use super::*;

impl TerminalLogicalLine {
    fn new(snapshot: &TerminalSnapshot, range: Range<usize>) -> Self {
        let mut hasher = new_cache_key_hasher();
        range.len().hash(&mut hasher);
        snapshot.cols.hash(&mut hasher);
        for row in &snapshot.lines[range.clone()] {
            hash_row_content(row, &mut hasher);
            row.wrapped.hash(&mut hasher);
            row.active_input.hash(&mut hasher);
        }
        let context = snapshot.logical_context_arc_for_row(range.start).cloned();
        if let Some(ctx) = &context {
            ctx.signature.hash(&mut hasher);
            ctx.active_input.hash(&mut hasher);
            ctx.mapping_signature.hash(&mut hasher);
        }
        let signature = hasher.finish();
        Self {
            range,
            signature,
            context,
            transient: false,
            link_key: TerminalLogicalLinkCacheKey { signature },
        }
    }
}

enum FrameLinks {
    Cached(Arc<Vec<TerminalLinkRange>>),
    Transient(Vec<TerminalLinkRange>),
}

impl FrameLinks {
    fn as_slice(&self) -> &[TerminalLinkRange] {
        match self {
            Self::Cached(links) => links,
            Self::Transient(links) => links,
        }
    }
}

impl TerminalLogicalLine {
    fn collect_links(&self, snapshot: &TerminalSnapshot) -> Vec<TerminalLinkRange> {
        let mut links = links_for_line(snapshot, self.range.clone(), self.context.as_deref());
        for link in &mut links {
            link.row -= self.range.start;
        }
        links
    }
}

impl TerminalLayoutCache {
    fn persistent_for_line(
        &mut self,
        snapshot: &TerminalSnapshot,
        line: &TerminalLogicalLine,
        metrics: bool,
    ) -> Arc<Vec<TerminalLinkRange>> {
        self.get_or_insert_links_with(line.link_key.clone(), metrics, || {
            line.collect_links(snapshot)
        })
    }

    // Keep only the pointed line's optional filesystem matches. Moving the
    // pointer within a stable viewport does not re-tokenize its contents.
    fn pointer_line(
        &mut self,
        snapshot: &TerminalSnapshot,
        row: usize,
    ) -> Option<&mut PointerLine> {
        snapshot.lines.get(row)?;
        let mut key = new_cache_key_hasher();
        snapshot.cols.hash(&mut key);
        snapshot
            .lines
            .layout_signature(0..snapshot.lines.len())
            .hash(&mut key);
        if let Some(ctx) = snapshot.logical_context_for_row(row) {
            ctx.signature.hash(&mut key);
            ctx.mapping_signature.hash(&mut key);
            ctx.active_input.hash(&mut key);
        }
        let stamp = key.finish();
        if self
            .pointer
            .as_ref()
            .is_none_or(|cached| cached.stamp != stamp || !cached.range.contains(&row))
        {
            let range = crate::highlight::logical_line_range(snapshot, row)?;
            let line = TerminalLogicalLine::new(snapshot, range.clone());
            let links = self.persistent_for_line(snapshot, &line, false);
            self.pointer = Some(PointerLine {
                stamp,
                range,
                links,
                paths: None,
            });
        }
        self.pointer.as_mut()
    }

    pub fn link_at(
        &mut self,
        snapshot: &TerminalSnapshot,
        row: usize,
        col: usize,
        archive: Option<fn(&str) -> bool>,
    ) -> Option<TerminalLinkRange> {
        let line = self.pointer_line(snapshot, row)?;
        let first = line.range.start;
        let pos = line
            .links
            .partition_point(|link| (link.row + first, link.end_col) <= (row, col));
        if let Some(link) = line
            .links
            .get(pos)
            .filter(|l| l.row + first == row && l.start_col <= col)
        {
            let result = TerminalLinkRange {
                row,
                ..link.clone()
            };
            return should_display_link(snapshot, &result).then_some(result);
        }
        let archive = archive?;
        let context = snapshot.logical_context_for_row(row);
        if snapshot.lines[row].active_input || context.is_some_and(|ctx| ctx.active_input) {
            return None;
        }
        if line
            .paths
            .as_ref()
            .is_none_or(|(policy, _)| !std::ptr::fn_addr_eq(*policy, archive))
        {
            let paths = paths_for_line(
                snapshot,
                line.range.clone(),
                context,
                (&line.links, first),
                archive,
            );
            line.paths = Some((archive, paths));
        }
        let paths = &line.paths.as_ref()?.1;
        let pos = paths.partition_point(|l| (l.row, l.end_col) <= (row, col));
        paths
            .get(pos)
            .filter(|l| l.row == row && l.start_col <= col)
            .cloned()
    }

    pub(super) fn persistent_at_row(
        &mut self,
        snapshot: &TerminalSnapshot,
        row: usize,
    ) -> Vec<TerminalLinkRange> {
        let Some(line) = self.pointer_line(snapshot, row) else {
            return Vec::new();
        };
        let start = line
            .links
            .partition_point(|l| line.range.start + l.row < row);
        line.links[start..]
            .iter()
            .take_while(|link| line.range.start + link.row == row)
            .map(|link| TerminalLinkRange {
                row,
                ..link.clone()
            })
            .filter(|link| should_display_link(snapshot, link))
            .collect()
    }
}

