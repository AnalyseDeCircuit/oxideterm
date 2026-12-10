use std::{collections::HashMap, sync::Arc};

use alacritty_terminal::{event::EventListener, term::Term};
use oxideterm_terminal_graphics::{GraphicsCursor, TerminalGraphicsEvent, TerminalImagePlacement};

use crate::{
    TerminalImageData, TerminalImageId, TerminalImageProtocol, TerminalImageSnapshot,
    TerminalPalette, TerminalSize,
};

pub struct TerminalGraphicsState {
    report_error: fn(&str),
    images: HashMap<TerminalImageId, Arc<TerminalImageData>>,
    next_image_version: u64,
    placements: Vec<TerminalImagePlacement>,
    alternate_screen: bool,
}

impl Default for TerminalGraphicsState {
    fn default() -> Self {
        Self {
            report_error: |_| {},
            images: HashMap::new(),
            next_image_version: 1,
            placements: Vec::new(),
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
                self.placements.retain(|placement| placement.id != image.id);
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
                if let Some(sixel) = &placement.sixel {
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
                for event in events {
                    if let Some(response) = self.handle_event(event) {
                        responses.extend(response);
                    }
                }
                (!responses.is_empty()).then_some(responses)
            }
            TerminalGraphicsEvent::Respond(bytes) => Some(bytes),
            TerminalGraphicsEvent::Error(error) => {
                (self.report_error)(&error);
                None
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

    pub(crate) fn snapshot_images<T: EventListener>(
        &self,
        term: &Term<T>,
        display_offset: usize,
        rows: usize,
    ) -> Vec<TerminalImageSnapshot> {
        let changes = term.pending_wide_graphics();
        if changes.is_empty() {
            return self.visible_images(display_offset, rows);
        }
        let placements =
            oxideterm_terminal_graphics::preview_sixel_placements(&self.placements, &changes);
        self.images_for_placements(&placements, display_offset, rows)
    }

    pub(crate) fn visible_images(
        &self,
        display_offset: usize,
        rows: usize,
    ) -> Vec<TerminalImageSnapshot> {
        self.images_for_placements(&self.placements, display_offset, rows)
    }

    fn images_for_placements(
        &self,
        placements: &[TerminalImagePlacement],
        display_offset: usize,
        rows: usize,
    ) -> Vec<TerminalImageSnapshot> {
        placements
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
                    version: self
                        .images
                        .get(&placement.id)
                        .map(|image| image.version)
                        .unwrap_or_default(),
                    data: self.images.get(&placement.id).cloned(),
                })
            })
            .collect()
    }

    fn remove_image(&mut self, id: TerminalImageId) {
        self.images.remove(&id);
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

pub(crate) fn resolve_sixel_backgrounds(
    images: &mut [TerminalImageSnapshot],
    palette: &TerminalPalette,
    colors: &alacritty_terminal::term::color::Colors,
) {
    use alacritty_terminal::vte::ansi::{Color, Rgb};
    for image in images {
        if let Some(sixel) = &mut image.sixel
            && let Some(background) = sixel.background
        {
            let rgb = crate::palette::color_to_rgb(background, palette, colors);
            sixel.background = Some(Color::Spec(Rgb {
                r: rgb.r,
                g: rgb.g,
                b: rgb.b,
            }));
        }
    }
}

pub fn apply_graphics_terminal_event<T: EventListener>(
    term: &mut Term<T>,
    event: &TerminalGraphicsEvent,
) {
    if let TerminalGraphicsEvent::MoveCursor { cols, rows } = event {
        let column = term.grid().cursor.point.column.0.saturating_add(*cols);
        term.advance_graphics_cursor(*rows, column);
    } else if let TerminalGraphicsEvent::SixelCursor { rows, column } = event {
        term.advance_graphics_cursor(*rows, *column);
    }
}

pub fn graphics_cursor_from_term<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
) -> GraphicsCursor {
    term.capture_graphics_placeholders();
    term.capture_sixel_background();
    let content = term.renderable_content();
    let line = content.cursor.point.line.0;
    GraphicsCursor {
        line,
        row: viewport_row_for_grid_line(line, content.display_offset).unwrap_or_default(),
        col: content.cursor.point.column.0,
        cols: size.cols,
        rows: size.rows,
        cell_width: size.cell_width,
        cell_height: size.cell_height,
    }
}

fn viewport_row_for_grid_line(line: i32, display_offset: usize) -> Option<usize> {
    (line + display_offset as i32).try_into().ok()
}

#[cfg(test)]
mod tests;
