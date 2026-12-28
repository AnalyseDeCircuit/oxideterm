// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only
//! Ordered grid changes and sparse anchors for terminal graphics consumers.

use crate::grid::{Dimensions, Grid};
use crate::index::{Line, Point};
use crate::screen::cell::Cell;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use crate::attributes::{Color, NamedColor};

mod placeholder;
pub use placeholder::PlaceholderRun;

pub const SIXEL_MAX_COLORS: usize = 256;
pub const SIXEL_MAX_DIMENSION: u32 = 1_000_000;

#[derive(Clone, Debug)]
pub enum GraphicsGridChange {
    Geometry { cols: usize, rows: usize, cells: (u16, u16) },
    Page { alternate: bool, page: usize },
    TrimPages { last: usize },
    ScrollRect { alternate: bool, top: i32, bottom: i32, left: usize, right: usize, delta: i32 },
    Erase { alternate: bool, top: i32, bottom: i32, left: usize, right: usize },
    ShiftColumns { alternate: bool, line: i32, start: usize, end: usize, delta: i32 },
    SixelPaletteReset,
    Scroll {
        alternate: bool,
        start: i32,
        end: i32,
        delta: i32,
        topmost: i32,
        history: bool,
    },
    Screen {
        alternate: bool,
        clear_alternate: bool,
    },
    Clear {
        alternate: bool,
        history: bool,
    },
    Reset,
    TrimHistory {
        topmost: i32,
    },
    Reflow {
        alternate: bool,
        anchors: Vec<(u64, Point)>,
        columns: usize,
    },
    Placeholders {
        alternate: bool,
        line: i32,
        runs: Vec<PlaceholderRun>,
    },
    DropImages {
        alternate: bool,
    },
}

#[derive(Default)]
struct State {
    changes: Vec<GraphicsGridChange>,
    anchors: HashMap<(bool, u64), (usize, Point, usize, i32)>,
    pages: [usize; 2],
    dirty_rows: HashSet<(bool, i32)>,
    // Only live rows are writable. History moves with the scroll transform;
    // the newest retained row suffices to know when the last one expires.
    placeholder_rows: [Vec<i32>; 2],
    newest_history: Option<i32>,
    alternate: bool,
    queued_bytes: usize,
    sixel_background: Option<Color>,
    sixel_colors: Option<usize>,
    sixel_size: Option<[u32; 2]>,
}

#[derive(Default)]
struct Events {
    state: Mutex<State>,
    queued: AtomicBool,
    placeholders: AtomicBool,
    visible_mask: AtomicU64,
    anchored: AtomicBool,
    dirty_line: AtomicU64,
    rescan: AtomicBool,
    byte_limit: AtomicUsize,
    sixel: AtomicBool,
    sixel_modes: AtomicUsize,
    sixel_screens: AtomicUsize,
    fixed_sixel_screens: AtomicUsize,
}

/// Shared only between a terminal model and its ordered graphics parser.
#[derive(Clone, Default)]
pub struct GraphicsGridEvents(Arc<Events>);

