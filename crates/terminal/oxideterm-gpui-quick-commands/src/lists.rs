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
    pub(crate) highlight_hint: Option<usize>,
    category_index: OnceCell<HashMap<String, usize>>,
    trigger_width: Option<([u32; 4], f32)>,
    counts: Option<Arc<HashMap<String, usize>>>,
    available: Option<Available>,
    managed: Option<(String, Rows)>,
    filtered: Option<Filtered>,
    signatures: Vec<OnceCell<u64>>,
    search: Vec<OnceCell<[Zeroizing<String>; 3]>>,
}

impl CommandLists {
    fn category_position(&self, data: &QuickCommandsSnapshot, id: &str) -> Option<usize> {
        self.category_index
            .get_or_init(|| {
                let mut positions = HashMap::with_capacity(data.categories.len());
                for (i, category) in data.categories.iter().enumerate() {
                    positions.entry(category.id.clone()).or_insert(i);
                }
                positions
            })
            .get(id)
            .copied()
    }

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
                    let group = if let Some(group) = groups.get_mut(&command.category) {
                        group
                    } else {
                        groups.entry(command.category.clone()).or_default()
                    };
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

impl QuickCommandsState {
    pub fn category_counts(&self) -> Arc<HashMap<String, usize>> {
        self.lists.borrow_mut().counts(&self.data)
    }

    pub(crate) fn category_name(&self, id: &str) -> Option<&str> {
        let i = self.lists.borrow().category_position(&self.data, id)?;
        Some(&self.categories[i].name)
    }

    pub(crate) fn launcher_category_width(&self, tokens: &oxideterm_theme::ThemeTokens) -> f32 {
        // These are the metrics consumed by estimate_select_trigger_width.
        let key = [
            tokens.metrics.ui_control_padding_x,
            tokens.spacing.two,
            tokens.metrics.ui_select_check_size,
            tokens.metrics.ui_text_sm,
        ]
        .map(f32::to_bits);
        let mut lists = self.lists.borrow_mut();
        if let Some((previous, width)) = lists.trigger_width
            && previous == key
        {
            return width;
        }
        let counts = lists.counts(&self.data);
        let labels = self
            .categories
            .iter()
            .map(|category| {
                let count = counts.get(&category.id).copied().unwrap_or_default();
                format!("{} ({count})", category.name)
            })
            .collect::<Vec<_>>();
        let width = oxideterm_gpui_ui::select::estimate_select_trigger_width(
            tokens,
            116.0,
            210.0,
            labels.iter().map(String::as_str),
        );
        lists.trigger_width = Some((key, width));
        width
    }
}

impl TerminalQuickCommandsState {
    pub(crate) fn quick_bar_snapshot(
        &self,
        target: Option<&QuickCommandTargetContext>,
        category: Option<&str>,
    ) -> (&[QuickCommandCategory], Rows, Arc<Groups>) {
        let mut lists = self.store.lists.borrow_mut();
        let category =
            category.filter(|id| lists.category_position(&self.store.data, id).is_some());
        let available = lists.available(&self.store.data, target);
        let rows = match category {
            Some(id) => available.groups.get(id).cloned().unwrap_or_default(),
            None => available.ordered.clone(),
        };
        (&self.store.categories, rows, available.groups.clone())
    }

    pub(crate) fn visible_rows(&self, target: Option<&QuickCommandTargetContext>) -> Rows {
        let store = &self.store;
        let mut lists = store.lists.borrow_mut();
        let category = &store.active_category;
        // Revalidate target eligibility before accepting a cached launcher result.
        if !self.manager_open {
            lists.available(&store.data, target);
        }
        if let Some(list) = &lists.filtered
            && list.managing == self.manager_open
            && list.category == *category
            && list.query.as_str() == store.query
        {
            return list.rows.clone();
        }
        let query = Zeroizing::new(store.query.trim().to_lowercase());
        let rows = if query.is_empty() {
            if !self.manager_open {
                lists
                    .available
                    .as_ref()
                    .expect("launcher availability")
                    .groups
                    .get(category)
                    .cloned()
                    .unwrap_or_default()
            } else if let Some((id, rows)) = &lists.managed
                && id == category
            {
                rows.clone()
            } else {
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
            }
        } else {
            lists
                .search
                .resize_with(store.commands.len(), OnceCell::new);
            // Active-category matches stay first while still surfacing commands from other folders.
            let mut active_matches = Vec::new();
            let mut other_matches = Vec::new();
            let lists = &*lists;
            let mut visit = |index: usize| {
                let row = &store.commands[index];
                let fields = lists.search[index].get_or_init(|| {
                    [
                        row.name.as_str(),
                        row.command.as_str(),
                        row.description.as_deref().unwrap_or_default(),
                    ]
                    .map(|field| Zeroizing::new(field.to_lowercase()))
                });
                if fields.iter().any(|text| text.contains(query.as_str())) {
                    let matches = if row.category == *category {
                        &mut active_matches
                    } else {
                        &mut other_matches
                    };
                    matches.push(CommandRow {
                        source: store.data.clone(),
                        index,
                    });
                }
            };
            if self.manager_open {
                (0..store.commands.len()).for_each(visit);
            } else {
                for row in lists
                    .available
                    .as_ref()
                    .expect("launcher availability")
                    .ordered
                    .iter()
                {
                    visit(row.index);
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
        lists.highlight_hint = None;
        lists.filtered = Some(Filtered {
            managing: self.manager_open,
            category: category.clone(),
            query: Zeroizing::new(store.query.clone()),
            rows: rows.clone(),
        });
        rows
    }
}
