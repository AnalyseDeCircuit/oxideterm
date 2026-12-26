//! Search data belongs to a single window, not to the renderer or the settings store.
use super::model::*;
use oxideterm_workspace::{CommandPaletteMode as Mode, PaletteSearchQuery, PaletteSearchText};
use std::{cell::OnceCell, collections::BTreeMap, ops::Deref, rc::Rc};

const LIMIT: usize = 80;
// Declaration order is also the stable tie breaker for equal scores.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Commands,
    Quick,
    Sessions,
    Saved,
    Aliases,
    Discovery,
    Plugins,
    Help,
}
impl Source {
    pub fn includes(self, mode: Mode) -> bool {
        mode == Mode::All
            || mode
                == match self {
                    Self::Commands | Self::Plugins | Self::Help => Mode::Commands,
                    Self::Quick => Mode::QuickCommands,
                    Self::Sessions => Mode::Sessions,
                    _ => Mode::Connections,
                }
    }
}

pub struct PaletteResults<A> {
    items: Vec<RankedItem<A>>,
    pub(super) rows: Vec<CommandPaletteVirtualRow>,
    pub(super) details: Vec<Vec<usize>>,
}
impl<A> Deref for PaletteResults<A> {
    type Target = [RankedItem<A>];
    fn deref(&self) -> &Self::Target {
        &self.items
    }
}
impl<A> PaletteResults<A> {
    pub fn new(items: Vec<RankedItem<A>>, query: &str) -> Rc<Self> {
        let search = PaletteSearchQuery::new(query);
        Self::from_search(items, &search)
    }
    fn from_search(items: Vec<RankedItem<A>>, search: &PaletteSearchQuery) -> Rc<Self> {
        let rows = command_palette_virtual_rows(&items);
        let details = items
            .iter()
            .map(|row| {
                row.item
                    .detail
                    .as_deref()
                    .map(|s| search.detail_highlights(s))
                    .unwrap_or_default()
            })
            .collect();
        Rc::new(Self {
            items,
            rows,
            details,
        })
    }
}

struct Group<A> {
    revision: u64,
    items: Vec<PaletteItem<A>>,
    index: OnceCell<Vec<PaletteSearchText>>,
    searchable: bool,
}
pub struct PaletteDirectory<A> {
    groups: BTreeMap<Source, Group<A>>,
    results: Option<Rc<PaletteResults<A>>>,
    query_revision: u64,
    recent: Vec<String>,
}
impl<A> Default for PaletteDirectory<A> {
    fn default() -> Self {
        Self {
            groups: BTreeMap::new(),
            results: None,
            query_revision: 0,
            recent: Vec::new(),
        }
    }
}
impl<A: Clone> PaletteDirectory<A> {
    pub fn end_session(&mut self) {
        self.results = None;
        // Do not retain command bodies or targets from a quick-connect query.
        self.groups.remove(&Source::Quick);
    }

    pub fn update(
        &mut self,
        source: Source,
        revision: u64,
        need_search: bool,
        build: impl FnOnce() -> Vec<PaletteItem<A>>,
    ) {
        if self
            .groups
            .get(&source)
            .is_some_and(|g| g.revision == revision && (!need_search || g.searchable))
        {
            return;
        }
        self.groups.insert(
            source,
            Group {
                revision,
                items: build(),
                index: OnceCell::new(),
                searchable: need_search,
            },
        );
        self.results = None;
    }

    pub fn rank(
        &mut self,
        mode: Mode,
        query: &str,
        revision: u64,
        mru: &[String],
        quick_connect: impl FnOnce() -> Option<PaletteItem<A>>,
    ) -> Rc<PaletteResults<A>> {
        let recent = if mode == Mode::All && query.is_empty() {
            &mru[..mru.len().min(5)]
        } else {
            &[]
        };
        if let Some(results) = &self.results
            && self.query_revision == revision
            && self.recent == recent
        {
            return results.clone();
        }
        self.query_revision = revision;
        self.recent.clear();
        self.recent.extend_from_slice(recent);
        let groups = self
            .groups
            .iter()
            .filter(|(source, _)| source.includes(mode))
            .map(|(_, g)| g);
        let search = PaletteSearchQuery::new(query);
        let mut ranked = Vec::new();
        if query.is_empty() {
            let mut hits = [None; 5];
            if !recent.is_empty() {
                for item in groups.clone().flat_map(|g| &g.items) {
                    if let Some(i) = recent.iter().position(|id| id == &item.id) {
                        hits[i] = Some(item);
                    }
                }
            }
            for item in hits.into_iter().flatten() {
                let mut item = item.clone();
                item.section = PaletteSection::Recent;
                ranked.push(RankedItem {
                    item,
                    score: 1.,
                    highlights: vec![],
                });
            }
            let room = LIMIT - ranked.len();
            ranked.extend(
                groups
                    .flat_map(|g| &g.items)
                    .filter(|item| !recent.contains(&item.id))
                    .take(room)
                    .map(|item| RankedItem {
                        item: item.clone(),
                        score: 1.,
                        highlights: vec![],
                    }),
            );
        } else {
            let quick = (mode == Mode::All).then(quick_connect).flatten();
            let mut matches = Vec::new();
            if let Some(item) = &quick {
                matches.push((item, 4.0_f32, Vec::new(), 0));
            }
            for group in groups {
                let index = group.index.get_or_init(|| {
                    group
                        .items
                        .iter()
                        .map(|item| PaletteSearchText::new(&item.label, &item.value))
                        .collect()
                });
                for (item, text) in group.items.iter().zip(index) {
                    if let Some(m) = search.matches(text) {
                        matches.push((item, m.score, m.highlights, matches.len()));
                    }
                }
            }
            // Partitioning is unstable: original order must be an explicit tie breaker.
            let order = |a: &(&PaletteItem<A>, f32, Vec<usize>, usize),
                         b: &(&PaletteItem<A>, f32, Vec<usize>, usize)| {
                compare_rank(a.1, a.0.section, b.1, b.0.section).then_with(|| a.3.cmp(&b.3))
            };
            if matches.len() > LIMIT {
                matches.select_nth_unstable_by(LIMIT, order);
                matches.truncate(LIMIT);
            }
            matches.sort_unstable_by(order);
            ranked.extend(
                matches
                    .into_iter()
                    .map(|(item, score, highlights, _)| RankedItem {
                        item: item.clone(),
                        score,
                        highlights,
                    }),
            );
        }
        let result = PaletteResults::from_search(ranked, &search);
        self.results = Some(result.clone());
        result
    }
}
