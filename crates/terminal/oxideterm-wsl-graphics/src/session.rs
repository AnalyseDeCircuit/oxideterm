// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Session registry for WSL graphics.
//!
//! Tauri owns WSL graphics sessions in backend state, not in the React view.
//! Native keeps the same ownership boundary here: the registry owns VNC,
//! desktop/app child processes, while the GPUI viewer connects to VNC directly.

use std::{collections::HashMap, sync::Arc};

use tokio::process::Child;
use tokio::sync::RwLock;

use crate::{GraphicsSessionMode, WslGraphicsError, WslGraphicsSession, wsl};

pub const MAX_APP_SESSIONS_PER_DISTRO: usize = 4;
pub const MAX_APP_SESSIONS_GLOBAL: usize = 8;
pub const MAX_DESKTOP_SESSIONS_PER_DISTRO: usize = 1;

// Every window has its own registry. Reservations must span windows and cover
// the asynchronous launch interval, including cancellation before publication.
static RESERVED: std::sync::Mutex<Vec<(uuid::Uuid, String, bool)>> =
    std::sync::Mutex::new(Vec::new());
struct Reservation {
    id: uuid::Uuid,
    cleanup_distro: Option<String>,
}
impl Reservation {
    fn acquire(distro: &str, desktop: bool) -> Result<Self, WslGraphicsError> {
        let mut slots = RESERVED.lock().unwrap();
        let same = slots
            .iter()
            .filter(|(_, name, kind)| *kind == desktop && name.eq_ignore_ascii_case(distro))
            .count();
        if desktop && same >= MAX_DESKTOP_SESSIONS_PER_DISTRO {
            return Err(WslGraphicsError::SessionLimit(format!(
                "A graphics session is already active for '{distro}'. Stop it first."
            )));
        }
        if !desktop {
            if slots.iter().filter(|(_, _, kind)| !*kind).count() >= MAX_APP_SESSIONS_GLOBAL {
                return Err(WslGraphicsError::SessionLimit(format!(
                    "Global app session limit reached (max {MAX_APP_SESSIONS_GLOBAL}). Stop an existing session first."
                )));
            }
            if same >= MAX_APP_SESSIONS_PER_DISTRO {
                return Err(WslGraphicsError::SessionLimit(format!(
                    "App session limit reached for '{distro}' (max {MAX_APP_SESSIONS_PER_DISTRO}). Stop an existing session first."
                )));
            }
        }
        let id = uuid::Uuid::new_v4();
        slots.push((id, distro.to_owned(), desktop));
        Ok(Self {
            id,
            cleanup_distro: None,
        })
    }

    async fn cleanup(&mut self) {
        if let Some(distro) = &self.cleanup_distro {
            wsl::cleanup_wsl_session(distro, self.id).await;
            self.cleanup_distro = None;
        }
    }
}
#[cfg(test)]
#[test]
fn desktop_reservation_excludes_a_concurrent_window_until_cancelled() {
    let name = uuid::Uuid::new_v4().to_string();
    let first = Reservation::acquire(&name, true).unwrap();
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                assert!(matches!(
                    Reservation::acquire(&name, true),
                    Err(WslGraphicsError::SessionLimit(_))
                ))
            })
            .join()
            .unwrap();
    });
    let old_id = first.id;
    drop(first);
    assert_ne!(old_id, Reservation::acquire(&name, true).unwrap().id);
}

impl Drop for Reservation {
    fn drop(&mut self) {
        RESERVED.lock().unwrap().retain(|(id, _, _)| *id != self.id);
        // A launch or stop future can be cancelled while WSL owns Linux children.
        if let Some(distro) = self.cleanup_distro.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let id = self.id;
            runtime.spawn(async move { wsl::cleanup_wsl_session(&distro, id).await });
        }
    }
}

pub struct WslGraphicsState {
    launch: tokio::sync::Mutex<()>,
    sessions: Arc<RwLock<HashMap<String, WslGraphicsHandle>>>,
}

