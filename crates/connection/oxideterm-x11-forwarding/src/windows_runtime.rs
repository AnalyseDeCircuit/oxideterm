// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(not(any(windows, test)))]
use std::path::PathBuf;
#[cfg(any(windows, test))]
use std::path::{Path, PathBuf};

/// Local Windows X server distribution discovered outside OxideTerm's managed plugin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsX11ServerKind {
    VcXsrv,
    Xming,
}

/// Discovered system-installed Windows X server executable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowsSystemX11Server {
    pub kind: WindowsX11ServerKind,
    pub executable: PathBuf,
}

/// Active local X11 provider that OxideTerm will use on Windows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsX11RuntimeSource {
    ExternalDisplay,
    ManagedPlugin,
    ExternalLocalZero,
    SystemVcXsrv,
    SystemXming,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsX11State {
    NotInstalled,
    PluginNeedsAttention,
    Ready(WindowsX11RuntimeSource),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowsX11Status {
    pub state: WindowsX11State,
    pub plugin_installed: bool,
    pub plugin_approved: bool,
}

#[cfg(any(windows, test))]
pub(crate) fn classify_windows_x11_state(
    has_explicit_display: bool,
    plugin_installed: bool,
    plugin_approved: bool,
    local_zero_active: bool,
    system_server: Option<WindowsX11ServerKind>,
) -> WindowsX11State {
    if has_explicit_display {
        WindowsX11State::Ready(WindowsX11RuntimeSource::ExternalDisplay)
    } else if plugin_approved {
        WindowsX11State::Ready(WindowsX11RuntimeSource::ManagedPlugin)
    } else if local_zero_active {
        WindowsX11State::Ready(WindowsX11RuntimeSource::ExternalLocalZero)
    } else if let Some(kind) = system_server {
        WindowsX11State::Ready(match kind {
            WindowsX11ServerKind::VcXsrv => WindowsX11RuntimeSource::SystemVcXsrv,
            WindowsX11ServerKind::Xming => WindowsX11RuntimeSource::SystemXming,
        })
    } else if plugin_installed {
        WindowsX11State::PluginNeedsAttention
    } else {
        WindowsX11State::NotInstalled
    }
}

/// Normalizes a Windows registry install directory or quoted `UninstallString`
/// into a candidate installation root directory.
#[cfg(any(windows, test))]
pub(crate) fn registry_install_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unquoted = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or_default().trim()
    } else {
        trimmed
    };
    if unquoted.is_empty() {
        return None;
    }
    let normalized = unquoted.replace('\\', "/");
    let path = Path::new(&normalized);
    let looks_like_exe = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
    if looks_like_exe {
        let parent = path.parent()?.to_str()?;
        if parent.is_empty() {
            return None;
        }
        Some(PathBuf::from(if unquoted.contains('\\') {
            parent.replace('/', "\\")
        } else {
            parent.to_string()
        }))
    } else {
        Some(PathBuf::from(unquoted))
    }
}

#[cfg(any(windows, test))]
pub(crate) fn windows_system_x11_candidates(
    registry_vcxsrv_dirs: &[PathBuf],
    registry_xming_dirs: &[PathBuf],
    program_files: Option<&Path>,
    program_files_x86: Option<&Path>,
    local_app_data: Option<&Path>,
    path_entries: &[PathBuf],
) -> Vec<(WindowsX11ServerKind, PathBuf)> {
    let mut candidates = Vec::new();
    let mut push_unique = |kind: WindowsX11ServerKind, path: PathBuf| {
        if !candidates.iter().any(|(_, existing)| existing == &path) {
            candidates.push((kind, path));
        }
    };

    // Prefer VcXsrv over Xming because VcXsrv ships a modern X.Org server with
    // full X11 SECURITY extension support.
    for dir in registry_vcxsrv_dirs {
        push_unique(WindowsX11ServerKind::VcXsrv, dir.join("vcxsrv.exe"));
    }
    for base in [program_files, program_files_x86].into_iter().flatten() {
        push_unique(
            WindowsX11ServerKind::VcXsrv,
            base.join("VcXsrv").join("vcxsrv.exe"),
        );
    }
    if let Some(local) = local_app_data {
        push_unique(
            WindowsX11ServerKind::VcXsrv,
            local.join("Programs").join("VcXsrv").join("vcxsrv.exe"),
        );
    }
    for dir in path_entries {
        push_unique(WindowsX11ServerKind::VcXsrv, dir.join("vcxsrv.exe"));
    }

    for dir in registry_xming_dirs {
        push_unique(WindowsX11ServerKind::Xming, dir.join("Xming.exe"));
    }
    for base in [program_files, program_files_x86].into_iter().flatten() {
        push_unique(
            WindowsX11ServerKind::Xming,
            base.join("Xming").join("Xming.exe"),
        );
    }
    if let Some(local) = local_app_data {
        push_unique(
            WindowsX11ServerKind::Xming,
            local.join("Programs").join("Xming").join("Xming.exe"),
        );
    }
    for dir in path_entries {
        push_unique(WindowsX11ServerKind::Xming, dir.join("Xming.exe"));
    }

    candidates
}

