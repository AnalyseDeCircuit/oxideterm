// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Startup layout metadata. Authentication stays with the referenced connections.

use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::{fs, io, io::Read};

use serde::{Deserialize, Serialize};

use crate::{MAX_PANES_PER_TAB, SplitDirection};

pub const WORKSPACE_LAYOUT_SCHEMA_VERSION: u32 = 1;
pub const MAX_WORKSPACE_LAYOUT_BYTES: u64 = 512 * 1024;
pub const MAX_PERSISTED_TABS: usize = 64;
pub const MAX_SPLIT_DEPTH: usize = 8;

pub fn default_workspace_layout_path(settings_path: &Path) -> PathBuf {
    settings_path
        .parent()
        .unwrap_or(Path::new("."))
        .join("workspaces")
        .join("last_layout.json")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceLayoutSnapshot {
    pub version: u32,
    pub updated_at: u64,
    pub active_tab_index: Option<usize>,
    pub tabs: Vec<PersistedTab>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedTab {
    pub title: String,
    pub env_color: Option<u32>,
    pub kind: PersistedTabKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PersistedSplitDirection {
    Horizontal,
    Vertical,
}

impl From<SplitDirection> for PersistedSplitDirection {
    fn from(direction: SplitDirection) -> Self {
        match direction {
            SplitDirection::Horizontal => Self::Horizontal,
            SplitDirection::Vertical => Self::Vertical,
        }
    }
}

impl From<PersistedSplitDirection> for SplitDirection {
    fn from(direction: PersistedSplitDirection) -> Self {
        match direction {
            PersistedSplitDirection::Horizontal => Self::Horizontal,
            PersistedSplitDirection::Vertical => Self::Vertical,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSplitChild {
    pub node: PersistedPaneNode,
    pub size: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PersistedPaneNode {
    Leaf(PersistedLeafKind),
    Group {
        direction: PersistedSplitDirection,
        children: Vec<PersistedSplitChild>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PersistedLeafKind {
    LocalTerminal {
        profile_id: Option<String>,
        shell_id: Option<String>,
        cwd: Option<String>,
    },
    SshTerminal {
        node_id: String,
        saved_connection_id: Option<String>,
        host: String,
        port: u16,
        username: String,
    },
    StandaloneTerminal {
        standalone_id: String,
        saved_connection_id: Option<String>,
    },
    Sftp {
        node_id: Option<String>,
        standalone_id: Option<String>,
        saved_connection_id: Option<String>,
        initial_path: Option<String>,
    },
    FileManager {
        initial_path: Option<String>,
    },
    Forwards {
        node_id: String,
    },
    RemoteDesktop {
        standalone_id: String,
        saved_connection_id: Option<String>,
    },
    Sqlite {
        path: Option<String>,
        saved_connection_id: Option<String>,
    },
    StaticPage {
        page: PersistedStaticPage,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersistedStaticPage {
    SessionManager,
    Topology,
    Runtime,
    ConnectionPool,
    Knowledge,
    NotificationCenter,
    PluginManager,
    CloudSync,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PersistedTabKind {
    Single(#[serde(with = "single_leaf")] PersistedLeafKind),
    Split {
        root: PersistedPaneNode,
        active_leaf: usize,
    },
}

// Both enums use "type". Keep the leaf inside its own object as in a split tree.
mod single_leaf {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct Single<T> {
        leaf: T,
    }

    pub(super) fn serialize<S: serde::Serializer>(
        leaf: &PersistedLeafKind,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Single { leaf }.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PersistedLeafKind, D::Error> {
        Ok(Single::deserialize(deserializer)?.leaf)
    }
}

impl WorkspaceLayoutSnapshot {
    pub fn normalized(mut self) -> Option<Self> {
        if self.version != WORKSPACE_LAYOUT_SCHEMA_VERSION {
            return None;
        }
        self.tabs.truncate(MAX_PERSISTED_TABS);
        self.tabs.retain_mut(|tab| {
            if has_uri_credentials(&tab.title) {
                return false;
            }
            match &mut tab.kind {
                PersistedTabKind::Single(leaf) => !leaf.has_uri_credentials(),
                PersistedTabKind::Split { root, active_leaf } => {
                    let mut leaves = 0;
                    if !root.normalize(0, &mut leaves) || leaves < 2 {
                        return false;
                    }
                    *active_leaf = (*active_leaf).min(leaves - 1);
                    true
                }
            }
        });
        let last = self.tabs.len().checked_sub(1)?;
        self.active_tab_index = self.active_tab_index.map(|index| index.min(last));
        Some(self)
    }
}

impl PersistedPaneNode {
    // Reject a malformed tree as a unit rather than silently changing leaf identities.
    fn normalize(&mut self, depth: usize, leaves: &mut usize) -> bool {
        match self {
            Self::Leaf(leaf) => {
                *leaves += 1;
                *leaves <= MAX_PANES_PER_TAB && !leaf.has_uri_credentials()
            }
            Self::Group { children, .. } => {
                if depth >= MAX_SPLIT_DEPTH || !(2..=MAX_PANES_PER_TAB).contains(&children.len()) {
                    return false;
                }
                let equal = 100.0 / children.len() as f32;
                let mut total = 0.0;
                for child in children.iter_mut() {
                    if !child.node.normalize(depth + 1, leaves) {
                        return false;
                    }
                    child.size = if child.size.is_finite() && child.size > 0.0 {
                        child.size.clamp(f32::MIN_POSITIVE, 100.0)
                    } else {
                        equal
                    };
                    total += child.size;
                }
                if total != 100.0 {
                    for child in children {
                        child.size = child.size / total * 100.0;
                    }
                }
                true
            }
        }
    }
}

// Titles and paths can originate from external connection URIs, not just local labels.
fn has_uri_credentials(value: &str) -> bool {
    value.split("://").skip(1).any(|uri| {
        let authority = uri.split(['/', '?', '#']).next().unwrap_or_default();
        authority.contains('@') || uri.contains('?')
    })
}

impl PersistedLeafKind {
    fn has_uri_credentials(&self) -> bool {
        let optional = |value: &Option<String>| value.as_deref().is_some_and(has_uri_credentials);
        match self {
            Self::LocalTerminal {
                profile_id,
                shell_id,
                cwd,
            } => optional(profile_id) || optional(shell_id) || optional(cwd),
            Self::SshTerminal {
                node_id,
                saved_connection_id,
                host,
                username,
                ..
            } => {
                has_uri_credentials(node_id)
                    || optional(saved_connection_id)
                    || has_uri_credentials(host)
                    || has_uri_credentials(username)
            }
            Self::StandaloneTerminal {
                standalone_id,
                saved_connection_id,
            }
            | Self::RemoteDesktop {
                standalone_id,
                saved_connection_id,
            } => has_uri_credentials(standalone_id) || optional(saved_connection_id),
            Self::Sftp {
                node_id,
                standalone_id,
                saved_connection_id,
                initial_path,
            } => {
                optional(node_id)
                    || optional(standalone_id)
                    || optional(saved_connection_id)
                    || optional(initial_path)
            }
            Self::FileManager { initial_path } => optional(initial_path),
            Self::Forwards { node_id } => has_uri_credentials(node_id),
            Self::Sqlite {
                path,
                saved_connection_id,
            } => optional(path) || optional(saved_connection_id),
            Self::StaticPage { .. } => false,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn load_workspace_layout(path: &Path) -> Option<WorkspaceLayoutSnapshot> {
    let file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX_WORKSPACE_LAYOUT_BYTES {
        return None;
    }
    // Bound the actual read even if another writer grows the file after metadata().
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX_WORKSPACE_LAYOUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_WORKSPACE_LAYOUT_BYTES {
        return None;
    }
    serde_json::from_slice::<WorkspaceLayoutSnapshot>(&bytes)
        .ok()?
        .normalized()
}

#[cfg(not(target_family = "wasm"))]
pub fn save_workspace_layout(path: &Path, snapshot: &WorkspaceLayoutSnapshot) -> io::Result<()> {
    let Some(layout) = snapshot.clone().normalized() else {
        return remove_workspace_layout(path);
    };
    let bytes = serde_json::to_vec(&layout)?;
    if bytes.len() as u64 > MAX_WORKSPACE_LAYOUT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace layout exceeds size limit",
        ));
    }
    // durable_write creates the parent directory before staging the replacement.
    oxideterm_atomic_file::durable_write(path, &bytes)
}

#[cfg(not(target_family = "wasm"))]
pub fn remove_workspace_layout(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    fn files() -> PersistedPaneNode {
        PersistedPaneNode::Leaf(PersistedLeafKind::FileManager {
            initial_path: Some("/projects".into()),
        })
    }

    fn group(nodes: Vec<PersistedPaneNode>) -> PersistedPaneNode {
        PersistedPaneNode::Group {
            direction: PersistedSplitDirection::Vertical,
            children: nodes
                .into_iter()
                .map(|node| PersistedSplitChild { node, size: 50.0 })
                .collect(),
        }
    }

    fn snapshot() -> WorkspaceLayoutSnapshot {
        let ssh = PersistedPaneNode::Leaf(PersistedLeafKind::SshTerminal {
            node_id: "node-1".into(),
            saved_connection_id: Some("saved-1".into()),
            host: "example.org".into(),
            port: 2222,
            username: "dev".into(),
        });
        WorkspaceLayoutSnapshot {
            version: 1,
            updated_at: 42,
            active_tab_index: Some(1),
            tabs: vec![
                PersistedTab {
                    title: "Sessions".into(),
                    env_color: None,
                    kind: PersistedTabKind::Single(PersistedLeafKind::StaticPage {
                        page: PersistedStaticPage::SessionManager,
                    }),
                },
                PersistedTab {
                    title: "Project".into(),
                    env_color: Some(0x3467ab),
                    kind: PersistedTabKind::Split {
                        root: group(vec![files(), ssh]),
                        active_leaf: 1,
                    },
                },
            ],
        }
    }

    #[test]
    fn layout_round_trip_uses_a_dedicated_directory_and_distinct_type_tags() {
        let dir = tempfile::tempdir().unwrap();
        let path = default_workspace_layout_path(&dir.path().join("settings.json"));
        assert_eq!(path, dir.path().join("workspaces/last_layout.json"));
        let mut layout = snapshot();
        let PersistedTabKind::Split {
            root: PersistedPaneNode::Group { children, .. },
            ..
        } = &mut layout.tabs[1].kind
        else {
            unreachable!()
        };
        children[0].size = 25.0;
        children[1].size = 75.0;
        save_workspace_layout(&path, &layout).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            json["tabs"][0]["kind"],
            serde_json::json!({
                "type": "single", "leaf": { "type": "static_page", "page": "session_manager" }
            })
        );
        assert_eq!(json["tabs"][1]["envColor"], 0x3467ab);
        assert_eq!(json["tabs"][1]["kind"]["activeLeaf"], 1);
        assert_eq!(json["activeTabIndex"], 1);
        assert_eq!(load_workspace_layout(&path), Some(layout));
    }

    #[test]
    fn normalization_bounds_tabs_focus_and_non_finite_split_weights() {
        let mut layout = snapshot();
        layout.active_tab_index = Some(usize::MAX);
        layout
            .tabs
            .resize(MAX_PERSISTED_TABS + 1, layout.tabs[0].clone());
        let PersistedTabKind::Split {
            root: PersistedPaneNode::Group { children, .. },
            active_leaf,
        } = &mut layout.tabs[1].kind
        else {
            unreachable!()
        };
        *active_leaf = 5;
        children[0].size = f32::MAX;
        children[1].size = f32::NAN;
        let layout = layout.normalized().unwrap();
        assert_eq!(layout.tabs.len(), 64);
        assert_eq!(layout.active_tab_index, Some(63));
        let PersistedTabKind::Split {
            root: PersistedPaneNode::Group { children, .. },
            active_leaf,
        } = &layout.tabs[1].kind
        else {
            panic!("expected the repaired split")
        };
        assert_eq!(*active_leaf, 1);
        assert!(children.iter().all(|c| c.size.is_finite() && c.size > 0.0));
        assert!((children.iter().map(|c| c.size).sum::<f32>() - 100.0).abs() < 0.001);
    }

    #[test]
    fn normalization_rejects_unknown_versions_and_drops_only_invalid_trees() {
        let mut layout = snapshot();
        layout.version = 2;
        assert_eq!(layout.normalized(), None);

        let mut deep = files();
        for _ in 0..=MAX_SPLIT_DEPTH {
            deep = group(vec![deep, files()]);
        }
        let wide = group(vec![group(vec![files(); MAX_PANES_PER_TAB]), files()]);
        for root in [group(vec![]), group(vec![files()]), deep, wide] {
            let mut layout = snapshot();
            layout.tabs[1].kind = PersistedTabKind::Split {
                root,
                active_leaf: 0,
            };
            let result = layout.normalized().unwrap();
            assert_eq!(result.active_tab_index, Some(0));
            assert_eq!(result.tabs.len(), 1);
            assert_eq!(result.tabs[0].title, "Sessions");
        }
    }

    #[test]
    fn oversized_files_are_rejected_even_when_the_json_is_valid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.json");
        let mut bytes = serde_json::to_vec(&snapshot()).unwrap();
        bytes.resize(MAX_WORKSPACE_LAYOUT_BYTES as usize + 1, b' ');
        fs::write(&path, bytes).unwrap();
        assert_eq!(load_workspace_layout(&path), None);
    }

    #[test]
    fn saving_excludes_uri_credentials_and_clears_stale_layout_on_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout.json");
        let mut layout = snapshot();
        layout.tabs[0].title = "ssh://dev:secret@example.org".into();
        save_workspace_layout(&path, &layout).unwrap();
        let stored = fs::read_to_string(&path).unwrap();
        assert!(stored.contains("Project"));
        assert!(!stored.contains("secret"));
        layout.tabs.clear();
        save_workspace_layout(&path, &layout).unwrap();
        assert!(!path.try_exists().unwrap());
        remove_workspace_layout(&path).unwrap();
    }
}
