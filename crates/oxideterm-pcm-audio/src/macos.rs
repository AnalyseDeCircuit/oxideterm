// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::Mutex;
#[cfg(feature = "playback")]
use std::{ffi::c_void, ptr::NonNull, sync::mpsc::SyncSender};

use block2::RcBlock;
use objc2::{rc::autoreleasepool, runtime::Bool};
use objc2_avf_audio::{AVAudioRoutingArbiter, AVAudioRoutingArbitrationCategory};
#[cfg(feature = "playback")]
use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectRemovePropertyListener, kAudioHardwareNoError,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
};
use objc2_foundation::NSError;

#[cfg(feature = "playback")]
use crate::playback::WorkerEvent;

#[cfg(feature = "playback")]
fn default_output_device_address() -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// CoreAudio HAL callback invoked when the system default output device changes.
///
/// Safety: `client_data` must be a valid pointer to a boxed `SyncSender<WorkerEvent>`
/// whose lifetime extends until after `AudioObjectRemovePropertyListener` returns.
#[cfg(feature = "playback")]
unsafe extern "C-unwind" fn default_output_device_listener_proc(
    _object_id: AudioObjectID,
    _number_addresses: u32,
    _addresses: NonNull<AudioObjectPropertyAddress>,
    client_data: *mut c_void,
) -> i32 {
    if !client_data.is_null() {
        // SAFETY: `DefaultOutputDeviceListener` keeps the boxed sender alive until
        // after `AudioObjectRemovePropertyListener` completes in `Drop`.
        let sender = unsafe { &*(client_data as *const SyncSender<WorkerEvent>) };
        let _ = sender.try_send(WorkerEvent::DefaultDeviceChanged);
    }
    kAudioHardwareNoError
}

/// RAII listener for macOS `kAudioHardwarePropertyDefaultOutputDevice` changes.
#[cfg(feature = "playback")]
pub(crate) struct DefaultOutputDeviceListener {
    client_data: *mut SyncSender<WorkerEvent>,
}

#[cfg(feature = "playback")]
impl DefaultOutputDeviceListener {
    pub(crate) fn register(sender: SyncSender<WorkerEvent>) -> Option<Self> {
        let client_data = Box::into_raw(Box::new(sender));
        let mut address = default_output_device_address();
        let status = unsafe {
            AudioObjectAddPropertyListener(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&mut address),
                Some(default_output_device_listener_proc),
                client_data.cast::<c_void>(),
            )
        };
        if status != kAudioHardwareNoError {
            // SAFETY: Registration failed, so CoreAudio holds no reference to `client_data`.
            unsafe {
                drop(Box::from_raw(client_data));
            }
            eprintln!(
                "[oxideterm:pcm-audio] failed to watch macOS default output device (status={status})"
            );
            return None;
        }
        Some(Self { client_data })
    }
}

#[cfg(feature = "playback")]
impl Drop for DefaultOutputDeviceListener {
    fn drop(&mut self) {
        let mut address = default_output_device_address();
        let _ = unsafe {
            AudioObjectRemovePropertyListener(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&mut address),
                Some(default_output_device_listener_proc),
                self.client_data.cast::<c_void>(),
            )
        };
        // SAFETY: `AudioObjectRemovePropertyListener` guarantees no further callbacks
        // will dereference `self.client_data`.
        unsafe {
            drop(Box::from_raw(self.client_data));
        }
    }
}

/// Participates in macOS AirPods automatic switching via `AVAudioRoutingArbiter`
/// on behalf of the GUI host process.
pub(crate) fn begin_host_playback_arbitration(on_complete: impl FnOnce() + Send + 'static) {
    let on_complete = Mutex::new(Some(on_complete));
    autoreleasepool(|_| {
        let handler = RcBlock::new(move |_default_device_changed: Bool, error: *mut NSError| {
            if !error.is_null() {
                // SAFETY: CoreAudio/AVFAudio passes a valid NSError pointer when non-null.
                let error_ref = unsafe { &*error };
                eprintln!(
                    "[oxideterm:pcm-audio] AVAudioRoutingArbiter playback arbitration returned error: {error_ref:?}"
                );
            }
            let callback = on_complete
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(callback) = callback {
                callback();
            }
        });
        // SAFETY: `AVAudioRoutingArbiter` is available on macOS 11+ (our deployment target)
        // and its singleton methods are thread-safe (`Send + Sync`).
        unsafe {
            let arbiter = AVAudioRoutingArbiter::sharedRoutingArbiter();
            arbiter.beginArbitrationWithCategory_completionHandler(
                AVAudioRoutingArbitrationCategory::Playback,
                &handler,
            );
        }
    });
}

/// Participates in macOS AirPods automatic switching via `AVAudioRoutingArbiter`.
#[cfg(feature = "playback")]
pub(crate) fn begin_playback_arbitration(sender: SyncSender<WorkerEvent>, generation: u64) {
    autoreleasepool(|_| {
        let handler = RcBlock::new(move |default_device_changed: Bool, error: *mut NSError| {
            if !error.is_null() {
                // SAFETY: CoreAudio/AVFAudio passes a valid NSError pointer when non-null.
                let error_ref = unsafe { &*error };
                eprintln!(
                    "[oxideterm:pcm-audio] AVAudioRoutingArbiter playback arbitration returned error: {error_ref:?}"
                );
            }
            let _ = sender.try_send(WorkerEvent::ArbitrationComplete {
                generation,
                default_device_changed: default_device_changed.as_bool(),
            });
        });
        // SAFETY: `AVAudioRoutingArbiter` is available on macOS 11+ (our deployment target)
        // and its singleton methods are thread-safe (`Send + Sync`).
        unsafe {
            let arbiter = AVAudioRoutingArbiter::sharedRoutingArbiter();
            arbiter.beginArbitrationWithCategory_completionHandler(
                AVAudioRoutingArbitrationCategory::Playback,
                &handler,
            );
        }
    });
}

/// Releases routing arbitration so nearby Apple devices can reclaim AirPods cleanly.
pub(crate) fn leave_playback_arbitration() {
    autoreleasepool(|_| unsafe {
        let arbiter = AVAudioRoutingArbiter::sharedRoutingArbiter();
        arbiter.leaveArbitration();
    });
}
