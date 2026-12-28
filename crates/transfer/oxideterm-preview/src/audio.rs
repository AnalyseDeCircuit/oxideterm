// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(not(target_family = "wasm"))]
use std::fs::File;
use std::{path::Path, time::Duration};

#[cfg(not(target_family = "wasm"))]
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};

#[derive(Clone, Debug, PartialEq)]
pub struct AudioPreviewSnapshot {
    pub state: AudioPreviewState,
    pub position: Duration,
    pub duration: Option<Duration>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioPreviewState {
    Loading,
    Stopped,
    Playing,
    Paused,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AudioPreviewCommand {
    PlayPause,
    Seek(Duration),
    Stop,
}

pub trait AudioPreviewBackend {
    fn load(&mut self, path: &Path) -> Result<AudioPreviewSnapshot, String>;
    fn command(&mut self, command: AudioPreviewCommand) -> Result<AudioPreviewSnapshot, String>;
    fn snapshot(&self) -> AudioPreviewSnapshot;
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
pub struct RodioAudioPreviewBackend {
    tx: Option<std::sync::mpsc::SyncSender<AudioPreviewCommand>>,
    status: Option<std::sync::Arc<std::sync::Mutex<(AudioPreviewSnapshot, usize)>>>,
}

#[cfg(not(target_family = "wasm"))]
impl RodioAudioPreviewBackend {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn load_asset(
        &mut self,
        asset: crate::PreviewAssetOwner,
    ) -> Result<AudioPreviewSnapshot, String> {
        self.tx = None;
        let (tx, rx) = std::sync::mpsc::sync_channel(16);
        let state = std::sync::Arc::new(std::sync::Mutex::new((
            AudioPreviewSnapshot {
                state: AudioPreviewState::Loading,
                position: Duration::ZERO,
                duration: None,
                error: None,
            },
            0usize,
        )));
        self.status = Some(state.clone());
        // The decoder and its asset lease live until the last command sender drops.
        let worker = std::thread::Builder::new()
            .name("audio-preview".into())
            .spawn(move || {
                let mut player = AudioPlayer::default();
                let mut result = player.load(asset.path());
                let mut acknowledged = false;
                loop {
                    let snapshot = result.unwrap_or_else(|error| AudioPreviewSnapshot {
                        state: AudioPreviewState::Error,
                        position: Duration::ZERO,
                        duration: None,
                        error: Some(error),
                    });
                    let next = snapshot.state;
                    {
                        let mut guard = state.lock().unwrap();
                        guard.0 = snapshot;
                        if acknowledged {
                            guard.1 = guard.1.saturating_sub(1);
                        }
                        if next == AudioPreviewState::Error {
                            guard.1 = 0;
                            break;
                        }
                    }
                    acknowledged = false;
                    let command = if next == AudioPreviewState::Playing {
                        match rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(cmd) => cmd,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                result = Ok(player.snapshot());
                                continue;
                            }
                            Err(_) => break,
                        }
                    } else if let Ok(cmd) = rx.recv() {
                        cmd
                    } else {
                        break;
                    };
                    acknowledged = true;
                    if player.sink.as_ref().is_some_and(Player::empty) {
                        if let Err(err) = player.load(asset.path()) {
                            result = Err(err);
                            continue;
                        }
                    }
                    result = player.command(command);
                }
            });
        match worker {
            Ok(_) => self.tx = Some(tx),
            Err(error) => {
                let message = error.to_string();
                self.status = None;
                return Err(message);
            }
        }
        Ok(self.snapshot())
    }
}

#[cfg(not(target_family = "wasm"))]
impl AudioPreviewBackend for RodioAudioPreviewBackend {
    fn load(&mut self, path: &Path) -> Result<AudioPreviewSnapshot, String> {
        self.load_asset(crate::PreviewAssetOwner::local(
            path,
            "audio",
            crate::PreviewAssetKind::Audio,
        ))
    }
    fn command(&mut self, command: AudioPreviewCommand) -> Result<AudioPreviewSnapshot, String> {
        if command == AudioPreviewCommand::Stop {
            self.tx = None;
            self.status = None;
        } else if let (Some(tx), Some(status)) = (&self.tx, &self.status) {
            let mut guard = status.lock().unwrap();
            tx.try_send(command).map_err(|e| e.to_string())?;
            guard.1 += 1;
        }
        Ok(self.snapshot())
    }
    fn snapshot(&self) -> AudioPreviewSnapshot {
        if let Some(status) = &self.status {
            let guard = status.lock().unwrap();
            let mut snapshot = guard.0.clone();
            if guard.1 != 0 {
                snapshot.state = AudioPreviewState::Loading;
            }
            return snapshot;
        }
        AudioPreviewSnapshot {
            state: AudioPreviewState::Stopped,
            position: Duration::ZERO,
            duration: None,
            error: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct AudioPlayer {
    stream: Option<MixerDeviceSink>,
    sink: Option<Player>,
    duration: Option<Duration>,
    last_error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct UnsupportedAudioPreviewBackend;

#[cfg(not(target_family = "wasm"))]
impl AudioPreviewBackend for AudioPlayer {
    fn load(&mut self, path: &Path) -> Result<AudioPreviewSnapshot, String> {
        self.last_error = None;
        self.stop_current();
        let result = self.load_inner(path);
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result.map(|_| self.snapshot())
    }

    fn command(&mut self, command: AudioPreviewCommand) -> Result<AudioPreviewSnapshot, String> {
        if command == AudioPreviewCommand::Stop {
            self.last_error = None;
            self.stop_current();
            return Ok(self.snapshot());
        }
        let Some(sink) = self.sink.as_ref() else {
            return Ok(self.snapshot());
        };
        match command {
            AudioPreviewCommand::PlayPause => {
                if sink.is_paused() {
                    sink.play();
                } else {
                    sink.pause();
                }
            }
            AudioPreviewCommand::Seek(position) => {
                sink.try_seek(position)
                    .map_err(|error| format!("failed to seek audio preview: {error}"))?;
            }
            AudioPreviewCommand::Stop => {}
        }
        Ok(self.snapshot())
    }

    fn snapshot(&self) -> AudioPreviewSnapshot {
        if let Some(error) = &self.last_error {
            return AudioPreviewSnapshot {
                state: AudioPreviewState::Error,
                position: Duration::ZERO,
                duration: self.duration,
                error: Some(error.clone()),
            };
        }
        let Some(sink) = self.sink.as_ref() else {
            return AudioPreviewSnapshot {
                state: AudioPreviewState::Stopped,
                position: Duration::ZERO,
                duration: self.duration,
                error: None,
            };
        };
        let state = if sink.empty() {
            AudioPreviewState::Stopped
        } else if sink.is_paused() {
            AudioPreviewState::Paused
        } else {
            AudioPreviewState::Playing
        };
        AudioPreviewSnapshot {
            state,
            position: if state == AudioPreviewState::Stopped {
                self.duration.unwrap_or_default()
            } else {
                sink.get_pos()
            },
            duration: self.duration,
            error: None,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
impl AudioPlayer {
    fn load_inner(&mut self, path: &Path) -> Result<(), String> {
        let mut stream = DeviceSinkBuilder::open_default_sink()
            .map_err(|error| format!("failed to open default audio output: {error}"))?;
        stream.log_on_drop(false);
        let sink = Player::connect_new(stream.mixer());
        let file = File::open(path)
            .map_err(|error| format!("failed to open audio preview file: {error}"))?;
        let source = Decoder::try_from(file)
            .map_err(|error| format!("failed to decode audio preview file: {error}"))?;
        self.duration = source.total_duration();
        // Pause before enqueueing so opening a preview cannot leak the first sample.
        sink.pause();
        sink.append(source);
        self.stream = Some(stream);
        self.sink = Some(sink);
        self.last_error = None;
        Ok(())
    }

    fn stop_current(&mut self) {
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.stream = None;
        self.duration = None;
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.stop_current();
    }
}

impl AudioPreviewBackend for UnsupportedAudioPreviewBackend {
    fn load(&mut self, _path: &Path) -> Result<AudioPreviewSnapshot, String> {
        Ok(self.snapshot())
    }

    fn command(&mut self, _command: AudioPreviewCommand) -> Result<AudioPreviewSnapshot, String> {
        Ok(self.snapshot())
    }

    fn snapshot(&self) -> AudioPreviewSnapshot {
        AudioPreviewSnapshot {
            state: AudioPreviewState::Error,
            position: Duration::ZERO,
            duration: None,
            error: Some("native audio output backend is not linked in this build".to_string()),
        }
    }
}
