//! Retained image data and screen-relative placements. Snapshot readers
//! borrow a coherent view; only the ordered protocol owner can mutate it.
use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use oxideterm_terminal_graphics::{
    TerminalGraphicsEvent, TerminalImageData, TerminalImageId, TerminalImagePlacement,
    TerminalImageProtocol,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalImageSnapshot {
    pub id: TerminalImageId,
    pub protocol: TerminalImageProtocol,
    pub row: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub z_index: i32,
    pub placeholder: bool,
    pub kitty: Option<oxideterm_terminal_graphics::KittyPlacement>,
    pub sixel: Option<oxideterm_terminal_graphics::SixelPlacement>,
    pub clipped_rows: usize,
    pub version: u64,
    pub data: Option<Arc<TerminalImageData>>,
}

/// The local reader sends one ordered batch to its display owner. Other
/// sessions update their own retained images in the same grid transaction.
pub enum GraphicsTarget<'a> {
    Direct(&'a mut TerminalGraphicsState),
    Deferred(&'a mut Vec<TerminalGraphicsEvent>),
}

impl GraphicsTarget<'_> {
    pub(crate) fn apply(&mut self, event: TerminalGraphicsEvent) -> Option<Vec<u8>> {
        match self {
            Self::Direct(state) => state.handle_event(event),
            Self::Deferred(events) => match event {
                TerminalGraphicsEvent::Respond(bytes) => Some(bytes),
                event => {
                    events.push(event);
                    None
                }
            },
        }
    }
}

pub struct GraphicsView<'a> {
    spans: &'a OnceLock<Vec<(i64, i64)>>,
    pub images: &'a HashMap<TerminalImageId, Arc<TerminalImageData>>,
    pub placements: &'a [TerminalImagePlacement],
    pub alternate_screen: bool,
}

pub struct TerminalGraphicsState {
    report_error: fn(&str),
    images: HashMap<TerminalImageId, Arc<TerminalImageData>>,
    composed_ids: HashMap<TerminalImageId, TerminalImageId>,
    spans: OnceLock<Vec<(i64, i64)>>,
    placements: Vec<TerminalImagePlacement>,
    newest_serial: u64,
    alternate_screen: bool,
}

impl Default for TerminalGraphicsState {
    fn default() -> Self {
        Self {
            report_error: |_| {},
            images: HashMap::new(),
            composed_ids: HashMap::new(),
            spans: OnceLock::new(),
            placements: Vec::new(),
            newest_serial: 0,
            alternate_screen: false,
        }
    }
}

impl TerminalGraphicsState {
    pub fn with_error_reporter(report_error: fn(&str)) -> Self {
        Self {
            report_error,
            ..Self::default()
        }
    }

