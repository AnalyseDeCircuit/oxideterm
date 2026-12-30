// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_local_files::{
    PathCompletionRequest, local_path_completion_request, split_path_completion_request,
};

use super::*;

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn synchronized_browsing_mirrors_only_ancestor_and_descendant_moves() {
        for (old, new, counterpart, remote, expected) in [
            ("/", "/src", "/srv", true, Some("/srv/src")),
            (
                "/work/",
                "/work/src/ui/",
                "/srv/",
                true,
                Some("/srv/src/ui"),
            ),
            (
                r"C:\site",
                "C:/site/src/ui",
                "/var/www",
                true,
                Some("/var/www/src/ui"),
            ),
            (
                "/var/www",
                "/var/www/src/ui",
                r"C:\site",
                false,
                Some(r"C:\site\src\ui"),
            ),
            (
                r"C:\site\src",
                r"C:\site",
                "/var/www/src",
                true,
                Some("/var/www"),
            ),
            ("/a/b/c", "/a", r"C:\site\src", false, Some(r"C:\")),
            ("/var/www", "/etc", "/site", false, None),
            ("/site", "/site-old/assets", "/srv", true, None),
            ("/site", "~", "/srv", true, None),
            ("C:/site", "D:/site/src", "/srv", true, None),
            (r"C:\site\", "C:/site", "/srv", true, None),
            ("/site/", "/site", "/srv", true, None),
            ("/a/b/c", "/a", "/src", false, None),
        ] {
            assert_eq!(
                synchronized_counterpart_path(old, new, counterpart, remote).as_deref(),
                expected,
                "{old} -> {new} with counterpart {counterpart}"
            );
        }
    }

    #[test]
    fn sidebar_interactions_suspend_directory_following() {
        let mut sidebar = SftpWorkspaceEntity::default();
        assert!(!sidebar.is_busy_for_auto_follow());
        macro_rules! while_active {
            ($field:ident, $value:expr) => {{
                sidebar.$field = $value;
                assert!(sidebar.is_busy_for_auto_follow(), stringify!($field));
                sidebar.$field = Default::default();
            }};
        }
        while_active!(editing_remote_path, true);
        while_active!(focused_input, Some(SftpInput::RemoteFilter));
        while_active!(
            dialog,
            Some(SftpDialog::Rename {
                pane: SftpPane::Remote,
                old_name: "draft".into(),
                old_path: None,
            })
        );
        while_active!(
            conflict_state,
            Some(SftpConflictState {
                #[cfg(not(target_family = "wasm"))]
                download: None,
                conflicts: Vec::new(),
                current_index: 0,
                pending_transfers: Vec::new(),
                resolved_actions: HashMap::new(),
                apply_to_all: false,
            })
        );
        while_active!(
            context_menu,
            Some(SftpContextMenu {
                pane: SftpPane::Remote,
                page: SftpContextMenuPage::Main,
                file: None,
                x: 0.,
                y: 0.,
                tree: false,
            })
        );
        while_active!(bookmark_menu, Some(SftpBookmarkMenu { x: 0., y: 0. }));
        while_active!(
            action_menu,
            Some(SftpActionMenu {
                kind: SftpActionMenuKind::Sidebar,
                page: SftpActionMenuPage::Main,
                x: 0.,
                y: 0.,
            })
        );
        while_active!(
            drag_state,
            Some(SftpDragState {
                source_pane: SftpPane::Remote,
                names: vec!["draft".into()],
                start_x: 0.,
                start_y: 0.,
                active: true,
            })
        );
        while_active!(folder_picker_task, Some(Task::ready(())));
        assert!(!sidebar.is_busy_for_auto_follow());
    }

    #[test]
    fn directory_follow_only_navigates_an_idle_sidebar_bound_to_the_reporting_node() {
        let node = NodeId::new("pinned");
        let mut sidebar = SftpWorkspaceEntity::default();
        sidebar.activate_view(SftpSurfaceId::Sidebar, SftpRemoteId::Node(node.clone()));
        assert_eq!(sidebar.auto_follow_path(true, &node, "/"), Some("/"));
        sidebar.apply_remote_path("/srv/".into());
        for (enabled, source, path, expected) in [
            (false, &node, "/new", None),
            (true, &NodeId::new("other"), "/new", None),
            (true, &node, "", None),
            (true, &node, "/srv", None),
            (true, &node, "/srv/", None),
            (true, &node, "/srv/logs", Some("/srv/logs")),
            (true, &node, "C:/", Some("C:/")),
        ] {
            assert_eq!(sidebar.auto_follow_path(enabled, source, path), expected);
        }
        sidebar.focused_input = Some(SftpInput::RemotePath);
        assert_eq!(sidebar.auto_follow_path(true, &node, "/new"), None);
        sidebar.focused_input = None;
        sidebar.activate_view(
            SftpSurfaceId::Tab(TabId(1)),
            SftpRemoteId::Node(node.clone()),
        );
        assert_eq!(sidebar.auto_follow_path(true, &node, "/new"), None);
    }

    #[gpui::test]
    fn local_listing_only_reaches_the_active_local_pane(cx: &mut TestAppContext) {
        let view = cx.new(SftpWorkspaceEntity::new);
        let remote = SftpRemoteId::Node(NodeId::new("server"));
        let tab = SftpSurfaceId::Tab(TabId(7));
        view.update(cx, |s, _| {
            s.local_path_by_remote
                .insert(remote.clone(), env!("CARGO_MANIFEST_DIR").into());
            s.activate_view(SftpSurfaceId::Sidebar, remote.clone());
        });
        cx.run_until_parked();
        view.update(cx, |s, _| {
            assert!(
                s.local_files.is_empty(),
                "the sidebar only displays remote files"
            );
            s.activate_view(tab, remote.clone());
            assert!(
                s.local_files.is_empty(),
                "activation must yield before directory I/O"
            );
        });
        cx.run_until_parked();
        view.update(cx, |s, cx| {
            assert!(s.local_files.iter().any(|entry| entry.name == "Cargo.toml"));
            s.reload_local_directory(None, cx);
            s.set_primary_endpoint(
                SftpRemoteId::Standalone("left".into()),
                Some("/remote".into()),
            );
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.local_path, "/remote");
            assert!(
                s.local_files.is_empty(),
                "a late local result replaced the remote pane"
            );
        });
    }

    #[gpui::test]
    fn configured_local_directory_opens_or_falls_back_when_missing(cx: &mut TestAppContext) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let system_default = root.to_string_lossy().into_owned();
        let readable = root.join("src").to_string_lossy().into_owned();
        let missing = root
            .join("no-such-directory")
            .to_string_lossy()
            .into_owned();
        let tab = SftpSurfaceId::Tab(TabId(7));
        for (configured, expected, listed) in [
            (Some(&readable), &readable, "path_state.rs"),
            (Some(&missing), &system_default, "Cargo.toml"),
            (None, &system_default, "Cargo.toml"),
        ] {
            let view = cx.new(SftpWorkspaceEntity::new);
            view.update(cx, |s, _| {
                s.default_local_path = system_default.clone();
                s.set_configured_local_path(configured.cloned());
                s.activate_view(tab, SftpRemoteId::Node(NodeId::new("server")));
            });
            cx.run_until_parked();
            view.update(cx, |s, cx| {
                assert_eq!(&s.local_path, expected);
                assert_eq!(&s.local_path_input, expected);
                assert!(s.local_files.iter().any(|entry| entry.name == listed));
                // Only the automatic start falls back; a path the user enters reports its error.
                s.set_path(SftpPane::Local, missing.clone(), cx);
            });
            cx.run_until_parked();
            view.read_with(cx, |s, _| assert_eq!(s.local_path, missing));
        }
    }

    #[test]
    fn changing_the_configured_directory_moves_only_untouched_defaults() {
        let remote = |name: &str| SftpRemoteId::Node(NodeId::new(name));
        let mut sftp = SftpWorkspaceEntity::default();
        sftp.set_configured_local_path(Some("/first".into()));
        sftp.activate_view(SftpSurfaceId::Sidebar, remote("chosen"));
        sftp.apply_local_listing("/chosen".into(), Vec::new());
        sftp.activate_view(SftpSurfaceId::Sidebar, remote("untouched"));
        sftp.activate_view(SftpSurfaceId::Sidebar, remote("current"));
        sftp.set_configured_local_path(Some("/second".into()));
        assert_eq!(sftp.local_path, "/second");
        for (server, expected) in [("untouched", "/second"), ("chosen", "/chosen")] {
            sftp.activate_view(SftpSurfaceId::Sidebar, remote(server));
            assert_eq!(sftp.local_path, expected, "{server}");
        }

        let mut tab = SftpWorkspaceEntity::default();
        tab.set_configured_local_path(Some("/first".into()));
        tab.activate_view(SftpSurfaceId::Tab(TabId(1)), remote("current"));
        tab.set_configured_local_path(Some("/second".into()));
        assert_eq!(tab.local_path, "/first", "an open tab keeps its directory");
    }

    #[gpui::test]
    fn synchronized_local_navigation_waits_for_a_readable_directory(cx: &mut TestAppContext) {
        let view = cx.new(SftpWorkspaceEntity::new);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        view.update(cx, |s, cx| {
            s.activate_view(
                SftpSurfaceId::Tab(TabId(1)),
                SftpRemoteId::Node(NodeId::new("node")),
            );
            s.apply_local_listing(root.to_string_lossy().into_owned(), Vec::new());
            s.apply_remote_path("/srv".into());
            s.local_filter = "src".into();
            s.remote_filter = "logs".into();
            s.sync_browsing = true;
            s.set_path(
                SftpPane::Local,
                root.join("src").to_string_lossy().into_owned(),
                cx,
            );
            assert_eq!(s.remote_path, "/srv");
            assert_eq!(s.local_filter, "");
            assert_eq!(s.remote_filter, "logs");
        });
        cx.run_until_parked();
        view.update(cx, |s, cx| {
            assert_eq!(s.remote_path, "/srv/src");
            assert_eq!(s.remote_filter, "");
            s.set_path(
                SftpPane::Local,
                root.join("src/lib.rs").to_string_lossy().into_owned(),
                cx,
            );
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert!(!s.sync_browsing);
            assert_eq!(s.remote_path, "/srv/src");
        });
    }

    #[gpui::test]
    fn completing_a_primary_endpoint_file_selects_it_after_its_parent_loads(
        cx: &mut TestAppContext,
    ) {
        let view = cx.new(SftpWorkspaceEntity::new);
        view.update(cx, |s, cx| {
            let surface = SftpSurfaceId::Tab(TabId(7));
            let left = SftpRemoteId::Standalone("primary".into());
            let right = SftpRemoteId::Standalone("secondary".into());
            s.activate_pair_view(surface, left.clone(), right.clone(), Some("/".into()));
            s.local_filter = "logs".into();
            s.remote_filter = "archive".into();
            s.start_path_edit(SftpPane::Local, cx);
            s.local_path_input = "/logs/今日".into();
            let load = s.refresh_path_completion(SftpInput::LocalPath, cx).unwrap();
            assert_eq!(
                (&load.remote_id, load.parent_path.as_str()),
                (&left, "/logs")
            );
            let file = sftp_file_entry(
                "今日.txt".into(),
                "/logs/今日.txt".into(),
                SftpFileType::File,
                3,
                None,
            );
            let mut effects = VecDeque::new();
            s.reduce_worker_result(
                SftpWorkerResult::PairPrimaryPathCompletion {
                    generation: load.generation,
                    remote_id: left.clone(),
                    parent_path: load.parent_path,
                    result: Ok(vec![sftp_path_completion_candidate(file.clone())]),
                },
                &mut effects,
                cx,
            );
            assert!(matches!(
                s.accept_completion(SftpPane::Local, 0, cx),
                Some(SftpPathLoad::PairPrimary)
            ));
            let listing = |remote_id, generation| SftpWorkerResult::PairPrimaryList {
                surface_id: surface,
                remote_id,
                view_generation: generation,
                path: "/logs".into(),
                result: Ok(RemoteSftpListing {
                    cwd: "/logs".into(),
                    files: Arc::new(vec![file.clone()]),
                }),
            };
            s.reduce_worker_result(listing(right, s.view_generation), &mut effects, cx);
            assert!(s.local_selected.is_empty());
            s.reduce_worker_result(listing(left, s.view_generation), &mut effects, cx);
            assert_eq!(s.local_path, "/logs");
            assert_eq!(s.local_filter, "");
            assert_eq!(s.remote_filter, "archive");
            assert_eq!(s.selected_names(SftpPane::Local), ["今日.txt"]);
            assert!(s.remote_selected.is_empty());
        });
    }
}