struct WslGraphicsHandle {
    reservation: Reservation,
    info: WslGraphicsSession,
    vnc_child: Child,
    desktop_child: Option<Child>,
    vnc_port: u16,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl WslGraphicsState {
    pub fn new() -> Self {
        Self {
            launch: Default::default(),
            sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn start_desktop(
        &self,
        distro: String,
    ) -> Result<WslGraphicsSession, WslGraphicsError> {
        let mut reservation = Reservation::acquire(&distro, true)?;
        let _launch = self.launch.lock().await;
        let session_id = reservation.id.to_string();
        let prerequisites = wsl::check_prerequisites_async(&distro).await?;
        reservation.cleanup_distro = Some(distro.clone());
        let (vnc_port, vnc_child, desktop_child) = match wsl::start_session(
            &distro,
            reservation.id,
            prerequisites.desktop.launch_cmd,
            &prerequisites.dbus_cmd,
            prerequisites.desktop.extra_env,
        )
        .await
        {
            Ok(result) => result,
            Err(error) => {
                reservation.cleanup().await;
                return Err(error);
            }
        };

        let session = WslGraphicsSession {
            id: session_id.clone(),
            vnc_port,
            distro: distro.clone(),
            desktop_name: prerequisites.desktop.display_name.to_string(),
            mode: GraphicsSessionMode::Desktop,
        };
        let handle = WslGraphicsHandle {
            reservation,
            info: session.clone(),
            vnc_child,
            desktop_child,
            vnc_port,
            stop_tx: None,
        };
        self.sessions.write().await.insert(session_id, handle);
        Ok(session)
    }

    pub async fn start_app(
        &self,
        distro: String,
        argv: Vec<String>,
        title: Option<String>,
        geometry: Option<String>,
    ) -> Result<WslGraphicsSession, WslGraphicsError> {
        validate_argv(&argv)?;
        let mut reservation = Reservation::acquire(&distro, false)?;
        let _launch = self.launch.lock().await;
        let session_id = reservation.id.to_string();
        wsl::check_vnc_available(&distro).await?;
        reservation.cleanup_distro = Some(distro.clone());
        let (vnc_port, _x_display, vnc_child, app_child) =
            match wsl::start_app_session(&distro, reservation.id, &argv, geometry.as_deref()).await
            {
                Ok(app) => app,
                Err(e) => {
                    reservation.cleanup().await;
                    return Err(e);
                }
            };

        // Tauri gives app sessions a short grace point before relying on the
        // exit watcher. Keep the same observable ordering before returning.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        let app_title = title.clone().unwrap_or_else(|| argv[0].clone());
        let session = WslGraphicsSession {
            id: session_id.clone(),
            vnc_port,
            distro: distro.clone(),
            desktop_name: app_title,
            mode: GraphicsSessionMode::App { argv, title },
        };
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let handle = WslGraphicsHandle {
            reservation,
            info: session.clone(),
            vnc_child,
            desktop_child: None,
            vnc_port,
            stop_tx: Some(stop_tx),
        };
        self.sessions
            .write()
            .await
            .insert(session_id.clone(), handle);

        self.spawn_app_exit_watcher(session_id, app_child, stop_rx);
        Ok(session)
    }

    pub async fn stop(&self, session_id: &str) -> Result<(), WslGraphicsError> {
        let mut sessions = self.sessions.write().await;
        match sessions.remove(session_id) {
            Some(mut handle) => {
                drop(sessions);
                tracing::info!("WSL Graphics: stopping session {}", session_id);
                if let Some(tx) = handle.stop_tx.take() {
                    let _ = tx.send(());
                }
                let _ = handle.vnc_child.kill().await;
                if let Some(desktop) = handle.desktop_child.as_mut() {
                    let _ = desktop.kill().await;
                }
                handle.reservation.cleanup().await;
                Ok(())
            }
            None => {
                tracing::debug!(
                    "WSL Graphics: session {} already removed, ignoring",
                    session_id
                );
                Ok(())
            }
        }
    }

    pub async fn reconnect(
        &self,
        session_id: &str,
    ) -> Result<WslGraphicsSession, WslGraphicsError> {
        let sessions = self.sessions.read().await;
        let handle = sessions
            .get(session_id)
            .ok_or_else(|| WslGraphicsError::SessionNotFound(session_id.to_string()))?;

        tracing::info!(
            "WSL Graphics: reconnecting session {} (VNC port {})",
            session_id,
            handle.vnc_port
        );
        Ok(handle.info.clone())
    }

    pub async fn list_sessions(&self) -> Vec<WslGraphicsSession> {
        self.sessions
            .read()
            .await
            .values()
            .map(|handle| handle.info.clone())
            .collect()
    }

    pub async fn detect_wslg(&self, distro: &str) -> Result<crate::WslgStatus, WslGraphicsError> {
        crate::wslg::detect_wslg_async(distro).await
    }

    pub async fn shutdown(&self) {
        let _launch = self.launch.lock().await;
        let sessions = self.list_session_ids().await;
        for session_id in sessions {
            let _ = self.stop(&session_id).await;
        }
    }

    async fn list_session_ids(&self) -> Vec<String> {
        self.sessions.read().await.keys().cloned().collect()
    }

    fn spawn_app_exit_watcher(
        &self,
        session_id: String,
        mut app_child: Child,
        stop_rx: tokio::sync::oneshot::Receiver<()>,
    ) {
        // The registry owns the stop sender. A strong reference here would
        // keep every session alive when its last window closes.
        let sessions = Arc::downgrade(&self.sessions);
        tokio::spawn(async move {
            tokio::select! {
                status = app_child.wait() => {
                    if let Err(error) = status {
                        tracing::warn!("WSL Graphics App: error waiting for session {session_id}: {error}");
                    }
                    let Some(sessions) = sessions.upgrade() else { return };
                    let handle = sessions.write().await.remove(&session_id);
                    if let Some(mut handle) = handle {
                        let _ = handle.vnc_child.kill().await;
                        handle.reservation.cleanup().await;
                    }
                }
                _ = stop_rx => {
                    let _ = app_child.kill().await;
                }
            }
        });
    }
}

impl Default for WslGraphicsState {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_argv(argv: &[String]) -> Result<(), WslGraphicsError> {
    if argv.is_empty() {
        return Err(WslGraphicsError::InvalidAppArgv(
            "argv must contain at least one element (the program name)".to_string(),
        ));
    }
    let program = &argv[0];
    if program.is_empty() {
        return Err(WslGraphicsError::InvalidAppArgv(
            "Program name cannot be empty".to_string(),
        ));
    }

    const FORBIDDEN: &[char] = &[
        ';', '|', '&', '`', '$', '(', ')', '{', '}', '<', '>', '\n', '\r', '\\', '\'', '"', '!',
        '#',
    ];
    for (index, arg) in argv.iter().enumerate() {
        for ch in FORBIDDEN {
            if arg.contains(*ch) {
                return Err(WslGraphicsError::InvalidAppArgv(format!(
                    "argv[{index}] contains forbidden shell metacharacter '{ch}'"
                )));
            }
        }
    }
    if program.contains("..") {
        return Err(WslGraphicsError::InvalidAppArgv(
            "Program name must not contain '..' (path traversal)".to_string(),
        ));
    }
    if program.starts_with("./") || program.starts_with("../") {
        return Err(WslGraphicsError::InvalidAppArgv(
            "Program name must be a bare command or absolute path, not relative".to_string(),
        ));
    }

    let total_len = argv.iter().map(String::len).sum::<usize>();
    if total_len > 4096 {
        return Err(WslGraphicsError::InvalidAppArgv(format!(
            "Total argv length ({total_len}) exceeds limit (4096 bytes)"
        )));
    }
    Ok(())
}
