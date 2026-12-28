use super::*;
use std::ops::Range;

// One cache per terminal surface, independent of the window and other splits.
// Weak identities prevent an allocator address from masquerading as a cache hit.
#[derive(Default)]
pub(super) struct PanePaintCache {
    pub blink: [Option<TextBlink>; 2],
    pub base: Weak<TerminalElementLayout>,
    pub frame_key: Option<u64>,
    pub interaction: InteractionLayers,
    pub rows: Vec<Weak<TerminalRowLayout>>,
    pub geometry: Option<(
        gpui::Point<Pixels>,
        gpui::Point<Pixels>,
        gpui::GlyphEdgeEnhancement,
        bool,
        Option<usize>,
        [Pixels; 2],
    )>,
    pub text: gpui::PaintSegments,
    pub timestamps: gpui::PaintSegments,
    pub timestamp_origin: Option<gpui::Point<Pixels>>,
    pub backgrounds: gpui::PaintSegments,
    pub highlights: gpui::PaintSegments,
    pub edges: EdgeMask,
    pub spare_edges: EdgeMask,
}

// Dropping the pane cache or its last affected row cancels the clock.
pub(super) struct TextBlink {
    pub visibility: gpui::PaintVisibility,
    _task: gpui::Task<()>,
}

impl TextBlink {
    pub(super) fn new(window: &gpui::Window, cx: &gpui::App, millis: u64) -> Self {
        let visibility = gpui::PaintVisibility::new(window, true);
        let layer = visibility.clone();
        let task = cx.spawn(async move |cx| {
            let mut shown = true;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(millis))
                    .await;
                shown = !shown;
                cx.update(|cx| layer.set_visible(shown, cx));
            }
        });
        Self {
            visibility,
            _task: task,
        }
    }
}

// One flat bitmap per buffer, without a viewport-width limit. An empty
// buffer means the solid backdrop permits enhancement everywhere.
#[derive(Default)]
pub(crate) struct EdgeMask {
    cols: usize,
    words: Vec<u64>,
}

impl EdgeMask {
    pub(super) fn reset(&mut self, rows: usize, cols: usize) {
        self.cols = cols;
        self.words.clear();
        self.words.resize(rows * cols.div_ceil(64), 0);
    }

