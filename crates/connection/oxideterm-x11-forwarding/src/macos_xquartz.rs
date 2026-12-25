// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(any(target_os = "macos", test))]
use std::path::{Path, PathBuf};

/// Official XQuartz download page shown when macOS X11 forwarding needs installation.
pub const XQUARTZ_DOWNLOAD_URL: &str = "https://www.xquartz.org/";

/// Homebrew Cask install command offered as a copyable hint when Homebrew is detected.
pub const XQUARTZ_HOMEBREW_COMMAND: &str = "brew install --cask xquartz";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MacOsXQuartzState {
    NotInstalled,
    InstalledNotRunning,
    Ready,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacOsXQuartzStatus {
    pub state: MacOsXQuartzState,
    pub homebrew_available: bool,
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn classify_macos_xquartz_state(
    installed: bool,
    has_display: bool,
) -> MacOsXQuartzState {
    if has_display {
        MacOsXQuartzState::Ready
    } else if installed {
        MacOsXQuartzState::InstalledNotRunning
    } else {
        MacOsXQuartzState::NotInstalled
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn xquartz_app_candidates(home_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/Applications/Utilities/XQuartz.app"),
        PathBuf::from("/Applications/XQuartz.app"),
    ];
    if let Some(home) = home_dir {
        candidates.push(home.join("Applications/Utilities/XQuartz.app"));
        candidates.push(home.join("Applications/XQuartz.app"));
    }
    candidates
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn xquartz_binary_candidates() -> [&'static Path; 2] {
    [
        Path::new("/opt/X11/bin/Xquartz"),
        Path::new("/opt/X11/bin/xauth"),
    ]
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn homebrew_binary_candidates() -> [&'static Path; 2] {
    [
        Path::new("/opt/homebrew/bin/brew"),
        Path::new("/usr/local/bin/brew"),
    ]
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn first_existing_path<'a, P>(
    candidates: &'a [P],
    exists: impl Fn(&Path) -> bool,
) -> Option<&'a Path>
where
    P: AsRef<Path>,
{
    candidates
        .iter()
        .map(AsRef::as_ref)
        .find(|path| exists(path))
}

#[cfg(target_os = "macos")]
pub(crate) fn find_xquartz_app_path() -> Option<PathBuf> {
    let home = std::env::home_dir();
    let candidates = xquartz_app_candidates(home.as_deref());
    first_existing_path(&candidates, Path::is_dir).map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
pub(crate) fn xquartz_is_installed() -> bool {
    find_xquartz_app_path().is_some()
        || first_existing_path(&xquartz_binary_candidates(), Path::is_file).is_some()
}

#[cfg(target_os = "macos")]
pub(crate) fn homebrew_is_available() -> bool {
    first_existing_path(&homebrew_binary_candidates(), Path::is_file).is_some()
}

/// Probes local macOS XQuartz installation and display availability without launching any server.
#[cfg(target_os = "macos")]
pub fn probe_macos_xquartz_status() -> MacOsXQuartzStatus {
    let installed = xquartz_is_installed();
    let homebrew_available = homebrew_is_available();
    // Checking the form must not connect to launchd: the connection itself starts XQuartz.
    let display = std::env::var("DISPLAY")
        .ok()
        .filter(|value| configured_display(value.trim()))
        .or_else(launchctl_display);
    let has_display = match display.as_deref().map(str::trim) {
        Some(value) => match launchd_socket(value) {
            Some(socket) => socket_identity(socket)
                .and_then(|id| server_socket_for(id.uid))
                .is_some(),
            None => crate::X11Display::parse(value).is_ok(),
        },
        None => socket_metadata(DISPLAY_ZERO).is_some(),
    };
    MacOsXQuartzStatus {
        state: classify_macos_xquartz_state(installed, has_display),
        homebrew_available,
    }
}

/// Returns a neutral ready status on non-macOS targets where XQuartz does not apply.
#[cfg(not(target_os = "macos"))]
pub fn probe_macos_xquartz_status() -> MacOsXQuartzStatus {
    MacOsXQuartzStatus {
        state: MacOsXQuartzState::Ready,
        homebrew_available: false,
    }
}

#[cfg(target_os = "macos")]
fn launchctl_display() -> Option<String> {
    use std::process::{Command, Stdio};

    let output = Command::new("/bin/launchctl")
        .args(["getenv", "DISPLAY"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let value = std::str::from_utf8(&output.stdout).ok()?.trim();
    (output.status.success() && configured_display(value)).then(|| value.to_owned())
}

/// Only match the socket names registered by XQuartz, never an arbitrary
/// user-supplied Unix socket, TCP display or a path containing a lookalike.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn launchd_socket(display: &str) -> Option<&str> {
    let (path, suffix) = display.rsplit_once(':')?;
    let socket = if suffix == "0" {
        display
    } else {
        let screen = suffix.strip_prefix("0.")?;
        if !screen.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        screen.parse::<u16>().ok()?;
        display.rsplit_once('.')?.0
    };
    let dir = path
        .strip_suffix("/org.xquartz")
        .or_else(|| path.strip_suffix("/org.macosforge.xquartz"))?;
    let (root, name) = dir.rsplit_once('/')?;
    let token = name.strip_prefix("com.apple.launchd.")?;
    if !matches!(
        root,
        "/tmp" | "/private/tmp" | "/var/run" | "/private/var/run"
    ) || token.is_empty()
        || !token.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(socket)
}

#[cfg(target_os = "macos")]
const DISPLAY_ZERO: &str = "/tmp/.X11-unix/X0";

#[cfg(target_os = "macos")]
fn socket_metadata(path: &str) -> Option<std::fs::Metadata> {
    use std::os::unix::fs::FileTypeExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.file_type().is_socket().then_some(meta)
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketIdentity {
    uid: u32,
    dev: u64,
    ino: u64,
}

#[cfg(target_os = "macos")]
impl From<std::fs::Metadata> for SocketIdentity {
    fn from(meta: std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            uid: meta.uid(),
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

#[cfg(target_os = "macos")]
fn socket_identity(socket: &str) -> Option<SocketIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = socket_metadata(socket)?;
    let parent = std::fs::symlink_metadata(Path::new(socket).parent()?).ok()?;
    if !parent.is_dir() || parent.uid() != meta.uid() || parent.mode() & 0o077 != 0 {
        return None;
    }
    Some(meta.into())
}

#[cfg(target_os = "macos")]
pub(crate) fn configured_display(value: &str) -> bool {
    // Discard a previous login's launchd endpoint, but never replace a custom
    // display just because the server is offline.
    !value.is_empty()
        && launchd_socket(value).is_none_or(|socket| socket_identity(socket).is_some())
}

#[cfg(target_os = "macos")]
fn server_socket_for(uid: u32) -> Option<SocketIdentity> {
    socket_metadata(DISPLAY_ZERO)
        .map(SocketIdentity::from)
        .filter(|id| id.uid == uid)
}

#[cfg(target_os = "macos")]
pub(crate) async fn display_zero_active() -> bool {
    tokio::time::timeout(
        std::time::Duration::from_millis(200),
        tokio::net::UnixStream::connect(DISPLAY_ZERO),
    )
    .await
    .is_ok_and(|result| result.is_ok())
}

#[cfg(target_os = "macos")]
mod startup {
    use super::*;
    use crate::{X11ForwardingError::MissingDisplay, X11Result};
    use std::{process::Stdio, time::Duration};
    use tokio::{
        net::UnixStream,
        process::Command,
        sync::Mutex,
        time::{Instant, sleep, timeout_at},
    };

    struct Attempt {
        socket: SocketIdentity,
        server: Option<SocketIdentity>,
        finished: Instant,
        ready: bool,
    }

    #[derive(PartialEq, Eq)]
    pub(crate) enum Readiness {
        Verified,
        Cached,
    }

    // launchd keeps the same socket across server restarts. Only reuse a
    // successful query while the corresponding X server socket is live.
    static STARTUP: Mutex<Option<Attempt>> = Mutex::const_new(None);

    pub(crate) async fn ensure_ready(
        socket: &str,
        deadline: Instant,
        recovery: bool,
    ) -> X11Result<Readiness> {
        let requested = Instant::now();
        let mut previous = timeout_at(deadline, STARTUP.lock())
            .await
            .map_err(|_| MissingDisplay)?;
        let identity = socket_identity(socket).ok_or(MissingDisplay)?;
        if let Some(attempt) = previous.as_ref()
            && attempt.socket == identity
        {
            if attempt.finished >= requested {
                return attempt
                    .ready
                    .then_some(Readiness::Verified)
                    .ok_or(MissingDisplay);
            }
            if !recovery
                && attempt.ready
                && attempt.server.is_some()
                && attempt.server == server_socket_for(identity.uid)
                && timeout_at(deadline, display_zero_active())
                    .await
                    .map_err(|_| MissingDisplay)?
            {
                return Ok(Readiness::Cached);
            }
        }

        // The caller owns the probe. Cancellation drops the child and releases
        // the lock so another waiting session can finish startup.
        *previous = None;
        let ready = timeout_at(deadline, wake_and_query(socket))
            .await
            .unwrap_or(false);
        *previous = Some(Attempt {
            socket: identity,
            server: server_socket_for(identity.uid),
            finished: Instant::now(),
            ready,
        });
        ready.then_some(Readiness::Verified).ok_or(MissingDisplay)
    }

    async fn wake_and_query(socket: &str) -> bool {
        // launchd queues a connection before startx has installed its Xauthority
        // entry. A successful connect is therefore not a completed X11 setup.
        if UnixStream::connect(socket).await.is_err() {
            return false;
        }
        loop {
            let result = Command::new("/opt/X11/bin/xset")
                .args(["-display", socket, "q"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status()
                .await;
            match result {
                Ok(status) if status.success() => return true,
                Ok(_) => sleep(Duration::from_millis(250)).await,
                Err(_) => return false,
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) use startup::{Readiness, ensure_ready};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xquartz_state_classification_distinguishes_install_and_display_readiness() {
        for (installed, has_display, expected) in [
            (false, false, MacOsXQuartzState::NotInstalled),
            (true, false, MacOsXQuartzState::InstalledNotRunning),
            (true, true, MacOsXQuartzState::Ready),
            // A configured DISPLAY (for example a custom X server) must not nag to install XQuartz.
            (false, true, MacOsXQuartzState::Ready),
        ] {
            assert_eq!(
                classify_macos_xquartz_state(installed, has_display),
                expected,
                "installed={installed}, has_display={has_display}"
            );
        }
    }

    #[test]
    fn only_xquartz_launchd_displays_use_managed_startup() {
        for socket in [
            "/var/run/com.apple.launchd.ab2026/org.xquartz:0",
            "/private/var/run/com.apple.launchd.A1/org.xquartz:0",
            "/tmp/com.apple.launchd.X42/org.macosforge.xquartz:0",
            "/private/tmp/com.apple.launchd.abcd/org.xquartz:0",
        ] {
            assert_eq!(launchd_socket(socket), Some(socket));
            assert_eq!(launchd_socket(&format!("{socket}.2")), Some(socket));
        }
        for custom in [
            ":0",
            "unix:2",
            "localhost:10.0",
            "/tmp/org.xquartz:0",
            "/tmp/com.apple.launchd.a/custom:0",
            "/tmp/com.apple.launchd./org.xquartz:0",
            "/tmp/com.apple.launchd.a/../org.xquartz:0",
            "/tmp/com.apple.launchd.a/org.xquartz:1",
            "/tmp/com.apple.launchd.a/org.xquartz:0.bad",
        ] {
            assert_eq!(launchd_socket(custom), None, "{custom}");
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn overlapping_requests_share_startup_but_a_listening_socket_is_not_ready() {
        use std::os::unix::fs::PermissionsExt;
        use tokio::time::{Duration, Instant, timeout};

        let dir = tempfile::Builder::new()
            .prefix("com.apple.launchd.")
            .tempdir_in("/tmp")
            .unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = dir.path().join("org.xquartz:0");
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let socket = path.to_str().unwrap();
        // The second caller has ample time to make a separate attempt. It
        // must receive the first failure instead of starting a second wait.
        let start = Instant::now();
        let (first, second) = timeout(Duration::from_secs(2), async {
            tokio::join!(biased;
                ensure_ready(socket, start + Duration::from_millis(300), false),
                ensure_ready(socket, start + Duration::from_secs(5), false),
            )
        })
        .await
        .expect("concurrent callers did not share the startup deadline");
        assert!(matches!(
            first,
            Err(crate::X11ForwardingError::MissingDisplay)
        ));
        assert!(matches!(
            second,
            Err(crate::X11ForwardingError::MissingDisplay)
        ));
        let (mut wake, _) = timeout(Duration::from_secs(1), listener.accept())
            .await
            .expect("the launchd socket was not contacted")
            .unwrap();
        use tokio::io::AsyncReadExt;
        assert_eq!(
            wake.read(&mut [0; 1]).await.unwrap(),
            0,
            "the wake-up must send no data"
        );
    }

    #[test]
    fn xquartz_and_homebrew_candidate_lookup_prefers_standard_locations() {
        let home = Path::new("/Users/example");
        let app_candidates = xquartz_app_candidates(Some(home));
        assert_eq!(
            first_existing_path(&app_candidates, |path| {
                path == Path::new("/Users/example/Applications/Utilities/XQuartz.app")
            }),
            Some(Path::new(
                "/Users/example/Applications/Utilities/XQuartz.app",
            ))
        );
        assert_eq!(
            first_existing_path(&homebrew_binary_candidates(), |path| {
                path == Path::new("/usr/local/bin/brew")
            }),
            Some(Path::new("/usr/local/bin/brew"))
        );
        assert_eq!(
            first_existing_path(&xquartz_binary_candidates(), |_| false),
            None
        );
    }
}
