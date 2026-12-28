use oxideterm_terminal_engine_core::screen::graphics::{GraphicsGridChange, GraphicsGridEvents};

impl GraphicsIngress {
    pub fn attach_grid(&mut self, events: GraphicsGridEvents) {
        if self.grid_events.as_ref().is_some_and(|old| old.same_grid(&events)) {
            return;
        }
        events.set_sixel_enabled(self.options.enabled && self.options.sixel);
        events.set_byte_limit(MAX_GRAPHICS_METADATA_MB as usize * 1024 * 1024);
        self.grid_events = Some(events);
        self.track_sixel_screens();
    }

    /// Apply model changes before the next graphics command, not at repaint time.
    pub fn synchronize_grid(&mut self) -> Vec<TerminalGraphicsEvent> {
        let Some(grid) = self.grid_events.clone() else {
            return Vec::new();
        };
        let changes = grid.drain();
        if changes.is_empty() {
            return Vec::new();
        }
        let mut events = Vec::new();
        for change in changes {
            let change = match change {
                GraphicsGridChange::Clear {
                    alternate: false,
                    history: true,
                } => GraphicsGridChange::TrimHistory { topmost: 0 },
                GraphicsGridChange::Clear {
                    alternate: true,
                    history: true,
                } => continue,
                change => change,
            };
            self.synchronize_sixel_grid(&change, &grid, &mut events);
            let mut columns = None;
            let change = match change {
                GraphicsGridChange::ScrollRect { alternate, top, bottom, left, right, delta } => {
                    columns = Some(left..right);
                    GraphicsGridChange::Scroll { alternate, start: top, end: bottom, delta, topmost: 0, history: false }
                }
                other => other,
            };
            match change {
                GraphicsGridChange::Geometry { cols, rows, cells: (cell_width, cell_height) } => {
                    self.resize_images(GraphicsCursor { cols, rows, cell_width, cell_height, line: 0, row: 0, col: 0 }, &grid, &mut events);
                }
                GraphicsGridChange::TrimPages { last } => {
                    for page in &mut self.pages {
                        if *page > last { *page = 0; }
                    }
                    self.placeholder_rows.retain(|(_, page, _), _| *page <= last);
                    self.placeholders_changed = true;
                    self.kitty_placements.retain(|p| {
                        let k = p.kitty.as_ref().unwrap();
                        if k.page <= last { return true; }
                        events.push(TerminalGraphicsEvent::DeletePlacement { serial: k.serial });
                        false
                    });
                }
                GraphicsGridChange::Page { alternate, page } => {
                    self.pages[alternate as usize] = page;
                }
                GraphicsGridChange::ScrollRect { .. } => unreachable!(),
                GraphicsGridChange::Erase { .. } | GraphicsGridChange::ShiftColumns { .. } => {}
                GraphicsGridChange::SixelPaletteReset => {
                    if let Some(state) = &mut self.sixel_state {
                        state.colors.fill(None);
                    }
                }
                GraphicsGridChange::Placeholders {
                    alternate,
                    line,
                    runs,
                } => self.update_placeholder_row(alternate, line, runs, &mut events),
                GraphicsGridChange::DropImages { alternate } => {
                    self.placeholder_rows.clear();
                    self.placeholder_index_incomplete = true;
                    self.upload_deadline = None;
                    self.kitty_chunks = None;
                    self.iterm_parts = None;
                    self.account_image_event(&TerminalGraphicsEvent::Delete { id: None });
                    events.push(TerminalGraphicsEvent::Delete { id: None });
                    self.alternate_screen = alternate;
                    events.push(TerminalGraphicsEvent::Screen { alternate });
                }
                GraphicsGridChange::Reset => {
                    self.kitty_chunks = None;
                    self.iterm_parts = None;
                    self.upload_deadline = None;
                    self.pages = [0; 2];
                    self.sixel_state = None;
                    self.placeholder_rows.clear();
                    self.placeholder_rendered.clear();
                    self.kitty_placements.clear();
                    self.kitty_images.clear();
                    self.kitty_numbers.clear();
                    self.kitty_wire_ids.clear();
                    self.image_order.clear();
                    self.clear_image_indexes();
                    self.storage_bytes = 0;
                    self.alternate_screen = false;
                    events.push(TerminalGraphicsEvent::Delete { id: None });
                    events.push(TerminalGraphicsEvent::Screen { alternate: false });
                }
                GraphicsGridChange::TrimHistory { topmost } => {
                    self.placeholder_rows.retain(|(screen, page, line), runs| {
                        let keep = *screen || *page != 0 || *line >= topmost;
                        if !keep {
                            for run in runs {
                                grid.set_anchor(*screen, run.serial, None);
                            }
                        }
                        keep
                    });
                    self.placeholders_changed = true;
                    self.kitty_placements.retain_mut(|p| {
                        if p.alternate_screen || p.kitty.as_ref().unwrap().page != 0
                            || p.kitty
                                .as_ref()
                                .is_some_and(|k| k.virtual_placement || k.parent.is_some())
                        {
                            return true;
                        }
                        let kitty = p.kitty.as_mut().unwrap();
                        if p.line.saturating_add(p.rows.min(i32::MAX as usize) as i32) <= topmost {
                            grid.set_anchor(false, kitty.serial, None);
                            events.push(TerminalGraphicsEvent::DeletePlacement {
                                serial: kitty.serial,
                            });
                            false
                        } else {
                            kitty.clip_top = kitty
                                .clip_top
                                .max(topmost.saturating_sub(p.line).max(0) as usize);
                            grid.set_placement_anchor(
                                false,
                                kitty.serial,
                                oxideterm_terminal_engine_core::index::Point::new(
                                    oxideterm_terminal_engine_core::index::Line(
                                        p.line.saturating_add(kitty.clip_top as i32),
                                    ),
                                    oxideterm_terminal_engine_core::index::Column(p.col),
                                ),
                                p.cols, p.rows.saturating_sub(kitty.clip_top + kitty.clip_bottom),
                            );
                            events.push(TerminalGraphicsEvent::Place(p.clone()));
                            true
                        }
                    });
                }
                GraphicsGridChange::Screen { alternate, clear_alternate } => {
                    self.alternate_screen = alternate;
                    if clear_alternate {
                        self.placeholder_rows.retain(|(screen, _, _), runs| {
                            if *screen {
                                for run in runs {
                                    grid.set_anchor(*screen, run.serial, None);
                                }
                            }
                            !screen
                        });
                        // Grid screen switches already retired the alternate anchors.
                        // Drop the placement index once, not once per image.
                        self.kitty_placements.retain(|p| !p.alternate_screen);
                        self.kitty_numbers.retain(|(alt, _), _| !alt);
                        self.kitty_wire_ids.retain(|(alt, _), _| !alt);
                        self.next_wire[1] = 1;
                        let mut release = |id| {
                            self.kitty_images.remove(&id);
                            self.storage_bytes -= self.image_order.remove(id);
                            self.number_by_image.remove(&id);
                            self.placeholder_rendered.forget_image(id);
                            events.push(TerminalGraphicsEvent::Delete { id: Some(id) });
                        };
                        self.wire_by_image.retain(|id, (alt, _)| {
                            if *alt { release(*id); }
                            !*alt
                        });
                        for id in self.alternate_anonymous.drain() { release(id); }
                    }
                    events.push(TerminalGraphicsEvent::Screen { alternate });
                    self.placeholders_changed = true;
                }
                GraphicsGridChange::Clear { alternate, .. } => {
                    self.placeholders_changed = true;
                    self.kitty_placements.retain(|p| {
                        let visible =
                            p.line.saturating_add(p.rows.min(i32::MAX as usize) as i32) > 0;
                        let remove = p.alternate_screen == alternate
                            && p.kitty.as_ref().unwrap().page == self.pages[alternate as usize]
                            && visible
                            && !p.kitty.as_ref().unwrap().virtual_placement;
                        if remove {
                            let serial = p.kitty.as_ref().unwrap().serial;
                            grid.set_anchor(alternate, serial, None);
                            events.push(TerminalGraphicsEvent::DeletePlacement { serial });
                        }
                        !remove
                    });
                }
                GraphicsGridChange::Scroll {
                    alternate,
                    start,
                    end,
                    delta,
                    topmost,
                    history,
                } => {
                    if columns.is_none() {
                        self.scroll_placeholders(alternate, start, end, delta, topmost, history);
                    }
                    self.kitty_placements.retain_mut(|p| {
                        if p.alternate_screen != alternate || p.kitty.as_ref().unwrap().page != self.pages[alternate as usize]
                            || columns.as_ref().is_some_and(|cols| p.col < cols.start || p.col.saturating_add(p.cols) > cols.end)
                            || p.kitty
                                .as_ref()
                                .is_some_and(|k| k.virtual_placement || k.parent.is_some())
                        {
                            return true;
                        }
                        let bottom = p.line.saturating_add(p.rows.min(i32::MAX as usize) as i32);
                        let kitty = p.kitty.as_ref().unwrap();
                        let visible_top = p
                            .line
                            .saturating_add(kitty.clip_top.min(i32::MAX as usize) as i32);
                        let visible_bottom =
                            bottom.saturating_sub(kitty.clip_bottom.min(i32::MAX as usize) as i32);
                        let history_scroll = history && delta < 0;
                        if history_scroll || (start <= visible_top && visible_bottom <= end) {
                            p.line = p.line.saturating_add(delta);
                            let kitty = p.kitty.as_mut().unwrap();
                            if !history_scroll {
                                kitty.clip_top = kitty
                                    .clip_top
                                    .max(start.saturating_sub(p.line).max(0) as usize);
                                kitty.clip_bottom = kitty.clip_bottom.max(
                                    p.line
                                        .saturating_add(p.rows.min(i32::MAX as usize) as i32)
                                        .saturating_sub(end)
                                        .max(0) as usize,
                                );
                            }
                            if p.line.saturating_add(p.rows.min(i32::MAX as usize) as i32)
                                <= topmost
                                || kitty.clip_top + kitty.clip_bottom >= p.rows
                            {
                                grid.set_anchor(alternate, kitty.serial, None);
                                events.push(TerminalGraphicsEvent::DeletePlacement {
                                    serial: kitty.serial,
                                });
                                return false;
                            }
                            grid.set_placement_anchor(
                                alternate,
                                kitty.serial,
                                oxideterm_terminal_engine_core::index::Point::new(
                                    oxideterm_terminal_engine_core::index::Line(
                                        p.line.saturating_add(kitty.clip_top as i32),
                                    ),
                                    oxideterm_terminal_engine_core::index::Column(p.col),
                                ),
                                p.cols, p.rows.saturating_sub(kitty.clip_top + kitty.clip_bottom),
                            );
                            events.push(TerminalGraphicsEvent::Place(p.clone()));
                        }
                        true
                    });
                }
                GraphicsGridChange::Reflow {
                    alternate,
                    anchors,
                    columns,
                } => {
                    let anchors: HashMap<_, _> = anchors.into_iter().collect();
                    self.reflow_placeholders(alternate, &anchors, columns);
                    self.kitty_placements.retain_mut(|p| {
                        if p.alternate_screen != alternate || p.kitty.as_ref().unwrap().page != self.pages[alternate as usize]
                            || p.kitty
                                .as_ref()
                                .is_some_and(|k| k.virtual_placement || k.parent.is_some())
                        {
                            return true;
                        }
                        let serial = p.kitty.as_ref().unwrap().serial;
                        if let Some(point) = anchors.get(&serial) {
                            p.line = point.line.0.saturating_sub(
                                p.kitty.as_ref().unwrap().clip_top.min(i32::MAX as usize) as i32,
                            );
                            p.col = point.column.0;
                            events.push(TerminalGraphicsEvent::Place(p.clone()));
                            true
                        } else {
                            events.push(TerminalGraphicsEvent::DeletePlacement { serial });
                            false
                        }
                    });
                }
            }
        }
        self.refresh_placeholders(&mut events);
        self.cascade_missing_parents(&mut events);
        self.refresh_relatives(&mut events);
        events
    }

