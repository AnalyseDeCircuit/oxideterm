use super::*;

mod simple_path;
pub(super) use simple_path::simple_path;

struct RetainedTexture {
    id: AtlasTextureId,
    generation: Option<u64>,
    backdrop_version: Option<u64>,
}

pub(super) struct RetainedScene {
    id: u64,
    instance_generation: u64,
    instance_bytes: u64,
    path_offset: u64,
    textures: Vec<RetainedTexture>,
    backdrop: wgpu::TextureView,
    backdrop_color: Option<wgpu::Color>,
    backdrop_commands: wgpu::RenderBundle,
    frame_commands: wgpu::RenderBundle,
}

impl RetainedScene {
    fn refresh_textures(&mut self, atlas: &WgpuAtlas) -> bool {
        for texture in &mut self.textures {
            let info = atlas.get_texture_info(texture.id);
            if info.as_ref().map(|info| info.generation) != texture.generation {
                return false;
            }
            // An upload changes pixels, not bindings. Replay the backdrop bundle
            // without re-encoding commands or uploading the static instances.
            if let (Some(version), Some(info)) = (&mut texture.backdrop_version, info)
                && *version != info.content_version
            {
                *version = info.content_version;
                self.backdrop_color = None;
            }
        }
        true
    }
}

impl WgpuRendererCore {
    fn build_retained_scene(
        &mut self,
        scene: &Scene,
        id: u64,
        path: GpuSimplePath,
    ) -> Result<RetainedScene> {
        let instance_generation = self.instance_generation;
        let mut cursor = InstanceCursor::default();
        let instances = self.write_instances(scene, &mut cursor)?;
        let path_binding = self.write_instance_binding("animated_path", &mut cursor, &[path])?;
        self.prepare_texture_bind_groups(scene);

        let resources = &self.resources;
        let backdrop = resources.path_intermediate_view.as_ref().unwrap().clone();
        let backdrop_binding = self.create_texture_bind_group("animated_path_backdrop", &backdrop);
        let new_bundle = || {
            resources
                .device
                .create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                    label: Some("animated_path_scene"),
                    color_formats: &[Some(self.target_format)],
                    depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                        format: DEPTH_FORMAT,
                        depth_read_only: false,
                        stencil_read_only: true,
                    }),
                    sample_count: 1,
                    multiview: None,
                })
        };
        let mut prefix = new_bundle();
        let mut batches = scene.batches();
        for batch in batches.by_ref() {
            if matches!(batch, PrimitiveBatch::Paths(_)) {
                break;
            }
            self.encode_static_batch(&batch, &instances, &mut prefix);
        }

        // Foreground batches are composed after the path to preserve text and overlay blending.
        let mut frame = new_bundle();
        frame.set_pipeline(&resources.pipelines.cached_prefix);
        frame.set_bind_group(0, &resources.globals_bind_group, &[]);
        frame.set_bind_group(1, &path_binding.bind_group, &[]);
        frame.set_bind_group(2, &backdrop_binding, &[]);
        frame.draw(0..4, 0..1);
        frame.set_pipeline(&resources.pipelines.simple_paths);
        frame.set_bind_group(0, &resources.globals_bind_group, &[]);
        frame.set_bind_group(1, &path_binding.bind_group, &[]);
        frame.draw(
            0..6,
            path_binding.first_instance..path_binding.first_instance + 1,
        );
        for batch in batches {
            self.encode_static_batch(&batch, &instances, &mut frame);
        }

        let mut textures: Vec<RetainedTexture> = Vec::new();
        let mut in_backdrop = true;
        for batch in scene.batches() {
            let texture = match batch {
                PrimitiveBatch::MonochromeSprites { texture_id, .. }
                | PrimitiveBatch::SubpixelSprites { texture_id, .. }
                | PrimitiveBatch::PolychromeSprites { texture_id, .. } => texture_id,
                PrimitiveBatch::Paths(_) => {
                    in_backdrop = false;
                    continue;
                }
                _ => continue,
            };
            if !textures.iter().any(|previous| previous.id == texture) {
                textures.push(RetainedTexture {
                    id: texture,
                    generation: resources
                        .atlas_texture_bind_groups
                        .get(&texture)
                        .map(|group| group.texture_generation),
                    backdrop_version: if in_backdrop {
                        self.atlas
                            .get_texture_info(texture)
                            .map(|info| info.content_version)
                    } else {
                        None
                    },
                });
            }
        }

        Ok(RetainedScene {
            id,
            instance_generation,
            instance_bytes: cursor.previous_bytes + cursor.offset,
            path_offset: path_binding.offset,
            textures,
            backdrop,
            backdrop_color: None,
            backdrop_commands: prefix.finish(&wgpu::RenderBundleDescriptor::default()),
            frame_commands: frame.finish(&wgpu::RenderBundleDescriptor::default()),
        })
    }

    pub(super) fn render_retained_scene(
        &mut self,
        scene: &Scene,
        id: u64,
        path: GpuSimplePath,
        frame_view: &wgpu::TextureView,
        clear_color: wgpu::Color,
    ) -> Result<wgpu::SubmissionIndex> {
        // Regular frames release path intermediates, so retained rendering must
        // ensure its backdrop target exists regardless of how it is entered.
        self.ensure_path_intermediate();
        let cached = self.retained_scene.take().filter(|cached| {
            cached.id == id
                && cached.instance_generation == self.instance_generation
                && self.resources.path_intermediate_view.as_ref() == Some(&cached.backdrop)
        });

        let mut cached = if let Some(mut cached) = cached
            && cached.refresh_textures(&self.atlas)
        {
            let data = bytemuck::bytes_of(&path);
            match &self.resources.instance_data {
                InstanceData::Storage(buffer) => {
                    self.resources
                        .queue
                        .write_buffer(buffer, cached.path_offset, data);
                }
                InstanceData::Texture { .. } => {
                    Self::write_instance_texture(&self.resources, cached.path_offset, data);
                }
            }
            cached
        } else {
            self.build_retained_scene(scene, id, path)?
        };

        let mut encoder =
            self.resources
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("animated_path_frame"),
                });
        if cached.backdrop_color != Some(clear_color) {
            self.execute_retained_bundle(
                &mut encoder,
                &cached.backdrop,
                clear_color,
                &cached.backdrop_commands,
            );
            cached.backdrop_color = Some(clear_color);
        }
        self.execute_retained_bundle(
            &mut encoder,
            frame_view,
            clear_color,
            &cached.frame_commands,
        );

        let index = self.submit_frame(encoder.finish());
        let used_bytes = cached.instance_bytes;
        // Bind groups survive a mid-frame resize but still reference the preceding allocations.
        if cached.instance_generation == self.instance_generation {
            self.retained_scene = Some(cached);
        }
        self.record_frame_usage(used_bytes);
        Ok(index)
    }

    fn execute_retained_bundle(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: wgpu::Color,
        bundle: &wgpu::RenderBundle,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("animated_path_pass"),
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self
                    .depth_texture
                    .as_ref()
                    .expect("retained frame depth")
                    .view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        pass.execute_bundles(std::iter::once(bundle));
    }
    fn encode_static_batch<'a>(
        &'a self,
        batch: &PrimitiveBatch,
        instances: &'a InstanceBindings,
        encoder: &mut wgpu::RenderBundleEncoder<'a>,
    ) {
        let (pipeline, binding, range, texture) = match batch {
            PrimitiveBatch::Quads(range) => (
                &self.resources.pipelines.quads,
                &instances.quads,
                range,
                None,
            ),
            PrimitiveBatch::Shadows(range) => (
                &self.resources.pipelines.shadows,
                &instances.shadows,
                range,
                None,
            ),
            PrimitiveBatch::Underlines(range) => (
                &self.resources.pipelines.underlines,
                &instances.underlines,
                range,
                None,
            ),
            PrimitiveBatch::MonochromeSprites { texture_id, range } => (
                &self.resources.pipelines.mono_sprites,
                &instances.monochrome_sprites,
                range,
                Some(*texture_id),
            ),
            PrimitiveBatch::SubpixelSprites { texture_id, range } => (
                self.resources
                    .pipelines
                    .subpixel_sprites
                    .as_ref()
                    .unwrap_or(&self.resources.pipelines.mono_sprites),
                &instances.subpixel_sprites,
                range,
                Some(*texture_id),
            ),
            PrimitiveBatch::PolychromeSprites { texture_id, range } => (
                &self.resources.pipelines.poly_sprites,
                &instances.polychrome_sprites,
                range,
                Some(*texture_id),
            ),
            PrimitiveBatch::Paths(_) => unreachable!(),
            PrimitiveBatch::NativeViews(_)
            | PrimitiveBatch::Surfaces(_)
            | PrimitiveBatch::BackdropFilters(_)
            | PrimitiveBatch::FilterBoundary(_) => {
                unreachable!("filtered and external-surface scenes use the regular encoder")
            }
        };
        encoder.set_pipeline(pipeline);
        encoder.set_bind_group(0, &self.resources.globals_bind_group, &[]);
        encoder.set_bind_group(1, &binding.bind_group, &[]);
        if let Some(texture) = texture {
            let Some(texture) = self.resources.atlas_texture_bind_groups.get(&texture) else {
                return;
            };
            encoder.set_bind_group(2, &texture.bind_group, &[]);
        }
        encoder.draw(
            0..4,
            binding.first_instance + range.start as u32..binding.first_instance + range.end as u32,
        );
    }
}