impl<H: 'static> TerminalElement<H> {
    pub(super) fn painted_row_limit(&self) -> usize {
        let overscan_rows = if f32::from(self.scroll_y_offset).abs() > f32::EPSILON {
            1
        } else {
            0
        };
        self.viewport_rows
            .saturating_add(overscan_rows)
            .min(self.snapshot.lines.len())
    }

    pub(super) fn visible_rows_for_bounds(&self, bounds: Bounds<Pixels>) -> Range<usize> {
        let mut rows = terminal_visible_rows_for_limit(bounds, &self.metrics, self.viewport_rows);
        if f32::from(self.scroll_y_offset).abs() > f32::EPSILON {
            rows.end = rows.end.saturating_add(1).min(self.painted_row_limit());
        }
        rows
    }

    pub(super) fn cursor_overlay(&self, visible_rows: Range<usize>) -> CursorOverlay {
        let row = self.snapshot.cursor_row;
        let logical = self.snapshot.cursor_col;
        if !visible_rows.contains(&row) || logical >= self.snapshot.cols {
            return CursorOverlay::default();
        }
        let Some(line) = self.snapshot.lines.get(row) else {
            return CursorOverlay::default();
        };
        let (col, cells) = if let Some(cache) = &self.layout_cache {
            cache
                .borrow_mut()
                .visual_cursor_cell(line, logical, self.bidi_enabled)
        } else {
            terminal_visual_cursor_cell(line, logical, self.bidi_enabled)
        };
        let marked_text = self.marked_text_run(col);
        let cursor = if let Some(marked) = &marked_text {
            self.composition_caret(marked)
        } else if self.snapshot.cursor_shape != TerminalCursorShape::Hidden
            && logical < line.cells.len()
        {
            Some(TerminalCursor {
                row,
                col,
                shape: self.snapshot.cursor_shape,
            })
        } else {
            None
        };
        CursorOverlay {
            cursor,
            cells,
            marked_text,
            ghost_text: self.ghost_text_run(col),
            ime_cursor_bounds: Some(layout::cursor_bounds(row, col, cells, &self.metrics)),
        }
    }

    // Inspection callers receive a composed layout. GPUI shares the immutable
    // base and resolves the live overlay at paint time instead.
    pub(super) fn layout_for_rows(
        &self,
        visible_rows: Range<usize>,
        cache: Option<&mut TerminalLayoutCache>,
    ) -> TerminalElementLayout {
        let overlay = self.cursor_overlay(visible_rows.clone());
        let mut layout =
            self.base_layout_for_rows(visible_rows.clone(), cache, self.row_layout_style_hasher());
        let mut layers = InteractionLayers::default();
        layers.update(self, visible_rows, true);
        layout.selections = layers.selections;
        layout.selection_matches = layers.selection_matches;
        layout.search_matches = layers.search.rects;
        layout.search_scrollbar_markers = layers.search.markers;
        layout.scrollbar = self.scrollbar_for_frame();
        layout.ime_cursor_bounds = overlay.ime_cursor_bounds;
        layout.ghost_text = overlay.ghost_text;
        layout.marked_text = overlay.marked_text;
        if self.cursor_visible
            && let Some(cursor) = overlay.cursor
        {
            layout.cursor = Some(cursor);
            if cursor.shape == TerminalCursorShape::Block {
                layout.backgrounds.push(TerminalRect {
                    row: cursor.row,
                    col: cursor.col,
                    cells: overlay.cells,
                    color: self.cursor_background(),
                    powerline_cutout: None,
                });
            }
        }
        layout
    }

    fn base_layout_for_rows(
        &self,
        visible_rows: Range<usize>,
        mut cache: Option<&mut TerminalLayoutCache>,
        row_style_hasher: CacheKeyHasher,
    ) -> TerminalElementLayout {
        if let Some(cache) = cache.as_deref_mut() {
            // A top-to-bottom frame would otherwise evict every next entry in a tall viewport.
            // Keep room for the whole viewport plus a screen of recently scrolled content.
            cache.highlights.set_capacity(
                TERMINAL_HIGHLIGHT_CACHE_CAPACITY
                    .max(self.viewport_rows.saturating_add(1).saturating_mul(2)),
            );
            let metrics = [
                self.metrics.font_size,
                self.metrics.cell_width,
                self.metrics.line_height,
            ]
            .map(|value| f32::from(value).to_bits());
            if cache.reuse_metrics != Some(metrics) {
                cache.recent_row_keys.clear();
                cache.timestamps.clear();
                cache.reuse_metrics = Some(metrics);
            }
        }
        let mut backgrounds = Vec::new();
        let logical_lines = self.logical_lines_for_rows(visible_rows.clone());
        #[cfg(feature = "bench")]
        let roles_started = Instant::now();
        let semantic_roles = self.semantic_roles_for_lines(&logical_lines, cache.as_deref_mut());
        #[cfg(feature = "bench")]
        if let Some(cache) = cache.as_deref_mut() {
            cache.performance.semantic_roles_micros = duration_micros(roles_started.elapsed());
            cache.performance.semantic_command_lines = semantic_roles
                .values()
                .filter(|role| **role == SemanticLineRole::Command)
                .count();
        }
        #[cfg(feature = "bench")]
        let highlights_started = Instant::now();
        // Empty highlight results need neither per-line cache keys nor cache lookups.
        let (highlight_layout, cached_highlights) = if !self.semantic_coloring
            && self.transient_command_highlight.is_none()
            && self
                .compiled_rules
                .as_deref()
                .unwrap_or_default()
                .is_empty()
        {
            (TerminalHighlightLayout::empty(), Vec::new())
        } else if let Some(cache) = cache.as_deref_mut() {
            self.cached_highlight_layout_for_rows(&logical_lines, &semantic_roles, cache)
        } else {
            (
                self.highlight_layout_for_logical_lines(&logical_lines, &semantic_roles),
                Vec::new(),
            )
        };
        let mut line_links: Option<(usize, FrameLinks)> = None;
        #[cfg(feature = "bench")]
        if let Some(cache) = cache.as_deref_mut() {
            cache.performance.highlights_micros = duration_micros(highlights_started.elapsed());
        }
        let command_mark_overlays = command_mark_overlays_for_rows(
            &self.snapshot,
            &self.command_marks,
            self.selected_command_mark_id.as_deref(),
            self.hovered_command_mark_id.as_deref(),
            self.collapsed_commands.ids(),
            &self.fold_rotations,
        );
        let mut images = self
            .rendered_images
            .iter()
            .filter(|image| {
                image.snapshot.row < self.painted_row_limit()
                    && image.snapshot.row + image.snapshot.rows > visible_rows.start
                    && image.snapshot.row < visible_rows.end
            })
            .cloned()
            .map(|image| TerminalImageLayout { image })
            .collect::<Vec<_>>();
        images.sort_by_key(|image| {
            (
                image.image.snapshot.z_index,
                image
                    .image
                    .snapshot
                    .kitty
                    .as_ref()
                    .map_or(image.image.snapshot.id.0, |k| u64::from(k.image_id)),
            )
        });
        let mut text_runs = Vec::new();
        let mut timestamp_runs = Vec::new();
        let mut cached_rows = Vec::new();
        let mut cached_background_rows = 0;
        let mut blinking_rows = [0usize; 2];
        let terminal_background = terminal_background(&self.theme);
        #[cfg(feature = "bench")]
        let links_started = Instant::now();
        let mut link_ranges = if cache.is_none() {
            persistent_link_ranges_for_rows(&self.snapshot, visible_rows.clone())
        } else {
            Vec::new()
        };
        // Paths are hit-tested by the pointer handlers, not by the frame layout.
        // Keep persistent links first so an explicit hyperlink still wins.
        // Only fully flattened, uncached layouts bake the link style into runs.
        let inline_hover = cache
            .is_none()
            .then_some(self.hovered_link.as_ref())
            .flatten();
        if let Some(path) = inline_hover.filter(|link| {
            self.detect_file_paths_as_links
                && visible_rows.contains(&link.row)
                && self.snapshot.lines.get(link.row).is_some_and(|row| {
                    !row.active_input && link.detected_path_row_signature == Some(row.signature)
                })
        }) {
            let index = link_ranges.partition_point(|range| range.row <= path.row);
            link_ranges.insert(index, path.clone());
        }

        #[cfg(feature = "bench")]
        if let Some(cache) = cache.as_deref_mut() {
            cache.performance.links_micros = duration_micros(links_started.elapsed());
        }
        let row_terminal_background = self
            .transition_colors
            .as_ref()
            .map_or(terminal_background, |transition| {
                transition.target_background_hsla
            });
        let gutter_enabled = self.row_timestamps.is_some() || self.line_numbers_enabled;
        let timestamp_style_signature = gutter_enabled.then(|| self.timestamp_style_signature());
        let line_number_digits = self
            .line_numbers_enabled
            .then(|| terminal_line_number_digits(self.gutter_buffer_lines));
        let line_number_origin = self
            .line_number_origin
            .unwrap_or(self.snapshot.scrollback_lines);
        let last_numbered_row = self
            .line_numbers_enabled
            .then(|| self.last_numbered_row())
            .flatten();
        let timestamp_col =
            line_number_digits.map_or(0, |digits| digits + TERMINAL_GUTTER_INTER_GAP_CELLS);
        let cold =
            self.snapshot.lines.is_replacement() && visible_rows == (0..self.snapshot.lines.len());
        for row_index in visible_rows {
            let Some(row) = self.snapshot.lines.get(row_index) else {
                continue;
            };
            if let Some(cache) = cache.as_deref_mut() {
                let logical_line = logical_lines
                    .line_for_row(row_index)
                    .expect("visible snapshot rows must have logical line metadata");
                let semantic_role = semantic_roles.get(&logical_line.range).copied();
                let key = (!cold).then(|| {
                    self.row_layout_cache_key_with_logical_line(
                        row_index,
                        logical_line,
                        semantic_role,
                        &row_style_hasher,
                    )
                });
                let row_layout = cache.get_or_insert_row_with(
                    key,
                    row.line_id,
                    self.performance_metrics_enabled,
                    |cache, previous| {
                        // Only a row miss consumes links or foreground colors. Keep both
                        // in logical coordinates through shaping, even after a scroll.
                        let start = logical_line.range.start;
                        if line_links.as_ref().is_none_or(|(last, _)| *last != start) {
                            #[cfg(feature = "bench")]
                            let started = Instant::now();
                            let links = if cold {
                                // A one-shot frame can reuse a hit, but must not evict scrollback.
                                let hit = cache.links.get(&logical_line.link_key);
                                cache.record_cache_access(
                                    hit.is_some(),
                                    self.performance_metrics_enabled,
                                );
                                match hit {
                                    Some(links) => FrameLinks::Cached(links),
                                    None => FrameLinks::Transient(
                                        logical_line.collect_links(&self.snapshot),
                                    ),
                                }
                            } else {
                                FrameLinks::Cached(cache.persistent_for_line(
                                    &self.snapshot,
                                    logical_line,
                                    self.performance_metrics_enabled,
                                ))
                            };
                            line_links = Some((start, links));
                            #[cfg(feature = "bench")]
                            {
                                cache.performance.links_micros +=
                                    duration_micros(started.elapsed());
                            }
                        }
                        let line_index = logical_lines.line_for_visible_row
                            [row_index - logical_lines.visible_rows.start];
                        let highlights = cached_highlights
                            .get(line_index)
                            .map_or(&highlight_layout, |(_, cached)| cached.as_ref());
                        let peek_col = self
                            .privacy_peek_cell
                            .and_then(|(peek_row, col)| (peek_row == row_index).then_some(col));
                        self.row_layout(
                            row_index - start,
                            row,
                            highlights,
                            line_links.as_ref().unwrap().1.as_slice(),
                            None,
                            row_terminal_background,
                            previous,
                            cold,
                            peek_col,
                        )
                    },
                );
                // Keep cached row data shared through paint instead of rebuilding flattened
                // vectors after every cache hit.
                cached_background_rows += usize::from(!row_layout.backgrounds.is_empty());
                if row_layout.blink != 0 {
                    for (speed, count) in blinking_rows.iter_mut().enumerate() {
                        *count += usize::from(row_layout.blink & (1 << speed) != 0);
                    }
                }
                cached_rows.push(CachedTerminalRowLayout {
                    row: row_index,
                    layout: row_layout,
                });
            } else {
                let peek_col = self
                    .privacy_peek_cell
                    .and_then(|(peek_row, col)| (peek_row == row_index).then_some(col));
                let row_layout = self.row_layout(
                    row_index,
                    row,
                    &highlight_layout,
                    &link_ranges,
                    inline_hover,
                    row_terminal_background,
                    None,
                    false,
                    peek_col,
                );
                append_cached_row_layout(
                    row_index,
                    &row_layout,
                    self.transition_colors.as_ref(),
                    terminal_background,
                    &mut backgrounds,
                    &mut text_runs,
                );
            }
            if let Some(style_signature) = timestamp_style_signature {
                if let (Some(digits), Some(limit)) = (line_number_digits, last_numbered_row)
                    && row_index <= limit
                {
                    let line_number =
                        (line_number_origin as i64 + row.absolute_line + 1).max(1) as usize;
                    timestamp_runs.push(self.line_number_run_for_row(
                        row_index,
                        line_number,
                        digits,
                        style_signature,
                        cache.as_deref_mut(),
                    ));
                }
                self.push_timestamp_runs_for_row(
                    row_index,
                    timestamp_col,
                    terminal_row_timestamp_identity(row),
                    style_signature,
                    cache.as_deref_mut(),
                    &mut timestamp_runs,
                );
            }
        }
        TerminalElementLayout {
            backgrounds,
            highlight_backgrounds: map_rects_to_visual(
                &self.snapshot,
                self.bidi_enabled,
                highlight_layout.backgrounds,
            ),
            highlight_underlines: map_rects_to_visual(
                &self.snapshot,
                self.bidi_enabled,
                highlight_layout.underlines,
            ),
            highlight_outlines: map_rects_to_visual(
                &self.snapshot,
                self.bidi_enabled,
                highlight_layout.outlines,
            ),
            search_scrollbar_markers: Vec::new(),
            search_matches: Vec::new(),
            selection_matches: Vec::new(),
            command_mark_overlays,
            selections: Vec::new(),
            images,
            text_runs,
            timestamp_runs,
            marked_text: None,
            ghost_text: None,
            ime_cursor_bounds: None,
            cursor: None,
            scrollbar: None,
            cached_rows,
            cached_background_rows,
            blinking_rows,
            frame_key: None,
            patch: None,
        }
    }

    fn timestamp_style_signature(&self) -> u64 {
        let mut hasher = new_cache_key_hasher();
        f32::from(self.metrics.font_size)
            .to_bits()
            .hash(&mut hasher);
        f32::from(self.metrics.cell_width)
            .to_bits()
            .hash(&mut hasher);
        f32::from(self.metrics.line_height)
            .to_bits()
            .hash(&mut hasher);
        self.metrics.font.hash(&mut hasher);
        self.theme.foreground.hash(&mut hasher);
        hasher.finish()
    }

    fn last_numbered_row(&self) -> Option<usize> {
        let folded = !self.collapsed_commands.ids().is_empty();
        let content_last = self.snapshot.lines.iter().rposition(|row| {
            // Summary text is an overlay, not part of the row's cells.
            (folded && row.source_id == 0 && row.cells.is_empty())
                || row.timestamp_signature.is_some()
                || row
                    .cells
                    .iter()
                    .any(|cell| cell.ch != ' ' && cell.ch != '\0')
        });
        let cursor = self.numbered_cursor_row();
        match (content_last, cursor) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    fn line_number_run_for_row(
        &self,
        row_index: usize,
        line_number: usize,
        digits: usize,
        style_signature: u64,
        cache: Option<&mut TerminalLayoutCache>,
    ) -> BatchedTextRun {
        let with_timestamps = self.row_timestamps.is_some();
        let text = SharedString::from(format!("{line_number:>digits$}"));
        let cache_sig = style_signature ^ if with_timestamps { 3 } else { 2 };
        let run_cache = cache.map(|cache| {
            cache
                .timestamps
                .get_or_insert_with((text.clone(), cache_sig), || {
                    Arc::new(TerminalTextRunCache::default())
                })
                .0
        });
        BatchedTextRun {
            row: row_index,
            col: 0,
            cells: digits,
            style: canvas_line_number_text_run(&text, with_timestamps, &self.theme, &self.metrics),
            custom_underline: None,
            text,
            fit: GridFit::Native,
            cache: run_cache,
        }
    }

    fn push_timestamp_runs_for_row(
        &self,
        row_index: usize,
        start_col: usize,
        index: u64,
        style_signature: u64,
        cache: Option<&mut TerminalLayoutCache>,
        out: &mut Vec<BatchedTextRun>,
    ) {
        let Some(stamp) = self.row_timestamps.as_ref().and_then(|s| s.get(index)) else {
            return;
        };
        match self.timestamp_precision {
            oxideterm_settings::TerminalTimestampPrecision::Minutes => {
                let text = SharedString::from(stamp.minutes_label());
                let run_cache = cache.map(|cache| {
                    cache
                        .timestamps
                        .get_or_insert_with((text.clone(), style_signature), || {
                            Arc::new(TerminalTextRunCache::default())
                        })
                        .0
                });
                out.push(BatchedTextRun {
                    row: row_index,
                    col: start_col,
                    cells: TERMINAL_TIMESTAMP_MINUTES_CELLS,
                    style: canvas_timestamp_text_run(&text, &self.theme, &self.metrics),
                    custom_underline: None,
                    text,
                    fit: GridFit::Native,
                    cache: run_cache,
                });
            }
            oxideterm_settings::TerminalTimestampPrecision::Seconds => {
                let text = SharedString::from(stamp.main_label());
                let run_cache = cache.map(|cache| {
                    cache
                        .timestamps
                        .get_or_insert_with((text.clone(), style_signature), || {
                            Arc::new(TerminalTextRunCache::default())
                        })
                        .0
                });
                out.push(BatchedTextRun {
                    row: row_index,
                    col: start_col,
                    cells: TERMINAL_TIMESTAMP_MAIN_CELLS,
                    style: canvas_timestamp_text_run(&text, &self.theme, &self.metrics),
                    custom_underline: None,
                    text,
                    fit: GridFit::Native,
                    cache: run_cache,
                });
            }
            oxideterm_settings::TerminalTimestampPrecision::Milliseconds => {
                let main_text = SharedString::from(stamp.main_label());
                let millis_text = SharedString::from(stamp.millis_label());
                // Rows emitted in the same second share the shaped `HH:MM:SS` layout cache,
                // while the softer `.mmm` suffix caches under a distinct style signature.
                let (main_cache, millis_cache) = match cache {
                    Some(cache) => (
                        Some(
                            cache
                                .timestamps
                                .get_or_insert_with((main_text.clone(), style_signature), || {
                                    Arc::new(TerminalTextRunCache::default())
                                })
                                .0,
                        ),
                        Some(
                            cache
                                .timestamps
                                .get_or_insert_with(
                                    (millis_text.clone(), style_signature ^ 1),
                                    || Arc::new(TerminalTextRunCache::default()),
                                )
                                .0,
                        ),
                    ),
                    None => (None, None),
                };
                out.push(BatchedTextRun {
                    row: row_index,
                    col: start_col,
                    cells: TERMINAL_TIMESTAMP_MAIN_CELLS,
                    style: canvas_timestamp_text_run(&main_text, &self.theme, &self.metrics),
                    custom_underline: None,
                    text: main_text,
                    fit: GridFit::Native,
                    cache: main_cache,
                });
                out.push(BatchedTextRun {
                    row: row_index,
                    col: start_col + TERMINAL_TIMESTAMP_MAIN_CELLS,
                    cells: TERMINAL_TIMESTAMP_MILLIS_CELLS,
                    style: canvas_timestamp_millis_text_run(
                        &millis_text,
                        &self.theme,
                        &self.metrics,
                    ),
                    custom_underline: None,
                    text: millis_text,
                    fit: GridFit::Native,
                    cache: millis_cache,
                });
            }
        }
    }

    fn frame_layout_dependencies(
        &self,
        visible_rows: &Range<usize>,
        mut hasher: CacheKeyHasher,
    ) -> CacheKeyHasher {
        visible_rows.start.hash(&mut hasher);
        visible_rows.end.hash(&mut hasher);
        self.viewport_rows.hash(&mut hasher);
        let painted_limit = self.painted_row_limit();
        painted_limit.hash(&mut hasher);
        self.metrics
            .letter_spacing
            .map(|value| f32::from(value).to_bits())
            .hash(&mut hasher);
        f32::from(self.metrics.primary_ascent)
            .to_bits()
            .hash(&mut hasher);
        f32::from(self.metrics.primary_descent)
            .to_bits()
            .hash(&mut hasher);
        self.highlight_ui_colors().hash(&mut hasher);

        // Wrapped text is keyed separately so a patch can authenticate its
        // predecessor without treating changed context as a style change.
        if !self.command_marks.is_empty() {
            self.snapshot.cursor_row.hash(&mut hasher);
        }
        self.snapshot.display_offset.hash(&mut hasher);
        self.snapshot.scrollback_lines.hash(&mut hasher);
        self.snapshot.rows.hash(&mut hasher);
        self.snapshot.lines.len().hash(&mut hasher);

        self.transient_command_highlight_signature.hash(&mut hasher);

        self.command_marks.len().hash(&mut hasher);
        if !self.command_marks.is_empty() {
            self.command_marks.as_ptr().hash(&mut hasher);
        }
        self.command_marks
            .first()
            .map(|mark| {
                (
                    mark.command_id.as_str(),
                    mark.start_line,
                    mark.end_line,
                    mark.is_closed,
                    mark.exit_code,
                    mark.stale,
                    mark.finished_at,
                )
            })
            .hash(&mut hasher);
        self.command_marks
            .last()
            .map(|mark| {
                (
                    mark.command_id.as_str(),
                    mark.start_line,
                    mark.end_line,
                    mark.is_closed,
                    mark.exit_code,
                    mark.stale,
                    mark.finished_at,
                )
            })
            .hash(&mut hasher);
        self.selected_command_mark_id.hash(&mut hasher);
        self.hovered_command_mark_id.hash(&mut hasher);
        self.collapsed_commands.ids().len().hash(&mut hasher);
        self.collapsed_commands.digest.hash(&mut hasher);
        self.fold_rotations.len().hash(&mut hasher);
        let mut rotation_acc = 0u64;
        for (id, rotation) in &self.fold_rotations {
            let mut item_hasher = new_cache_key_hasher();
            id.hash(&mut item_hasher);
            rotation.to_bits().hash(&mut item_hasher);
            rotation_acc = rotation_acc.wrapping_add(item_hasher.finish());
        }
        rotation_acc.hash(&mut hasher);

        self.compiled_rules
            .as_deref()
            .unwrap_or_default()
            .is_empty()
            .hash(&mut hasher);
        self.transient_command_highlight.is_some().hash(&mut hasher);
        self.semantic_coloring.hash(&mut hasher);
        self.semantic_shell.hash(&mut hasher);
        self.semantic_classification_signature.hash(&mut hasher);
        self.semantic_style_signature.hash(&mut hasher);
        self.semantic_scheme
            .as_ref()
            .map(|scheme| Arc::as_ptr(scheme) as usize)
            .hash(&mut hasher);

        let mut visible_image_count = 0usize;
        for image in &self.rendered_images {
            if image.snapshot.row < painted_limit
                && image.snapshot.row + image.snapshot.rows > visible_rows.start
                && image.snapshot.row < visible_rows.end
            {
                visible_image_count += 1;
                image.snapshot.id.0.hash(&mut hasher);
                image.snapshot.version.hash(&mut hasher);
                image.snapshot.row.hash(&mut hasher);
                image.snapshot.col.hash(&mut hasher);
                image.snapshot.rows.hash(&mut hasher);
                image.snapshot.cols.hash(&mut hasher);
                image.snapshot.z_index.hash(&mut hasher);
                image.snapshot.clipped_rows.hash(&mut hasher);
                image.snapshot.source_x.hash(&mut hasher);
                image.snapshot.source_y.hash(&mut hasher);
                image.snapshot.source_width.hash(&mut hasher);
                image.snapshot.source_height.hash(&mut hasher);
                image.snapshot.pixel_width.hash(&mut hasher);
                image.snapshot.pixel_height.hash(&mut hasher);
                image.snapshot.placeholder.hash(&mut hasher);
                if let Some(s) = &image.snapshot.sixel {
                    (
                        s.serial,
                        s.page,
                        s.fixed,
                        s.clip_top,
                        s.clip_bottom,
                        s.clip_left,
                        s.clip_right,
                        s.column_offset,
                        s.background_rgb(),
                    )
                        .hash(&mut hasher);
                }
                if let Some(k) = &image.snapshot.kitty {
                    (
                        k.page,
                        k.clip_left,
                        k.clip_right,
                        k.unicode.as_ref().map(|r| (r.row, r.col, r.cols)),
                    )
                        .hash(&mut hasher);
                }
                image
                    .snapshot
                    .kitty
                    .as_ref()
                    .map(|placement| {
                        (
                            placement.serial,
                            placement.id,
                            placement.image_id,
                            placement.offset_x,
                            placement.offset_y,
                            placement.clip_top,
                            placement.clip_bottom,
                            placement.column_offset,
                            placement.hidden,
                            placement.scaled,
                        )
                    })
                    .hash(&mut hasher);
                image
                    .render_image
                    .as_ref()
                    .map(|img| Arc::as_ptr(img) as usize)
                    .hash(&mut hasher);
                image.playback.frame.hash(&mut hasher);
            }
        }
        visible_image_count.hash(&mut hasher);

        self.row_timestamps.is_some().hash(&mut hasher);
        self.timestamp_precision.hash(&mut hasher);
        self.line_numbers_enabled.hash(&mut hasher);
        if self.row_timestamps.is_some() || self.line_numbers_enabled {
            self.theme.foreground.hash(&mut hasher);
        }
        if self.line_numbers_enabled {
            terminal_line_number_digits(self.gutter_buffer_lines).hash(&mut hasher);
            self.line_number_origin.hash(&mut hasher);
            self.last_numbered_row().hash(&mut hasher);
        }
        hasher
    }

    pub(super) fn cached_layout_for_bounds(
        &self,
        bounds: Bounds<Pixels>,
    ) -> Arc<TerminalElementLayout> {
        let Some(cache) = &self.layout_cache else {
            return Arc::new(self.base_layout_for_rows(
                self.visible_rows_for_bounds(bounds),
                None,
                self.row_layout_style_hasher(),
            ));
        };
        let visible_rows = self.visible_rows_for_bounds(bounds);
        let style = self.row_layout_style_hasher();
        let dependencies = self.frame_layout_dependencies(&visible_rows, style.clone());
        let frame_key_for = |signature: u64, context: u64| {
            let mut hasher = dependencies.clone();
            signature.hash(&mut hasher);
            context.hash(&mut hasher);
            hasher.finish()
        };
        let frame_key = frame_key_for(
            self.snapshot.lines.layout_signature(visible_rows.clone()),
            self.snapshot.context_signature(),
        );
        let mut cache = cache.borrow_mut();
        // Row identities and content belong to the frame key. A producer may
        // also retimestamp an unchanged row independently of terminal damage.
        let labels_match =
            |outside: &[Range<usize>]| match (&cache.frame_timestamps, &self.row_timestamps) {
                (None, None) => true,
                (Some(old), Some(new)) => {
                    Arc::ptr_eq(old, new)
                        || visible_rows.clone().all(|i| {
                            let index = outside.partition_point(|r| r.end <= i);
                            if outside.get(index).is_some_and(|r| r.contains(&i)) {
                                return true;
                            }
                            self.snapshot.lines.get(i).is_none_or(|row| {
                                let id = terminal_row_timestamp_identity(row);
                                old.get(id).map(|t| t.millis) == new.get(id).map(|t| t.millis)
                            })
                        })
                }
                _ => false,
            };
        if let Some((cached_key, layout)) = &cache.last_frame
            && *cached_key == frame_key
            && labels_match(&[])
        {
            let layout = Arc::clone(layout);
            if self.performance_metrics_enabled {
                cache.performance.text_frames_reused += 1;
            }
            #[cfg(feature = "bench")]
            {
                cache.performance.semantic_roles_micros = 0;
                cache.performance.links_micros = 0;
                cache.performance.highlights_micros = 0;
            }
            cache.record_cache_hits(
                visible_rows.len().max(1) as u64,
                self.performance_metrics_enabled,
            );
            return layout;
        }
        // Only patch a direct predecessor with identical non-text dependencies.
        // Reads may skip frames; generation proximity alone is not sufficient.
        let edit = self
            .snapshot
            .lines
            .layout_edit(&visible_rows)
            .filter(|edit| {
                labels_match(&edit.ranges)
                    && self.rendered_images.is_empty()
                    && cache.last_frame.as_ref().is_some_and(|(key, layout)| {
                        *key == frame_key_for(edit.previous_rows, edit.previous_context)
                            && layout.cached_rows.len() == visible_rows.len()
                    })
            });
        let layout = if let Some(edit) = edit {
            let (before, mut frame) = cache.last_frame.take().unwrap();
            let layout = Arc::make_mut(&mut frame);
            layout.frame_key = Some(frame_key);
            layout.patch = Some((before, edit.ranges.clone()));
            let retain = |rect: &TerminalRect| {
                let i = edit.ranges.partition_point(|r| r.end <= rect.row);
                edit.ranges.get(i).is_none_or(|r| r.start > rect.row)
            };
            layout.highlight_backgrounds.retain(retain);
            layout.highlight_underlines.retain(retain);
            layout.highlight_outlines.retain(retain);
            layout.timestamp_runs.retain(|run| {
                let i = edit.ranges.partition_point(|r| r.end <= run.row);
                edit.ranges.get(i).is_none_or(|r| r.start > run.row)
            });
            for range in edit.ranges.iter() {
                let patch =
                    self.base_layout_for_rows(range.clone(), Some(&mut cache), style.clone());
                for row in patch.cached_rows {
                    let index = row.row;
                    layout.cached_background_rows -=
                        usize::from(!layout.cached_rows[index].layout.backgrounds.is_empty());
                    layout.cached_background_rows +=
                        usize::from(!row.layout.backgrounds.is_empty());
                    let old = layout.cached_rows[index].layout.blink;
                    if row.layout.blink != old {
                        for (speed, count) in layout.blinking_rows.iter_mut().enumerate() {
                            *count -= usize::from(old & (1 << speed) != 0);
                            *count += usize::from(row.layout.blink & (1 << speed) != 0);
                        }
                    }
                    layout.cached_rows[index] = row;
                }
                layout
                    .highlight_backgrounds
                    .extend(patch.highlight_backgrounds);
                layout
                    .highlight_underlines
                    .extend(patch.highlight_underlines);
                layout.highlight_outlines.extend(patch.highlight_outlines);
                layout.command_mark_overlays = patch.command_mark_overlays;
                layout.timestamp_runs.extend(patch.timestamp_runs);
            }
            layout
                .timestamp_runs
                .sort_unstable_by_key(|run| (run.row, run.col));
            frame
        } else {
            let mut layout = self.base_layout_for_rows(visible_rows, Some(&mut cache), style);
            layout.frame_key = Some(frame_key);
            Arc::new(layout)
        };
        if self.performance_metrics_enabled {
            cache.performance.text_frames_built += 1;
        }
        cache.frame_timestamps = self.row_timestamps.clone();
        cache.last_frame = Some((frame_key, Arc::clone(&layout)));
        layout
    }

    pub(super) fn cached_highlight_layout_for_rows(
        &self,
        logical_lines: &TerminalLogicalLineIndex,
        semantic_roles: &FastHashMap<Range<usize>, SemanticLineRole>,
        cache: &mut TerminalLayoutCache,
    ) -> (
        TerminalHighlightLayout,
        Vec<(usize, Arc<TerminalHighlightLayout>)>,
    ) {
        let mut layout = TerminalHighlightLayout::empty();
        let mut cached = Vec::new();

        for logical_line in &logical_lines.lines {
            let semantic_role = semantic_roles.get(&logical_line.range).copied();
            let key =
                self.logical_highlight_cache_key_with_logical_line(logical_line, semantic_role);
            let relative_layout = if let Some(layout) = cache.highlights.get(&key) {
                cache.record_cache_access(true, self.performance_metrics_enabled);
                layout
            } else {
                // Classification is only needed when the visible layout cannot be reused.
                let active = semantic_role == Some(SemanticLineRole::Command)
                    && (logical_line
                        .context
                        .as_ref()
                        .is_some_and(|c| c.active_input)
                        || self.snapshot.lines[logical_line.range.clone()]
                            .iter()
                            .any(|row| row.active_input));
                let mut syntax = active.then(|| std::mem::take(&mut cache.command_syntax));
                let spans = logical_line.context.as_deref()
                    .filter(|_| self.semantic_coloring)
                    .map(|context| {
                        let role = semantic_role.unwrap_or(SemanticLineRole::Unknown);
                        cache.semantic_spans_for(
                            (context.signature, role, self.semantic_classification_signature),
                            || {
                                if let Some(parser) = syntax.as_mut() {
                                    return oxideterm_terminal_semantic::classify_with_session(
                                        &context.text, role, self.semantic_scheme(), self.semantic_shell, parser
                                    );
                                }
                                oxideterm_terminal_semantic::classify_line_with_compiled_scheme_and_shell(
                                    &context.text, role, self.semantic_scheme(), self.semantic_shell,
                                )
                            },
                        )
                    });
                let result = cache.get_or_insert_highlight_with(
                    key,
                    self.performance_metrics_enabled,
                    || {
                        self.highlight_layout_for_rows_with_spans(
                            logical_line,
                            logical_line.range.start,
                            semantic_role,
                            spans.as_deref().map(Vec::as_slice),
                            syntax.as_mut(),
                        )
                    },
                );
                if let Some(parser) = syntax {
                    cache.command_syntax = parser;
                }
                result
            };
            append_relative_highlight_layout(
                logical_line.range.start,
                &relative_layout,
                &mut layout,
            );
            cached.push((logical_line.range.start, relative_layout));
        }

        (layout, cached)
    }

    fn highlight_layout_for_logical_lines(
        &self,
        logical_lines: &TerminalLogicalLineIndex,
        roles: &FastHashMap<Range<usize>, SemanticLineRole>,
    ) -> TerminalHighlightLayout {
        let mut layout = TerminalHighlightLayout::empty();
        for logical_line in &logical_lines.lines {
            let mut line_layout = self.highlight_layout_for_rows_with_spans(
                logical_line,
                0,
                roles.get(&logical_line.range).copied(),
                None,
                None,
            );
            layout.backgrounds.append(&mut line_layout.backgrounds);
            layout.underlines.append(&mut line_layout.underlines);
            layout.outlines.append(&mut line_layout.outlines);
            layout.foregrounds.extend(line_layout.foregrounds);
        }
        layout
    }

    fn highlight_ui_colors(&self) -> (u32, u32) {
        self.transition_colors.as_ref().map_or(
            (self.theme.tokens.ui.error, self.theme.tokens.ui.warning),
            |transition| (transition.target_ui_error, transition.target_ui_warning),
        )
    }

    fn highlight_layout_for_rows_with_spans(
        &self,
        line: &TerminalLogicalLine,
        origin: usize,
        role: Option<SemanticLineRole>,
        spans: Option<&[oxideterm_terminal_semantic::SemanticSpan]>,
        syntax: Option<&mut oxideterm_terminal_semantic::CommandSyntax>,
    ) -> TerminalHighlightLayout {
        let (ui_error, ui_warning) = self.highlight_ui_colors();
        let transient = self
            .transient_command_highlight
            .as_ref()
            .filter(|_| line.transient)
            .map(|highlight| {
                (
                    highlight,
                    rgba((ui_warning << 8) | TRANSIENT_COMMAND_HIGHLIGHT_ALPHA).into(),
                )
            });
        let mut layout = TerminalHighlightLayout::empty();
        layout.origin = origin;
        let custom = !self
            .compiled_rules
            .as_deref()
            .unwrap_or_default()
            .is_empty()
            || transient.is_some();
        let visible = (custom || (self.semantic_coloring && line.context.is_none())).then(|| {
            build_line_with_context(&self.snapshot, line.range.clone(), line.context.as_deref())
        });
        if custom && let Some(text) = visible.as_ref() {
            append_highlights(
                text,
                self.compiled_rules.as_deref().unwrap_or_default(),
                transient,
                &mut layout,
            );
        }
        if self.semantic_coloring {
            let terminal_palette = self
                .transition_colors
                .as_ref()
                .map_or(self.theme.tokens.terminal, |transition| {
                    transition.target_terminal
                });
            let fallback = if spans.is_none()
                && let Some(parser) = syntax
                && let Some(visible) = visible.as_ref()
            {
                Some(oxideterm_terminal_semantic::classify_with_session(
                    &visible.text,
                    SemanticLineRole::Command,
                    self.semantic_scheme(),
                    self.semantic_shell,
                    parser,
                ))
            } else {
                None
            };
            let spans = spans.or(fallback.as_deref());
            append_terminal_semantics_with_palette(
                &self.snapshot,
                role.unwrap_or(SemanticLineRole::Unknown),
                line.range.clone(),
                line.context.as_deref(),
                visible.as_ref(),
                terminal_palette,
                ui_error,
                ui_warning,
                self.semantic_scheme(),
                self.semantic_shell,
                &mut layout,
                spans,
            );
        }
        layout
    }

    pub(super) fn logical_highlight_cache_key_with_logical_line(
        &self,
        logical_line: &TerminalLogicalLine,
        semantic_role: Option<SemanticLineRole>,
    ) -> TerminalLogicalHighlightCacheKey {
        let mut hasher = new_cache_key_hasher();
        self.snapshot.cols.hash(&mut hasher);
        self.highlight_rules_signature.hash(&mut hasher);
        if logical_line.transient {
            self.transient_command_highlight_signature.hash(&mut hasher);
        }
        // UI colors affect the cached line bands, not token classifications or row glyphs.
        if self.semantic_coloring {
            self.highlight_ui_colors().hash(&mut hasher);
        } else if logical_line.transient {
            self.highlight_ui_colors().1.hash(&mut hasher);
        }
        self.hash_semantic_layout(logical_line.range.clone(), semantic_role, &mut hasher);
        logical_line.signature.hash(&mut hasher);
        TerminalLogicalHighlightCacheKey {
            signature: hasher.finish(),
        }
    }

    pub(super) fn hash_semantic_layout(
        &self,
        rows: Range<usize>,
        semantic_role: Option<SemanticLineRole>,
        hasher: &mut impl Hasher,
    ) {
        self.semantic_style_signature.hash(hasher);
        if !self.semantic_coloring {
            return;
        }
        semantic_role
            .unwrap_or_else(|| {
                semantic_line_role_for_rows(&self.snapshot, &self.command_marks, rows)
            })
            .hash(hasher);
    }

    pub(super) fn logical_lines_for_rows(
        &self,
        visible_rows: Range<usize>,
    ) -> TerminalLogicalLineIndex {
        let visible_rows = visible_rows.start.min(self.snapshot.lines.len())
            ..visible_rows.end.min(self.snapshot.lines.len());
        let mut line_for_visible_row = vec![0; visible_rows.len()];
        let mut lines = Vec::new();
        let mut row_index = visible_rows.start;

        while row_index < visible_rows.end {
            let Some(range) = crate::highlight::logical_line_range(&self.snapshot, row_index)
            else {
                break;
            };
            let mut line = TerminalLogicalLine::new(&self.snapshot, range.clone());
            line.transient = self
                .transient_command_highlight
                .as_ref()
                .is_some_and(|highlight| {
                    logical_line_overlaps_transient_output(&self.snapshot, range.clone(), highlight)
                });
            let line_index = lines.len();
            let mapped_start = range.start.max(visible_rows.start);
            let mapped_end = range.end.min(visible_rows.end);
            line_for_visible_row
                [mapped_start - visible_rows.start..mapped_end - visible_rows.start]
                .fill(line_index);
            lines.push(line);
            row_index = range.end.max(row_index + 1);
        }

        TerminalLogicalLineIndex {
            visible_rows,
            line_for_visible_row,
            lines,
        }
    }

    pub(super) fn semantic_roles_for_lines(
        &self,
        logical_lines: &TerminalLogicalLineIndex,
        mut cache: Option<&mut TerminalLayoutCache>,
    ) -> FastHashMap<Range<usize>, SemanticLineRole> {
        if !self.semantic_coloring {
            return FastHashMap::new();
        }
        let mut roles = FastHashMap::new();
        if let Some(cache) = cache.as_deref_mut() {
            if cache
                .semantic_marks
                .as_ref()
                .is_none_or(|marks| !std::ptr::eq(marks.as_ptr(), Arc::as_ptr(&self.command_marks)))
            {
                cache.semantic_roles.entries.clear();
                cache.semantic_roles.insertion_order.clear();
                // Weak identity versions the immutable mark snapshot without keeping it alive.
                cache.semantic_marks = Some(Arc::downgrade(&self.command_marks));
            }
        }
        let viewport_start = self
            .snapshot
            .scrollback_lines
            .saturating_sub(self.snapshot.display_offset);
        // Layout already resolved wrapped ranges; sharing them avoids rescanning
        // the same logical line for each physical row in the viewport.
        for line in &logical_lines.lines {
            let classify = || {
                crate::semantic::semantic_role_with_context(
                    &self.snapshot,
                    &self.command_marks,
                    line.range.clone(),
                    line.context.as_deref(),
                )
            };
            let role = if let Some(cache) = cache
                .as_deref_mut()
                .filter(|_| !self.command_marks.is_empty() && line.context.is_none())
            {
                let active_input = self
                    .snapshot
                    .lines
                    .get(line.range.clone())
                    .unwrap_or(&[])
                    .iter()
                    .any(|row| row.active_input);
                let key = (
                    viewport_start.saturating_add(line.range.start),
                    viewport_start.saturating_add(line.range.end.saturating_sub(1)),
                    active_input,
                );
                cache.semantic_roles.get_or_insert_with(key, classify).0
            } else {
                classify()
            };
            roles.insert(line.range.clone(), role);
        }
        roles
    }
}