    fn resize_images(
        &mut self,
        cursor: GraphicsCursor,
        grid: &GraphicsGridEvents,
        events: &mut Vec<TerminalGraphicsEvent>,
    ) {
        for p in &mut self.kitty_placements.rows {
            let k = p.kitty.as_ref().unwrap();
            if k.explicit_cols && k.explicit_rows {
                continue;
            }
            let (cols, rows) = complete_kitty_display_cells(
                k.explicit_cols.then_some(p.cols),
                k.explicit_rows.then_some(p.rows),
                p.source_width,
                p.source_height,
                (k.offset_x, k.offset_y),
                cursor,
            );
            if (p.cols, p.rows) == (cols, rows) || cols.max(rows) > u16::MAX as usize {
                continue;
            }
            p.cols = cols;
            p.rows = rows;
            if k.virtual_placement {
                self.placeholders_changed = true;
            } else if k.parent.is_none() {
                use oxideterm_terminal_engine_core::index::{Column, Line, Point};
                grid.set_placement_anchor(
                    p.alternate_screen,
                    k.serial,
                    Point::new(
                        Line(p.line.saturating_add(k.clip_top as i32)),
                        Column(p.col),
                    ),
                    cols,
                    rows.saturating_sub(k.clip_top + k.clip_bottom),
                );
            }
            events.push(TerminalGraphicsEvent::Place(p.clone()));
        }
        for p in &mut self.sixel_placements {
            let s = p.sixel.as_mut().unwrap();
            let (width, height) = if let Some(sizing) = s.sizing {
                let Ok(size) = sizing.resolve(cursor, p.source_width, p.source_height) else {
                    continue;
                };
                size
            } else {
                (p.pixel_width, p.pixel_height)
            };
            let (mut cols, mut rows) = if s.sizing.is_some() {
                cursor.image_cells(width, height)
            } else {
                (
                    (width as usize).div_ceil(usize::from(cursor.cell_width.max(1))),
                    (height as usize).div_ceil(usize::from(cursor.cell_height.max(1))),
                )
            };
            // Preserve interior cuts in cell coordinates. Expanding a fragment across
            // an old cut would repaint text that has already replaced the raster.
            if s.clip_right != 0 {
                let edge = p.cols.saturating_sub(s.clip_right);
                cols = cols.max(edge + 1);
                s.clip_right = cols - edge;
            }
            if s.clip_bottom != 0 {
                let edge = p.rows.saturating_sub(s.clip_bottom);
                rows = rows.max(edge + 1);
                s.clip_bottom = rows - edge;
            }
            if (cols, rows, width, height) == (p.cols, p.rows, p.pixel_width, p.pixel_height) {
                continue;
            }
            p.cols = cols;
            p.rows = rows;
            p.pixel_width = width;
            p.pixel_height = height;
            events.push(TerminalGraphicsEvent::Place(p.clone()));
        }
    }

    fn emit_grid_changes(&mut self, emit: &mut OrderedEmit<'_>) {
        for event in self.synchronize_grid() {
            emit(TerminalGraphicsSegment::Event(event), None);
        }
    }
}
