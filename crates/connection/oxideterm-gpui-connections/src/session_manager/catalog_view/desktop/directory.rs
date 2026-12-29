//! Native catalog data is owned by the manager, not by individual mounts.
use super::*;
use crate::session_manager::{catalog, catalog_native, groups};
use crate::views::SessionIcons;
use oxideterm_connections::{ConnectionStore, PinyinSearchIndex};
use oxideterm_forwarding::{PersistedForward, SavedForwardStore};

pub(in crate::session_manager) struct NativeDirectory {
    revision: u64,
    icons: Option<u64>,
    source: Option<(std::sync::Weak<SavedForwardStore>, u64)>,
    group_order: Vec<String>,
    base: Vec<Arc<CatalogRow>>,
    order: Option<(
        SessionSortField,
        SortDirection,
        SessionSortField,
        SortDirection,
    )>,
    manual: Vec<String>,
    query: Option<String>,
    frame: CatalogEnvironment,
}

impl NativeDirectory {
    fn build(
        manager: &SessionManagerState,
        store: &ConnectionStore,
        tunnels: Vec<PersistedForward>,
        icons: Option<&SessionIcons>,
        privacy: bool,
        badges: bool,
    ) -> Self {
        let (counts, openable) = groups::group_membership(store, &tunnels, true);
        let groups = groups::group_tree_with_members(
            store,
            &tunnels,
            &manager.group_manual_order,
            openable.iter().map(String::as_str),
        );
        let mut rows = Vec::with_capacity(store.connections().len() + tunnels.len());
        let mut owners = HashMap::new();
        for c in store.connections() {
            if !tunnels.is_empty() {
                owners.entry(c.id.as_str()).or_insert(c);
            }
            let mut row = CatalogRow::new(
                SessionManagerOpenTarget::Connection(c.id.clone()),
                String::new(),
            );
            row.name = c.name.clone();
            row.host = c.host.clone();
            row.port = c.port.into();
            row.username = c.username.clone();
            row.group = c.group.clone();
            row.subtitle = format!("{}@{}:{}", c.username, c.host, c.port);
            row.auth_label = auth_label(c.auth.auth_type()).to_lowercase();
            row.last_used = c.last_used_at.map(|time| time.to_rfc3339());
            row.color = c.color.clone();
            row.icon_background_color = c.icon_background_color.clone();
            row.icon = icons
                .map(|icons| icons.resolve(Some(c), None))
                .or_else(|| crate::icons::session_icon_from_id(c.icon.as_deref()))
                .unwrap_or(row.icon);
            row.tags = c.tags.clone();
            row.protocol_badge = Some("SSH".into());
            row.search_text = format!(
                "{}\n{}\n{}\n{}\n{}\n{}",
                c.name,
                c.host,
                c.port,
                c.username,
                c.group.as_deref().unwrap_or_default(),
                c.tags.join(" ")
            );
            row.pinyin = PinyinSearchIndex::from_fields(
                std::iter::once(row.name.as_str())
                    .chain(row.group.as_deref())
                    .chain(row.tags.iter().map(String::as_str))
                    .chain([row.subtitle.as_str()]),
            );
            rows.push(row);
        }
        let mut disabled = HashSet::new();
        for tunnel in &tunnels {
            let Some(profile) = &tunnel.tunnel else {
                continue;
            };
            let owner = tunnel
                .owner_connection_id
                .as_deref()
                .and_then(|id| owners.get(id));
            if owner.is_some_and(|c| !c.options.available_ssh_tools().port_forwarding) {
                disabled.insert(tunnel.id.clone());
            }
            rows.push(CatalogRow::from(SessionManagerDisplayItem::Tunnel(
                TunnelDisplayItem {
                    forward: tunnel.clone(),
                    profile: profile.clone(),
                    host: owner.map(|c| (c.host.clone(), c.username.clone())),
                },
            )));
        }
        rows.extend(catalog_native::saved_profiles(store).map(CatalogRow::from));
        rows.extend(
            manager
                .ssh_config_hosts
                .iter()
                .filter(|host| !host.already_imported)
                .map(|host| CatalogRow::from(SessionManagerDisplayItem::SshConfig(host.into()))),
        );
        let mut base: Vec<_> = rows
            .into_iter()
            .map(|mut row| {
                row.search_text = row.search_text.to_lowercase();
                if !badges {
                    row.protocol_badge = None;
                }
                Arc::new(row)
            })
            .collect();
        let mut cache = manager.discovery_rows.borrow_mut();
        let mut previous = std::mem::take(&mut *cache);
        for entry in manager.discovery_entries.iter() {
            let key = Arc::as_ptr(entry) as usize;
            let row = previous
                .remove(&key)
                .map(|(_, row)| row)
                .unwrap_or_else(|| {
                    let mut row =
                        CatalogRow::from(SessionManagerDisplayItem::Discovery(entry.clone()));
                    row.search_text = row.search_text.to_lowercase();
                    Arc::new(row)
                });
            cache.insert(key, (Arc::downgrade(entry), row.clone()));
            base.push(row);
        }
        Self {
            revision: store.catalog_revision(),
            icons: icons.map(SessionIcons::revision),
            source: None,
            group_order: manager.group_manual_order.clone(),
            base,
            order: None,
            manual: vec![],
            query: None,
            frame: CatalogEnvironment {
                groups: Arc::new(groups),
                group_counts: Arc::new(counts),
                connectable_groups: Arc::new(openable),
                disabled_tunnels: Arc::new(disabled),
                stored_groups: Arc::new(store.groups().to_vec()),
                privacy_mode: privacy,
                show_protocol_badges: badges,
                ..Default::default()
            },
        }
    }

