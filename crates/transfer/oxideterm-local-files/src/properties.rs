use super::{LocalFileEntry, LocalFileProperties, LocalFileType, local_preview_metadata};

pub fn local_file_properties(entry: &LocalFileEntry) -> LocalFileProperties {
    local_file_properties_until(entry, &|| false)
}

impl LocalFileProperties {
    pub fn from_entry(entry: &LocalFileEntry) -> Self {
        Self {
            location: std::path::Path::new(&entry.path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            size: entry.size,
            modified: entry.modified,
            readonly: entry.readonly,
            accessed: None,
            created: None,
            mode: None,
            mime_type: None,
            is_symlink: entry.symlink_target.is_some(),
            dir_files: None,
            dir_dirs: None,
            total_size: None,
        }
    }
}

pub fn local_file_properties_until(
    entry: &LocalFileEntry,
    cancelled: &impl Fn() -> bool,
) -> LocalFileProperties {
    let mut details = LocalFileProperties::from_entry(entry);
    if !cancelled()
        && let Some(metadata) = local_preview_metadata(&entry.path)
    {
        details.accessed = metadata.accessed;
        details.created = metadata.created;
        details.mode = metadata.mode;
        details.mime_type = metadata.mime_type;
        details.is_symlink = metadata.is_symlink;
    }
    if entry.file_type == LocalFileType::Directory && !cancelled() {
        let (files, dirs, size) =
            super::drives::directory_stats_until(std::path::Path::new(&entry.path), cancelled);
        details.dir_files = Some(files);
        details.dir_dirs = Some(dirs);
        details.total_size = Some(size);
    }
    details
}