    pub(super) fn matches(&self, rows: usize, cols: usize) -> bool {
        self.cols == cols && self.words.len() == rows * cols.div_ceil(64)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub(super) fn row(&self, row: usize) -> &[u64] {
        let stride = self.cols.div_ceil(64);
        let start = row * stride;
        self.words.get(start..start + stride).unwrap_or_default()
    }

    pub(super) fn clear_row(&mut self, row: usize) {
        let stride = self.cols.div_ceil(64);
        let start = row * stride;
        self.words[start..start + stride].fill(0);
    }

    #[inline]
    fn masks(cols: usize, col: usize, cells: usize) -> impl Iterator<Item = (usize, u64)> {
        let end = col.saturating_add(cells).min(cols);
        let start = col.min(end);
        (start / 64..end.div_ceil(64)).map(move |i| {
            let left = start.saturating_sub(i * 64);
            let right = (i * 64 + 64).saturating_sub(end);
            (i, (u64::MAX << left) & (u64::MAX >> right))
        })
    }

    pub(super) fn exclude(&mut self, row: usize, col: usize, cells: usize) {
        let base = row * self.cols.div_ceil(64);
        if base >= self.words.len() {
            return;
        }
        for (i, mask) in Self::masks(self.cols, col, cells) {
            self.words[base + i] |= mask;
        }
    }

    // Report both excluded and clear cells for mixed word/selection runs.
    #[inline]
    pub(super) fn coverage(&self, row: usize, col: usize, cells: usize) -> (bool, bool) {
        let words = self.row(row);
        if words.is_empty() {
            return (false, true);
        }
        let mut excluded = false;
        let mut clear = false;
        for (i, mask) in Self::masks(self.cols, col, cells) {
            excluded |= words[i] & mask != 0;
            clear |= !words[i] & mask != 0;
            if excluded && clear {
                break;
            }
        }
        (excluded, clear)
    }
}

#[derive(Default)]
pub(super) struct InteractionLayers {
    pub selections: Vec<TerminalRect>,
    pub selection_matches: Vec<TerminalRect>,
    pub search: SearchOverlay,
    pub hover: Option<TerminalLinkRange>,
    pub link_spans: Vec<Range<usize>>,
    pub explicit_links: Vec<TerminalRect>,
    pub damage: Vec<bool>,
    selection: Option<TerminalSelection>,
    spans: Option<Vec<TerminalSelectionRange>>,
    selection_color: Option<Hsla>,
    pub selection_text: Option<Hsla>,
    highlight_key: Option<u64>,
    paths: bool,
}

#[derive(Default)]
pub(super) struct SearchOverlay {
    pub rects: Vec<TerminalRect>,
    pub markers: Vec<(f32, bool)>,
    result_ids: Vec<usize>,
    source: Option<Weak<[TerminalSearchMatch]>>,
    overview: Option<Weak<[TerminalSearchMatch]>>,
    folded_overview: Option<Weak<[i32]>>,
    overview_geometry: Option<(usize, usize, f32)>,
    query: Option<u64>,
    selected: Option<usize>,
    marker: Option<usize>,
}

fn changed<T>(source: &mut Option<Weak<[T]>>, matches: &Arc<[T]>) -> bool {
    if matches.is_empty() {
        return source.take().is_some();
    }
    if source
        .as_ref()
        .is_some_and(|s| std::ptr::eq(s.as_ptr(), Arc::as_ptr(matches)))
    {
        return false;
    }
    *source = Some(Arc::downgrade(matches));
    true
}

impl SearchOverlay {
    fn update<H: 'static>(
        &mut self,
        view: &TerminalElement<H>,
        rows: Range<usize>,
        new_frame: bool,
        damage: &mut [bool],
    ) {
        let snapshot = &view.snapshot;
        let selected = view.selected_search_match;
        let mut key = new_cache_key_hasher();
        view.search_matches_precomputed.hash(&mut key);
        view.search_query.hash(&mut key);
        view.scrollbar_search_matches.is_some().hash(&mut key);
        let key = key.finish();
        let rebuild =
            changed(&mut self.source, &view.search_matches) || new_frame || self.query != Some(key);
        if rebuild {
            self.query = Some(key);
            if !new_frame {
                for r in &self.rects {
                    damage[r.row] = true;
                }
            }
            self.rects.clear();
            self.result_ids.clear();
            if !view.search_matches_precomputed && view.search_matches.is_empty() {
                self.rects = map_rects_to_visual(
                    snapshot,
                    view.bidi_enabled,
                    search_match_rects_for_rows(snapshot, view.search_query.as_deref(), rows),
                );
            } else {
                let offset = if view.scrollbar_search_matches.is_some() {
                    0
                } else {
                    snapshot.display_offset
                };
                rows::visit_visual_rects(
                    snapshot,
                    view.bidi_enabled,
                    layout::indexed_matches(&view.search_matches, offset, rows, selected),
                    |index, rect| {
                        self.result_ids.push(index);
                        self.rects.push(rect);
                    },
                );
            }
            for r in &self.rects {
                damage[r.row] = true;
            }
        } else if self.selected != selected {
            // A result can wrap and can split again under bidi reordering.
            for index in [self.selected, selected].into_iter().flatten() {
                let start = self.result_ids.partition_point(|&id| id < index);
                let end = self.result_ids.partition_point(|&id| id <= index);
                for rect in &mut self.rects[start..end] {
                    rect.color = layout::search_color(selected == Some(index));
                }
            }
        }
        self.selected = selected;
        let history = snapshot.scrollback_lines;
        let height = view.viewport_rows as f32 * view.metrics.line_height_f32();
        let (matches, marker) = view
            .scrollbar_search_matches
            .as_ref()
            .map(|(hits, index)| (hits, *index))
            .unwrap_or((&view.search_matches, selected));
        let folded = view.folded_search_markers.as_ref();
        let mapping_changed = match folded {
            Some(lines) => changed(&mut self.folded_overview, lines),
            None => self.folded_overview.take().is_some(),
        };
        if view.search_query.as_deref().is_none_or(str::is_empty)
            || matches.is_empty()
            || height <= 0.0
        {
            self.overview = None;
            self.markers.clear();
        } else if changed(&mut self.overview, matches)
            || mapping_changed
            || self.overview_geometry != Some((history, view.viewport_rows, height))
        {
            self.markers = if let Some(lines) = folded {
                layout::line_markers(
                    lines.iter().copied(),
                    history,
                    view.viewport_rows,
                    height,
                    marker,
                )
            } else {
                search_scrollbar_markers(matches, history, view.viewport_rows, height, marker)
            };
            self.overview_geometry = Some((history, view.viewport_rows, height));
        } else if self.marker != marker {
            for index in [self.marker, marker].into_iter().flatten() {
                if let Some(found) = matches.get(index) {
                    let line = folded
                        .and_then(|lines| lines.get(index))
                        .copied()
                        .unwrap_or(found.line);
                    let top = layout::marker_top(line, history, view.viewport_rows, height);
                    if let Ok(at) = self.markers.binary_search_by(|(y, _)| y.total_cmp(&top)) {
                        self.markers[at].1 = marker == Some(index);
                    }
                }
            }
        }
        self.marker = marker;
    }
}

