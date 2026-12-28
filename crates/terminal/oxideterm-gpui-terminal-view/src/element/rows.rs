use super::*;

impl<H: 'static> TerminalElement<H> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn row_layout(
        &self,
        row_index: usize,
        row: &oxideterm_terminal_emulator::TerminalRow,
        highlight_layout: &TerminalHighlightLayout,
        link_ranges: &[TerminalLinkRange],
        inline_hover: Option<&TerminalLinkRange>,
        terminal_background: Hsla,
        previous: Option<&TerminalRowLayout>,
        cold: bool,
        privacy_peek_col: Option<usize>,
    ) -> TerminalRowLayout {
        let redacted_spans = redacted_col_ranges_for_row(
            row,
            oxideterm_gpui_ui::privacy_terminal_redaction(),
            privacy_peek_col,
        );
        let redacted_fg = if redacted_spans.is_empty() {
            Hsla::default()
        } else {
            let mut fg = Hsla::from(rgb(self.theme.foreground));
            fg.a = (fg.a * 0.6).max(0.35);
            fg
        };
        let redacted_bg = if redacted_spans.is_empty() {
            Hsla::default()
        } else {
            let mut bg = Hsla::from(rgb(self.theme.foreground));
            bg.a = 0.14;
            bg
        };
        // Visible link ranges are ordered by row. Restrict cell styling to this row so output in
        // other rows cannot multiply every character lookup in a link-dense terminal.
        let row_links_start = link_ranges.partition_point(|range| range.row < row_index);
        let row_links_end = row_links_start
            + link_ranges[row_links_start..].partition_point(|range| range.row == row_index);
        let link_ranges = &link_ranges[row_links_start..row_links_end];
        let mut backgrounds = Vec::new();
        let mut text_runs = Vec::new();
        let mut previous_runs = previous
            .into_iter()
            .flat_map(|row| row.text_runs.iter())
            .peekable();
        let mut spare = String::new();
        let mut blink = 0;
        let mut emit_run = |run: PendingTerminalRowTextRun, spare: &mut String| {
            while previous_runs.peek().is_some_and(|old| old.col < run.col) {
                previous_runs.next();
            }
            blink |= run.effects & 3;
            text_runs.push(run.finish(previous_runs.peek().copied(), spare, cold));
        };
        let mut remaining_links = link_ranges;
        let mut current_background: Option<TerminalRowRect> = None;
        let mut current_run: Option<PendingTerminalRowTextRun> = None;
        let mut current_run_is_drawing = false;
        let mut current_run_ascii = false;
        let mut current_run_redacted = false;
        let mut current_run_style_key: Option<CellTextRunStyleKey> = None;
        let visual_line = visual_line_for_row_with_bidi(row, self.bidi_enabled);
        let transition_colors = self.transition_colors.as_ref();

        let factor = row.hints.column_scale();
        for (col_index, cell) in row
            .cells
            .iter()
            .take((row.cells.len() / factor).max(1))
            .enumerate()
        {
            let paint_col = visual_line
                .as_ref()
                .map(|line| line.visual_col_for_logical_col(col_index))
                .unwrap_or(col_index)
                * factor;
            let (bg, bg_key) =
                resolve_cell_background(cell, &self.theme, terminal_background, transition_colors);
            let cell_width = if cell.wide { 2 } else { 1 } * factor;
            let cell_redacted =
                !redacted_spans.is_empty() && is_col_redacted(&redacted_spans, col_index);
            let (bg, bg_key) = if cell_redacted {
                (redacted_bg, TerminalTransitionColorKey::Static)
            } else {
                (bg, bg_key)
            };

            let foreground = highlight_layout.foreground_for_cell(row_index, col_index);
            let cutout = powerline_background_cutout(
                cell,
                self.transparent_background,
                foreground.is_some(),
            );
            let emits_background_rect = cell_redacted
                || (bg_key != TerminalTransitionColorKey::TerminalBackground
                    && (bg != terminal_background
                        || matches!(bg_key, TerminalTransitionColorKey::PaletteColor(_))));

            if let Some(ch) = cutout {
                if let Some(rect) = current_background.take() {
                    backgrounds.push(rect);
                }
                // Paint only the part outside the glyph; a full-cell quad would hide the image.
                if bg_key != TerminalTransitionColorKey::TerminalBackground
                    && (bg != terminal_background || cell.style_origin.background_explicit())
                {
                    backgrounds.push(TerminalRowRect {
                        col: paint_col,
                        cells: cell_width,
                        color: bg,
                        transition_key: bg_key,
                        powerline_cutout: Some(ch),
                    });
                }
            } else if emits_background_rect {
                extend_or_push_row_rect(
                    &mut current_background,
                    &mut backgrounds,
                    paint_col,
                    cell_width,
                    bg,
                    bg_key,
                );
            } else if let Some(rect) = current_background.take() {
                backgrounds.push(rect);
            }

            // DEC halves occupy separate grid rows; only OSC 66 owns cells below its anchor.
            if factor == 2 {
                if cell.ch != ' ' && cell.ch != '\0' {
                    let (fg, fg_key) = resolve_cell_foreground(cell, foreground, transition_colors);
                    let style = CellTextRunStyleKey::for_cell(cell, fg, false, &self.metrics.font);
                    let text = cell_text(cell, &mut spare);
                    let half = row.hints.rendition() > 1;
                    let block = oxideterm_terminal_emulator::SizedCell {
                        raster: cell
                            .extra()
                            .and_then(|e| e.sized.as_ref())
                            .and_then(|s| s.raster.clone()),
                        stretch: !half,
                        text: std::sync::Arc::from(text.as_str()),
                        x: 0,
                        y: u8::from(row.hints.rendition() == 3),
                        cols: cell_width as u8,
                        scale: if half { 2 } else { 1 },
                        numerator: 0,
                        denominator: 0,
                        horizontal: 2,
                        vertical: 0,
                    };
                    emit_run(
                        PendingTerminalRowTextRun {
                            sized: Some(Box::new(block)),
                            effects: cell.style_origin.effects(),
                            simple_han: false,
                            col: paint_col,
                            cells: cell_width,
                            style: style.into_text_run(
                                text.len(),
                                &self.metrics.font,
                                self.metrics.letter_spacing,
                            ),
                            text,
                            custom_underline: None,
                            transition_key: fg_key,
                        },
                        &mut spare,
                    );
                }
                continue;
            }
            if let Some(block) = cell.extra().and_then(|extra| extra.sized.as_ref()) {
                if let Some(run) = current_run.take() {
                    emit_run(run, &mut spare);
                }
                if block.x == 0 {
                    let (fg, fg_key) = resolve_cell_foreground(cell, foreground, transition_colors);
                    let style = CellTextRunStyleKey::for_cell(cell, fg, false, &self.metrics.font);
                    emit_run(
                        PendingTerminalRowTextRun {
                            sized: Some(Box::new(block.clone())),
                            effects: cell.style_origin.effects(),
                            simple_han: false,
                            col: paint_col,
                            cells: block.cols as usize,
                            text: block.text.to_string(),
                            style: style.into_text_run(
                                block.text.len(),
                                &self.metrics.font,
                                self.metrics.letter_spacing,
                            ),
                            custom_underline: None,
                            transition_key: fg_key,
                        },
                        &mut spare,
                    );
                }
                continue;
            }
            if visual_line.is_some() {
                continue;
            }

            // The trailing cell still contributes its background above.
            if cell.ch == ' '
                && cell.zerowidth().is_empty()
                && current_run
                    .as_ref()
                    .is_some_and(|run| run.simple_han && run.col + run.cells == col_index + 1)
            {
                continue;
            }

            if cutout.is_some() || cell.ch == '\u{10eeee}' {
                if let Some(run) = current_run.take() {
                    emit_run(run, &mut spare);
                }
                continue;
            }
            if cell.ch != ' '
                || !cell.zerowidth().is_empty()
                || cell.style_origin.effects() & 12 != 0
            {
                let (fg, fg_key) = if cell_redacted {
                    (redacted_fg, TerminalTransitionColorKey::Static)
                } else {
                    resolve_cell_foreground(cell, foreground, transition_colors)
                };
                // Cached ranges are non-overlapping and ordered by logical column.
                // Pointer-only overrides in standalone layouts keep explicit-link precedence.
                let link = !cell_redacted
                    && (cell.hyperlink().is_some() || is_link_stylable_cell(cell))
                    && if inline_hover.is_some() {
                        link_should_be_styled(link_ranges, inline_hover, row_index, col_index)
                    } else {
                        while remaining_links
                            .first()
                            .is_some_and(|l| l.end_col <= col_index)
                        {
                            remaining_links = &remaining_links[1..];
                        }
                        remaining_links.first().is_some_and(|l| {
                            l.start_col <= col_index && l.kind == TerminalLinkKind::Url
                        })
                    };
                let style_key = CellTextRunStyleKey::for_cell(cell, fg, link, &self.metrics.font);
                let custom_underline = if cell_redacted {
                    None
                } else {
                    custom_underline_for_cell(cell, fg, link)
                };
                let is_drawing = !cell_redacted
                    && cell.zerowidth().is_empty()
                    && cell_drawing::is_cell_drawing(cell.ch);
                if !cell_redacted
                    && cell.zerowidth().is_empty()
                    && powerline_separator(cell.ch).is_some()
                {
                    if let Some(run) = current_run.take() {
                        emit_run(run, &mut spare);
                    }
                    emit_run(
                        PendingTerminalRowTextRun {
                            sized: None,
                            effects: cell.style_origin.effects(),
                            col: col_index,
                            simple_han: false,
                            text: cell_text(cell, &mut spare),
                            cells: cell_width,
                            style: style_key.into_text_run(
                                cell_text_len(cell),
                                &self.metrics.font,
                                self.metrics.letter_spacing,
                            ),
                            custom_underline,
                            transition_key: fg_key,
                        },
                        &mut spare,
                    );
                    continue;
                }
                let simple_han = !cell_redacted && is_simple_han(cell);
                if let Some(run) = &mut current_run
                    && run.effects == cell.style_origin.effects()
                    && run.simple_han == simple_han
                    && current_run_style_key == Some(style_key)
                    && run.custom_underline == custom_underline
                    && run.transition_key == fg_key
                    && current_run_is_drawing == is_drawing
                    && current_run_redacted == cell_redacted
                    && (run.col + run.cells == col_index
                        || (!cell_redacted
                            && current_run_ascii
                            && can_bridge_spaces(
                                &row.cells,
                                run.col + run.cells,
                                col_index,
                                highlight_layout,
                                row_index,
                            )))
                {
                    // Materialize a gap only when a compatible word follows.
                    // Leading spaces and right-side padding never enter shaping.
                    let gap = col_index - (run.col + run.cells);
                    if gap != 0 {
                        run.text.extend(std::iter::repeat_n(' ', gap));
                        run.cells += gap;
                        run.style.len += gap;
                    }
                    if cell_redacted {
                        for _ in 0..cell_width {
                            run.text.push('•');
                        }
                        run.cells += cell_width;
                        run.style.len += '•'.len_utf8() * cell_width;
                    } else {
                        current_run_ascii &= plain_ascii(cell);
                        // Append directly to the existing run so ordinary rows do not
                        // allocate a temporary String or clone Font/Fallbacks per cell.
                        push_cell_text(&mut run.text, cell);
                        run.cells += cell_width;
                        run.style.len += cell_text_len(cell);
                    }
                    continue;
                }

                if let Some(run) = current_run.take() {
                    emit_run(run, &mut spare);
                }
                current_run_is_drawing = is_drawing;
                current_run_redacted = cell_redacted;
                // The editing row reuses unchanged word caches on each keystroke.
                // Decorations must not extend across previously unpainted blanks.
                current_run_ascii = !cell_redacted
                    && !row.active_input
                    && !is_drawing
                    && !link
                    && plain_ascii(cell)
                    && !cell.attrs.underline()
                    && !cell.attrs.strikeout()
                    && cell.style_origin.effects() == 0;
                current_run_style_key = Some(style_key);
                let (text, text_len) = if cell_redacted {
                    let masked = "•".repeat(cell_width);
                    let len = masked.len();
                    (masked, len)
                } else {
                    (cell_text(cell, &mut spare), cell_text_len(cell))
                };
                current_run = Some(PendingTerminalRowTextRun {
                    sized: None,
                    effects: cell.style_origin.effects(),
                    col: col_index,
                    simple_han,
                    text,
                    cells: cell_width,
                    style: style_key.into_text_run(
                        text_len,
                        &self.metrics.font,
                        self.metrics.letter_spacing,
                    ),
                    custom_underline,
                    transition_key: fg_key,
                });
            } else if !current_run_ascii && let Some(run) = current_run.take() {
                emit_run(run, &mut spare);
            }
        }

        if factor == 1
            && let Some(visual_line) = visual_line
        {
            push_visual_text_runs(
                row_index,
                row,
                visual_line,
                link_ranges,
                inline_hover,
                &self.metrics,
                transition_colors,
                self.transparent_background,
                highlight_layout,
                &redacted_spans,
                redacted_fg,
                &mut |run| emit_run(run, &mut spare),
            );
        }

        if let Some(rect) = current_background.take() {
            backgrounds.push(rect);
        }
        if let Some(run) = current_run.take() {
            emit_run(run, &mut spare);
        }

        TerminalRowLayout {
            blink,
            backgrounds,
            text_runs,
        }
    }

    pub(super) fn row_layout_style_hasher(&self) -> CacheKeyHasher {
        // Every row in this layout shares these settings. Preserve the hash state so only
        // row-dependent data is appended for each cache key, without repeating font hashing.
        let mut hasher = new_cache_key_hasher();
        self.snapshot.cols.hash(&mut hasher);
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
        if let Some(transition) = &self.transition_colors {
            // Keep row layouts cached under a transition-invariant key while live colors remap at paint time.
            true.hash(&mut hasher);
            transition.layout_signature.hash(&mut hasher);
        } else {
            false.hash(&mut hasher);
            self.theme.background.hash(&mut hasher);
            self.theme.foreground.hash(&mut hasher);
            self.theme.header_foreground.hash(&mut hasher);
        }
        self.transparent_background.hash(&mut hasher);
        self.bidi_enabled.hash(&mut hasher);
        self.highlight_rules_signature.hash(&mut hasher);
        let redaction = oxideterm_gpui_ui::privacy_terminal_redaction();
        redaction.is_active().hash(&mut hasher);
        if redaction.is_active() {
            redaction.redact_secrets.hash(&mut hasher);
            redaction.redact_endpoints.hash(&mut hasher);
        }
        hasher
    }

    pub(super) fn row_layout_cache_key_with_logical_line(
        &self,
        row_index: usize,
        logical_line: &TerminalLogicalLine,
        semantic_role: Option<SemanticLineRole>,
        style_hasher: &CacheKeyHasher,
    ) -> TerminalRowLayoutCacheKey {
        let mut hasher = style_hasher.clone();
        // The logical signature already covers every member's identity,
        // content and wrapping. Only its relative position distinguishes rows.
        (row_index - logical_line.range.start).hash(&mut hasher);
        logical_line.signature.hash(&mut hasher);
        self.hash_semantic_layout(logical_line.range.clone(), semantic_role, &mut hasher);
        if oxideterm_gpui_ui::privacy_terminal_redaction().is_active() {
            let peek_col = self
                .privacy_peek_cell
                .and_then(|(peek_row, col)| (peek_row == row_index).then_some(col));
            peek_col.hash(&mut hasher);
        }
        TerminalRowLayoutCacheKey {
            signature: hasher.finish(),
        }
    }

    pub(super) fn marked_text_run(&self, marked_col: usize) -> Option<BatchedTextRun> {
        let text = self.marked_text.as_ref()?;
        Some(BatchedTextRun {
            row: self.snapshot.cursor_row,
            col: marked_col,
            text: SharedString::from(text.to_string()),
            cells: text.cells_before(usize::MAX).max(1),
            style: canvas_marked_text_run(text, &self.theme, &self.metrics),
            custom_underline: None,
            fit: GridFit::Native,
            cache: None,
        })
    }

    pub(super) fn composition_caret(&self, marked_text: &BatchedTextRun) -> Option<TerminalCursor> {
        let caret_cells = self
            .marked_text_caret_utf16
            .and_then(|caret| {
                self.marked_text
                    .as_ref()
                    .map(|text| text.cells_before(caret))
            })
            .unwrap_or(marked_text.cells);
        // A bar keeps preedit glyphs readable when the IME caret sits between
        // composed characters, independent of the program's grid cursor shape.
        Some(TerminalCursor {
            row: marked_text.row,
            col: marked_text.col + caret_cells,
            shape: TerminalCursorShape::Bar,
        })
    }

    pub(super) fn ghost_text_run(&self, col: usize) -> Option<BatchedTextRun> {
        if self.marked_text.is_some() || self.snapshot.cursor_shape == TerminalCursorShape::Hidden {
            return None;
        }
        let text = self.ghost_text.as_deref().filter(|text| !text.is_empty())?;
        let remaining_cells = self.snapshot.cols.saturating_sub(col);
        if remaining_cells == 0 {
            return None;
        }

        let (visible_text, visible_cells) = ghost_text_prefix_for_cells(text, remaining_cells);
        if visible_text.is_empty() {
            return None;
        }

        Some(BatchedTextRun {
            row: self.snapshot.cursor_row,
            col,
            cells: visible_cells,
            style: canvas_ghost_text_run(&visible_text, &self.theme, &self.metrics),
            custom_underline: None,
            text: SharedString::from(visible_text),
            fit: GridFit::Native,
            cache: None,
        })
    }
}

