use super::*;
use oxideterm_connection_monitor::container as model;
use std::rc::{Rc, Weak};

#[derive(Default)]
pub(super) enum Inventory {
    #[default]
    Empty,
    Manual(Arc<model::ContainerSnapshot>),
    Sample(Arc<model::ContainerSamplingSnapshot>, usize),
    #[cfg(not(target_family = "wasm"))]
    Monitor(Arc<oxideterm_ssh::DockerMonitorSample>),
}
impl Inventory {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::Manual(a), Self::Manual(b)) => Arc::ptr_eq(a, b),
            (Self::Sample(a, i), Self::Sample(b, j)) => i == j && Arc::ptr_eq(a, b),
            #[cfg(not(target_family = "wasm"))]
            (Self::Monitor(a), Self::Monitor(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    fn containers(&self) -> &[Container] {
        match self {
            Self::Empty => &[],
            Self::Manual(m) => &m.containers,
            Self::Sample(s, i) => &s.engines[*i].containers,
            #[cfg(not(target_family = "wasm"))]
            Self::Monitor(m) => &m.containers,
        }
    }
    fn stats<'a>(&'a self, stats: Option<&'a [ContainerStat]>) -> &'a [ContainerStat] {
        #[cfg(not(target_family = "wasm"))]
        if let Self::Monitor(m) = self {
            return &m.stats;
        }
        stats.unwrap_or_default()
    }
    fn len(&self, tab: HostContainerTab) -> usize {
        if let Self::Manual(m) = self {
            match tab {
                HostContainerTab::Images => return m.images.len(),
                HostContainerTab::Volumes => return m.volumes.len(),
                HostContainerTab::Networks => return m.networks.len(),
                HostContainerTab::Pods => return m.pods.len(),
                _ => {}
            }
        }
        self.containers().len()
    }
    fn row(&self, tab: HostContainerTab, (i, stat): (usize, Option<usize>)) -> ContainerRow<'_> {
        if let Self::Manual(m) = self {
            match tab {
                HostContainerTab::Images => return ContainerRow::Image(&m.images[i]),
                HostContainerTab::Volumes => return ContainerRow::Volume(&m.volumes[i]),
                HostContainerTab::Networks => return ContainerRow::Network(&m.networks[i]),
                HostContainerTab::Pods => return ContainerRow::Pod(&m.pods[i]),
                _ => {}
            }
        }
        ContainerRow::Container(&self.containers()[i], stat)
    }
}