pub fn remote_path_completion_request(input: &str) -> Option<PathCompletionRequest> {
    if input.trim().is_empty() {
        return None;
    }
    let normalized = oxideterm_sftp::normalize_remote_path(input);
    split_path_completion_request(
        &normalized,
        input.ends_with('/') || normalized == "/",
        |character| character == '/',
        "/",
    )
}

pub struct SftpCompletionLoad {
    pub pane: SftpPane,
    pub generation: u64,
    pub remote_id: SftpRemoteId,
    pub parent_path: String,
}

/// Mirror only moves along a single directory branch, never a jump to another root.
pub fn synchronized_counterpart_path(
    old_source: &str,
    new_source: &str,
    counterpart_current: &str,
    counterpart_is_remote: bool,
) -> Option<String> {
    fn parts(path: &str) -> Option<Vec<&str>> {
        if !oxideterm_sftp::is_absolute_remote_path(path) || path.starts_with("//") {
            return None;
        }
        let drive = !path.starts_with('/');
        let (root, tail) = if drive { path.split_at(2) } else { ("/", path) };
        let mut parts = vec![root];
        for part in tail
            .split(|c| c == '/' || (drive && c == '\\'))
            .filter(|p| !p.is_empty())
        {
            // Resolving dot segments across symlinks requires the source filesystem.
            if matches!(part, "." | "..") {
                return None;
            }
            parts.push(part);
        }
        Some(parts)
    }
    let old = parts(old_source)?;
    let new = parts(new_source)?;
    let counterpart = parts(counterpart_current)?;
    let drive = counterpart[0] != "/";
    let separator = if drive && !counterpart_is_remote && counterpart_current.contains('\\') {
        '\\'
    } else {
        '/'
    };
    let mut path = counterpart_current.to_owned();
    if let Some(children) = new.strip_prefix(old.as_slice()) {
        if children.is_empty() {
            return None;
        }
        if drive {
            path = path.replace(['/', '\\'], &separator.to_string());
        }
        for child in children {
            if child.contains('\\') && (drive || counterpart_is_remote) {
                return None;
            }
            if !path.ends_with(separator) {
                path.push(separator);
            }
            path.push_str(child);
        }
    } else {
        let levels = old.strip_prefix(new.as_slice())?.len();
        if levels >= counterpart.len() {
            return None;
        }
        for _ in 0..levels {
            path = parent_path(&path, counterpart_is_remote && !drive);
        }
        if drive && separator == '/' {
            path = path.replace('\\', "/");
        }
    }
    Some(path)
}

