use std::path::{Path, PathBuf};

use crate::LocalPathSegment;
#[cfg(not(target_family = "wasm"))]
use crate::{LocalSidebarLocation, LocalSidebarLocationKind};

#[cfg(target_os = "macos")]
const MACOS_APPLICATIONS_PATH: &str = "/Applications";

#[cfg(not(target_family = "wasm"))]
pub fn home_path() -> String {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| {
            #[cfg(windows)]
            {
                "C:\\".to_string()
            }
            #[cfg(not(windows))]
            {
                "/".to_string()
            }
        })
}

#[cfg(not(target_family = "wasm"))]
pub fn default_download_path() -> String {
    select_default_download_path(dirs::download_dir(), std::env::temp_dir(), Path::is_dir)
        .to_string_lossy()
        .to_string()
}

#[cfg(not(target_family = "wasm"))]
fn select_default_download_path(
    download_directory: Option<PathBuf>,
    fallback_directory: PathBuf,
    is_directory: impl Fn(&Path) -> bool,
) -> PathBuf {
    // Prefer the operating system's discoverable Downloads folder, but never
    // fall back to the user's home directory where configuration files live.
    download_directory
        .filter(|path| is_directory(path))
        .unwrap_or(fallback_directory)
}

#[cfg(not(target_family = "wasm"))]
pub fn local_sidebar_locations() -> Vec<LocalSidebarLocation> {
    let candidates = [
        (
            LocalSidebarLocationKind::Home,
            dirs::home_dir().or_else(|| Some(PathBuf::from(home_path()))),
        ),
        (
            LocalSidebarLocationKind::Applications,
            platform_applications_path(),
        ),
        (LocalSidebarLocationKind::Desktop, dirs::desktop_dir()),
        (LocalSidebarLocationKind::Documents, dirs::document_dir()),
        (LocalSidebarLocationKind::Downloads, dirs::download_dir()),
    ];
    sidebar_locations_from_candidates(candidates, Path::is_dir)
}

#[cfg(not(target_family = "wasm"))]
fn sidebar_locations_from_candidates<const N: usize>(
    candidates: [(LocalSidebarLocationKind, Option<PathBuf>); N],
    is_directory: impl Fn(&Path) -> bool,
) -> Vec<LocalSidebarLocation> {
    // Only expose real directories so every sidebar row is immediately navigable.
    candidates
        .into_iter()
        .filter_map(|(kind, path)| path.map(|path| (kind, path)))
        .filter(|(_, path)| is_directory(path))
        .map(|(kind, path)| LocalSidebarLocation {
            kind,
            path: path.to_string_lossy().to_string(),
        })
        .collect()
}

#[cfg(not(target_family = "wasm"))]
fn platform_applications_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from(MACOS_APPLICATIONS_PATH))
    }
    #[cfg(windows)]
    {
        std::env::var_os("ProgramFiles").map(PathBuf::from)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

#[cfg(target_family = "wasm")]
pub fn normalize_local_path(path: &str) -> String {
    // Browser paths have no host home directory to expand.
    path.trim().to_string()
}

#[cfg(not(target_family = "wasm"))]
pub fn normalize_local_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed == "~" || trimmed == "$HOME" {
        return home_path();
    }
    for prefix in ["~/", "~\\", "$HOME/", "$HOME\\"] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Path::new(&home_path())
                .join(rest)
                .to_string_lossy()
                .to_string();
        }
    }
    if trimmed.is_empty() {
        home_path()
    } else {
        trimmed.to_string()
    }
}

pub fn local_parent_path(path: &str) -> Option<String> {
    let normalized = normalize_local_path(path);
    if let Some(segments) = windows_path_segments(&normalized) {
        // A drive or share root has no browsable filesystem parent.
        return segments
            .get(segments.len().checked_sub(2)?)
            .map(|segment| segment.full_path.clone());
    }
    let path = Path::new(&normalized);
    path.parent()
        .map(|parent| parent.to_string_lossy().to_string())
        .filter(|parent| !parent.is_empty())
}

pub fn local_path_segments(path: &str) -> Vec<LocalPathSegment> {
    let normalized = normalize_local_path(path);
    if let Some(segments) = windows_path_segments(&normalized) {
        return segments;
    }

    let unix_path = normalized.replace('\\', "/");
    let mut segments = vec![LocalPathSegment {
        name: "/".to_string(),
        full_path: "/".to_string(),
        root_is_drive: false,
    }];
    let mut current = String::from("/");
    for part in unix_path
        .trim_start_matches('/')
        .split('/')
        .filter(|part| !part.is_empty())
    {
        current = if current == "/" {
            format!("/{part}")
        } else {
            format!("{current}/{part}")
        };
        segments.push(LocalPathSegment {
            name: part.to_string(),
            full_path: current.clone(),
            root_is_drive: false,
        });
    }
    segments
}

