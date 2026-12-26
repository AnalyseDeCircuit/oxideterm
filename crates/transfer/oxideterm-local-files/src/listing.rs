#[cfg(any(not(target_family = "wasm"), test))]
use crate::LocalFileType;
use crate::{LocalFileEntry, LocalSortDirection, LocalSortField};

#[cfg(not(target_family = "wasm"))]
pub fn list_local_files(path: &str) -> std::io::Result<Vec<LocalFileEntry>> {
    let mut entries = read_directory(path)?;
    entries.sort_by_cached_key(|entry| (!entry.is_directory_like(), entry.name.to_lowercase()));
    Ok(entries)
}

#[cfg(not(target_family = "wasm"))]
fn read_directory(path: &str) -> std::io::Result<Vec<LocalFileEntry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let path_buf = entry.path();
        let Ok(symlink_metadata) = std::fs::symlink_metadata(&path_buf) else {
            // Some platform entries can be listed but fail metadata probing.
            // Keep the directory usable instead of failing the whole listing.
            continue;
        };
        let is_link = symlink_metadata.file_type().is_symlink();
        let target_metadata = if is_link {
            std::fs::metadata(&path_buf).ok()
        } else {
            None
        };
        let metadata = target_metadata.as_ref().unwrap_or(&symlink_metadata);
        let file_type = if is_link {
            LocalFileType::Symlink
        } else if metadata.is_dir() {
            LocalFileType::Directory
        } else {
            LocalFileType::File
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|mtime| mtime.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);
        entries.push(LocalFileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            path: path_buf.to_string_lossy().to_string(),
            file_type,
            size: if metadata.is_dir() { 0 } else { metadata.len() },
            modified,
            readonly: metadata.permissions().readonly(),
            symlink_target: is_link
                .then(|| std::fs::read_link(&path_buf).ok())
                .flatten()
                .map(|target| target.to_string_lossy().to_string()),
        });
    }
    Ok(entries)
}

pub fn local_file_default_cmp(left: &LocalFileEntry, right: &LocalFileEntry) -> std::cmp::Ordering {
    match (left.is_directory_like(), right.is_directory_like()) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
    }
}

pub fn sorted_local_files(
    files: &[LocalFileEntry],
    filter: &str,
    sort_field: LocalSortField,
    sort_direction: LocalSortDirection,
) -> Vec<LocalFileEntry> {
    let order = LocalFileOrder::new(files, sort_field, sort_direction);
    order
        .filtered(filter)
        .iter()
        .map(|&index| files[index].clone())
        .collect()
}

/// Keep original file identities and stable tie ordering across filter changes.
#[derive(Clone, Default)]
pub struct LocalFileOrder {
    pub(crate) names: std::sync::Arc<Vec<String>>,
    pub(crate) indices: std::sync::Arc<Vec<usize>>,
}

/// Immutable directory data shared by the list, selection and path completion.
#[derive(Default)]
pub struct LocalDirectory {
    pub files: std::sync::Arc<Vec<LocalFileEntry>>,
    pub by_name: std::collections::HashMap<String, usize>,
    pub name_order: LocalFileOrder,
}

impl From<Vec<LocalFileEntry>> for LocalDirectory {
    fn from(files: Vec<LocalFileEntry>) -> Self {
        let order = LocalFileOrder::new(&files, LocalSortField::Name, LocalSortDirection::Asc);
        Self::indexed(files, order)
    }
}