    pub fn handle_event(&mut self, event: TerminalGraphicsEvent) -> Option<Vec<u8>> {
        match event {
            TerminalGraphicsEvent::Screen { alternate } => {
                self.alternate_screen = alternate;
                None
            }
            TerminalGraphicsEvent::MoveCursor { .. }
            | TerminalGraphicsEvent::SixelCursor { .. } => None,
            TerminalGraphicsEvent::ImageReady(mut image) => {
                if self.images.contains_key(&image.id) {
                    self.spans.take();
                    self.placements.retain(|placement| placement.id != image.id);
                }
                image.version = self.allocate_image_version();
                self.images.insert(image.id, Arc::new(image));
                None
            }
            TerminalGraphicsEvent::ImageUpdated(mut image) => {
                image.version = self.allocate_image_version();
                self.images.insert(image.id, Arc::new(image));
                None
            }
            TerminalGraphicsEvent::Place(placement) => {
                self.spans.take();
                let serial = placement_serial(&placement);
                if serial.is_some_and(|s| s > self.newest_serial) {
                    self.newest_serial = serial.unwrap();
                } else if let Some(sixel) = &placement.sixel {
                    self.placements
                        .retain(|old| old.sixel.as_ref().is_none_or(|s| s.serial != sixel.serial));
                } else if let Some(kitty) = &placement.kitty {
                    self.placements.retain(|existing| {
                        existing
                            .kitty
                            .as_ref()
                            .is_none_or(|old| old.serial != kitty.serial)
                    });
                } else {
                    self.placements
                        .retain(|existing| existing.id != placement.id);
                }
                self.placements.push(placement);
                None
            }
            TerminalGraphicsEvent::DeletePlacement { serial } => {
                self.spans.take();
                self.placements.retain(|p| {
                    p.kitty.as_ref().is_none_or(|k| k.serial != serial)
                        && p.sixel.as_ref().is_none_or(|s| s.serial != serial)
                });
                None
            }
            TerminalGraphicsEvent::Delete { id } => {
                self.spans.take();
                if let Some(id) = id {
                    self.remove_image(id);
                    self.placements.retain(|placement| placement.id != id);
                } else {
                    self.clear();
                }
                None
            }
            TerminalGraphicsEvent::DeletePlacements { id } => {
                self.spans.take();
                self.placements.retain(|placement| {
                    placement.protocol != TerminalImageProtocol::Kitty
                        || id.is_some_and(|id| placement.id != id)
                });
                None
            }
            TerminalGraphicsEvent::Batch(events) => {
                let mut responses = Vec::new();
                let mut updates = Vec::new();
                for event in events {
                    match event {
                        TerminalGraphicsEvent::Place(ref p) if placement_serial(p).is_some() => {
                            updates.push(event)
                        }
                        TerminalGraphicsEvent::DeletePlacement { .. } => updates.push(event),
                        other => {
                            self.flush_placements(&mut updates);
                            if let Some(response) = self.handle_event(other) {
                                responses.extend(response);
                            }
                        }
                    }
                }
                self.flush_placements(&mut updates);
                (!responses.is_empty()).then_some(responses)
            }
            TerminalGraphicsEvent::Respond(bytes) => Some(bytes),
            TerminalGraphicsEvent::Error(error) => {
                (self.report_error)(&error);
                None
            }
        }
    }