pub enum SftpPathLoad {
    Local,
    Remote,
    PairPrimary,
}

impl SftpWorkspaceEntity {
    pub fn is_busy_for_auto_follow(&self) -> bool {
        self.editing_remote_path
            || self.focused_input.is_some()
            || self.dialog.is_some()
            || self.conflict_state.is_some()
            || self.context_menu.is_some()
            || self.bookmark_menu.is_some()
            || self.action_menu.is_some()
            || self.drag_state.is_some()
            || self.folder_picker_task.is_some()
    }

    pub fn auto_follow_path<'a>(
        &self,
        enabled: bool,
        node: &NodeId,
        reported_path: &'a str,
    ) -> Option<&'a str> {
        if !enabled
            || self.current_surface_id != Some(SftpSurfaceId::Sidebar)
            || self
                .current_remote_id
                .as_ref()
                .and_then(SftpRemoteId::node_id)
                != Some(node)
            || self.is_busy_for_auto_follow()
            || reported_path.is_empty()
        {
            return None;
        }
        // Compare without trailing slashes, but keep roots such as C:/ intact for navigation.
        // An empty browser path is an unresolved login directory, not root.
        (self.remote_path.is_empty()
            || self.remote_path.trim_end_matches('/') != reported_path.trim_end_matches('/'))
        .then_some(reported_path)
    }

    pub fn refresh_path_completion(
        &mut self,
        input: SftpInput,
        cx: &mut Context<Self>,
    ) -> Option<SftpCompletionLoad> {
        let pair_primary = self.pair_primary_remote_id.clone();
        let (pane, request, completion) = match input {
            SftpInput::LocalPath => (
                SftpPane::Local,
                if pair_primary.is_some() {
                    remote_path_completion_request(&self.local_path_input)
                } else {
                    local_path_completion_request(&self.local_path_input)
                },
                &mut self.local_path_completion,
            ),
            SftpInput::RemotePath => (
                SftpPane::Remote,
                remote_path_completion_request(&self.remote_path_input),
                &mut self.remote_path_completion,
            ),
            _ => return None,
        };
        let Some(request) = request else {
            completion.dismiss();
            cx.notify();
            return None;
        };
        let pending = completion.request(request);
        // A cache hit can narrow the menu without scheduling an I/O task.
        cx.notify();
        let (generation, parent_path) = pending?;

        let remote_id = match pane {
            SftpPane::Local => {
                if let Some(remote_id) = pair_primary {
                    remote_id
                } else {
                    let listing = self.local_host.list(&parent_path, cx);
                    self.local_completion_task =
                        listing.deliver(self, cx, move |state, result, cx| {
                            let entries = result
                                .unwrap_or_default()
                                .into_iter()
                                .map(sftp_path_completion_candidate)
                                .collect();
                            state.local_path_completion.apply_entries(
                                generation,
                                &parent_path,
                                entries,
                            );
                            cx.notify();
                        });
                    return None;
                }
            }
            SftpPane::Remote => {
                if parent_path == self.remote_path && !self.remote_loading {
                    let entries = self
                        .remote_files
                        .iter()
                        .map(|entry| PathCompletionCandidate {
                            name: entry.name.clone(),
                            path: entry.path.clone(),
                            is_directory: entry.file_type == SftpFileType::Directory,
                        })
                        .collect();
                    completion.apply_entries(generation, &parent_path, entries);
                    return None;
                }
                if let Some(remote_id) = self.current_remote_id.clone() {
                    remote_id
                } else {
                    completion.apply_entries(generation, &parent_path, Vec::new());
                    return None;
                }
            }
        };
        Some(SftpCompletionLoad {
            pane,
            generation,
            remote_id,
            parent_path,
        })
    }

    pub fn accept_completion(
        &mut self,
        pane: SftpPane,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<SftpPathLoad> {
        let (completion, current) = match pane {
            SftpPane::Local => (&self.local_path_completion, &self.local_path),
            SftpPane::Remote => (&self.remote_path_completion, &self.remote_path),
        };
        let candidate = completion.candidate(index)?.clone();
        if candidate.is_directory {
            return Some(self.set_path(pane, candidate.path, cx));
        }
        let parent = completion.parent_path().unwrap_or(current).to_string();
        let load = self.set_path(pane, parent.clone(), cx);
        self.completion_selection
            .insert(pane, (parent, candidate.name));
        if pane == SftpPane::Local
            && self.pair_primary_remote_id.is_none()
            && self.local_listing_task.is_none()
        {
            self.select_completed_path(pane);
        }
        Some(load)
    }

    /// Apply a file suggestion after its parent listing arrives on the same pane.
    pub fn select_completed_path(&mut self, pane: SftpPane) {
        let Some((parent, name)) = self.completion_selection.remove(&pane) else {
            return;
        };
        let (cwd, entries, selected, last) = match pane {
            SftpPane::Local => (
                &self.local_path,
                &self.local_files,
                &mut self.local_selected,
                &mut self.local_last_selected,
            ),
            SftpPane::Remote => (
                &self.remote_path,
                &self.remote_files,
                &mut self.remote_selected,
                &mut self.remote_last_selected,
            ),
        };
        if *cwd == parent && entries.iter().any(|e| e.name == name) {
            selected.insert(name.clone());
            *last = Some(name);
        }
    }

    pub fn set_path(
        &mut self,
        pane: SftpPane,
        path: String,
        cx: &mut Context<Self>,
    ) -> SftpPathLoad {
        let mirrored = self.mirrored_path(pane, &path);
        self.change_path(pane, path, mirrored, cx)
    }

    fn mirrored_path(&self, pane: SftpPane, path: &str) -> Option<String> {
        if self.sync_browsing
            && self.pair_primary_remote_id.is_none()
            && matches!(self.current_surface_id, Some(SftpSurfaceId::Tab(_)))
        {
            let (old, counterpart) = match pane {
                SftpPane::Local => (&self.local_path, &self.remote_path),
                SftpPane::Remote => (&self.remote_path, &self.local_path),
            };
            synchronized_counterpart_path(old, path, counterpart, pane == SftpPane::Local)
        } else {
            None
        }
    }

    pub(crate) fn open_picked_local_folder(
        &mut self,
        path: String,
        audit: BrowseAudit,
        cx: &mut Context<Self>,
    ) {
        self.set_input_focus(None, cx);
        let mirrored = self.mirrored_path(SftpPane::Local, &path);
        if matches!(
            self.browse_local_directory(path, mirrored, audit, cx),
            SftpPathLoad::Remote
        ) {
            self.load_mirrored_remote(cx);
        }
        cx.notify();
    }

    fn load_mirrored_remote(&mut self, cx: &mut Context<Self>) {
        if let (Some(surface_id), Some(remote_id)) =
            (self.current_surface_id, self.current_remote_id.clone())
        {
            self.request_remote_load();
            cx.emit(SftpWorkspaceEvent::RemoteLoadReady {
                surface_id,
                remote_id,
                delivery: self.worker_sender(),
            });
        }
    }

    fn browse_local_directory(
        &mut self,
        path: String,
        mirrored: Option<String>,
        audit: BrowseAudit,
        cx: &mut Context<Self>,
    ) -> SftpPathLoad {
        if let Some(remote_id) = self.current_remote_id.clone() {
            self.local_path_by_remote.insert(remote_id, path.clone());
        }
        self.apply_local_listing(path.clone(), Vec::new());
        let finish = audit.begin(&path);
        let listing = self.local_host.list(&path, cx);
        let previous_remote = self.remote_path.clone();
        // In-memory hosts dispatch through the immediate return value. Desktop
        // mirrors only after the corresponding local directory was readable.
        let pending = matches!(
            listing,
            oxideterm_gpui_file_manager::filesystem::FileIo::Pending(_)
        );
        let deferred_remote = mirrored.clone();
        self.local_listing_task = listing.deliver(self, cx, move |state, result, cx| {
            finish(&result);
            state.finish_local_listing();
            if result.is_err() {
                state.sync_browsing = false;
            } else if pending
                && state.sync_browsing
                && state.remote_path == previous_remote
                && let Some(remote) = deferred_remote
            {
                state.set_remote_browse_path(remote);
                state.load_mirrored_remote(cx);
            }
            state.replace_pane_files(SftpPane::Local, local_files_or_error(&path, result));
            state.select_completed_path(SftpPane::Local);
            cx.notify();
        });
        if !pending
            && self.sync_browsing
            && let Some(remote) = mirrored
        {
            self.set_remote_browse_path(remote);
            return SftpPathLoad::Remote;
        }
        SftpPathLoad::Local
    }

    pub(crate) fn change_path(
        &mut self,
        pane: SftpPane,
        path: String,
        mirrored: Option<String>,
        cx: &mut Context<Self>,
    ) -> SftpPathLoad {
        self.set_input_focus(None, cx);
        let load = match pane {
            SftpPane::Local if self.pair_primary_remote_id.is_some() => {
                self.apply_pair_primary_path(path);
                SftpPathLoad::PairPrimary
            }
            SftpPane::Local => {
                self.browse_local_directory(path, mirrored, BrowseAudit::capture(), cx)
            }
            SftpPane::Remote => {
                self.set_remote_browse_path(path);
                if let Some(local) = mirrored {
                    // Keep the last usable listing when the matching local directory is missing.
                    self.cancel_local_listing();
                    let remote = self.remote_path.clone();
                    let finish = BrowseAudit::capture().begin(&local);
                    let listing = self.local_host.list(&local, cx);
                    self.local_listing_task =
                        listing.deliver(self, cx, move |state, result, cx| {
                            finish(&result);
                            state.finish_local_listing();
                            if !state.sync_browsing || state.remote_path != remote {
                                return;
                            }
                            if let Ok(files) = result {
                                if let Some(id) = &state.current_remote_id {
                                    state.local_path_by_remote.insert(id.clone(), local.clone());
                                }
                                // A transfer may have finished after this mirrored read began.
                                let refresh = state.local_load_pending;
                                state.apply_local_listing(local, files);
                                state.local_load_pending = refresh;
                            } else {
                                state.sync_browsing = false;
                            }
                            cx.notify();
                        });
                }
                SftpPathLoad::Remote
            }
        };
        cx.notify();
        load
    }

    fn set_remote_browse_path(&mut self, path: String) {
        #[cfg(not(target_family = "wasm"))]
        {
            let request = oxideterm_audit::AuditContext::current_request().or_else(|| {
                oxideterm_audit::AuditContext::current().map(|mut context| {
                    context.source = oxideterm_audit::AuditSource::User;
                    context
                })
            });
            self.remote_browse_request = self
                .current_remote_id
                .clone()
                .zip(request)
                .map(|(remote_id, context)| (remote_id, path.clone(), context));
        }
        self.apply_remote_path(path);
    }

    pub fn committed_path_input(&self, pane: SftpPane) -> String {
        match pane {
            SftpPane::Local if self.pair_primary_remote_id.is_some() => {
                normalize_remote_path(&self.local_path_input)
            }
            SftpPane::Local => self.local_path_input.trim().to_string(),
            SftpPane::Remote => normalize_remote_path(&self.remote_path_input),
        }
    }

    pub fn navigation_target(&self, pane: SftpPane, target: &str) -> String {
        match (pane, target) {
            (SftpPane::Local, "~") if self.pair_primary_remote_id.is_some() => {
                let sftp = self;
                sftp.pair_primary_remote_id
                    .as_ref()
                    .and_then(|remote_id| sftp.remote_home_by_remote.get(remote_id))
                    .cloned()
                    .unwrap_or_else(|| "/".to_string())
            }
            (SftpPane::Local, "~") => self.local_host.home(),
            (SftpPane::Remote, "~") => {
                let sftp = self;
                sftp.current_remote_id
                    .as_ref()
                    .and_then(|remote_id| sftp.remote_home_by_remote.get(remote_id))
                    .cloned()
                    .unwrap_or_else(|| "/".to_string())
            }
            (SftpPane::Local, "..") => {
                parent_path(&self.local_path, self.pair_primary_remote_id.is_some())
            }
            (SftpPane::Remote, "..") => parent_path(&self.remote_path, true),
            _ => target.to_string(),
        }
    }
}
