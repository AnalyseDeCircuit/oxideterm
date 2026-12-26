// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SessionManagerState;
use crate::icons::{DISTRO_ICONS, DistroIcon, SessionIcon, resolved_session_icon};
use gpui::{App, Entity, Global, Task, WeakEntity};
use oxideterm_connections::{ConnectionInfo, ConnectionStore, SavedConnection};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    rc::Rc,
};

// This is a disposable local display cache, never connection or sync metadata.
// An edit that retargets a saved ID must not inherit the previous host's icon.
fn endpoint_key(id: &str, host: &str, port: u16, username: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    (id, host, port, username).hash(&mut hash);
    hash.finish()
}

fn saved_key(connection: &SavedConnection) -> u64 {
    endpoint_key(
        &connection.id,
        &connection.host,
        connection.port,
        &connection.username,
    )
}

#[derive(Default)]
struct IconStores(HashMap<PathBuf, Rc<RefCell<DetectedIcons>>>);
impl Global for IconStores {}

#[derive(Default)]
struct DetectedIcons {
    revision: u64,
    entries: HashMap<u64, &'static DistroIcon>,
    catalogs: Vec<WeakEntity<SessionManagerState>>,
    writer: Option<Task<()>>,
}

impl DetectedIcons {
    fn load(path: &Path, store: &ConnectionStore) -> Self {
        let mut cache = Self::default();
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return cache,
            Err(_) => {
                tracing::warn!("Could not read local SSH icon cache");
                return cache;
            }
        };
        let Ok(mut saved) = serde_json::from_slice::<HashMap<u64, String>>(&bytes) else {
            tracing::warn!("Ignoring invalid local SSH icon cache");
            return cache;
        };
        for connection in store.connections() {
            let key = saved_key(connection);
            if let Some(id) = saved.remove(&key)
                && let Some(icon) = DISTRO_ICONS.iter().find(|icon| icon.id == id)
            {
                cache.entries.insert(key, icon);
            }
        }
        cache
    }

    fn save(&mut self, path: PathBuf, cx: &App) {
        // Serialize writes across windows, off the UI thread. The application
        // owns the last task even if the originating pane is closed.
        let ids: HashMap<_, _> = self
            .entries
            .iter()
            .map(|(&key, icon)| (key, icon.id))
            .collect();
        let previous = self.writer.take();
        self.writer = Some(cx.background_executor().spawn(async move {
            if let Some(task) = previous {
                task.await;
            }
            if serde_json::to_vec(&ids)
                .map_err(std::io::Error::other)
                .and_then(|bytes| oxideterm_atomic_file::durable_write(&path, &bytes))
                .is_err()
            {
                tracing::warn!("Could not persist local SSH icon cache");
            }
        }));
    }
}

pub struct SessionIcons {
    cache: Rc<RefCell<DetectedIcons>>,
    path: PathBuf,
}

impl SessionIcons {
    pub(super) fn bind(
        store: &ConnectionStore,
        manager: &Entity<SessionManagerState>,
        cx: &mut App,
    ) -> Self {
        let path = store.path().with_extension("detected-icons.json");
        let cache = cx
            .default_global::<IconStores>()
            .0
            .entry(path.clone())
            .or_insert_with(|| Rc::new(RefCell::new(DetectedIcons::load(&path, store))))
            .clone();
        let mut state = cache.borrow_mut();
        state.catalogs.retain(|manager| manager.upgrade().is_some());
        state.catalogs.push(manager.downgrade());
        drop(state);
        Self { cache, path }
    }

    pub fn remember(&self, saved: &SavedConnection, system: &str, cx: &mut App) {
        let SessionIcon::Distro(icon) = resolved_session_icon(None, Some(system)) else {
            return;
        };
        let mut cache = self.cache.borrow_mut();
        let key = saved_key(saved);
        if cache.entries.get(&key) == Some(&icon) {
            return;
        }
        cache.entries.insert(key, icon);
        cache.revision += 1;
        cache.save(self.path.clone(), cx);
        cache.catalogs.retain(|weak| {
            let Some(manager) = weak.upgrade() else {
                return false;
            };
            cx.notify(manager.entity_id());
            true
        });
    }

    pub(crate) fn revision(&self) -> u64 {
        self.cache.borrow().revision
    }

    pub fn resolve(&self, saved: Option<&SavedConnection>, system: Option<&str>) -> SessionIcon {
        let manual = saved
            .and_then(|c| c.icon.as_deref())
            .filter(|id| !id.trim().is_empty());
        let live = resolved_session_icon(manual, system);
        if manual.is_some() || matches!(live, SessionIcon::Distro(_)) {
            return live;
        }
        saved
            .and_then(|connection| {
                self.cache
                    .borrow()
                    .entries
                    .get(&saved_key(connection))
                    .copied()
            })
            .map(SessionIcon::Distro)
            .unwrap_or(live)
    }

    /// Only the catalog's display DTO is decorated; the editor and exports
    /// continue to see an empty manual icon in automatic mode.
    pub fn apply_catalog_icon(&self, row: &mut ConnectionInfo) {
        if row.icon.as_deref().is_some_and(|id| !id.trim().is_empty()) {
            return;
        }
        let key = endpoint_key(&row.id, &row.host, row.port, &row.username);
        if let Some(icon) = self.cache.borrow().entries.get(&key) {
            row.icon = Some(icon.id.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};
    use oxideterm_connections::ConnectionStoreData;

    #[gpui::test]
    fn detected_icon_survives_restart_without_overriding_or_retargeting_saved_icons(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"lab", "name":"Lab", "host":"lab.example", "username":"operator",
            "auth":{"type":"agent"}, "created_at":"2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let source = serde_json::to_vec(&ConnectionStoreData {
            connections: vec![connection],
            ..Default::default()
        })
        .unwrap();
        std::fs::write(&path, &source).unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let saved = store.get("lab").unwrap();
        let manager = cx.new(SessionManagerState::new);
        cx.update(|cx| {
            let icons = SessionIcons::bind(&store, &manager, cx);
            icons.remember(saved, "Ubuntu 24.04 LTS", cx);
            icons.remember(saved, "unknown", cx);
            let mut row = ConnectionInfo::from(saved);
            icons.apply_catalog_icon(&mut row);
            assert_eq!(row.icon.as_deref(), Some("ubuntu"));
        });
        cx.run_until_parked();
        assert_eq!(std::fs::read(&path).unwrap(), source);
        cx.update(|cx| {
            cx.global_mut::<IconStores>().0.clear();
            let icons = SessionIcons::bind(&store, &manager, cx);
            let mut row = ConnectionInfo::from(saved);
            icons.apply_catalog_icon(&mut row);
            assert_eq!(row.icon.as_deref(), Some("ubuntu"));
            let mut manual = saved.clone();
            manual.icon = Some("terminal".into());
            let mut row = ConnectionInfo::from(&manual);
            icons.apply_catalog_icon(&mut row);
            assert_eq!(row.icon.as_deref(), Some("terminal"));
            assert_eq!(
                icons.resolve(Some(&manual), Some("Ubuntu")),
                SessionIcon::Lucide(oxideterm_gpui_ui::icons::LucideIcon::Terminal)
            );
            let mut moved = ConnectionInfo::from(saved);
            moved.port = 2222;
            icons.apply_catalog_icon(&mut moved);
            assert_eq!(moved.icon, None);
        });
    }
}