#[cfg(any(windows, test))]
pub(crate) fn find_first_system_x11_server(
    candidates: &[(WindowsX11ServerKind, PathBuf)],
    is_file: impl Fn(&Path) -> bool,
) -> Option<WindowsSystemX11Server> {
    candidates
        .iter()
        .find(|(_, path)| is_file(path))
        .map(|(kind, path)| WindowsSystemX11Server {
            kind: *kind,
            executable: path.clone(),
        })
}

#[cfg(windows)]
pub(crate) fn discover_windows_system_x11_server() -> Option<WindowsSystemX11Server> {
    let registry_vcxsrv_dirs = windows_registry_install_dirs(&[
        (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\VcXsrv",
            &["InstallLocation", "UninstallString"],
        ),
        (
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\VcXsrv",
            &["InstallLocation", "UninstallString"],
        ),
        (r"SOFTWARE\VcXsrv", &["Install_Dir", ""]),
    ]);
    let registry_xming_dirs = windows_registry_install_dirs(&[
        (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Xming_is1",
            &["InstallLocation", "Inno Setup: App Path", "UninstallString"],
        ),
        (
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Xming_is1",
            &["InstallLocation", "Inno Setup: App Path", "UninstallString"],
        ),
    ]);
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
    let program_files_x86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let path_entries: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    let candidates = windows_system_x11_candidates(
        &registry_vcxsrv_dirs,
        &registry_xming_dirs,
        program_files.as_deref(),
        program_files_x86.as_deref(),
        local_app_data.as_deref(),
        &path_entries,
    );
    find_first_system_x11_server(&candidates, Path::is_file)
}

#[cfg(windows)]
fn windows_registry_install_dirs(queries: &[(&str, &[&str])]) -> Vec<PathBuf> {
    use ::windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let mut dirs = Vec::new();
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for (subkey, values) in queries {
            for value_name in *values {
                if let Some(raw) = windows_registry_string(root, subkey, value_name)
                    && let Some(dir) = registry_install_dir(&raw)
                    && !dirs.contains(&dir)
                {
                    dirs.push(dir);
                }
            }
        }
    }
    dirs
}

#[cfg(windows)]
fn windows_registry_string(
    key: ::windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value: &str,
) -> Option<String> {
    use ::windows::Win32::Foundation::ERROR_SUCCESS;
    use ::windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    use ::windows::core::PCWSTR;
    use std::os::windows::ffi::OsStrExt;

    let subkey: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_wide: Vec<u16> = std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value_ptr = if value.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(value_wide.as_ptr())
    };
    let mut buf = [0u16; 512];
    let mut byte_count = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let result = unsafe {
        RegGetValueW(
            key,
            PCWSTR(subkey.as_ptr()),
            value_ptr,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_count),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = (byte_count as usize / std::mem::size_of::<u16>()).saturating_sub(1);
    let text = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(windows)]
fn local_display_zero_tcp_is_active() -> bool {
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::time::Duration;

    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, crate::X11Display::TCP_PORT_BASE));
    TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