impl ContainerRow<'_> {
    fn search_key(&self) -> String {
        match self {
            Self::Container(c, _) => [c.id.as_str(), &c.name, &c.image, &c.state, &c.status]
                .join("\0")
                .to_lowercase(),
            Self::Image(i) => [i.repository.as_str(), &i.tag, &i.id]
                .join("\0")
                .to_lowercase(),
            Self::Pod(p) => [p.id.as_str(), &p.name, &p.status]
                .join("\0")
                .to_lowercase(),
            Self::Network(n) => n.name.to_lowercase(),
            Self::Volume(v) => v.name.to_lowercase(),
        }
    }
    fn expandable_id(&self) -> Option<String> {
        match self {
            Self::Container(c, _) => Some(c.id.clone()),
            Self::Image(i) => Some(image_row_identity(i)),
            Self::Pod(p) => Some(p.id.clone()),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Rows {
    source: Rc<Inventory>,
    tab: HostContainerTab,
    indices: Vec<(usize, Option<usize>)>,
    positions: HashMap<String, usize>,
}
impl Rows {
    pub(super) fn len(&self) -> usize {
        self.indices.len()
    }
    pub(super) fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
    pub(super) fn get(&self, i: usize) -> Option<ContainerRow<'_>> {
        self.indices
            .get(i)
            .map(|&index| self.source.row(self.tab, index))
    }
    fn iter(&self) -> impl Iterator<Item = ContainerRow<'_>> {
        self.indices
            .iter()
            .map(|&index| self.source.row(self.tab, index))
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    pub(super) instances: Arc<[ContainerInstance]>,
    pub(super) by_id: HashMap<String, usize>,
    pub(super) sampling: std::sync::Weak<model::ContainerSamplingSnapshot>,
    pub(super) stopped: Vec<model::ContainerEngine>,
    rows: Rc<Rows>,
    stats: Option<Arc<[ContainerStat]>>,
    stats_index: StatIndex,
    base: Vec<(usize, Option<usize>)>,
    keys: Vec<String>,
    query: String,
    sort: Option<ContainerSort>,
    images: Option<model::ImageSort>,
    descending: bool,
    layout: Weak<Rows>,
    identity: String,
    selected: Option<usize>,
}
impl Cache {
    pub(super) fn selected(&self, selected: Option<&str>) -> Option<&ContainerInstance> {
        match selected {
            Some(id) => self.instances.get(*self.by_id.get(id)?),
            None => model::preferred_instance(&self.instances),
        }
    }
    pub(super) fn visible(
        &mut self,
        source: Inventory,
        tab: HostContainerTab,
        query: &str,
        state: &HostContainerState,
    ) -> Rc<Rows> {
        let source_changed = tab != self.rows.tab || !self.rows.source.same(&source);
        let stats = (tab == HostContainerTab::Containers)
            .then_some(&state.stats)
            .and_then(Option::as_ref);
        let stats_changed = match (stats, &self.stats) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        let query = query.trim();
        if !source_changed
            && !stats_changed
            && self.sort == state.container_sort
            && self.images == state.image_sort
            && self.descending == state.image_sort_descending
            && self.query == query
        {
            return self.rows.clone();
        }
        if source_changed {
            self.keys.clear();
        }
        self.stats = stats.cloned();
        let samples = source.stats(self.stats.as_deref());
        if stats_changed || (source_changed && stats.is_none()) {
            self.stats_index = index_stats(samples);
        }
        if source_changed || stats_changed {
            self.base = if tab == HostContainerTab::Containers {
                matched_containers(source.containers(), samples, &self.stats_index)
            } else {
                (0..source.len(tab)).map(|i| (i, None)).collect()
            };
        }
        self.sort = state.container_sort;
        self.images = state.image_sort;
        self.descending = state.image_sort_descending;
        self.query = query.to_owned();
        let query = query.to_lowercase();
        if !query.is_empty() && self.keys.is_empty() {
            self.keys = self
                .base
                .iter()
                .map(|&index| source.row(tab, index).search_key())
                .collect();
        }
        let mut indices: Vec<_> = self
            .base
            .iter()
            .copied()
            .filter(|(i, _)| query.is_empty() || self.keys[*i].contains(&query))
            .collect();
        if tab == HostContainerTab::Containers
            && let Some(sort) = self.sort
        {
            sort_containers(&mut indices, sort, samples);
        } else if tab == HostContainerTab::Images
            && let Some(sort) = self.images
            && let Inventory::Manual(m) = &source
        {
            indices.sort_by(|a, b| {
                model::compare_images(&m.images[a.0], &m.images[b.0], sort, self.descending)
            });
        }
        let positions = indices
            .iter()
            .enumerate()
            .filter_map(|(i, &idx)| Some((source.row(tab, idx).expandable_id()?, i)))
            .collect();
        self.rows = Rc::new(Rows {
            source: Rc::new(source),
            tab,
            indices,
            positions,
        });
        self.rows.clone()
    }
    pub(super) fn sync(&mut self, state: &HostContainerState, identity: String, rows: &Rc<Rows>) {
        let changed = self.identity != identity
            || !self.layout.ptr_eq(&Rc::downgrade(rows))
            || state.list_state.item_count() != rows.len();
        if changed {
            sync_container_list_state(
                &state.list_state,
                &mut state.list_cache.borrow_mut(),
                &identity,
                rows.iter(),
            );
            self.layout = Rc::downgrade(rows);
            self.identity = identity;
        }
        let selected = state
            .selected_row
            .as_ref()
            .and_then(|id| rows.positions.get(id).copied());
        if self.selected != selected || changed {
            for i in [self.selected, selected]
                .into_iter()
                .flatten()
                .filter(|&i| i < rows.len())
            {
                state.list_state.remeasure_items(i..i + 1);
            }
            self.selected = selected;
        }
    }
}