fn append_relative_highlight_layout(
    start_row: usize,
    cached: &TerminalHighlightLayout,
    layout: &mut TerminalHighlightLayout,
) {
    let mapped = |rect: &TerminalRect| TerminalRect {
        row: start_row + (rect.row - cached.origin),
        ..rect.clone()
    };
    layout
        .backgrounds
        .extend(cached.backgrounds.iter().map(mapped));
    layout
        .underlines
        .extend(cached.underlines.iter().map(mapped));
    layout.outlines.extend(cached.outlines.iter().map(mapped));
}

fn hash_highlight_rules(rules: &[TerminalHighlightRule], hasher: &mut impl Hasher) {
    rules.len().hash(hasher);
    for rule in rules {
        rule.id.hash(hasher);
        rule.pattern.hash(hasher);
        rule.is_regex.hash(hasher);
        rule.case_sensitive.hash(hasher);
        rule.foreground.hash(hasher);
        rule.background.hash(hasher);
        match rule.render_mode {
            TerminalHighlightRenderMode::Background => 0u8,
            TerminalHighlightRenderMode::Underline => 1,
            TerminalHighlightRenderMode::Outline => 2,
        }
        .hash(hasher);
        match rule.match_scope {
            crate::theme::TerminalHighlightMatchScope::Match => 0u8,
            crate::theme::TerminalHighlightMatchScope::LogicalLine => 1,
        }
        .hash(hasher);
        rule.preserve_background.hash(hasher);
        rule.enabled.hash(hasher);
        rule.priority.hash(hasher);
    }
}