fn windows_path_segments(path: &str) -> Option<Vec<LocalPathSegment>> {
    let normalized = path.replace('/', "\\");
    let bytes = normalized.as_bytes();
    let (root, tail) = if path.starts_with(r"\\") {
        // The server and share form one root, including WSL's distribution share.
        let (server, rest) = normalized[2..].split_once('\\')?;
        let (share, tail) = rest.split_once('\\').unwrap_or((rest, ""));
        if matches!(server, "" | "." | "?") || share.is_empty() {
            return None;
        }
        (format!(r"\\{server}\{share}"), tail)
    } else if bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\')
    {
        (normalized[..2].to_string(), &normalized[2..])
    } else {
        return None;
    };

    let mut current = format!("{root}\\");
    let mut segments = vec![LocalPathSegment {
        name: root,
        full_path: current.clone(),
        root_is_drive: true,
    }];
    for part in tail.split('\\').filter(|part| !part.is_empty()) {
        if !current.ends_with('\\') {
            current.push('\\');
        }
        current.push_str(part);
        segments.push(LocalPathSegment {
            name: part.to_string(),
            full_path: current.clone(),
            root_is_drive: true,
        });
    }
    Some(segments)
}

pub fn join_local_path(base: &str, name: &str) -> String {
    Path::new(base).join(name).to_string_lossy().to_string()
}