impl<H: 'static> TerminalElement<H> {
    pub(super) fn scrollbar_for_frame(&self) -> Option<TerminalScrollbar> {
        self.scrollbar_override.or_else(|| {
            terminal_scrollbar_for_viewport_display_offset(
                &self.snapshot,
                &self.metrics,
                self.viewport_rows,
                self.scrollbar_display_offset,
            )
        })
    }

    fn selection_span(
        &self,
        selection: Option<TerminalSelection>,
        row: usize,
    ) -> Option<Range<usize>> {
        let selection = selection?;
        let line = row as i32 - self.snapshot.display_offset as i32;
        let (first, last) = selection.normalized();
        if !(first.line..=last.line).contains(&line) {
            return None;
        }
        let cells = &self.snapshot.lines.get(row)?.cells;
        let (start, end) = if selection.mode == crate::selection::TerminalSelectionMode::Block {
            (
                first.col.min(last.col),
                first.col.max(last.col).saturating_add(1),
            )
        } else {
            (
                if first.line == line { first.col } else { 0 },
                if last.line == line {
                    last.col.saturating_add(1)
                } else {
                    cells.len()
                },
            )
        };
        let end = end.min(cells.len());
        (start < end).then_some(start..end)
    }

    // Only the pointed row can acquire a transient style. Persistent URLs
    // already have a style in the base. Keep explicit application colors.
    fn hover_spans(&self, link: &TerminalLinkRange) -> Vec<Range<usize>> {
        let Some(row) = self.snapshot.lines.get(link.row) else {
            return vec![];
        };
        if link.kind == TerminalLinkKind::Url
            || (link.kind == TerminalLinkKind::Path
                && (!self.detect_file_paths_as_links
                    || row.active_input
                    || link.detected_path_row_signature != Some(row.signature)))
        {
            return vec![];
        }
        let persistent = if let Some(cache) = &self.layout_cache {
            cache
                .borrow_mut()
                .persistent_at_row(&self.snapshot, link.row)
        } else {
            persistent_link_ranges_for_rows(&self.snapshot, link.row..link.row + 1)
        };
        let visual = self
            .bidi_enabled
            .then(|| visual_line_for_row_if_bidi(row))
            .flatten();
        let mut spans = Vec::new();
        for col in link.start_col..link.end_col.min(row.cells.len()) {
            let cell = &row.cells[col];
            if (cell.hyperlink().is_none() && !is_link_stylable_cell(cell))
                || link_should_be_styled(&persistent, None, link.row, col)
            {
                continue;
            }
            let at = visual
                .as_ref()
                .map_or(col, |v| v.visual_col_for_logical_col(col));
            spans.push(at..at + if cell.wide { 2 } else { 1 });
        }
        merge_spans(&mut spans);
        spans
    }
}

// Bidi text may put adjacent logical cells in disjoint visual intervals.
// Include the leading/trailing blanks and wide spacer cells in selections.
fn merge_spans(spans: &mut Vec<Range<usize>>) {
    spans.sort_unstable_by_key(|range| range.start);
    spans.dedup_by(|next, prev| {
        if next.start > prev.end {
            return false;
        }
        prev.end = prev.end.max(next.end);
        true
    });
}