    fn filter(&mut self, manager: &SessionManagerState) {
        let order = (
            manager.sort_field,
            manager.sort_direction,
            manager.fallback_sort_field,
            manager.fallback_sort_direction,
        );
        if self.order != Some(order) || self.manual != manager.manual_order {
            catalog::sort_session_manager_items_with_order(
                &mut self.base,
                order.0,
                order.1,
                order.2,
                order.3,
                &manager.manual_order,
            );
            self.order = Some(order);
            self.manual.clone_from(&manager.manual_order);
            self.query = None;
        }
        let query = manager.search_query.trim().to_lowercase();
        if self.query.as_ref() == Some(&query) {
            return;
        }
        self.frame.items = self
            .base
            .iter()
            .filter(|row| {
                query.is_empty()
                    || row.pinyin.matches_query(&query)
                    || row.search_text.contains(&query)
            })
            .map(|row| {
                if !self.frame.privacy_mode {
                    return row.clone();
                }
                // Match and sort by the original metadata, mask only the rendered copy.
                use SessionManagerOpenTarget::*;
                let hint = matches!(
                    row.target,
                    Connection(_) | Ftp(_) | Telnet(_) | Mosh(_) | Et(_) | RemoteDesktop(_)
                )
                .then_some(row.host.as_str());
                let mut display = row.as_ref().clone();
                display.name = oxideterm_gpui_ui::mask_display_name(&row.name, hint);
                display.subtitle = oxideterm_gpui_ui::mask_endpoint(&row.subtitle);
                Arc::new(display)
            })
            .collect();
        self.frame.has_tunnels = self
            .frame
            .items
            .iter()
            .any(|row| matches!(row.target, SessionManagerOpenTarget::Tunnel(_)));
        self.query = Some(query);
    }
}

impl CatalogEnvironment {
    pub fn from_store(
        manager: &SessionManagerState,
        store: &ConnectionStore,
        tunnels: Vec<PersistedForward>,
        include_items: bool,
    ) -> Self {
        let mut directory = NativeDirectory::build(manager, store, tunnels, None, false, true);
        if include_items {
            directory.filter(manager);
        }
        directory.frame.edit_targets =
            crate::batch_edit::selection(store, &manager.selected_items).map(Arc::new);
        directory.frame
    }

    pub fn desktop_frame(
        manager: &SessionManagerState,
        store: &ConnectionStore,
        forwards: Option<Arc<SavedForwardStore>>,
        include_items: bool,
        icons: Option<&SessionIcons>,
        privacy: bool,
        badges: bool,
    ) -> Self {
        let mut cache = manager.directory.borrow_mut();
        let source = forwards
            .as_ref()
            .map(|store| (Arc::downgrade(store), store.revision()));
        if cache.as_ref().is_none_or(|d| {
            let same_store = match (&d.source, &source) {
                (None, None) => true,
                (Some((a, x)), Some((b, y))) => a.ptr_eq(b) && x == y,
                _ => false,
            };
            !same_store
                || d.revision != store.catalog_revision()
                || d.icons != icons.map(SessionIcons::revision)
                || d.group_order != manager.group_manual_order
                || d.frame.privacy_mode != privacy
                || d.frame.show_protocol_badges != badges
        }) {
            let tunnels = forwards
                .map(|store| store.load_saved_tunnels())
                .unwrap_or_default();
            let mut directory =
                NativeDirectory::build(manager, store, tunnels, icons, privacy, badges);
            directory.source = source;
            *cache = Some(directory);
        }
        let directory = cache.as_mut().expect("initialized catalog");
        if include_items {
            directory.filter(manager);
        }
        let mut frame = directory.frame.clone();
        frame.edit_targets =
            crate::batch_edit::selection(store, &manager.selected_items).map(Arc::new);
        if !include_items {
            frame.items = Arc::default();
        }
        frame
    }

    pub fn retain_selection(
        &self,
        manager: &mut SessionManagerState,
        cx: &mut Context<SessionManagerState>,
    ) {
        manager.retain_selection_targets(
            self.items
                .iter()
                .filter_map(|item| item.selection_target())
                .collect(),
            cx,
        );
    }
}