pub(super) fn terminal_highlight_rules_signature(rules: &[TerminalHighlightRule]) -> u64 {
    let mut hasher = new_cache_key_hasher();
    hash_highlight_rules(rules, &mut hasher);
    hasher.finish()
}

pub(super) fn terminal_transient_command_highlight_signature(
    highlight: Option<&TransientCommandHighlight>,
) -> u64 {
    let mut hasher = new_cache_key_hasher();
    highlight.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn terminal_semantic_classification_signature(
    enabled: bool,
    scheme: &CompiledSemanticScheme,
    shell: SemanticShellDialect,
) -> u64 {
    let mut hasher = new_cache_key_hasher();
    enabled.hash(&mut hasher);
    if enabled {
        scheme.signature().hash(&mut hasher);
        shell.hash(&mut hasher);
    }
    hasher.finish()
}

pub(super) fn terminal_semantic_style_signature_from_palette(
    enabled: bool,
    terminal: oxideterm_theme::TerminalTheme,
    scheme: &CompiledSemanticScheme,
    shell: SemanticShellDialect,
) -> u64 {
    let mut hasher = new_cache_key_hasher();
    enabled.hash(&mut hasher);
    if enabled {
        terminal.red.hash(&mut hasher);
        terminal.bright_red.hash(&mut hasher);
        terminal.green.hash(&mut hasher);
        terminal.bright_green.hash(&mut hasher);
        terminal.yellow.hash(&mut hasher);
        terminal.bright_yellow.hash(&mut hasher);
        terminal.blue.hash(&mut hasher);
        terminal.bright_blue.hash(&mut hasher);
        terminal.magenta.hash(&mut hasher);
        terminal.bright_magenta.hash(&mut hasher);
        terminal.cyan.hash(&mut hasher);
        terminal.bright_cyan.hash(&mut hasher);
        terminal.bright_black.hash(&mut hasher);
        scheme.signature().hash(&mut hasher);
        shell.hash(&mut hasher);
    }
    hasher.finish()
}

fn command_mark_overlays_for_rows(
    snapshot: &TerminalSnapshot,
    marks: &[CommandMarkAnnotation],
    selected_command_mark_id: Option<&str>,
    hovered_command_mark_id: Option<&str>,
    collapsed_commands: &HashSet<String>,
    fold_rotations: &HashMap<String, f32>,
) -> Vec<TerminalCommandMarkOverlay> {
    let viewport_start = snapshot
        .scrollback_lines
        .saturating_sub(snapshot.display_offset);
    let viewport_end = viewport_start.saturating_add(snapshot.lines.len().saturating_sub(1));
    let total_lines = snapshot.scrollback_lines.saturating_add(snapshot.rows);
    let mut overlays = Vec::new();

    for mark in marks {
        let start_line = mark.start_line;
        let end_line = mark.end_line.unwrap_or_else(|| {
            if mark.has_output_start {
                return snapshot_absolute_cursor_line(snapshot).max(mark.start_line);
            }
            snapshot_prompt_block_start_line(snapshot, snapshot_absolute_cursor_line(snapshot))
                .saturating_sub(1)
                .max(mark.start_line)
        });
        if end_line < start_line || end_line < viewport_start || start_line > viewport_end {
            continue;
        }

        let selected = selected_command_mark_id == Some(mark.command_id.as_str());
        let hovered = !selected && hovered_command_mark_id == Some(mark.command_id.as_str());
        let visible_start_line = start_line.max(viewport_start);
        let visible_end_line = end_line.min(viewport_end);
        let collapsed = collapsed_commands.contains(&mark.command_id);
        let foldable = collapsed
            || mark
                .foldable_output
                .as_ref()
                .is_some_and(|range| range.end <= total_lines);
        let fold_rotation = fold_rotations
            .get(&mark.command_id)
            .copied()
            .unwrap_or(if collapsed { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        overlays.push(TerminalCommandMarkOverlay {
            start_row: visible_start_line.saturating_sub(viewport_start),
            end_row: visible_end_line.saturating_sub(viewport_start),
            has_top: start_line >= viewport_start && !mark.command_line_clipped,
            has_bottom: end_line <= viewport_end,
            stale: mark.stale,
            selected,
            hovered,
            running: !mark.is_closed,
            exit_code: mark.exit_code,
            collapsed,
            foldable,
            fold_rotation,
        });
    }

    // Passive command edges should stay behind hover/selection fills when ranges overlap.
    overlays.sort_by_key(|overlay| (overlay.selected, overlay.hovered));
    overlays
}

fn snapshot_absolute_cursor_line(snapshot: &TerminalSnapshot) -> usize {
    snapshot
        .scrollback_lines
        .saturating_add(snapshot.cursor_row)
        .saturating_sub(snapshot.display_offset)
}

fn snapshot_prompt_block_start_line(snapshot: &TerminalSnapshot, command_line: usize) -> usize {
    if !snapshot_line_text(snapshot, command_line).is_some_and(is_likely_prompt_input_line) {
        return command_line;
    }

    let mut start_line = command_line;
    let min_line = command_line.saturating_sub(3);
    for line in (min_line..command_line).rev() {
        if !snapshot_line_text(snapshot, line).is_some_and(is_likely_prompt_preamble_line) {
            break;
        }
        start_line = line;
    }
    start_line
}

fn snapshot_line_text(snapshot: &TerminalSnapshot, absolute_line: usize) -> Option<String> {
    let viewport_start = snapshot
        .scrollback_lines
        .saturating_sub(snapshot.display_offset);
    let row = absolute_line.checked_sub(viewport_start)?;
    snapshot.lines.get(row).map(|line| line.text())
}

fn is_likely_prompt_input_line(text: String) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty()
        || trimmed.chars().next().is_some_and(|ch| {
            matches!(
                ch,
                '❯' | '➜' | 'λ' | '>' | '$' | '#' | '%' | '❮' | '›' | '»'
            )
        })
}

fn is_likely_prompt_preamble_line(text: String) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let has_private_use_glyph = trimmed
        .chars()
        .any(|ch| ('\u{e000}'..='\u{f8ff}').contains(&ch));
    let has_powerline_glyph = trimmed
        .chars()
        .any(|ch| matches!(ch, '' | '' | '' | ''));
    let has_ruler = has_repeated_ruler(trimmed);
    let has_clock = has_clock_like_text(trimmed);
    let has_prompt_context = trimmed.contains('@')
        || trimmed.contains('~')
        || trimmed.contains('/')
        || trimmed.contains('$');

    has_powerline_glyph
        || (has_private_use_glyph && (has_clock || has_ruler || has_prompt_context))
        || (has_ruler && (has_clock || has_prompt_context))
}

fn has_repeated_ruler(text: &str) -> bool {
    let mut count = 0;
    for ch in text.chars() {
        if matches!(ch, '·' | '•' | '∙' | '.') {
            count += 1;
            if count >= 6 {
                return true;
            }
        } else {
            count = 0;
        }
    }
    false
}

fn has_clock_like_text(text: &str) -> bool {
    text.split(|ch: char| !ch.is_ascii_digit() && ch != ':')
        .any(|part| {
            let pieces = part.split(':').collect::<Vec<_>>();
            match pieces.as_slice() {
                [hour, minute] | [hour, minute, ..] => {
                    (1..=2).contains(&hour.len()) && minute.len() == 2
                }
                _ => false,
            }
        })
}