impl InteractionLayers {
    pub(super) fn update<H: 'static>(
        &mut self,
        view: &TerminalElement<H>,
        rows: Range<usize>,
        new_frame: bool,
    ) {
        let rows = rows.start..rows.end.min(view.snapshot.lines.len());
        self.damage.resize(view.snapshot.lines.len(), false);
        self.damage.fill(new_frame);
        let mut key = new_cache_key_hasher();
        view.selection_highlight_query
            .as_deref()
            .map(|q| q.as_str())
            .hash(&mut key);
        view.theme.tokens.ui.warning.hash(&mut key);
        let key = key.finish();
        if new_frame || self.highlight_key != Some(key) {
            self.highlight_key = Some(key);
            let next = map_rects_to_visual(
                &view.snapshot,
                view.bidi_enabled,
                crate::highlight::selection_match_rects(
                    &view.snapshot,
                    view.selection_highlight_query.as_ref().map(|q| q.as_str()),
                    rows.clone(),
                    rgba((view.theme.tokens.ui.warning << 8) | TRANSIENT_COMMAND_HIGHLIGHT_ALPHA)
                        .into(),
                ),
            );
            if !new_frame {
                for r in self.selection_matches.iter().chain(&next) {
                    self.damage[r.row] = true;
                }
            }
            self.selection_matches = next;
        }
        self.search
            .update(view, rows.clone(), new_frame, &mut self.damage);
        if new_frame
            || self.paths != view.detect_file_paths_as_links
            || self.hover != view.hovered_link
        {
            for link in self.hover.iter().chain(view.hovered_link.iter()) {
                if let Some(dirty) = self.damage.get_mut(link.row) {
                    *dirty = true;
                }
            }
            self.paths = view.detect_file_paths_as_links;
            self.hover.clone_from(&view.hovered_link);
            self.explicit_links.clear();
            // OSC 8 groups can span disjoint labels and wrapped rows. Match
            // both attributes; the same ID alone does not authorize a URL.
            if let Some(link) = &self.hover
                && let Some(cell) = view
                    .snapshot
                    .lines
                    .get(link.row)
                    .and_then(|line| line.cells.get(link.start_col))
                && let Some(id) = cell.hyperlink_id()
                && cell.hyperlink() == Some(link.target.as_str())
            {
                let mut rects = Vec::new();
                for row in rows.clone() {
                    let line = &view.snapshot.lines[row];
                    if !line.hints.may_have_links() {
                        continue;
                    }
                    for span in crate::links::detect_osc8_ranges(row, line) {
                        if span.target == link.target
                            && line.cells[span.start_col].hyperlink_id() == Some(id)
                        {
                            rects.push(TerminalRect {
                                row,
                                col: span.start_col,
                                cells: span.end_col - span.start_col,
                                color: crate::style::link_color().opacity(0.18),
                                powerline_cutout: None,
                            });
                        }
                    }
                }
                self.explicit_links = map_rects_to_visual(&view.snapshot, view.bidi_enabled, rects);
            }
            self.link_spans = self
                .hover
                .as_ref()
                .filter(|link| rows.contains(&link.row))
                .map_or_else(Vec::new, |link| view.hover_spans(link));
        }
        let color = view
            .transition_colors
            .as_ref()
            .map_or(view.theme.selection_background, |t| {
                t.resolve_row_color(
                    TerminalTransitionColorKey::SelectionBackground,
                    t.target_selection_background,
                    terminal_background(&view.theme),
                )
            });
        let color = view
            .snapshot
            .selection_background()
            .map(to_hsla)
            .unwrap_or(color);
        let text = view.snapshot.selection_foreground().map(to_hsla);
        let reset = new_frame
            || text != self.selection_text
            || self.selection_color != Some(color)
            || self.spans != view.display_selection_spans;
        self.selection_color = Some(color);
        self.selection_text = text;
        if reset || self.selection != view.selection {
            if reset {
                for rect in &self.selections {
                    if let Some(dirty) = self.damage.get_mut(rect.row) {
                        *dirty = true;
                    }
                }
                self.selections.clear();
                self.spans.clone_from(&view.display_selection_spans);
            }
            if let Some(spans) = &self.spans {
                if reset {
                    let rects = spans
                        .iter()
                        .filter_map(|s| {
                            let row = usize::try_from(s.start_line).ok()?;
                            (rows.contains(&row) && s.end_col >= s.start_col).then(|| {
                                TerminalRect {
                                    row,
                                    col: s.start_col,
                                    cells: s.end_col - s.start_col + 1,
                                    color,
                                    powerline_cutout: None,
                                }
                            })
                        })
                        .collect();
                    self.selections = map_rects_to_visual(&view.snapshot, view.bidi_enabled, rects);
                    for r in &self.selections {
                        self.damage[r.row] = true;
                    }
                }
            } else if self.selection.is_some() || view.selection.is_some() {
                for row in rows {
                    let span = view.selection_span(view.selection, row);
                    if span
                        == (if reset {
                            None
                        } else {
                            view.selection_span(self.selection, row)
                        })
                    {
                        continue;
                    }
                    self.damage[row] = true;
                    let start = self.selections.partition_point(|r| r.row < row);
                    let end = self.selections.partition_point(|r| r.row <= row);
                    self.selections.drain(start..end);
                    let Some(span) = span else { continue };
                    let line = &view.snapshot.lines[row];
                    let rect = |span: Range<usize>| TerminalRect {
                        row,
                        col: span.start,
                        cells: span.len(),
                        color,
                        powerline_cutout: None,
                    };
                    if let Some(visual) = view
                        .bidi_enabled
                        .then(|| visual_line_for_row_if_bidi(line))
                        .flatten()
                    {
                        let mut ranges = span
                            .map(|col| {
                                let left = visual.visual_col_for_logical_col(col);
                                left..left + 1 + usize::from(line.cells[col].wide)
                            })
                            .collect::<Vec<_>>();
                        merge_spans(&mut ranges);
                        self.selections
                            .splice(start..start, ranges.into_iter().map(rect));
                    } else {
                        let end = span.end + usize::from(line.cells[span.end - 1].wide);
                        self.selections.insert(start, rect(span.start..end));
                    }
                }
            }
            self.selection = view.selection;
        }
    }
}