impl LocalDirectory {
    fn indexed(files: Vec<LocalFileEntry>, name_order: LocalFileOrder) -> Self {
        let mut by_name = std::collections::HashMap::with_capacity(files.len());
        for (index, file) in files.iter().enumerate() {
            by_name.entry(file.name.clone()).or_insert(index);
        }
        Self {
            files: std::sync::Arc::new(files),
            by_name,
            name_order,
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn read(path: &str) -> std::io::Result<Self> {
        // Desktop selection and stable column ties use alphabetical source order.
        let mut rows: Vec<_> = read_directory(path)?
            .into_iter()
            .map(|entry| (entry.name.to_lowercase(), entry))
            .collect();
        rows.sort_by(|(a, left), (b, right)| {
            right
                .is_directory_like()
                .cmp(&left.is_directory_like())
                .then_with(|| a.cmp(b))
        });
        let (names, files): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        let order = LocalFileOrder {
            names: std::sync::Arc::new(names),
            indices: std::sync::Arc::new((0..files.len()).collect()),
        };
        Ok(Self::indexed(files, order))
    }
}

impl LocalFileOrder {
    pub fn new(
        files: &[LocalFileEntry],
        field: LocalSortField,
        direction: LocalSortDirection,
    ) -> Self {
        let names = files
            .iter()
            .map(|file| file.name.to_lowercase())
            .collect::<Vec<_>>();
        let mut order = Self {
            names: std::sync::Arc::new(names),
            indices: Default::default(),
        };
        order.resort(files, field, direction);
        order
    }

    /// The entries and their original order must be the same as at construction.
    pub fn resort(
        &mut self,
        files: &[LocalFileEntry],
        field: LocalSortField,
        direction: LocalSortDirection,
    ) {
        let names = &self.names;
        // Reset ties to source order, not the previous column's order.
        let mut indices = (0..files.len()).collect::<Vec<_>>();
        let compare = |&a: &usize, &b: &usize| {
            let (left, right) = (&files[a], &files[b]);
            right
                .is_directory_like()
                .cmp(&left.is_directory_like())
                .then_with(|| {
                    let order = match field {
                        LocalSortField::Name => names[a].cmp(&names[b]),
                        LocalSortField::Size => left.size.cmp(&right.size),
                        LocalSortField::Modified => left.modified.cmp(&right.modified),
                    };
                    match direction {
                        LocalSortDirection::Asc => order,
                        LocalSortDirection::Desc => order.reverse(),
                    }
                })
        };
        indices.sort_by(compare);
        self.indices = std::sync::Arc::new(indices);
    }

    pub fn filtered(&self, filter: &str) -> std::sync::Arc<Vec<usize>> {
        self.filtered_from(filter, None)
    }

    pub fn filtered_from(
        &self,
        filter: &str,
        previous: Option<(&str, &[usize])>,
    ) -> std::sync::Arc<Vec<usize>> {
        let filter = filter.trim().to_lowercase();
        if filter.is_empty() {
            return self.indices.clone();
        }
        let candidates = previous
            .filter(|(query, _)| filter.starts_with(&query.trim().to_lowercase()))
            .map_or(self.indices.as_slice(), |(_, indices)| indices);
        std::sync::Arc::new(
            candidates
                .iter()
                .copied()
                .filter(|&i| self.names[i].contains(&filter))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, file_type: LocalFileType, size: u64) -> LocalFileEntry {
        LocalFileEntry {
            name: name.to_string(),
            path: format!("/tmp/{name}"),
            file_type,
            size,
            modified: None,
            readonly: false,
            symlink_target: None,
        }
    }

    #[test]
    fn sorted_files_keep_directories_before_files() {
        let files = vec![
            entry("b.txt", LocalFileType::File, 2),
            entry("a-dir", LocalFileType::Directory, 0),
            entry("a.txt", LocalFileType::File, 1),
        ];
        let sorted = sorted_local_files(&files, "", LocalSortField::Name, LocalSortDirection::Asc);
        let names = sorted
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["a-dir", "a.txt", "b.txt"]);
        let index = crate::PathCompletionIndex::from_directory(std::sync::Arc::new(files.into()));
        let matches = index.matching(&crate::PathCompletionRequest {
            parent_path: "/tmp".into(),
            prefix: "A".into(),
        });
        assert_eq!(
            matches.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            ["/tmp/a-dir", "/tmp/a.txt"]
        );
    }
}
