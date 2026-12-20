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
    let has_display = process_env_has_display()
        || launchctl_has_display()
        || local_display_zero_socket_is_active();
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
fn process_env_has_display() -> bool {
    std::env::var("DISPLAY")
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn launchctl_has_display() -> bool {
    use std::process::{Command, Stdio};

    let Ok(output) = Command::new("/bin/launchctl")
        .args(["getenv", "DISPLAY"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    output.status.success()
        && std::str::from_utf8(&output.stdout).is_ok_and(|value| !value.trim().is_empty())
}

#[cfg(target_os = "macos")]
fn local_display_zero_socket_is_active() -> bool {
    std::os::unix::net::UnixStream::connect("/tmp/.X11-unix/X0").is_ok()
}

#[cfg(target_os = "macos")]
pub(crate) async fn launch_xquartz_in_background(app_path: &Path) -> crate::X11Result<()> {
    use std::{process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};

    const LAUNCH_TIMEOUT: Duration = Duration::from_secs(5);

    let mut command = Command::new("/usr/bin/open");
    // `-g` launches XQuartz without stealing foreground focus from OxideTerm.
    command
        .args(["-g", "-a"])
        .arg(app_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| crate::X11ForwardingError::XauthFailed(error.to_string()))?;
    let status = timeout(LAUNCH_TIMEOUT, child.wait())
        .await
        .map_err(|_| crate::X11ForwardingError::XauthTimedOut)?
        .map_err(|error| crate::X11ForwardingError::XauthFailed(error.to_string()))?;
    if !status.success() {
        return Err(crate::X11ForwardingError::XauthFailed(format!(
            "open XQuartz exited with {status}"
        )));
    }
    Ok(())
}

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