fn ghost_text_prefix_for_cells(text: &str, max_cells: usize) -> (String, usize) {
    // Clipping and painting must agree on complete graphemes so a viewport edge
    // cannot split a joined emoji or detach a combining mark.
    let mut prefix = String::new();
    let mut cells = 0;
    for grapheme in text.graphemes(true) {
        let width = grapheme.width();
        if cells + width > max_cells {
            break;
        }
        prefix.push_str(grapheme);
        cells += width;
    }
    (prefix, cells)
}

fn visual_line_for_row_with_bidi(
    row: &oxideterm_terminal_emulator::TerminalRow,
    bidi_enabled: bool,
) -> Option<TerminalVisualLine> {
    // Ordinary rows use their logical cell order without allocating a visual map.
    if bidi_enabled {
        visual_line_for_row_if_bidi(row)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_cached_row_layout(
    row_index: usize,
    row_layout: &TerminalRowLayout,
    transition_colors: Option<&TerminalTransitionColors>,
    live_terminal_background: Hsla,
    backgrounds: &mut Vec<TerminalRect>,
    text_runs: &mut Vec<BatchedTextRun>,
) {
    backgrounds.extend(row_layout.backgrounds.iter().map(|rect| TerminalRect {
        row: row_index,
        col: rect.col,
        cells: rect.cells,
        color: transition_colors.map_or(rect.color, |transition| {
            transition.resolve_row_color(rect.transition_key, rect.color, live_terminal_background)
        }),
        powerline_cutout: rect.powerline_cutout,
    }));
    text_runs.extend(row_layout.text_runs.iter().map(|run| {
        let mut style = run.style.clone();
        let mut custom_underline = run.custom_underline;
        if let Some(transition) = transition_colors {
            style.color = transition.resolve_row_color(
                run.transition_key,
                run.style.color,
                live_terminal_background,
            );
            if let Some(ul) = custom_underline.as_mut()
                && !ul.explicit_color
            {
                ul.color = style.color;
            }
        }
        BatchedTextRun {
            row: row_index,
            col: run.col,
            text: run.text.clone(),
            cells: run.cells,
            style,
            custom_underline,
            fit: run.fit,
            cache: run.cache.clone(),
        }
    }));
}

fn extend_or_push_row_rect(
    current: &mut Option<TerminalRowRect>,
    rects: &mut Vec<TerminalRowRect>,
    col: usize,
    cells: usize,
    color: Hsla,
    transition_key: TerminalTransitionColorKey,
) {
    if let Some(rect) = current
        && col <= rect.col + rect.cells
        && rect.col <= col + cells
        && rect.color == color
        && rect.transition_key == transition_key
    {
        // A wide glyph and its spacer overlap by one column. Union their
        // coverage instead of painting translucent selection color twice.
        let end = (rect.col + rect.cells).max(col + cells);
        rect.col = rect.col.min(col);
        rect.cells = end - rect.col;
        return;
    }

    if let Some(rect) = current.take() {
        rects.push(rect);
    }
    *current = Some(TerminalRowRect {
        col,
        cells,
        color,
        transition_key,
        powerline_cutout: None,
    });
}

pub(super) fn hash_row_content(
    row: &oxideterm_terminal_emulator::TerminalRow,
    hasher: &mut impl Hasher,
) {
    // The pane may assign a new line ID when a row re-enters the viewport.
    // The emulator's row ID survives that round trip; the signature tracks edits and styles.
    if row.source_id != 0 {
        true.hash(hasher);
        row.source_id.hash(hasher);
    } else {
        false.hash(hasher);
        row.line_id.hash(hasher);
    }
    row.signature.hash(hasher);
}

fn resolve_cell_background(
    cell: &TerminalCell,
    theme: &TerminalUiTheme,
    terminal_background: Hsla,
    transition_colors: Option<&TerminalTransitionColors>,
) -> (Hsla, TerminalTransitionColorKey) {
    if let Some(transition) = transition_colors {
        if !cell.style_origin.background_explicit() && cell.bg == transition.target_background {
            return (
                terminal_background,
                TerminalTransitionColorKey::TerminalBackground,
            );
        }
        if cell.style_origin.foreground_is_default_background()
            && cell.bg == transition.target_foreground
        {
            return (
                transition.target_foreground_hsla,
                TerminalTransitionColorKey::DefaultForeground,
            );
        }
        if cell.style_origin.background_explicit() && transition.map_ansi_color(cell.bg).is_some() {
            return (
                to_hsla(cell.bg),
                TerminalTransitionColorKey::PaletteColor(cell.bg),
            );
        }
        return (to_hsla(cell.bg), TerminalTransitionColorKey::Static);
    }
    if cell.bg == terminal_color_from_hex(theme.background) {
        (terminal_background, TerminalTransitionColorKey::Static)
    } else {
        (to_hsla(cell.bg), TerminalTransitionColorKey::Static)
    }
}

fn resolve_cell_foreground(
    cell: &TerminalCell,
    highlight_fg: Option<TerminalHighlightForeground>,
    transition_colors: Option<&TerminalTransitionColors>,
) -> (Hsla, TerminalTransitionColorKey) {
    if let Some(highlight_fg) = highlight_fg {
        if let Some(transition) = transition_colors
            && let Some(ansi) = highlight_fg.ansi_color
            && transition.map_ansi_color(ansi).is_some()
        {
            return (
                highlight_fg.color,
                TerminalTransitionColorKey::PaletteColor(ansi),
            );
        }
        return (highlight_fg.color, TerminalTransitionColorKey::Static);
    }
    if let Some(transition) = transition_colors {
        if cell.style_origin.foreground_is_default_background()
            && cell.fg == transition.target_background
        {
            return (
                transition.target_background_hsla,
                TerminalTransitionColorKey::TerminalBackground,
            );
        }
        if !cell.style_origin.foreground_explicit() {
            if cell.fg == transition.target_foreground {
                return (
                    transition.target_foreground_hsla,
                    TerminalTransitionColorKey::DefaultForeground,
                );
            }
            if cell.fg == transition.target_dim_foreground {
                return (
                    transition.target_dim_foreground_hsla,
                    TerminalTransitionColorKey::DefaultDimForeground,
                );
            }
            return (to_hsla(cell.fg), TerminalTransitionColorKey::Static);
        }
        if transition.map_ansi_color(cell.fg).is_some() {
            return (
                to_hsla(cell.fg),
                TerminalTransitionColorKey::PaletteColor(cell.fg),
            );
        }
        return (to_hsla(cell.fg), TerminalTransitionColorKey::Static);
    }
    (to_hsla(cell.fg), TerminalTransitionColorKey::Static)
}

#[allow(clippy::too_many_arguments)]
fn push_visual_text_runs(
    source_row_index: usize,
    row: &oxideterm_terminal_emulator::TerminalRow,
    visual_line: TerminalVisualLine,
    link_ranges: &[TerminalLinkRange],
    hovered_link: Option<&TerminalLinkRange>,
    metrics: &TerminalMetrics,
    transition_colors: Option<&TerminalTransitionColors>,
    transparent_background: bool,
    highlight_layout: &TerminalHighlightLayout,
    redacted_spans: &[Range<usize>],
    redacted_fg: Hsla,
    emit_run: &mut impl FnMut(PendingTerminalRowTextRun),
) {
    let mut current_run: Option<PendingTerminalRowTextRun> = None;
    let mut current_run_is_drawing = false;
    let mut current_run_style_key: Option<CellTextRunStyleKey> = None;
    for cluster in visual_line.clusters {
        let Some(cell) = row.cells.get(cluster.logical_col) else {
            continue;
        };
        if cell.extra().is_some_and(|e| e.sized.is_some()) {
            continue;
        }
        if (cell.ch == ' ' && cell.zerowidth().is_empty() && cell.style_origin.effects() & 12 == 0)
            || cell.ch == '\u{10eeee}'
        {
            if let Some(run) = current_run.take() {
                emit_run(run);
            }
            continue;
        }

        let cell_redacted =
            !redacted_spans.is_empty() && is_col_redacted(redacted_spans, cluster.logical_col);
        let text = if cell_redacted {
            "•".repeat(cluster.cells.max(1))
        } else {
            cluster.text
        };
        let bytes = text.len();
        let foreground =
            highlight_layout.foreground_for_cell(source_row_index, cluster.logical_col);
        if powerline_background_cutout(cell, transparent_background, foreground.is_some()).is_some()
        {
            if let Some(run) = current_run.take() {
                emit_run(run);
            }
            continue;
        }
        let (fg, fg_key) = if cell_redacted {
            (redacted_fg, TerminalTransitionColorKey::Static)
        } else {
            resolve_cell_foreground(cell, foreground, transition_colors)
        };
        let link = !cell_redacted
            && (cell.hyperlink().is_some() || is_link_stylable_cell(cell))
            && if hovered_link.is_none() {
                // Visual order need not be logical order for bidi clusters.
                let at = link_ranges.partition_point(|l| l.end_col <= cluster.logical_col);
                link_ranges.get(at).is_some_and(|l| {
                    l.start_col <= cluster.logical_col && l.kind == TerminalLinkKind::Url
                })
            } else {
                link_should_be_styled(
                    link_ranges,
                    hovered_link,
                    source_row_index,
                    cluster.logical_col,
                )
            };
        let style_key = CellTextRunStyleKey::for_cell(cell, fg, link, &metrics.font);
        let custom_underline = if cell_redacted {
            None
        } else {
            custom_underline_for_cell(cell, fg, link)
        };
        let is_drawing =
            !cell_redacted && cell.zerowidth().is_empty() && cell_drawing::is_cell_drawing(cell.ch);
        if !cell_redacted && cell.zerowidth().is_empty() && powerline_separator(cell.ch).is_some() {
            if let Some(run) = current_run.take() {
                emit_run(run);
            }
            emit_run(PendingTerminalRowTextRun {
                sized: None,
                effects: cell.style_origin.effects(),
                col: cluster.visual_col,
                simple_han: false,
                text,
                cells: cluster.cells,
                style: style_key.into_text_run(bytes, &metrics.font, metrics.letter_spacing),
                custom_underline,
                transition_key: fg_key,
            });
            continue;
        }

        let wide = cluster.cells > 1;
        let simple_han = !cell_redacted
            && cluster.cells == 2
            && !cluster.rtl
            && is_simple_han(cell)
            && text.len() == cell.ch.len_utf8();
        if (!wide || simple_han)
            && let Some(run) = &mut current_run
            && run.effects == cell.style_origin.effects()
            && run.simple_han == simple_han
            && run.col + run.cells == cluster.visual_col
            && current_run_style_key == Some(style_key)
            && run.custom_underline == custom_underline
            && run.transition_key == fg_key
            && current_run_is_drawing == is_drawing
        {
            run.text.push_str(&text);
            run.cells += cluster.cells;
            run.style.len += text.len();
            continue;
        }

        if let Some(run) = current_run.take() {
            emit_run(run);
        }
        let run = PendingTerminalRowTextRun {
            sized: None,
            effects: cell.style_origin.effects(),
            col: cluster.visual_col,
            simple_han,
            text,
            cells: cluster.cells,
            style: style_key.into_text_run(bytes, &metrics.font, metrics.letter_spacing),
            custom_underline,
            transition_key: fg_key,
        };
        if wide && !simple_han {
            emit_run(run);
        } else {
            current_run_is_drawing = is_drawing;
            current_run_style_key = Some(style_key);
            current_run = Some(run);
        }
    }

    if let Some(run) = current_run.take() {
        emit_run(run);
    }
}

fn redacted_col_ranges_for_row(
    row: &oxideterm_terminal_emulator::TerminalRow,
    config: oxideterm_gpui_ui::TerminalRedactionConfig,
    peek_col: Option<usize>,
) -> Vec<Range<usize>> {
    if !config.is_active() {
        return Vec::new();
    }
    let mut row_text = String::with_capacity(row.cells.len());
    let mut cell_spans: Vec<(usize, usize, usize)> = Vec::with_capacity(row.cells.len());
    for (col_idx, cell) in row.cells.iter().enumerate() {
        if cell.ch == '\u{10eeee}' || cell.ch == '\0' {
            continue;
        }
        let width = if cell.wide { 2 } else { 1 };
        cell_spans.push((row_text.len(), col_idx, width));
        row_text.push(cell.ch);
    }
    if row_text.trim().is_empty() {
        return Vec::new();
    }
    let byte_spans = oxideterm_gpui_ui::find_sensitive_spans(
        &row_text,
        config.redact_secrets,
        config.redact_endpoints,
    );
    if byte_spans.is_empty() {
        return Vec::new();
    }
    let mut col_spans = Vec::with_capacity(byte_spans.len());
    for span in byte_spans {
        let start_idx = cell_spans.partition_point(|&(byte_off, _, _)| byte_off < span.start);
        let end_idx = cell_spans.partition_point(|&(byte_off, _, _)| byte_off < span.end);
        if start_idx >= end_idx || start_idx >= cell_spans.len() {
            continue;
        }
        let start_col = cell_spans[start_idx].1;
        let (_, last_col, last_width) = cell_spans[end_idx - 1];
        let end_col = last_col + last_width;
        if peek_col.is_some_and(|col| (start_col..end_col).contains(&col)) {
            continue;
        }
        col_spans.push(start_col..end_col);
    }
    col_spans
}

fn is_col_redacted(spans: &[Range<usize>], col: usize) -> bool {
    spans.iter().any(|range| range.contains(&col))
}

pub(super) fn map_rects_to_visual(
    snapshot: &TerminalSnapshot,
    bidi_enabled: bool,
    rects: Vec<TerminalRect>,
) -> Vec<TerminalRect> {
    if !bidi_enabled {
        let mut rects = rects;
        rects.retain_mut(|rect| {
            let Some(row) = snapshot.lines.get(rect.row) else {
                return false;
            };
            let scale = row.hints.column_scale();
            rect.col *= scale;
            rect.cells *= scale;
            true
        });
        return rects;
    }
    let mut mapped = Vec::with_capacity(rects.len());
    visit_visual_rects(
        snapshot,
        bidi_enabled,
        rects.into_iter().map(|r| ((), r)),
        |_, r| mapped.push(r),
    );
    mapped
}

pub(super) fn visit_visual_rects<K: Copy>(
    snapshot: &TerminalSnapshot,
    bidi_enabled: bool,
    rects: impl Iterator<Item = (K, TerminalRect)>,
    mut push: impl FnMut(K, TerminalRect),
) {
    let mut mapped_row = None;
    let mut visual_line = None;
    for (key, rect) in rects {
        let Some(row) = snapshot.lines.get(rect.row) else {
            continue;
        };
        if mapped_row != Some(rect.row) {
            // Dense matches share a row; bidi detection and mapping only need to run once for it.
            visual_line = visual_line_for_row_with_bidi(row, bidi_enabled);
            mapped_row = Some(rect.row);
        }
        let Some(visual_line) = &visual_line else {
            let s = row.hints.column_scale();
            push(
                key,
                TerminalRect {
                    col: rect.col * s,
                    cells: rect.cells * s,
                    ..rect
                },
            );
            continue;
        };

        for range in visual_line.visual_rects_for_logical_range(rect.col..rect.col + rect.cells) {
            push(
                key,
                TerminalRect {
                    row: rect.row,
                    col: range.start * row.hints.column_scale(),
                    cells: range.end.saturating_sub(range.start) * row.hints.column_scale(),
                    color: rect.color,
                    powerline_cutout: rect.powerline_cutout,
                },
            );
        }
    }
}

fn plain_ascii(cell: &TerminalCell) -> bool {
    cell.ch.is_ascii_graphic() && !cell.wide && cell.extra().is_none()
}

fn can_bridge_spaces(
    cells: &[TerminalCell],
    start: usize,
    end: usize,
    highlights: &TerminalHighlightLayout,
    row: usize,
) -> bool {
    if start >= end {
        return false;
    }
    let left = &cells[start - 1];
    let color = highlights.foreground_for_cell(row, start - 1);
    // The first cell of the next word has already passed the run style
    // check. Include the intervening blanks in the color and metadata check.
    cells[start..=end].iter().enumerate().all(|(i, cell)| {
        !cell.wide
            && cell.extra().is_none()
            && cell.fg == left.fg
            && cell.bg == left.bg
            && cell.attrs == left.attrs
            && cell.style_origin == left.style_origin
            && highlights.foreground_for_cell(row, start + i) == color
    }) && cells[end..]
        .iter()
        .take_while(|cell| cell.ch != ' ' || !cell.zerowidth().is_empty())
        .all(plain_ascii)
}

fn is_simple_han(cell: &oxideterm_terminal_emulator::TerminalCell) -> bool {
    cell.wide
        && matches!(cell.ch, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
        && cell.zerowidth().is_empty()
}

fn cell_text(cell: &oxideterm_terminal_emulator::TerminalCell, spare: &mut String) -> String {
    let mut text = std::mem::take(spare);
    text.reserve(cell_text_len(cell));
    push_cell_text(&mut text, cell);
    text
}

fn push_cell_text(text: &mut String, cell: &oxideterm_terminal_emulator::TerminalCell) {
    text.push(cell.ch);
    text.push_str(cell.zerowidth());
}

fn cell_text_len(cell: &oxideterm_terminal_emulator::TerminalCell) -> usize {
    cell.ch.len_utf8() + cell.zerowidth().len()
}
