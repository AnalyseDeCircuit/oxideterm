#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathCompletionRequest {
    pub parent_path: String,
    pub prefix: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathCompletionCandidate {
    pub name: String,
    pub path: String,
    pub is_directory: bool,
}

const PATH_COMPLETION_MAX_MATCHES: usize = 512;

impl PathCompletionRequest {
    pub fn matching_candidates(
        &self,
        entries: &[PathCompletionCandidate],
    ) -> Vec<PathCompletionCandidate> {
        PathCompletionIndex::new(entries.to_vec()).matching(self)
    }
}

#[derive(Default)]
pub struct PathCompletionIndex {
    entries: Vec<(String, PathCompletionCandidate)>,
    directory: Option<std::sync::Arc<crate::LocalDirectory>>,
}

impl PathCompletionIndex {
    pub fn new(entries: Vec<PathCompletionCandidate>) -> Self {
        let mut entries: Vec<_> = entries
            .into_iter()
            .map(|e| (e.name.to_lowercase(), e))
            .collect();
        entries.sort_by(|(a, left), (b, right)| {
            right
                .is_directory
                .cmp(&left.is_directory)
                .then_with(|| a.cmp(b))
        });
        Self {
            entries,
            directory: None,
        }
    }

    pub fn from_directory(directory: std::sync::Arc<crate::LocalDirectory>) -> Self {
        Self {
            entries: Vec::new(),
            directory: Some(directory),
        }
    }

    pub fn matching(&self, request: &PathCompletionRequest) -> Vec<PathCompletionCandidate> {
        let prefix = request.prefix.to_lowercase();
        let compare = |name: &str| {
            if name.starts_with(&prefix) {
                std::cmp::Ordering::Equal
            } else {
                name.cmp(&prefix)
            }
        };
        if let Some(dir) = &self.directory {
            let order = &dir.name_order;
            return matches_in_order(
                order.indices.as_slice(),
                |&i| dir.files[i].is_directory_like(),
                |&i| compare(&order.names[i]),
                |&i| {
                    let entry = &dir.files[i];
                    PathCompletionCandidate {
                        name: entry.name.clone(),
                        path: entry.path.clone(),
                        is_directory: entry.is_directory_like(),
                    }
                },
            );
        }
        matches_in_order(
            &self.entries,
            |(_, e)| e.is_directory,
            |(name, _)| compare(name),
            |(_, entry)| entry.clone(),
        )
    }
}

fn matches_in_order<T>(
    rows: &[T],
    is_dir: impl Fn(&T) -> bool,
    compare: impl Fn(&T) -> std::cmp::Ordering,
    candidate: impl Fn(&T) -> PathCompletionCandidate,
) -> Vec<PathCompletionCandidate> {
    let (directories, files) = rows.split_at(rows.partition_point(is_dir));
    let mut matches = Vec::new();
    for group in [directories, files] {
        let start = group.partition_point(|row| compare(row).is_lt());
        for row in &group[start..] {
            if !compare(row).is_eq() {
                break;
            }
            matches.push(candidate(row));
            if matches.len() == PATH_COMPLETION_MAX_MATCHES {
                return matches;
            }
        }
    }
    matches
}

pub fn local_path_completion_request(input: &str) -> Option<PathCompletionRequest> {
    if input.trim().is_empty() {
        return None;
    }
    let normalized = super::normalize_local_path(input);
    split_path_completion_request(
        &normalized,
        input.ends_with(['/', '\\']),
        |character| character == '/' || character == '\\',
        ".",
    )
}

pub fn split_path_completion_request(
    normalized: &str,
    input_ends_with_separator: bool,
    is_separator: impl Fn(char) -> bool,
    relative_parent: &str,
) -> Option<PathCompletionRequest> {
    if normalized.is_empty() {
        return None;
    }
    if input_ends_with_separator {
        let parent_path = trim_completion_trailing_separators(normalized, &is_separator);
        return Some(PathCompletionRequest {
            parent_path,
            prefix: String::new(),
        });
    }

    let separator = normalized
        .char_indices()
        .rev()
        .find(|(_, character)| is_separator(*character));
    let Some((separator_index, separator_character)) = separator else {
        return Some(PathCompletionRequest {
            parent_path: relative_parent.to_string(),
            prefix: normalized.to_string(),
        });
    };
    let prefix_start = separator_index + separator_character.len_utf8();
    let raw_parent = &normalized[..separator_index];
    let parent_path = if raw_parent.is_empty() {
        separator_character.to_string()
    } else if raw_parent.len() == 2 && raw_parent.as_bytes().get(1) == Some(&b':') {
        format!("{raw_parent}{separator_character}")
    } else {
        raw_parent.to_string()
    };
    Some(PathCompletionRequest {
        parent_path,
        prefix: normalized[prefix_start..].to_string(),
    })
}

fn trim_completion_trailing_separators(path: &str, is_separator: &impl Fn(char) -> bool) -> String {
    let trimmed = path.trim_end_matches(is_separator);
    if trimmed.is_empty() {
        path.chars()
            .next()
            .map(|character| character.to_string())
            .unwrap_or_else(|| "/".to_string())
    } else if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        let separator = path.chars().last().unwrap_or(std::path::MAIN_SEPARATOR);
        format!("{trimmed}{separator}")
    } else {
        trimmed.to_string()
    }
}