impl GraphicsGridEvents {
    pub fn same_grid(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn publish_rows(&self, state: &State) {
        // Collisions only cause a lookup, never a missed update.
        let mask = state.placeholder_rows[usize::from(state.alternate)].iter()
            .fold(0u64, |mask, &line| mask | 1u64.rotate_left(line as u32));
        self.0.visible_mask.store(mask, Ordering::Relaxed);
        self.0.placeholders.store(
            !state.dirty_rows.is_empty() || state.newest_history.is_some()
                || state.placeholder_rows.iter().any(|rows| !rows.is_empty()),
            Ordering::Relaxed,
        );
    }

    pub fn note_raster(&self, alternate: bool, fixed: bool) {
        let mask = 1 << usize::from(alternate);
        self.0.sixel_screens.fetch_or(mask, Ordering::Relaxed);
        if fixed { self.0.fixed_sixel_screens.fetch_or(mask, Ordering::Relaxed); }
    }

    pub fn set_sixel_screens(&self, active: [bool; 2], fixed: [bool; 2]) {
        self.0.sixel_screens.store(
            usize::from(active[0]) | (usize::from(active[1]) << 1),
            Ordering::Relaxed,
        );
        self.0.fixed_sixel_screens.store(
            usize::from(fixed[0]) | (usize::from(fixed[1]) << 1),
            Ordering::Relaxed,
        );
    }

    pub(super) fn has_fixed_sixel(&self, alternate: bool) -> bool {
        self.0.fixed_sixel_screens.load(Ordering::Relaxed) & (1 << usize::from(alternate)) != 0
    }

    pub(super) fn has_sixel(&self, alternate: bool) -> bool {
        self.0.sixel_screens.load(Ordering::Relaxed) & (1 << usize::from(alternate)) != 0
    }

    pub(super) fn erase_sixel(
        &self,
        alternate: bool,
        top: i32,
        bottom: i32,
        left: usize,
        right: usize,
    ) {
        if top < bottom && left < right && self.has_sixel(alternate) {
            self.record(GraphicsGridChange::Erase {
                alternate,
                top,
                bottom,
                left,
                right,
            });
        }
    }

    pub(super) fn shift_sixel(
        &self,
        alternate: bool,
        line: i32,
        start: usize,
        end: usize,
        delta: i32,
    ) {
        if start < end && delta != 0 && self.has_sixel(alternate) {
            self.record(GraphicsGridChange::ShiftColumns {
                alternate,
                line,
                start,
                end,
                delta,
            });
        }
    }
    pub fn sixel_limits(&self) -> (usize, [u32; 2]) {
        let state = self.0.state.lock();
        (
            state.sixel_colors.unwrap_or(SIXEL_MAX_COLORS),
            state.sixel_size.unwrap_or([SIXEL_MAX_DIMENSION; 2]),
        )
    }

    pub(super) fn sixel_attribute(
        &self,
        item: u16,
        action: u16,
        value: [u16; 2],
    ) -> Option<String> {
        if !self.sixel_enabled() {
            return None;
        }
        let mut state = self.0.state.lock();
        let mut status = 0;
        match (item, action) {
            (1, 2) => state.sixel_colors = None,
            (1, 3) if value[0] > 0 && usize::from(value[0]) <= SIXEL_MAX_COLORS => {
                state.sixel_colors = Some(value[0] as usize)
            }
            (2, 2) => state.sixel_size = None,
            (2, 3) if value[0] > 0 && value[1] > 0 => {
                state.sixel_size = Some([u32::from(value[0]), u32::from(value[1])])
            }
            (1 | 2, 1 | 4) => {}
            (1 | 2, 3) => status = 3,
            (1 | 2, _) => status = 2,
            _ => status = 1,
        }
        let result = match item {
            1 => if action == 4 {
                SIXEL_MAX_COLORS
            } else {
                state.sixel_colors.unwrap_or(SIXEL_MAX_COLORS)
            }
            .to_string(),
            2 => {
                let [w, h] = if action == 4 {
                    [SIXEL_MAX_DIMENSION; 2]
                } else {
                    state.sixel_size.unwrap_or([SIXEL_MAX_DIMENSION; 2])
                };
                format!("{w};{h}")
            }
            _ => "0".to_owned(),
        };
        drop(state);
        if item == 1 && action == 2 {
            self.record(GraphicsGridChange::SixelPaletteReset);
        }
        Some(format!("\x1b[?{item};{status};{result}S"))
    }
    pub fn set_sixel_enabled(&self, enabled: bool) {
        self.0.sixel.store(enabled, Ordering::Relaxed);
    }

    pub fn sixel_enabled(&self) -> bool {
        self.0.sixel.load(Ordering::Relaxed)
    }

    pub fn sixel_mode(&self, mode: u16) -> Option<bool> {
        if !self.sixel_enabled() {
            return None;
        }
        let flags = self.0.sixel_modes.load(Ordering::Relaxed);
        match mode {
            80 => Some(flags & 1 != 0),
            1070 => Some(flags & 2 == 0),
            8452 => Some(flags & 4 != 0),
            _ => None,
        }
    }

    pub(super) fn set_sixel_mode(&self, mode: u16, set: bool) -> bool {
        if !self.sixel_enabled() {
            return false;
        }
        let (flag, set) = match mode {
            80 => (1, set),
            1070 => (2, !set),
            8452 => (4, set),
            _ => return false,
        };
        if set {
            self.0.sixel_modes.fetch_or(flag, Ordering::Relaxed);
        } else {
            self.0.sixel_modes.fetch_and(!flag, Ordering::Relaxed);
        }
        true
    }

    pub fn capture_sixel_background(&self, background: Color) {
        if self.sixel_enabled() {
            self.0.state.lock().sixel_background = Some(background);
        }
    }

    pub fn sixel_background(&self) -> Color {
        self.0
            .state
            .lock()
            .sixel_background
            .unwrap_or(Color::Named(NamedColor::Background))
    }
    pub fn drain(&self) -> Vec<GraphicsGridChange> {
        if !self.0.queued.load(Ordering::Acquire) { return Vec::new(); }
        let mut state = self.0.state.lock();
        self.0.queued.store(false, Ordering::Release);
        state.queued_bytes = 0;
        std::mem::take(&mut state.changes)
    }

    pub fn set_byte_limit(&self, bytes: usize) {
        self.0.byte_limit.store(bytes, Ordering::Relaxed);
    }
    pub fn invalidate_placeholders(&self) {
        self.0.rescan.store(true, Ordering::Relaxed);
    }

    pub fn set_anchor(&self, alternate: bool, serial: u64, point: Option<Point>) {
        self.update_anchor(alternate, serial, point, None);
    }

    pub fn set_placement_anchor(
        &self,
        alternate: bool,
        serial: u64,
        point: Point,
        cols: usize,
        rows: usize,
    ) {
        self.update_anchor(
            alternate,
            serial,
            Some(point),
            Some((cols, rows.min(i32::MAX as usize) as i32)),
        );
    }

    fn update_anchor(
        &self,
        alternate: bool,
        serial: u64,
        point: Option<Point>,
        extent: Option<(usize, i32)>,
    ) {
        let mut state = self.0.state.lock();
        if let Some(point) = point {
            let page = state.pages[alternate as usize];
            let anchor = state
                .anchors
                .entry((alternate, serial))
                .or_insert((page, point, 1, 1));
            anchor.1 = point;
            if let Some((cols, rows)) = extent {
                anchor.2 = cols;
                anchor.3 = rows;
            }
        } else {
            state.anchors.remove(&(alternate, serial));
        }
        self.0
            .anchored
            .store(!state.anchors.is_empty(), Ordering::Relaxed);
    }

    pub(super) fn record(&self, change: GraphicsGridChange) {
        if matches!(change, GraphicsGridChange::Scroll { .. } | GraphicsGridChange::ScrollRect { .. })
            && !self.has_placeholders()
            && !self.0.anchored.load(Ordering::Relaxed)
        {
            return;
        }
        self.0.dirty_line.store(0, Ordering::Relaxed);
        let mut state = self.0.state.lock();
        let pages = state.pages;
        match &change {
            GraphicsGridChange::TrimPages { last } => {
                state.anchors.retain(|_, (page, ..)| *page <= *last);
                for page in &mut state.pages {
                    if *page > *last { *page = 0; }
                }
            }
            GraphicsGridChange::Page { alternate, page } => {
                state.pages[*alternate as usize] = *page;
                state.placeholder_rows[*alternate as usize].clear();
                state.dirty_rows.retain(|(screen, _)| screen != alternate);
                self.0.rescan.store(true, Ordering::Relaxed);
                self.publish_rows(&state);
            }
            GraphicsGridChange::Erase {
                alternate,
                top,
                bottom,
                left,
                right,
            } => {
                if let Some(GraphicsGridChange::Erase {
                    alternate: screen,
                    top: a,
                    bottom: b,
                    left: x,
                    right: y,
                }) = state.changes.last_mut()
                    && screen == alternate
                {
                    // Only merge exact rectangular unions; an L-shaped union would erase extra pixels.
                    if a == top && b == bottom && *x <= *right && *left <= *y {
                        *x = (*x).min(*left);
                        *y = (*y).max(*right);
                        return;
                    }
                    if x == left && y == right && *a <= *bottom && *top <= *b {
                        *a = (*a).min(*top);
                        *b = (*b).max(*bottom);
                        return;
                    }
                }
            }
            GraphicsGridChange::Scroll {
                alternate,
                start,
                end,
                delta,
                topmost,
                history,
            } => {
                if self.has_placeholders() {
                    let into_history = *history && *delta < 0;
                    let shift = |line: i32| {
                        if !into_history && !(*start..*end).contains(&line) {
                            return Some(line);
                        }
                        let moved = line.saturating_add(*delta);
                        (moved >= *topmost && (into_history || (*start..*end).contains(&moved)))
                            .then_some(moved)
                    };
                    if !state.dirty_rows.is_empty() {
                        state.dirty_rows = state.dirty_rows.drain().filter_map(|(screen, line)| {
                            if screen != *alternate { Some((screen, line)) }
                            else { shift(line).map(|moved| (screen, moved)) }
                        }).collect();
                    }
                    let mut newest = state.newest_history;
                    if into_history {
                        newest = newest.and_then(shift);
                    }
                    state.placeholder_rows[usize::from(*alternate)].retain_mut(|line| {
                        let Some(moved) = shift(*line) else { return false };
                        if moved < 0 {
                            newest = newest.max(Some(moved));
                            return false;
                        }
                        *line = moved;
                        true
                    });
                    state.newest_history = newest;
                    self.publish_rows(&state);
                }
                state.anchors.retain(|(screen, _), (page, point, _, height)| {
                    if *page != pages[*screen as usize] || screen != alternate {
                        return true;
                    }
                    if (*history && *delta < 0) || (*start <= point.line.0 && point.line.0.saturating_add(*height) <= *end) {
                        point.line.0 = point.line.0.saturating_add(*delta);
                    }
                    point.line.0 >= *topmost
                });
                if let Some(GraphicsGridChange::Scroll {
                    alternate: old_screen,
                    start: old_start,
                    end: old_end,
                    delta: old_delta,
                    topmost: old_top,
                    history: old_history,
                }) = state.changes.last_mut()
                    && old_screen == alternate
                    && old_history == history
                    && old_start == start
                    && old_end == end
                    && old_delta.signum() == delta.signum()
                {
                    *old_delta = old_delta.saturating_add(*delta);
                    *old_top = *topmost;
                    return;
                }
            }
            GraphicsGridChange::ScrollRect { alternate, top, bottom, left, right, delta } => {
                // New destinations need a decode even if they did not contain placeholders before.
                if self.has_placeholders() {
                    state.dirty_rows.extend((*top..*bottom).map(|line| (*alternate, line)));
                }
                state.anchors.retain(|(screen, _), (page, point, width, height)| {
                    if *page != pages[*screen as usize] || screen != alternate
                        || point.line.0 < *top || point.line.0.saturating_add(*height) > *bottom
                        || point.column.0 < *left || point.column.0.saturating_add(*width) > *right { return true; }
                    point.line.0 = point.line.0.saturating_add(*delta);
                    if point.line.0 >= *bottom || point.line.0.saturating_add(*height) <= *top { return false; }
                    *height = point.line.0.saturating_add(*height).min(*bottom) - point.line.0.max(*top);
                    point.line.0 = point.line.0.max(*top);
                    true
                });
            }
            GraphicsGridChange::Screen { alternate, clear_alternate } => {
                state.alternate = *alternate;
                if *clear_alternate {
                    state.anchors.retain(|(screen, _), _| !screen);
                    state.placeholder_rows[1].clear();
                    state.dirty_rows.retain(|(screen, _)| !screen);
                }
                self.publish_rows(&state);
            }
            GraphicsGridChange::Clear { alternate: false, history: true }
            | GraphicsGridChange::TrimHistory { .. } => {
                let top = match &change {
                    GraphicsGridChange::TrimHistory { topmost } => *topmost,
                    _ => 0,
                };
                state.anchors.retain(|(screen, _), (page, point, ..)| *screen || *page != 0 || point.line.0 >= top);
                state.newest_history = state.newest_history.filter(|&line| line >= top);
                state.dirty_rows.retain(|(screen, line)| *screen || *line >= top);
                self.publish_rows(&state);
            }
            GraphicsGridChange::DropImages { .. } => {
                state.anchors.clear();
                state.dirty_rows.clear();
                state.placeholder_rows = Default::default();
                state.newest_history = None;
                self.publish_rows(&state);
            }
            GraphicsGridChange::Reset => {
                self.0.sixel_screens.store(0, Ordering::Relaxed);
                self.0.fixed_sixel_screens.store(0, Ordering::Relaxed);
                self.0.sixel_modes.store(0, Ordering::Relaxed);
                state.sixel_background = None;
                state.sixel_colors = None;
                state.sixel_size = None;
                state.anchors.clear();
                state.alternate = false;
                state.pages = [0; 2];
                state.dirty_rows.clear();
                state.placeholder_rows = Default::default();
                state.newest_history = None;
                self.publish_rows(&state);
            }
            _ => {}
        }
        self.0
            .anchored
            .store(!state.anchors.is_empty(), Ordering::Relaxed);
        let extra = std::mem::size_of::<GraphicsGridChange>()
            + match &change {
                GraphicsGridChange::Placeholders { runs, .. } => {
                    runs.capacity() * std::mem::size_of::<PlaceholderRun>()
                }
                GraphicsGridChange::Reflow { anchors, .. } => {
                    anchors.capacity() * std::mem::size_of::<(u64, Point)>()
                }
                _ => 0,
            };
        let limit = self.0.byte_limit.load(Ordering::Relaxed);
        if limit != 0 && state.queued_bytes.saturating_add(extra) > limit {
            state.changes.clear();
            state.anchors.clear();
            self.0.anchored.store(false, Ordering::Relaxed);
            let alternate = state.alternate;
            state
                .changes
                .push(GraphicsGridChange::DropImages { alternate });
            state.queued_bytes = std::mem::size_of::<GraphicsGridChange>();
        } else {
            state.queued_bytes += extra;
            state.changes.push(change);
        }
        self.0.queued.store(true, Ordering::Release);
    }

    pub(super) fn anchors(&self, alternate: bool) -> Vec<(u64, Point)> {
        let state = self.0.state.lock();
        let active = state.pages[alternate as usize];
        state.anchors.iter()
            .filter_map(|((screen, id), (page, point, ..))| {
                (*screen == alternate && *page == active).then_some((*id, *point))
            })
            .collect()
    }

    pub(super) fn reflow(
        &self,
        alternate: bool,
        grid: &Grid<Cell>,
        old: &[(u64, Option<(usize, usize)>)],
    ) {
        let mut ids = old.iter().filter_map(|(_, p)| p.map(|(id, _)| id)).collect::<Vec<_>>();
        let mut heads = HashMap::with_capacity(ids.len());
        grid.visit_logical_heads(&mut ids, |id, line| { heads.insert(id, line); });
        let mut anchors = Vec::new();
        for (id, logical) in old {
            let point = logical.and_then(|(head, offset)| {
                grid.physical_position(*heads.get(&head)?, offset)
            });
            self.set_anchor(alternate, *id, point);
            if let Some(point) = point {
                anchors.push((*id, point));
            }
        }
        if !old.is_empty() {
            self.record(GraphicsGridChange::Reflow {
                alternate,
                anchors,
                columns: grid.columns(),
            });
        }
        if self.has_placeholders() {
            let mut state = self.0.state.lock();
            state.placeholder_rows[usize::from(alternate)].clear();
            if !alternate { state.newest_history = None; }
            state.dirty_rows.retain(|(screen, _)| *screen != alternate);
            grid.visit_placeholder_rows(|line| {
                state.dirty_rows.insert((alternate, line));
            });
        }
    }

    pub(super) fn placeholder_written(&self, line: i32) {
        let key = u64::from(line as u32) + 1;
        if self.0.dirty_line.load(Ordering::Relaxed) == key { return; }
        self.0.placeholders.store(true, Ordering::Relaxed);
        let mut state = self.0.state.lock();
        let alternate = state.alternate;
        state.dirty_rows.insert((alternate, line));
        self.0.dirty_line.store(key, Ordering::Relaxed);
    }
    pub(super) fn has_placeholders(&self) -> bool {
        self.0.placeholders.load(Ordering::Relaxed)
    }
    pub(super) fn dirty_row(&self, line: i32) {
        if self.0.visible_mask.load(Ordering::Relaxed) & 1u64.rotate_left(line as u32) != 0 {
            let key = u64::from(line as u32) + 1;
            // A printable run dirties a row once, even when scalar glyphs share it.
            if self.0.dirty_line.load(Ordering::Relaxed) == key {
                return;
            }
            let mut state = self.0.state.lock();
            let screen = state.alternate;
            if state.placeholder_rows[usize::from(screen)].binary_search(&line).is_ok() {
                state.dirty_rows.insert((screen, line));
                self.0.dirty_line.store(key, Ordering::Relaxed);
            }
        }
    }
}

impl<T> super::Term<T> {
    pub fn capture_graphics_placeholders(&self) {
        let Some(events) = &self.graphics_events else {
            return;
        };
        if !events.has_placeholders() && !events.0.rescan.load(Ordering::Relaxed) {
            return;
        }
        events.0.dirty_line.store(0, Ordering::Relaxed);
        let mut dirty = std::mem::take(&mut events.0.state.lock().dirty_rows);
        let active = self.mode.contains(super::TermMode::ALT_SCREEN);
        if events.0.rescan.swap(false, Ordering::Relaxed) {
            for (screen, grid) in [(active, &self.grid), (!active, &self.inactive_grid)] {
                grid.visit_placeholder_rows(|line| {
                    dirty.insert((screen, line));
                });
            }
        }
        if dirty.is_empty() { return; }
        for (alternate, line) in dirty {
            let grid = if alternate == active {
                &self.grid
            } else {
                &self.inactive_grid
            };
            if line < grid.topmost_line().0 || line > grid.bottommost_line().0 {
                continue;
            }
            let (present, runs) = placeholder::decode_row(&grid[Line(line)]);
            {
                let mut state = events.0.state.lock();
                if line < 0 {
                    if present { state.newest_history = state.newest_history.max(Some(line)); }
                } else {
                    let rows = &mut state.placeholder_rows[usize::from(alternate)];
                    match (rows.binary_search(&line), present) {
                        (Ok(index), false) => { rows.remove(index); },
                        (Err(index), true) => rows.insert(index, line),
                        _ => (),
                    }
                }
            }
            events.record(GraphicsGridChange::Placeholders {
                alternate,
                line,
                runs,
            });
        }
        events.publish_rows(&events.0.state.lock());
    }
}
