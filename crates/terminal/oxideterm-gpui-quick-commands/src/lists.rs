use crate::state::*;
use oxideterm_quick_commands::{QuickCommandMatcher, QuickCommandTargetContext};
use std::{cell::OnceCell, collections::HashMap, sync::Arc};
use zeroize::Zeroizing;

// Callbacks retain the exact immutable record displayed, not a mutable list position.
#[derive(Clone)]
pub(crate) struct CommandRow {
    source: Arc<QuickCommandsSnapshot>,
    index: usize,
}

impl std::ops::Deref for CommandRow {
    type Target = QuickCommand;
    fn deref(&self) -> &Self::Target {
        &self.source.commands[self.index]
    }
}

type Rows = Arc<Vec<CommandRow>>;
type Groups = HashMap<String, Rows>;

// Never keep the terminal selection, working directory or input parameter values.
#[derive(Clone, PartialEq, Eq)]
struct Identity {
    protocol: Option<QuickCommandTargetProtocol>,
    label: Zeroizing<String>,
    host: Option<Zeroizing<String>>,
    username: Option<Zeroizing<String>>,
    connection: Option<Zeroizing<String>>,
}

impl Identity {
    fn matches(&self, target: &QuickCommandTargetContext) -> bool {
        self.protocol == target.protocol
            && self.label.as_str() == target.label
            && self.host == target.values.host
            && self.username == target.values.username
            && self.connection == target.values.connection
    }
}

#[derive(Clone)]
struct Available {
    target: Option<Identity>,
    groups: Arc<Groups>,
    ordered: Rows,
}

#[derive(Clone)]
struct Filtered {
    managing: bool,
    category: String,
    query: Zeroizing<String>,
    rows: Rows,
}

#[derive(Clone, Default)]
pub(crate) struct CommandLists {
    pub(crate) palette: OnceCell<std::collections::hash_map::DefaultHasher>,
    counts: Option<Arc<HashMap<String, usize>>>,
    available: Option<Available>,
    managed: Option<(String, Rows)>,
    filtered: Option<Filtered>,
    signatures: Vec<OnceCell<u64>>,
    search: Vec<OnceCell<[Zeroizing<String>; 3]>>,
}

impl CommandLists {
    pub fn counts(&mut self, data: &QuickCommandsSnapshot) -> Arc<HashMap<String, usize>> {
        self.counts
            .get_or_insert_with(|| {
                let mut counts = HashMap::new();
                for command in &data.commands {
                    if let Some(count) = counts.get_mut(&command.category) {
                        *count += 1;
                    } else {
                        counts.insert(command.category.clone(), 1);
                    }
                }
                Arc::new(counts)
            })
            .clone()
    }

    fn available(
        &mut self,
        data: &Arc<QuickCommandsSnapshot>,
        target: Option<&QuickCommandTargetContext>,
    ) -> &Available {
        let hit = self
            .available
            .as_ref()
            .is_some_and(|cached| match (&cached.target, target) {
                (None, None) => true,
                (Some(id), Some(target)) => id.matches(target),
                _ => false,
            });
        if !hit {
            let matcher = QuickCommandMatcher::new(target);
            let mut groups = Groups::new();
            let mut ordered = Vec::new();
            for (index, command) in data.commands.iter().enumerate() {
                if matcher.allows(command) {
                    let row = CommandRow {
                        source: data.clone(),
                        index,
                    };
                    let group = groups.entry(command.category.clone()).or_default();
                    Arc::make_mut(group).push(row.clone());
                    ordered.push(row);
                }
            }
            self.available = Some(Available {
                target: target.map(|t| Identity {
                    protocol: t.protocol,
                    label: Zeroizing::new(t.label.clone()),
                    host: t.values.host.clone(),
                    username: t.values.username.clone(),
                    connection: t.values.connection.clone(),
                }),
                groups: Arc::new(groups),
                ordered: Arc::new(ordered),
            });
            if self.filtered.as_ref().is_some_and(|list| !list.managing) {
                self.filtered = None;
            }
        }
        self.available.as_ref().expect("availability initialized")
    }
}

impl TerminalQuickCommandsState {
    pub(crate) fn quick_bar_snapshot(
        &self,
        target: Option<&QuickCommandTargetContext>,
        category: Option<&str>,
    ) -> (&[QuickCommandCategory], Rows, Arc<Groups>) {
        let mut lists = self.store.lists.borrow_mut();
        let available = lists.available(&self.store.data, target);
        let rows = match category.filter(|id| self.store.categories.iter().any(|c| c.id == *id)) {
            Some(id) => available.groups.get(id).cloned().unwrap_or_default(),
            None => available.ordered.clone(),
        };
        (&self.store.categories, rows, available.groups.clone())
    }

    pub(crate) fn visible_rows(&self, target: Option<&QuickCommandTargetContext>) -> Rows {
        let store = &self.store;
        let mut lists = store.lists.borrow_mut();
        let category = &store.active_category;
        let query = Zeroizing::new(store.query.trim().to_lowercase());
        let (available_category, available_all) = if self.manager_open {
            (None, None)
        } else {
            let available = lists.available(&store.data, target);
            (
                Some(
                    available
                        .groups
                        .get(category)
                        .cloned()
                        .unwrap_or_default(),
                ),
                Some(available.ordered.clone()),
            )
        };
        if let Some(list) = &lists.filtered
            && list.managing == self.manager_open
            && list.category == *category
            && list.query.as_str() == store.query
        {
            return list.rows.clone();
        }
        let rows = if query.is_empty() {
            available_category.unwrap_or_else(|| {
                if let Some((id, rows)) = &lists.managed
                    && id == category
                {
                    return rows.clone();
                }
                let rows: Rows = Arc::new(
                    store
                        .commands
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.category == *category)
                        .map(|(index, _)| CommandRow {
                            source: store.data.clone(),
                            index,
                        })
                        .collect(),
                );
                lists.managed = Some((category.clone(), rows.clone()));
                rows
            })
        } else {
            lists
                .search
                .resize_with(store.commands.len(), OnceCell::new);
            let search_pool: Rows = available_all.unwrap_or_else(|| {
                Arc::new(
                    (0..store.commands.len())
                        .map(|index| CommandRow {
                            source: store.data.clone(),
                            index,
                        })
                        .collect(),
                )
            });
            // Active-category matches stay first while still surfacing commands from other folders.
            let mut active_matches = Vec::new();
            let mut other_matches = Vec::new();
            for row in search_pool.iter() {
                let fields = lists.search[row.index].get_or_init(|| {
                    [
                        row.name.as_str(),
                        row.command.as_str(),
                        row.description.as_deref().unwrap_or_default(),
                    ]
                    .map(|field| Zeroizing::new(field.to_lowercase()))
                });
                if fields.iter().any(|text| text.contains(query.as_str())) {
                    if row.category == *category {
                        active_matches.push(row.clone());
                    } else {
                        other_matches.push(row.clone());
                    }
                }
            }
            active_matches.extend(other_matches);
            Arc::new(active_matches)
        };
        lists
            .signatures
            .resize_with(store.commands.len(), OnceCell::new);
        let signatures = rows
            .iter()
            .map(|row| {
                *lists.signatures[row.index].get_or_init(|| quick_command_row_signature(row))
            })
            .collect::<Vec<_>>();
        self.sync_rows(&signatures);
        lists.filtered = Some(Filtered {
            managing: self.manager_open,
            category: category.clone(),
            query: Zeroizing::new(store.query.clone()),
            rows: rows.clone(),
        });
        rows
    }
}
