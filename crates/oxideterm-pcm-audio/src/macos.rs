// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::{Mutex, OnceLock};
#[cfg(feature = "playback")]
use std::{ffi::c_void, ptr::NonNull, sync::mpsc::SyncSender};

use block2::RcBlock;
use objc2::{
    msg_send,
    rc::autoreleasepool,
    runtime::{AnyClass, AnyObject, Bool},
};
use objc2_avf_audio::{AVAudioRoutingArbiter, AVAudioRoutingArbitrationCategory};
#[cfg(feature = "playback")]
use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress,
    AudioObjectRemovePropertyListener, kAudioHardwareNoError,
    kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSObject, NSString};

#[link(name = "MediaPlayer", kind = "framework")]
unsafe extern "C" {
    static MPMediaItemPropertyTitle: &'static NSString;
    static MPNowPlayingInfoPropertyPlaybackRate: &'static NSString;
    static MPNowPlayingInfoPropertyIsLiveStream: &'static NSString;
}

const MP_NOW_PLAYING_PLAYBACK_STATE_PLAYING: usize = 1;
const MP_NOW_PLAYING_PLAYBACK_STATE_STOPPED: usize = 3;
const MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS: isize = 0;
const NOW_PLAYING_TITLE: &str = "OxideTerm Remote Desktop";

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

/// Updates macOS `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter` so
/// `audiomxd` promotes remote desktop playback from low-priority Ambient (201)
/// to Media Playback (301), enabling AirPods Smart Routing to switch away from
/// an actively playing iPhone/iPad and yield back immediately when playback stops.
fn set_now_playing_active(active: bool) {
    static NOW_PLAYING_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static REMOTE_COMMANDS_INSTALLED: OnceLock<()> = OnceLock::new();

    let _guard = NOW_PLAYING_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    autoreleasepool(|_| {
        let Some(command_center_cls) = AnyClass::get(c"MPRemoteCommandCenter") else {
            return;
        };
        let Some(info_center_cls) = AnyClass::get(c"MPNowPlayingInfoCenter") else {
            return;
        };

        // SAFETY: `MPRemoteCommandCenter` and `MPNowPlayingInfoCenter` are
        // process-wide MediaPlayer singletons available on macOS 10.12.2+.
        unsafe {
            let command_center: *mut AnyObject = msg_send![command_center_cls, sharedCommandCenter];
            let info_center: *mut AnyObject = msg_send![info_center_cls, defaultCenter];
            if command_center.is_null() || info_center.is_null() {
                return;
            }

            let play_cmd: *mut AnyObject = msg_send![command_center, playCommand];
            let pause_cmd: *mut AnyObject = msg_send![command_center, pauseCommand];

            if active {
                REMOTE_COMMANDS_INSTALLED.get_or_init(|| {
                    if !play_cmd.is_null() {
                        let play_handler = RcBlock::new(|_event: *mut AnyObject| -> isize {
                            MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
                        });
                        let _: *mut AnyObject =
                            msg_send![play_cmd, addTargetWithHandler: &*play_handler];
                    }
                    if !pause_cmd.is_null() {
                        // When another Apple device reclaims AirPods, `BTSmartRoutingDaemon`
                        // sends a remote Pause command to the Mac's Now Playing client.
                        // Clearing Now Playing lets the other device take AirPods cleanly.
                        let pause_handler = RcBlock::new(|_event: *mut AnyObject| -> isize {
                            set_now_playing_active(false);
                            leave_playback_arbitration();
                            MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
                        });
                        let _: *mut AnyObject =
                            msg_send![pause_cmd, addTargetWithHandler: &*pause_handler];
                    }
                });

                if !play_cmd.is_null() {
                    let _: () = msg_send![play_cmd, setEnabled: Bool::YES];
                }
                if !pause_cmd.is_null() {
                    let _: () = msg_send![pause_cmd, setEnabled: Bool::YES];
                }

                let title = NSString::from_str(NOW_PLAYING_TITLE);
                let rate = NSNumber::new_f64(1.0);
                let live = NSNumber::new_bool(true);
                let keys: [&NSString; 3] = [
                    MPMediaItemPropertyTitle,
                    MPNowPlayingInfoPropertyPlaybackRate,
                    MPNowPlayingInfoPropertyIsLiveStream,
                ];
                let values: [&NSObject; 3] = [&*title, &*rate, &*live];
                let info = NSDictionary::from_slices(&keys, &values);

                let _: () = msg_send![info_center, setNowPlayingInfo: &*info];
                let _: () =
                    msg_send![info_center, setPlaybackState: MP_NOW_PLAYING_PLAYBACK_STATE_PLAYING];
            } else {
                let _: () =
                    msg_send![info_center, setPlaybackState: MP_NOW_PLAYING_PLAYBACK_STATE_STOPPED];
                let null_info: *const AnyObject = std::ptr::null();
                let _: () = msg_send![info_center, setNowPlayingInfo: null_info];
                if !play_cmd.is_null() {
                    let _: () = msg_send![play_cmd, setEnabled: Bool::NO];
                }
                if !pause_cmd.is_null() {
                    let _: () = msg_send![pause_cmd, setEnabled: Bool::NO];
                }
            }
        }
    });
}

/// Participates in macOS AirPods automatic switching via `MPNowPlayingInfoCenter`
/// and `AVAudioRoutingArbiter` on behalf of the GUI host process.
pub(crate) fn begin_host_playback_arbitration(on_complete: impl FnOnce() + Send + 'static) {
    // Publish Now Playing first so `audiomxd` raises Mac's routing score to 301
    // (Media Playback) before the helper opens its CoreAudio output stream.
    set_now_playing_active(true);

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

/// Releases host Now Playing state and routing arbitration so nearby Apple
/// devices can reclaim AirPods immediately.
pub(crate) fn leave_host_playback_arbitration() {
    set_now_playing_active(false);
    leave_playback_arbitration();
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
