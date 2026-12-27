// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Direct sampling is legal only when Vulkan agrees with the exact CPU
//! layout of this host allocation. Other strides use the buffer-copy path.

use super::{Importer, LinearBgra};
use ash::vk;
use std::{
    os::fd::{AsRawFd, IntoRawFd},
    sync::Arc,
};
use wgpu::hal::{self, api::Vulkan};

struct Image {
    device: ash::Device,
    raw: vk::Image,
    memory: vk::DeviceMemory,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: this guard is transferred to the HAL destruction callback,
        // or remains local if import failed before any GPU submission.
        unsafe {
            self.device.destroy_image(self.raw, None);
            if self.memory != vk::DeviceMemory::null() {
                self.device.free_memory(self.memory, None);
            }
        }
    }
}

impl Importer {
    pub(super) fn linear_image(
        &self,
        plane: &LinearBgra<'_>,
        ticket: impl Send + Sync + 'static,
    ) -> Option<Arc<wgpu::TextureView>> {
        let extent = wgpu::Extent3d {
            width: plane.width,
            height: plane.height,
            depth_or_array_layers: 1,
        };
        let format = vk::Format::B8G8R8A8_UNORM;
        let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
        let device = unsafe { self.device.as_hal::<Vulkan>() }?;
        let raw = device.raw_device();
        let instance = device.shared_instance().raw_instance();
        let physical = device.raw_physical_device();
        let mut input = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(handle);
        let mut external = vk::ExternalImageFormatProperties::default();
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(format)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::LINEAR)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .push_next(&mut input);
        let mut properties = vk::ImageFormatProperties2::default().push_next(&mut external);
        // SAFETY: all queries use GPUI's selected physical device. No tiled
        // modifiers or foreign decoder-produced layouts enter this path.
        let features = unsafe {
            instance
                .get_physical_device_image_format_properties2(physical, &info, &mut properties)
                .ok()?;
            instance
                .get_physical_device_format_properties(physical, format)
                .linear_tiling_features
        };
        let limit = properties.image_format_properties.max_extent;
        if limit.width < extent.width
            || limit.height < extent.height
            || !features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR)
            || !external
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
        {
            return None;
        }
        let mut memory_info = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle);
        let desc = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: plane.width,
                height: plane.height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::LINEAR)
            .usage(vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::PREINITIALIZED)
            .push_next(&mut memory_info);
        let mut image = Image {
            device: raw.clone(),
            raw: unsafe { raw.create_image(&desc, None).ok()? },
            memory: vk::DeviceMemory::null(),
        };
        let color = vk::ImageAspectFlags::COLOR;
        let layout = unsafe {
            raw.get_image_subresource_layout(
                image.raw,
                vk::ImageSubresource::default().aspect_mask(color),
            )
        };
        let requirements = unsafe { raw.get_image_memory_requirements(image.raw) };
        if layout.offset != plane.offset
            || layout.row_pitch != u64::from(plane.stride)
            || requirements.size > plane.bytes as u64
        {
            return None;
        }
        let fd = plane.fd.try_clone().ok()?;
        let ext = ash::khr::external_memory_fd::Device::new(instance, raw);
        let mut types = vk::MemoryFdPropertiesKHR::default();
        unsafe {
            ext.get_memory_fd_properties(handle, fd.as_raw_fd(), &mut types)
                .ok()?;
        }
        let bits = types.memory_type_bits & requirements.memory_type_bits;
        if bits == 0 {
            return None;
        }
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(handle)
            .fd(fd.as_raw_fd());
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image.raw);
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(plane.bytes as u64)
            .memory_type_index(bits.trailing_zeros())
            .push_next(&mut import)
            .push_next(&mut dedicated);
        // SAFETY: Vulkan takes the duplicate only after allocation succeeds.
        image.memory = unsafe { raw.allocate_memory(&alloc, None).ok()? };
        let _ = fd.into_raw_fd();
        unsafe {
            raw.bind_image_memory(image.raw, image.memory, 0).ok()?;
        }

        // PREINITIALIZED preserves the helper's completed CPU write. Starting
        // at UNDEFINED would permit the driver to discard the entire picture.
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let barrier = vk::ImageMemoryBarrier::default()
            .image(image.raw)
            .old_layout(vk::ImageLayout::PREINITIALIZED)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .src_access_mask(vk::AccessFlags::HOST_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .subresource_range(
                vk::ImageSubresourceRange::default()
                    .aspect_mask(color)
                    .level_count(1)
                    .layer_count(1),
            );
        unsafe {
            encoder.as_hal_mut::<Vulkan, _, _>(|cmd| {
                raw.cmd_pipeline_barrier(
                    cmd?.raw_handle(),
                    vk::PipelineStageFlags::HOST,
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[barrier],
                );
                Some(())
            })?;
        }
        let state = wgpu::TextureUses::RESOURCE;
        let texture_desc = hal::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: state,
            memory_flags: hal::MemoryFlags::empty(),
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            view_formats: Vec::new(),
        };
        // SAFETY: release the ticket only after wgpu retires the last use,
        // including retained scenes and commands queued on earlier repaints.
        let external = unsafe {
            device.texture_from_raw(
                image.raw,
                &texture_desc,
                Some(Box::new(move || {
                    drop(image);
                    drop(ticket);
                })),
                hal::vulkan::TextureMemory::External,
            )
        };
        drop(device);
        self.queue.submit([encoder.finish()])?;
        let desc = wgpu::TextureDescriptor {
            label: None,
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            view_formats: &[],
        };
        // SAFETY: the preceding barrier is ordered on the same queue as GPUI.
        let texture = unsafe {
            self.device
                .create_texture_from_hal::<Vulkan>(external, &desc, state, true)
        };
        let view = Arc::new(texture.create_view(&Default::default()));
        self.queue.on_submitted_work_done(move || drop(texture));
        Some(view)
    }
}