pub fn validate_local_name(name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("name is empty".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed == "." || trimmed == ".." {
        return Err("invalid name".to_string());
    }
    if trimmed.contains("..") {
        return Err("invalid name".to_string());
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub fn unique_copy_path(path: &Path) -> PathBuf {
    unique_copy_path_with(path, |p| p.symlink_metadata().is_ok())
}

pub fn unique_copy_path_with(path: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if !exists(path) {
        return path.to_owned();
    }
    copy_path_from(path, &mut 1, exists)
}

/// Each successful reservation stays occupied for the remainder of this batch.
#[derive(Default)]
pub struct CopyNames(std::collections::HashMap<PathBuf, usize>);

impl CopyNames {
    pub fn available(&mut self, path: PathBuf, exists: impl Fn(&Path) -> bool) -> PathBuf {
        if !exists(&path) {
            return path;
        }
        let mut next = self.0.get(&path).copied().unwrap_or(1);
        let candidate = copy_path_from(&path, &mut next, exists);
        self.0.insert(path, next);
        candidate
    }
}

fn copy_path_from(path: &Path, next: &mut usize, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "copy".to_string());
    let ext = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    for index in *next.. {
        let candidate = if index == 101 {
            parent.join(format!("{stem} (copy){ext}"))
        } else {
            parent.join(format!("{stem} ({index}){ext}"))
        };
        if !exists(&candidate) {
            *next = index + 1;
            return candidate;
        }
    }
    unreachable!("a finite directory always has a free suffix")
}

#[cfg(not(target_family = "wasm"))]
pub fn would_move_directory_into_itself(source: &Path, target: &Path) -> bool {
    check_move_destination(source, target)
        .is_err_and(|error| error.kind() == std::io::ErrorKind::InvalidInput)
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn check_move_destination(source: &Path, target: &Path) -> std::io::Result<()> {
    // Rename moves the link itself, even if its referent is missing.
    if source.symlink_metadata()?.is_dir() {
        resolve_destination(Some(source), target)?;
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn resolve_destination(
    source_dir: Option<&Path>,
    target: &Path,
) -> std::io::Result<(PathBuf, Vec<std::ffi::OsString>)> {
    use std::io::{Error, ErrorKind};
    let invalid = || {
        Error::new(
            ErrorKind::InvalidInput,
            "fileManager.destinationInsideSource",
        )
    };
    let source = source_dir.map(Path::canonicalize).transpose()?;
    let absolute = std::path::absolute(target)?;
    let mut ancestor = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        match ancestor.canonicalize() {
            Ok(resolved) => {
                if source.as_ref().is_some_and(|dir| resolved.starts_with(dir)) {
                    return Err(invalid());
                }
                if missing.is_empty() {
                    return Err(ErrorKind::AlreadyExists.into());
                }
                return Ok((resolved, missing));
            }
            // Only strip missing names. Skipping an unresolved ".." could
            // make parent creation walk back into the source tree.
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if ancestor.ends_with("..") {
                    return Err(invalid());
                }
                let Some(name) = ancestor.file_name() else {
                    return Err(error);
                };
                missing.push(name.to_owned());
                ancestor = ancestor.parent().ok_or(error)?;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn default_download_path_uses_downloads_when_available_and_temp_otherwise() {
        for (available, expected) in [(true, "/home/alice/Downloads"), (false, "/tmp")] {
            let downloads = PathBuf::from("/home/alice/Downloads");
            let selected = select_default_download_path(
                Some(downloads.clone()),
                PathBuf::from("/tmp"),
                |path| available && path == downloads,
            );
            assert_eq!(selected, PathBuf::from(expected), "available={available}");
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn sidebar_locations_keep_only_available_directories_in_semantic_order() {
        let existing = [
            PathBuf::from("/home/alice"),
            PathBuf::from("/Applications"),
            PathBuf::from("/home/alice/Documents"),
            PathBuf::from("/home/alice/Downloads"),
        ];

        let locations = sidebar_locations_from_candidates(
            [
                (
                    LocalSidebarLocationKind::Home,
                    Some(PathBuf::from("/home/alice")),
                ),
                (
                    LocalSidebarLocationKind::Applications,
                    Some(PathBuf::from("/Applications")),
                ),
                (
                    LocalSidebarLocationKind::Desktop,
                    Some(PathBuf::from("/home/alice/Desktop")),
                ),
                (
                    LocalSidebarLocationKind::Documents,
                    Some(PathBuf::from("/home/alice/Documents")),
                ),
                (
                    LocalSidebarLocationKind::Downloads,
                    Some(PathBuf::from("/home/alice/Downloads")),
                ),
            ],
            |path| existing.iter().any(|candidate| candidate == path),
        );

        assert_eq!(
            locations
                .iter()
                .map(|location| location.kind)
                .collect::<Vec<_>>(),
            vec![
                LocalSidebarLocationKind::Home,
                LocalSidebarLocationKind::Applications,
                LocalSidebarLocationKind::Documents,
                LocalSidebarLocationKind::Downloads,
            ]
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn sidebar_locations_preserve_redirected_system_paths() {
        let redirected_desktop = PathBuf::from(r"C:\Users\alice\OneDrive\Desktop");

        let locations = sidebar_locations_from_candidates(
            [(
                LocalSidebarLocationKind::Desktop,
                Some(redirected_desktop.clone()),
            )],
            |_| true,
        );

        assert_eq!(locations[0].path, redirected_desktop.to_string_lossy());
    }

    #[test]
    fn windows_drive_segments_remain_absolute_on_every_platform() {
        let segments = local_path_segments(r"D:\Projects\OxideTerm");

        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.full_path.as_str())
                .collect::<Vec<_>>(),
            [r"D:\", r"D:\Projects", r"D:\Projects\OxideTerm"]
        );
        assert!(segments.iter().all(|segment| segment.root_is_drive));
    }

    #[test]
    fn windows_wsl_breadcrumbs_and_parents_stop_at_the_distribution_root() {
        let root = r"\\wsl.localhost\Ubuntu Dev\";
        let home = r"\\wsl.localhost\Ubuntu Dev\home";
        let user = r"\\wsl.localhost\Ubuntu Dev\home\用户";
        let segments = local_path_segments(user);
        assert_eq!(
            segments
                .iter()
                .map(|segment| segment.full_path.as_str())
                .collect::<Vec<_>>(),
            [root, home, user]
        );
        assert_eq!(local_parent_path(user).as_deref(), Some(home));
        assert_eq!(local_parent_path(home).as_deref(), Some(root));
        assert_eq!(local_parent_path(root), None);
    }

    #[test]
    fn windows_drive_parent_never_becomes_a_unix_style_path() {
        assert_eq!(
            local_parent_path(r"D:\Projects\OxideTerm").as_deref(),
            Some(r"D:\Projects")
        );
        assert_eq!(local_parent_path(r"D:\Projects").as_deref(), Some(r"D:\"));
        assert_eq!(local_parent_path(r"D:\"), None);
    }

    #[test]
    fn validate_local_name_rejects_traversal_and_separators() {
        assert!(validate_local_name("notes.txt").is_ok());
        assert!(validate_local_name("../notes.txt").is_err());
        assert!(validate_local_name("folder/notes.txt").is_err());
        assert!(validate_local_name("..").is_err());
    }
}
