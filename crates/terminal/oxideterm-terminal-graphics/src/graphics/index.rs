type PlacementKey = (TerminalImageId, u32);

#[derive(Default)]
struct KittyPlacements {
    rows: Vec<TerminalImagePlacement>,
    latest: HashMap<PlacementKey, usize>,
    prototypes: HashMap<PlacementKey, usize>,
    counts: HashMap<TerminalImageId, usize>,
    relatives: Vec<usize>,
    changed: std::collections::HashSet<TerminalImageId>,
    virtual_changed: bool,
    removed: bool,
    parent_replaced: bool,
}

impl std::ops::Deref for KittyPlacements {
    type Target = [TerminalImagePlacement];
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}
impl KittyPlacements {
    fn push(&mut self, p: TerminalImagePlacement) {
        // A distinct key cannot change the origin of an existing child.
        let key = (p.id, p.kitty.as_ref().unwrap().id);
        self.parent_replaced |= self.latest.contains_key(&key);
        self.changed.insert(p.id);
        self.virtual_changed |= p.kitty.as_ref().is_some_and(|k| k.virtual_placement);
        self.rows.push(p);
        self.index(self.rows.len() - 1);
    }
    fn index(&mut self, i: usize) {
        let p = &self.rows[i];
        let k = p.kitty.as_ref().unwrap();
        self.latest.insert((p.id, k.id), i);
        *self.counts.entry(p.id).or_default() += 1;
        if k.virtual_placement {
            self.prototypes.insert((p.id, k.id), i);
            self.prototypes.insert((p.id, 0), i);
        }
        if k.parent.is_some() {
            self.relatives.push(i);
        }
    }
    fn clear(&mut self) {
        *self = Self::default();
    }
    fn retain(&mut self, mut keep: impl FnMut(&TerminalImagePlacement) -> bool) {
        self.retain_mut(|p| keep(p));
    }
    fn retain_mut(&mut self, mut keep: impl FnMut(&mut TerminalImagePlacement) -> bool) {
        let old = self.rows.len();
        self.rows.retain_mut(|p| {
            let keep = keep(p);
            if !keep {
                self.changed.insert(p.id);
                self.virtual_changed |= p.kitty.as_ref().is_some_and(|k| k.virtual_placement);
            }
            keep
        });
        if old == self.rows.len() {
            return;
        }
        self.removed = true;
        self.latest.clear();
        self.prototypes.clear();
        self.counts.clear();
        self.relatives.clear();
        for i in 0..self.rows.len() {
            self.index(i);
        }
    }
}

// A virtual parent's top and left edges can belong to different runs.
// Index both so editing one row never rescans the remaining scrollback.
#[derive(Default)]
struct RenderedPlaceholders {
    runs: HashMap<u64, TerminalImagePlacement>,
    lines: std::collections::BTreeSet<(u64, u32, usize, i32, u64)>,
    columns: std::collections::BTreeSet<(u64, u32, usize, usize, u64)>,
}

impl RenderedPlaceholders {
    fn origin(&self, image: TerminalImageId, id: u32, page: usize) -> Option<(i32, i64)> {
        let &(key, placement, sheet, line, _) = self
            .lines
            .range((image.0, id, page, i32::MIN, 0)..)
            .next()?;
        if (key, placement, sheet) != (image.0, id, page) {
            return None;
        }
        let col = self.columns.range((key, id, page, 0, 0)..).next()?.3;
        Some((line, col as i64))
    }

    fn insert(&mut self, serial: u64, p: TerminalImagePlacement) {
        self.remove(serial);
        let k = p.kitty.as_ref().unwrap();
        self.lines.insert((p.id.0, k.id, k.page, p.line, serial));
        self.columns.insert((p.id.0, k.id, k.page, p.col, serial));
        self.runs.insert(serial, p);
    }

    fn remove(&mut self, serial: u64) -> bool {
        let Some(p) = self.runs.remove(&serial) else {
            return false;
        };
        let k = p.kitty.as_ref().unwrap();
        self.lines.remove(&(p.id.0, k.id, k.page, p.line, serial));
        self.columns.remove(&(p.id.0, k.id, k.page, p.col, serial));
        true
    }

    fn forget_image(&mut self, image: TerminalImageId) {
        let range =
            (image.0, 0, 0, i32::MIN, 0)..=(image.0, u32::MAX, usize::MAX, i32::MAX, u64::MAX);
        while let Some(&(_, _, _, _, serial)) = self.lines.range(range.clone()).next() {
            self.remove(serial);
        }
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Default)]
struct ImageOrder {
    by_id: HashMap<TerminalImageId, (u64, usize, usize)>,
    unplaced: std::collections::BTreeMap<u64, TerminalImageId>,
    oldest: std::collections::BTreeMap<u64, TerminalImageId>,
    serial: u64,
}
impl ImageOrder {
    fn clear(&mut self) {
        *self = Self::default();
    }
    fn len(&self) -> usize {
        self.by_id.len()
    }
    fn remove(&mut self, id: TerminalImageId) -> usize {
        let Some((order, size, _)) = self.by_id.remove(&id) else {
            return 0;
        };
        self.unplaced.remove(&order);
        self.oldest.remove(&order);
        size
    }
    fn update(&mut self, id: TerminalImageId, size: usize, pixels: usize, renew: bool) -> usize {
        if !renew && let Some((_, old, previous_pixels)) = self.by_id.get_mut(&id) {
            *previous_pixels = pixels;
            return std::mem::replace(old, size);
        }
        let old = self.remove(id);
        self.serial += 1;
        self.oldest.insert(self.serial, id);
        self.by_id.insert(id, (self.serial, size, pixels));
        old
    }
}
