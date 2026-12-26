//! Retained image data and screen-relative placements. Snapshot readers
//! borrow a coherent view; only the ordered protocol owner can mutate it.
use std::{collections::HashMap, sync::Arc};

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
    pub images: &'a HashMap<TerminalImageId, Arc<TerminalImageData>>,
    pub placements: &'a [TerminalImagePlacement],
    pub alternate_screen: bool,
}

pub struct TerminalGraphicsState {
    report_error: fn(&str),
    images: HashMap<TerminalImageId, Arc<TerminalImageData>>,
    next_image_version: u64,
    placements: Vec<TerminalImagePlacement>,
    newest_serial: u64,
    alternate_screen: bool,
}

impl Default for TerminalGraphicsState {
    fn default() -> Self {
        Self {
            report_error: |_| {},
            images: HashMap::new(),
            next_image_version: 1,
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
                self.placements.retain(|p| {
                    p.kitty.as_ref().is_none_or(|k| k.serial != serial)
                        && p.sixel.as_ref().is_none_or(|s| s.serial != serial)
                });
                None
            }
            TerminalGraphicsEvent::Delete { id } => {
                if let Some(id) = id {
                    self.remove_image(id);
                    self.placements.retain(|placement| placement.id != id);
                } else {
                    self.clear();
                }
                None
            }
            TerminalGraphicsEvent::DeletePlacements { id } => {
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
        self.images.clear();
        self.placements.clear();
    }

    /// Approximate heap bytes retained by stored source images and placements,
    /// deduplicating shared pixel buffers into `seen_buffers`.
    pub fn memory_bytes_into(&self, seen_buffers: &mut std::collections::HashSet<usize>) -> usize {
        let map_overhead = self.images.capacity()
            * (std::mem::size_of::<TerminalImageId>()
                + std::mem::size_of::<Arc<TerminalImageData>>());
        let placement_bytes =
            self.placements.capacity() * std::mem::size_of::<TerminalImagePlacement>();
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
        // A global content revision avoids retaining a tombstone for every image id ever seen.
        let version = self.next_image_version;
        self.next_image_version = self.next_image_version.wrapping_add(1).max(1);
        version
    }

    pub fn view(&self) -> GraphicsView<'_> {
        GraphicsView {
            images: &self.images,
            placements: &self.placements,
            alternate_screen: self.alternate_screen,
        }
    }

    fn remove_image(&mut self, id: TerminalImageId) {
        self.images.remove(&id);
    }
}

fn placement_serial(p: &TerminalImagePlacement) -> Option<u64> {
    p.kitty
        .as_ref()
        .map(|k| k.serial)
        .or_else(|| p.sixel.as_ref().map(|s| s.serial))
}

impl GraphicsView<'_> {
    pub fn visible_images(&self, display_offset: usize, rows: usize) -> Vec<TerminalImageSnapshot> {
        self.placements
            .iter()
            .filter_map(|placement| {
                if placement.alternate_screen != self.alternate_screen {
                    return None;
                }
                if placement
                    .kitty
                    .as_ref()
                    .is_some_and(|k| k.virtual_placement || k.hidden)
                {
                    return None;
                }
                let signed_row =
                    i64::from(placement.line) + display_offset.min(i64::MAX as usize) as i64;
                let visible_rows = if placement
                    .kitty
                    .as_ref()
                    .is_some_and(|k| k.unicode.is_some())
                {
                    1
                } else {
                    placement.rows
                };
                if signed_row >= rows as i64
                    || signed_row.saturating_add(visible_rows.min(i64::MAX as usize) as i64) <= 0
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