    fn flush_placements(&mut self, events: &mut Vec<TerminalGraphicsEvent>) {
        if events.len() < 2 {
            if let Some(one) = events.pop() {
                self.handle_event(one);
            }
            return;
        }
        // Replacing a placement moves it to the end. Only its last event in this
        // uninterrupted run matters, but keep the wire order of those last events.
        self.spans.take();
        let mut last = HashMap::with_capacity(events.len());
        let mut existing = false;
        for (i, event) in events.iter().enumerate() {
            let serial = match event {
                TerminalGraphicsEvent::Place(p) => placement_serial(p).unwrap(),
                TerminalGraphicsEvent::DeletePlacement { serial } => *serial,
                _ => unreachable!(),
            };
            existing |= serial <= self.newest_serial;
            last.insert(serial, i);
        }
        if existing {
            self.placements
                .retain(|p| placement_serial(p).is_none_or(|s| !last.contains_key(&s)));
        }
        for (i, event) in events.drain(..).enumerate() {
            if let TerminalGraphicsEvent::Place(p) = event {
                let serial = placement_serial(&p).unwrap();
                if last[&serial] == i {
                    self.newest_serial = self.newest_serial.max(serial);
                    self.placements.push(p);
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.spans.take();
        self.composed_ids.clear();
        self.images.clear();
        self.placements.clear();
    }

    /// Approximate heap bytes retained by stored source images and placements,
    /// deduplicating shared pixel buffers into `seen_buffers`.
    pub fn memory_bytes_into(&self, seen_buffers: &mut std::collections::HashSet<usize>) -> usize {
        let map_overhead = self.images.capacity()
            * (std::mem::size_of::<TerminalImageId>()
                + std::mem::size_of::<Arc<TerminalImageData>>());
        let placement_bytes = self.placements.capacity()
            * std::mem::size_of::<TerminalImagePlacement>()
            + self
                .spans
                .get()
                .map_or(0, |v| v.capacity() * std::mem::size_of::<(i64, i64)>())
            + self.composed_ids.capacity()
                * std::mem::size_of::<(TerminalImageId, TerminalImageId)>();
        let mut image_bytes = 0usize;
        for image in self.images.values() {
            image_bytes =
                image_bytes.saturating_add(terminal_image_data_bytes(image, seen_buffers));
        }
        map_overhead
            .saturating_add(placement_bytes)
            .saturating_add(image_bytes)
    }

    pub fn memory_bytes(&self) -> usize {
        let mut seen = std::collections::HashSet::with_capacity(self.images.len());
        self.memory_bytes_into(&mut seen)
    }

    fn allocate_image_version(&mut self) -> u64 {
        // Replay seeks and PTY replacement may recreate the owner inside a live pane.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    /// A pane-local wire id stays interned until deletion, not just until it scrolls off screen.
    pub fn composed_id(&mut self, id: TerminalImageId) -> TerminalImageId {
        static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
        *self
            .composed_ids
            .entry(id)
            .or_insert_with(|| TerminalImageId(NEXT.fetch_sub(1, Ordering::Relaxed)))
    }

    pub fn view(&self) -> GraphicsView<'_> {
        GraphicsView {
            spans: &self.spans,
            images: &self.images,
            placements: &self.placements,
            alternate_screen: self.alternate_screen,
        }
    }

    fn remove_image(&mut self, id: TerminalImageId) {
        self.composed_ids.remove(&id);
        self.images.remove(&id);
    }
}

fn placement_serial(p: &TerminalImagePlacement) -> Option<u64> {
    p.kitty
        .as_ref()
        .map(|k| k.serial)
        .or_else(|| p.sixel.as_ref().map(|s| s.serial))
}

impl TerminalImageSnapshot {
    /// Clip in viewport cells without resampling pixels or changing the scale.
    pub fn clip_to_cells(&mut self, top: usize, bottom: usize, width: usize) -> bool {
        let y = self.row as i64 - self.clipped_rows as i64;
        let (left, right, above, below, offset, cols, rows) = if let Some(s) = &mut self.sixel {
            (
                &mut s.clip_left,
                &mut s.clip_right,
                &mut s.clip_top,
                &mut s.clip_bottom,
                s.column_offset,
                self.cols,
                self.rows,
            )
        } else if let Some(k) = &mut self.kitty {
            let (cols, rows) = k
                .unicode
                .as_ref()
                .map_or((self.cols, self.rows), |r| (r.cols, 1));
            (
                &mut k.clip_left,
                &mut k.clip_right,
                &mut k.clip_top,
                &mut k.clip_bottom,
                k.column_offset,
                cols,
                rows,
            )
        } else {
            return self.col < width && y < bottom as i64 && y + self.rows as i64 > top as i64;
        };
        let x = self.col as i64 + offset;
        *left = (*left).max((-x).max(0) as usize);
        *right = (*right).max((x + cols as i64 - width as i64).max(0) as usize);
        *above = (*above).max((top as i64 - y).max(0) as usize);
        *below = (*below).max((y + rows as i64 - bottom as i64).max(0) as usize);
        *left + *right < cols && *above + *below < rows
    }
}

impl GraphicsView<'_> {
    pub fn visible_images(&self, display_offset: usize, rows: usize) -> Vec<TerminalImageSnapshot> {
        self.visible_images_in(display_offset, rows, usize::MAX, 0)
    }

    pub fn visible_images_in(
        &self,
        display_offset: usize,
        rows: usize,
        cols: usize,
        page: usize,
    ) -> Vec<TerminalImageSnapshot> {
        self.images_from(-(display_offset as i64), rows, cols, page)
    }

    pub fn images_from(
        &self,
        first: i64,
        rows: usize,
        cols: usize,
        page: usize,
    ) -> Vec<TerminalImageSnapshot> {
        const BLOCK: usize = 64;
        if self.placements.is_empty() {
            return Vec::new();
        }
        // Keep wire order and include tall images whose origins are outside the viewport.
        let spans = (self.placements.len() > BLOCK).then(|| {
            self.spans.get_or_init(|| {
                self.placements
                    .chunks(BLOCK)
                    .map(|chunk| {
                        chunk.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| {
                            let y = i64::from(p.line);
                            (lo.min(y), hi.max(y + p.rows as i64))
                        })
                    })
                    .collect()
            })
        });
        self.placements
            .chunks(BLOCK)
            .enumerate()
            .filter(|(i, _)| spans.is_none_or(|s| s[*i].0 < first + rows as i64 && s[*i].1 > first))
            .flat_map(|(_, chunk)| chunk)
            .filter_map(|placement| {
                if placement.alternate_screen != self.alternate_screen {
                    return None;
                }
                let signed_row = i64::from(placement.line) - first;
                let (left, right, top, bottom, offset, width, height) =
                    if let Some(k) = &placement.kitty {
                        if k.virtual_placement || k.hidden || k.page != page {
                            return None;
                        }
                        let (w, h) = k
                            .unicode
                            .as_ref()
                            .map_or((placement.cols, placement.rows), |r| (r.cols, 1));
                        (
                            k.clip_left,
                            k.clip_right,
                            k.clip_top,
                            k.clip_bottom,
                            k.column_offset,
                            w,
                            h,
                        )
                    } else if let Some(s) = &placement.sixel {
                        if s.page != page {
                            return None;
                        }
                        (
                            s.clip_left,
                            s.clip_right,
                            s.clip_top,
                            s.clip_bottom,
                            s.column_offset,
                            placement.cols,
                            placement.rows,
                        )
                    } else {
                        (0, 0, 0, 0, 0, placement.cols, placement.rows)
                    };
                let x = placement.col as i64 + offset;
                if signed_row + top as i64 >= rows as i64
                    || signed_row + height.saturating_sub(bottom) as i64 <= 0
                    || x + left as i64 >= cols.min(i64::MAX as usize) as i64
                    || x + width.saturating_sub(right) as i64 <= 0
                {
                    return None;
                }
                let row = signed_row.max(0) as usize;
                let data = self.images.get(&placement.id);
                Some(TerminalImageSnapshot {
                    id: placement.id,
                    protocol: placement.protocol,
                    row,
                    col: placement.col,
                    cols: placement.cols,
                    rows: placement.rows,
                    pixel_width: placement.pixel_width,
                    pixel_height: placement.pixel_height,
                    source_x: placement.source_x,
                    source_y: placement.source_y,
                    source_width: placement.source_width,
                    source_height: placement.source_height,
                    z_index: placement.z_index,
                    placeholder: placement.placeholder,
                    kitty: placement.kitty.clone(),
                    sixel: placement.sixel.clone(),
                    clipped_rows: signed_row.saturating_neg().max(0) as usize,
                    version: data.map_or(0, |image| image.version),
                    data: data.cloned(),
                })
            })
            .collect()
    }
}

pub fn terminal_image_data_bytes(
    image: &TerminalImageData,
    seen_buffers: &mut std::collections::HashSet<usize>,
) -> usize {
    if !seen_buffers.insert(std::ptr::from_ref(image) as usize) {
        return 0;
    }
    let mut total = std::mem::size_of::<TerminalImageData>();
    let rgba_ptr = Arc::as_ptr(&image.rgba) as *const () as usize;
    if seen_buffers.insert(rgba_ptr) {
        total = total.saturating_add(image.rgba.len());
    }
    total = total.saturating_add(
        image.frames.capacity()
            * std::mem::size_of::<oxideterm_terminal_graphics::TerminalImageFrame>(),
    );
    for frame in &image.frames {
        let frame_ptr = Arc::as_ptr(&frame.rgba) as *const () as usize;
        if seen_buffers.insert(frame_ptr) {
            total = total.saturating_add(frame.rgba.len());
        }
    }
    if let Some(name) = &image.name {
        total = total.saturating_add(name.capacity());
    }
    total
}