/// Probes local Windows X11 runtime availability without launching any X server.
#[cfg(windows)]
pub fn probe_windows_x11_status(plugin_installed: bool, plugin_approved: bool) -> WindowsX11Status {
    let has_explicit_display = std::env::var("DISPLAY")
        .ok()
        .is_some_and(|value| !value.trim().is_empty());
    let local_zero_active =
        !has_explicit_display && !plugin_approved && local_display_zero_tcp_is_active();
    let system_server = if !has_explicit_display && !plugin_approved && !local_zero_active {
        discover_windows_system_x11_server().map(|server| server.kind)
    } else {
        None
    };
    WindowsX11Status {
        state: classify_windows_x11_state(
            has_explicit_display,
            plugin_installed,
            plugin_approved,
            local_zero_active,
            system_server,
        ),
        plugin_installed,
        plugin_approved,
    }
}

/// Returns a neutral status on non-Windows targets where Windows X11 discovery does not apply.
#[cfg(not(windows))]
pub fn probe_windows_x11_status(plugin_installed: bool, plugin_approved: bool) -> WindowsX11Status {
    WindowsX11Status {
        state: WindowsX11State::NotInstalled,
        plugin_installed,
        plugin_approved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_x11_state_classification_respects_runtime_priority() {
        for (display, installed, approved, local_zero, system, expected) in [
            (
                true,
                false,
                false,
                false,
                None,
                WindowsX11State::Ready(WindowsX11RuntimeSource::ExternalDisplay),
            ),
            (
                false,
                true,
                true,
                true,
                Some(WindowsX11ServerKind::VcXsrv),
                WindowsX11State::Ready(WindowsX11RuntimeSource::ManagedPlugin),
            ),
            (
                false,
                true,
                false,
                true,
                Some(WindowsX11ServerKind::VcXsrv),
                WindowsX11State::Ready(WindowsX11RuntimeSource::ExternalLocalZero),
            ),
            (
                false,
                false,
                false,
                false,
                Some(WindowsX11ServerKind::VcXsrv),
                WindowsX11State::Ready(WindowsX11RuntimeSource::SystemVcXsrv),
            ),
            (
                false,
                false,
                false,
                false,
                Some(WindowsX11ServerKind::Xming),
                WindowsX11State::Ready(WindowsX11RuntimeSource::SystemXming),
            ),
            (
                false,
                true,
                false,
                false,
                None,
                WindowsX11State::PluginNeedsAttention,
            ),
            (
                false,
                false,
                false,
                false,
                None,
                WindowsX11State::NotInstalled,
            ),
        ] {
            assert_eq!(
                classify_windows_x11_state(display, installed, approved, local_zero, system),
                expected
            );
        }
    }

    #[test]
    fn system_x11_candidate_lookup_prefers_vcxsrv_and_parses_registry_uninstall_paths() {
        let vcxsrv_dir =
            registry_install_dir(r#""C:\Custom\VcXsrv\uninstall.exe" /S"#).expect("vcxsrv dir");
        assert_eq!(vcxsrv_dir, PathBuf::from(r"C:\Custom\VcXsrv"));
        assert_eq!(
            registry_install_dir(r"C:\Program Files (x86)\Xming"),
            Some(PathBuf::from(r"C:\Program Files (x86)\Xming"))
        );
        assert_eq!(registry_install_dir("   "), None);

        let xming_dir = PathBuf::from(r"C:\Program Files (x86)\Xming");
        let candidates = windows_system_x11_candidates(
            &[vcxsrv_dir.clone()],
            &[xming_dir.clone()],
            Some(Path::new(r"C:\Program Files")),
            Some(Path::new(r"C:\Program Files (x86)")),
            Some(Path::new(r"C:\Users\dev\AppData\Local")),
            &[PathBuf::from(r"C:\Tools")],
        );
        let found = find_first_system_x11_server(&candidates, |path| {
            path == vcxsrv_dir.join("vcxsrv.exe") || path == xming_dir.join("Xming.exe")
        });
        assert_eq!(
            found,
            Some(WindowsSystemX11Server {
                kind: WindowsX11ServerKind::VcXsrv,
                executable: vcxsrv_dir.join("vcxsrv.exe"),
            })
        );
        let fallback_xming =
            find_first_system_x11_server(&candidates, |path| path == xming_dir.join("Xming.exe"));
        assert_eq!(
            fallback_xming,
            Some(WindowsSystemX11Server {
                kind: WindowsX11ServerKind::Xming,
                executable: xming_dir.join("Xming.exe"),
            })
        );
    }
}
