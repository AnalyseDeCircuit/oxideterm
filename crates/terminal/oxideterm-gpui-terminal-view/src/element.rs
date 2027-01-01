use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    hash::{BuildHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
    sync::{Arc, LazyLock, OnceLock, Weak},
    time::Duration,
};

use foldhash::{
    HashMap as FastHashMap, HashMapExt,
    quality::{FoldHasher, RandomState as CacheKeyHasherState},
};
use gpui::{
    App, Bounds, ContentMask, CursorStyle, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, Instant, LayoutId, LineLayout, LinePaintCache, Pixels, SharedString, Style,
    TextRun, Window, fill, point, px, relative, rgb, rgba, size,
};
use oxideterm_terminal_emulator::{
    TerminalCell, TerminalCursorShape, TerminalSearchMatch, TerminalSelectionRange,
    TerminalSnapshot,
};
use oxideterm_terminal_semantic::{
    CompiledSemanticScheme, SemanticLineRole, SemanticScheme, SemanticShellDialect,
    compiled_builtin_scheme,
};
use oxideterm_terminal_unicode::{TerminalVisualLine, visual_line_for_row_if_bidi};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroizing;

use crate::highlight::{
    RuntimeHighlightRule, TerminalHighlightForeground, TerminalHighlightLayout, append_highlights,
    build_line_with_context, build_runtime_rules, logical_line_overlaps_transient_output,
};
use crate::links::*;
use crate::selection::TerminalSelection;
use crate::semantic::{append_terminal_semantics_with_palette, semantic_line_role_for_rows};
use crate::{
    CommandMarkAnnotation, TerminalElementInput, TerminalRenderedImage, TerminalRowTimestampStore,
    TransientCommandHighlight,
};
use crate::{metrics::*, theme::*};

mod cell_drawing;
mod frame;
mod interaction;
pub(crate) use interaction::EdgeMask;
use interaction::{InteractionLayers, PanePaintCache};
mod rows;
use frame::{
    terminal_highlight_rules_signature, terminal_semantic_classification_signature,
    terminal_semantic_style_signature_from_palette, terminal_transient_command_highlight_signature,
};
use rows::{append_cached_row_layout, hash_row_content, map_rects_to_visual};
mod layout;
mod paint;

// Render cache key signatures stay process-local while all frames share one seed.
type CacheKeyHasher = FoldHasher<'static>;

static CACHE_KEY_HASHER_STATE: LazyLock<CacheKeyHasherState> =
    LazyLock::new(CacheKeyHasherState::default);

fn new_cache_key_hasher() -> CacheKeyHasher {
    CACHE_KEY_HASHER_STATE.build_hasher()
}

const TERMINAL_ROW_LAYOUT_CACHE_CAPACITY: usize = 512;
const TERMINAL_HIGHLIGHT_CACHE_CAPACITY: usize = 128;
const TERMINAL_SEMANTIC_SPAN_CACHE_BUDGET: usize = 65_536;
const TERMINAL_LINK_CACHE_CAPACITY: usize = 512;
const TERMINAL_TIMESTAMP_CACHE_CAPACITY: usize = 256;
const TRANSIENT_COMMAND_HIGHLIGHT_ALPHA: u32 = 0x52;

pub use crate::style::*;
pub use crate::style::{
    canvas_ghost_text_run as ghost_text_run, canvas_marked_text_run as marked_text_run,
    canvas_text_run_for_cell as text_run_for_cell, canvas_timestamp_text_run as timestamp_text_run,
};
pub use layout::*;
use paint::*;
pub use paint::{TerminalGhostTextSegment, TerminalPreedit, ghost_text_grid_segments};

type CursorTrailUpdate = Box<dyn FnMut(&Window, &App) -> Option<TerminalCursorTrail>>;

#[derive(Clone, Copy, Debug)]
pub struct TerminalLongLineHorizontalScroll {
    /// Full horizontal position, including columns removed before layout.
    pub total_offset_px: Pixels,
    /// Output overflow beyond the physical grid, excluding fixed gutters.
    pub max_scroll_px: Pixels,
    /// Horizontal offset for pinned gutters, active input and composition.
    pub pinned_offset_px: Pixels,
}

/// The fold set only changes on a mapping change, not on every paint.
#[derive(Clone, Default)]
pub struct CollapsedCommands {
    ids: Option<Arc<HashSet<String>>>,
    digest: u64,
}

impl From<HashSet<String>> for CollapsedCommands {
    fn from(ids: HashSet<String>) -> Self {
        if ids.is_empty() {
            return Self::default();
        }
        let digest = ids.iter().fold(0u64, |acc, id| {
            let mut item = new_cache_key_hasher();
            id.hash(&mut item);
            acc.wrapping_add(item.finish())
        });
        Self {
            ids: Some(Arc::new(ids)),
            digest,
        }
    }
}

impl CollapsedCommands {
    fn ids(&self) -> &HashSet<String> {
        static EMPTY: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
        self.ids.as_deref().unwrap_or(&EMPTY)
    }
}

pub struct TerminalElement<H> {
    long_line_horizontal_scroll: Option<TerminalLongLineHorizontalScroll>,
    scrollbar_override: Option<TerminalScrollbar>,
    display_selection_spans: Option<Vec<TerminalSelectionRange>>,
    scrollbar_search_matches: Option<(Arc<[TerminalSearchMatch]>, Option<usize>)>,
    folded_search_markers: Option<Arc<[i32]>>,
    snapshot: TerminalSnapshot,
    rendered_images: Vec<TerminalRenderedImage>,
    selection: Option<TerminalSelection>,
    metrics: TerminalMetrics,
    theme: TerminalUiTheme,
    transition_colors: Option<TerminalTransitionColors>,
    dilation_settle_row: Option<usize>,
    cursor_visible: bool,
    cursor_layer: Option<gpui::PaintVisibility>,
    cursor_trail: Option<(TerminalCursorTrail, CursorTrailUpdate)>,
    marked_text: Option<Arc<TerminalPreedit>>,
    marked_text_caret_utf16: Option<usize>,
    ghost_text: Option<String>,
    search_query: Option<String>,
    search_matches: Arc<[TerminalSearchMatch]>,
    search_matches_precomputed: bool,
    selection_highlight_query: Option<Arc<Zeroizing<String>>>,
    selected_search_match: Option<usize>,
    command_marks: Arc<[CommandMarkAnnotation]>,
    selected_command_mark_id: Option<String>,
    hovered_command_mark_id: Option<String>,
    highlight_rules: Arc<[TerminalHighlightRule]>,
    compiled_rules: Option<Arc<[RuntimeHighlightRule]>>,
    highlight_rules_signature: u64,
    transient_command_highlight: Option<TransientCommandHighlight>,
    transient_command_highlight_signature: u64,
    semantic_coloring: bool,
    semantic_scheme: Option<Arc<CompiledSemanticScheme>>,
    semantic_shell: SemanticShellDialect,
    semantic_classification_signature: u64,
    semantic_style_signature: u64,
    hovered_link: Option<TerminalLinkRange>,
    privacy_peek_cell: Option<(usize, usize)>,
    detect_file_paths_as_links: bool,
    bidi_enabled: bool,
    input: Option<TerminalElementInput<H>>,
    transparent_background: bool,
    row_timestamps: Option<Arc<TerminalRowTimestampStore>>,
    timestamp_precision: oxideterm_settings::TerminalTimestampPrecision,
    line_numbers_enabled: bool,
    line_number_origin: Option<usize>,
    gutter_buffer_lines: usize,
    layout_cache: Option<Rc<RefCell<TerminalLayoutCache>>>,
    performance_metrics_enabled: bool,
    viewport_rows: usize,
    scrollbar_display_offset: f32,
    scrollbar_visible: bool,
    scrollbar_active: bool,
    scrollbar_opacity: f32,
    scrollbar_emphasis: f32,
    scroll_y_offset: Pixels,
    scroll_x_offset: Pixels,
    command_mark_gutter_width: f32,
    command_mark_decorations: bool,
    collapsed_commands: CollapsedCommands,
    fold_rotations: HashMap<String, f32>,
}

#[allow(dead_code)]
#[derive(Clone)]
pub struct TerminalElementLayout {
    pub backgrounds: Vec<TerminalRect>,
    pub highlight_backgrounds: Vec<TerminalRect>,
    pub highlight_underlines: Vec<TerminalRect>,
    pub highlight_outlines: Vec<TerminalRect>,
    pub search_matches: Vec<TerminalRect>,
    pub search_scrollbar_markers: Vec<(f32, bool)>,
    pub selection_matches: Vec<TerminalRect>,
    pub command_mark_overlays: Vec<TerminalCommandMarkOverlay>,
    pub selections: Vec<TerminalRect>,
    pub images: Vec<TerminalImageLayout>,
    pub text_runs: Vec<BatchedTextRun>,
    pub timestamp_runs: Vec<BatchedTextRun>,
    pub marked_text: Option<BatchedTextRun>,
    pub ghost_text: Option<BatchedTextRun>,
    pub ime_cursor_bounds: Option<Bounds<Pixels>>,
    pub cursor: Option<TerminalCursor>,
    pub scrollbar: Option<TerminalScrollbar>,
    cached_rows: Vec<CachedTerminalRowLayout>,
    cached_background_rows: usize,
    blinking_rows: [usize; 2],
    frame_key: Option<u64>,
    patch: Option<(u64, Arc<[Range<usize>]>)>,
}

impl TerminalElementLayout {
    fn has_edge_exclusions(&self, marks: bool, interaction: &InteractionLayers) -> bool {
        self.cached_background_rows != 0
            || !self.backgrounds.is_empty()
            || !self.highlight_backgrounds.is_empty()
            || !self.selection_matches.is_empty()
            || !self.search_matches.is_empty()
            || !self.selections.is_empty()
            || !interaction.selections.is_empty()
            || !interaction.selection_matches.is_empty()
            || !interaction.search.rects.is_empty()
            || (marks
                && self
                    .command_mark_overlays
                    .iter()
                    .any(|o| o.selected || o.hovered))
    }

    fn glyph_edge_exclusions(
        &self,
        mask: &mut EdgeMask,
        rows: usize,
        cols: usize,
        command_mark_decorations: bool,
        interaction: &InteractionLayers,
    ) {
        if !self.has_edge_exclusions(command_mark_decorations, interaction) {
            mask.reset(0, cols);
            return;
        }
        mask.reset(rows, cols);
        for rect in self
            .backgrounds
            .iter()
            .chain(&self.highlight_backgrounds)
            .chain(&self.selection_matches)
            .chain(&self.search_matches)
            .chain(&self.selections)
            .chain(&interaction.selections)
            .chain(&interaction.selection_matches)
            .chain(&interaction.search.rects)
        {
            mask.exclude(rect.row, rect.col, rect.cells);
        }
        if self.cached_background_rows != 0 {
            for cached_row in &self.cached_rows {
                for rect in &cached_row.layout.backgrounds {
                    mask.exclude(cached_row.row, rect.col, rect.cells);
                }
            }
        }
        if command_mark_decorations {
            for overlay in &self.command_mark_overlays {
                if overlay.selected || overlay.hovered {
                    for row in overlay.start_row..=overlay.end_row {
                        mask.exclude(row, 0, cols);
                    }
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct TerminalRect {
    pub row: usize,
    pub col: usize,
    pub cells: usize,
    pub color: Hsla,
    pub powerline_cutout: Option<char>,
}

#[derive(Clone)]
pub struct BatchedTextRun {
    pub row: usize,
    pub col: usize,
    pub text: SharedString,
    pub cells: usize,
    pub style: TextRun,
    pub custom_underline: Option<CustomUnderline>,
    fit: GridFit,
    cache: Option<Arc<TerminalTextRunCache>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GridFit {
    Native,
    JoinedAscii,
    DoubleCell,
}

#[derive(Default)]
struct TerminalTextRunCache {
    layout: OnceLock<Option<Arc<LineLayout>>>,
    paint: LinePaintCache,
    braille: Option<Box<paint::BrailleRunCache>>,
}

#[derive(Clone)]
pub struct TerminalImageLayout {
    pub image: TerminalRenderedImage,
}

#[derive(Clone)]
pub struct TerminalCommandMarkOverlay {
    pub start_row: usize,
    pub end_row: usize,
    pub has_top: bool,
    pub has_bottom: bool,
    pub stale: bool,
    pub selected: bool,
    pub hovered: bool,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub collapsed: bool,
    pub foldable: bool,
    pub fold_rotation: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalCursor {
    pub row: usize,
    pub col: usize,
    pub shape: TerminalCursorShape,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalCursorTrail {
    /// Four quad vertices in clockwise order, in grid-local logical pixels relative to grid origin.
    pub vertices: [(f32, f32); 4],
    /// 24-bit RGB color (`0xRRGGBB`).
    pub color: u32,
    /// Opacity in `0.0..=1.0`.
    pub opacity: f32,
}

/// Resolves the displayed visual column and cell span (1 or 2 for wide cells)
/// for a logical cursor column, matching `TerminalElement` BiDi row layout.
pub fn terminal_visual_cursor_cell(
    row: &oxideterm_terminal_emulator::TerminalRow,
    logical_col: usize,
    bidi_enabled: bool,
) -> (usize, usize) {
    let visual_col = bidi_enabled
        .then(|| visual_line_for_row_if_bidi(row))
        .flatten()
        .map(|line| line.visual_col_for_logical_col(logical_col))
        .unwrap_or(logical_col);
    let cell_span = row
        .cells
        .get(logical_col)
        .filter(|cell| cell.wide)
        .map_or(1, |_| 2);
    (
        visual_col * row.hints.column_scale(),
        cell_span * row.hints.column_scale(),
    )
}

#[derive(Clone, Copy)]
pub struct TerminalScrollbar {
    pub top: f32,
    pub height: f32,
}

#[derive(Clone, Copy)]
pub struct TerminalHorizontalScrollbar {
    pub left: f32,
    pub width: f32,
    pub max_scroll: f32,
}

#[derive(Clone)]
struct TerminalRowLayout {
    blink: u8,
    backgrounds: Vec<TerminalRowRect>,
    text_runs: Vec<TerminalRowTextRun>,
}

#[derive(Clone)]
struct CachedTerminalRowLayout {
    row: usize,
    layout: Arc<TerminalRowLayout>,
}

#[derive(Clone)]
struct TerminalRowRect {
    col: usize,
    cells: usize,
    color: Hsla,
    transition_key: TerminalTransitionColorKey,
    powerline_cutout: Option<char>,
}

#[derive(Clone)]
struct TerminalRowTextRun {
    sized: Option<Box<oxideterm_terminal_emulator::SizedCell>>,
    effects: u8,
    col: usize,
    text: SharedString,
    cells: usize,
    style: TextRun,
    custom_underline: Option<CustomUnderline>,
    transition_key: TerminalTransitionColorKey,
    fit: GridFit,
    cache: Option<Arc<TerminalTextRunCache>>,
}

struct PendingTerminalRowTextRun {
    sized: Option<Box<oxideterm_terminal_emulator::SizedCell>>,
    effects: u8,
    simple_han: bool,
    col: usize,
    text: String,
    cells: usize,
    style: TextRun,
    custom_underline: Option<CustomUnderline>,
    transition_key: TerminalTransitionColorKey,
}

impl PendingTerminalRowTextRun {
    fn finish(
        mut self,
        previous: Option<&TerminalRowTextRun>,
        spare: &mut String,
        cold: bool,
    ) -> TerminalRowTextRun {
        let fit = if self.simple_han && self.cells > 2 {
            GridFit::DoubleCell
        } else if self.text.len() == self.cells && self.text.contains(' ') && self.text.is_ascii() {
            GridFit::JoinedAscii
        } else {
            GridFit::Native
        };
        let matched = previous.filter(|run| {
            // `TerminalTextRunCache.layout` depends only on glyph shaping inputs;
            // `DecorationRun` colors are supplied at paint time and keyed inside `LinePaintCache`.
            run.col == self.col
                && run.fit == fit
                && run.cells == self.cells
                && run.text.as_ref() == self.text
                && run.style.len == self.style.len
                && run.style.font == self.style.font
                && run.style.letter_spacing == self.style.letter_spacing
                && run.style.underline == self.style.underline
                && run.style.strikethrough == self.style.strikethrough
        });
        // Cold rows borrow frame-local slots instead of owning prepared batches.
        // Decorations and braille keep their specialized paint paths.
        let transient = cold
            && self.style.underline.is_none()
            && self.style.strikethrough.is_none()
            && self.custom_underline.is_none()
            && (self.text.is_ascii() || fit == GridFit::DoubleCell);
        let cache = (!transient).then(|| {
            matched.and_then(|r| r.cache.clone()).unwrap_or_else(|| {
                Arc::new(TerminalTextRunCache {
                    braille: paint::BrailleRunCache::for_text(&self.text, self.cells),
                    ..Default::default()
                })
            })
        });
        // Only new glyph strings need ownership. Reuse the comparison
        // buffer across unchanged words of the same edited row.
        let text = if let Some(run) = matched {
            self.text.clear();
            *spare = self.text;
            run.text.clone()
        } else {
            SharedString::from(self.text)
        };
        TerminalRowTextRun {
            sized: self.sized,
            effects: self.effects,
            col: self.col,
            text,
            cells: self.cells,
            style: self.style,
            custom_underline: self.custom_underline,
            transition_key: self.transition_key,
            fit,
            cache,
        }
    }
}

#[derive(Default)]
struct CursorOverlay {
    cursor: Option<TerminalCursor>,
    cells: usize,
    marked_text: Option<BatchedTextRun>,
    ghost_text: Option<BatchedTextRun>,
    ime_cursor_bounds: Option<Bounds<Pixels>>,
}

// Wrapped rows share highlight and semantic metadata. Build that metadata once per frame instead
// of walking and hashing the complete logical line again for every visible physical row.
struct TerminalLogicalLine {
    range: Range<usize>,
    context: Option<Arc<oxideterm_terminal_emulator::TerminalLogicalContext>>,
    transient: bool,
    signature: u64,
    link_key: TerminalLogicalLinkCacheKey,
}

struct TerminalLogicalLineIndex {
    visible_rows: Range<usize>,
    line_for_visible_row: Vec<usize>,
    lines: Vec<TerminalLogicalLine>,
}

impl TerminalLogicalLineIndex {
    fn line_for_row(&self, row: usize) -> Option<&TerminalLogicalLine> {
        let row_offset = row.checked_sub(self.visible_rows.start)?;
        let line_index = *self.line_for_visible_row.get(row_offset)?;
        self.lines.get(line_index)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct TerminalRowLayoutCacheKey {
    signature: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct TerminalLogicalHighlightCacheKey {
    signature: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct TerminalLogicalLinkCacheKey {
    signature: u64,
}

struct RecentCache<K, V> {
    entries: FastHashMap<K, V>,
    insertion_order: VecDeque<K>,
    capacity: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TerminalLayoutPerformance {
    #[cfg(feature = "bench")]
    pub semantic_roles_micros: u64,
    #[cfg(feature = "bench")]
    pub links_micros: u64,
    #[cfg(feature = "bench")]
    pub highlights_micros: u64,
    #[cfg(feature = "bench")]
    pub semantic_command_lines: usize,
    pub layout_micros: u64,
    pub paint_micros: u64,
    pub cache_hit_percent: u8,
    pub text_frames_reused: u64,
    pub text_frames_built: u64,
    pub text_rows_replayed: u64,
    pub text_rows_painted: u64,
}

impl<K, V> RecentCache<K, V>
where
    K: Clone + Eq + Hash,
    V: Clone,
{
    fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        // Grow on demand (matching `clear()`) so idle panes do not pre-reserve full cache tables.
        Self {
            entries: FastHashMap::new(),
            insertion_order: VecDeque::new(),
            capacity,
        }
    }

    fn get(&self, key: &K) -> Option<V> {
        self.entries.get(key).cloned()
    }

    fn pop_oldest(&mut self) -> Option<V> {
        let key = self.insertion_order.pop_front()?;
        self.entries.remove(&key)
    }

    fn set_capacity(&mut self, capacity: usize) {
        self.capacity = capacity;
        while self.entries.len() > capacity {
            let _ = self.pop_oldest();
        }
    }

    fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(previous) = self.entries.get_mut(&key) {
            return Some(std::mem::replace(previous, value));
        }
        // Insertion-order eviction keeps streaming misses constant-time.
        let evicted = if self.entries.len() >= self.capacity {
            self.pop_oldest()
        } else {
            None
        };
        self.insertion_order.push_back(key.clone());
        self.entries.insert(key, value);
        evicted
    }

    fn get_or_insert_with(&mut self, key: K, build: impl FnOnce() -> V) -> (V, bool) {
        if let Some(value) = self.get(&key) {
            return (value, true);
        }
        let value = build();
        self.insert(key, value.clone());
        (value, false)
    }

    fn clear(&mut self) {
        self.entries = FastHashMap::new();
        self.insertion_order = VecDeque::new();
    }
}

struct PointerLine {
    stamp: u64,
    range: Range<usize>,
    links: Arc<Vec<TerminalLinkRange>>,
    paths: Option<(fn(&str) -> bool, Vec<TerminalLinkRange>)>,
}

struct RuleSet {
    source: Arc<[TerminalHighlightRule]>,
    compiled: Arc<[RuntimeHighlightRule]>,
    signature: u64,
}

pub struct TerminalLayoutCache {
    rules: Option<RuleSet>,
    pointer: Option<PointerLine>,
    paint: Option<Box<PanePaintCache>>,
    cursor_row: Weak<Vec<TerminalCell>>,
    cursor_columns: Vec<Option<usize>>,
    last_frame: Option<(u64, Arc<TerminalElementLayout>)>,
    frame_timestamps: Option<Arc<TerminalRowTimestampStore>>,
    rows: RecentCache<TerminalRowLayoutCacheKey, Arc<TerminalRowLayout>>,
    recent_row_keys: RecentCache<u64, TerminalRowLayoutCacheKey>,
    reuse_metrics: Option<[u32; 3]>,
    semantic_roles: RecentCache<(usize, usize, bool), SemanticLineRole>,
    semantic_marks: Option<Weak<[CommandMarkAnnotation]>>,
    semantic_spans: RecentCache<
        (u64, SemanticLineRole, u64),
        Arc<Vec<oxideterm_terminal_semantic::SemanticSpan>>,
    >,
    command_syntax: oxideterm_terminal_semantic::CommandSyntax,
    semantic_span_count: usize,
    highlights: RecentCache<TerminalLogicalHighlightCacheKey, Arc<TerminalHighlightLayout>>,
    links: RecentCache<TerminalLogicalLinkCacheKey, Arc<Vec<TerminalLinkRange>>>,
    timestamps: RecentCache<(SharedString, u64), Arc<TerminalTextRunCache>>,
    performance: TerminalLayoutPerformance,
    cache_hits: u64,
    cache_misses: u64,
}

impl Default for TerminalLayoutCache {
    fn default() -> Self {
        Self {
            last_frame: None,
            frame_timestamps: None,
            rules: None,
            pointer: None,
            paint: None,
            cursor_row: Weak::new(),
            cursor_columns: Vec::new(),
            rows: RecentCache::new(TERMINAL_ROW_LAYOUT_CACHE_CAPACITY),
            recent_row_keys: RecentCache::new(TERMINAL_ROW_LAYOUT_CACHE_CAPACITY),
            reuse_metrics: None,
            semantic_roles: RecentCache::new(TERMINAL_ROW_LAYOUT_CACHE_CAPACITY),
            semantic_marks: None,
            semantic_spans: RecentCache::new(TERMINAL_HIGHLIGHT_CACHE_CAPACITY),
            command_syntax: Default::default(),
            semantic_span_count: 0,
            highlights: RecentCache::new(TERMINAL_HIGHLIGHT_CACHE_CAPACITY),
            links: RecentCache::new(TERMINAL_LINK_CACHE_CAPACITY),
            timestamps: RecentCache::new(TERMINAL_TIMESTAMP_CACHE_CAPACITY),
            performance: TerminalLayoutPerformance::default(),
            cache_hits: 0,
            cache_misses: 0,
        }
    }
}

impl TerminalLayoutCache {
    /// Shared by caret paint, IME, the bell pulse and the animated trail.
    /// Only retain the column mapping, never the text of the active row.
    pub fn visual_cursor_cell(
        &mut self,
        row: &oxideterm_terminal_emulator::TerminalRow,
        logical: usize,
        bidi: bool,
    ) -> (usize, usize) {
        if !bidi || row.hints.rendition() != 0 {
            return terminal_visual_cursor_cell(row, logical, bidi);
        }
        if self.cursor_row.as_ptr() != Arc::as_ptr(&row.cells) {
            self.cursor_row = Arc::downgrade(&row.cells);
            self.cursor_columns = visual_line_for_row_if_bidi(row)
                .map(|line| line.logical_to_visual)
                .unwrap_or_default();
        }
        let col = self
            .cursor_columns
            .get(logical)
            .copied()
            .flatten()
            .unwrap_or(logical);
        (
            col,
            1 + usize::from(row.cells.get(logical).is_some_and(|cell| cell.wide)),
        )
    }

    pub fn ime_bounds(
        &mut self,
        snapshot: &TerminalSnapshot,
        metrics: &TerminalMetrics,
        bidi: bool,
    ) -> Option<Bounds<Pixels>> {
        if snapshot.cursor_row >= snapshot.rows || snapshot.cursor_col >= snapshot.cols {
            return None;
        }
        let line = snapshot.lines.get(snapshot.cursor_row)?;
        let (col, cells) = self.visual_cursor_cell(line, snapshot.cursor_col, bidi);
        Some(layout::cursor_bounds(
            snapshot.cursor_row,
            col,
            cells,
            metrics,
        ))
    }

    fn get_or_insert_row_with(
        &mut self,
        key: Option<TerminalRowLayoutCacheKey>,
        row_id: u64,
        collect_performance_metrics: bool,
        build: impl FnOnce(&mut Self, Option<&TerminalRowLayout>) -> TerminalRowLayout,
    ) -> Arc<TerminalRowLayout> {
        // The frame itself retains these rows for sparse edits and redraws.
        // Do not evict useful scrollback entries for a cold screenful.
        let Some(key) = key else {
            self.record_cache_access(false, collect_performance_metrics);
            return Arc::new(build(self, None));
        };
        if let Some(layout) = self.rows.entries.get(&key).cloned() {
            self.record_cache_access(true, collect_performance_metrics);
            return layout;
        }
        // Keep only keys here: old text and glyph resources remain owned by the bounded row cache.
        let previous = (row_id != 0)
            .then(|| self.recent_row_keys.entries.get(&row_id))
            .flatten()
            .and_then(|key| self.rows.entries.get(key))
            .cloned();
        let layout = Arc::new(build(self, previous.as_deref()));
        self.rows.insert(key.clone(), layout.clone());
        if row_id != 0 {
            if let Some(previous_key) = self.recent_row_keys.entries.get_mut(&row_id) {
                *previous_key = key;
            } else {
                self.recent_row_keys.get_or_insert_with(row_id, || key);
            }
        }
        self.record_cache_access(false, collect_performance_metrics);
        layout
    }

    fn semantic_spans_for(
        &mut self,
        key: (u64, SemanticLineRole, u64),
        build: impl FnOnce() -> Vec<oxideterm_terminal_semantic::SemanticSpan>,
    ) -> Arc<Vec<oxideterm_terminal_semantic::SemanticSpan>> {
        if let Some(spans) = self.semantic_spans.get(&key) {
            return spans;
        }
        let spans = Arc::new(build());
        if spans.len() > TERMINAL_SEMANTIC_SPAN_CACHE_BUDGET {
            return spans;
        }
        while self.semantic_span_count + spans.len() > TERMINAL_SEMANTIC_SPAN_CACHE_BUDGET {
            let evicted = self
                .semantic_spans
                .pop_oldest()
                .expect("span budget belongs to cached entries");
            self.semantic_span_count -= evicted.len();
        }
        if let Some(evicted) = self.semantic_spans.insert(key, spans.clone()) {
            self.semantic_span_count -= evicted.len();
        }
        self.semantic_span_count += spans.len();
        spans
    }

    fn get_or_insert_highlight_with(
        &mut self,
        key: TerminalLogicalHighlightCacheKey,
        collect_performance_metrics: bool,
        build: impl FnOnce() -> TerminalHighlightLayout,
    ) -> Arc<TerminalHighlightLayout> {
        let (layout, hit) = self
            .highlights
            .get_or_insert_with(key, || Arc::new(build()));
        self.record_cache_access(hit, collect_performance_metrics);
        layout
    }

    fn get_or_insert_links_with(
        &mut self,
        key: TerminalLogicalLinkCacheKey,
        collect_performance_metrics: bool,
        build: impl FnOnce() -> Vec<TerminalLinkRange>,
    ) -> Arc<Vec<TerminalLinkRange>> {
        let (layout, hit) = self.links.get_or_insert_with(key, || Arc::new(build()));
        self.record_cache_access(hit, collect_performance_metrics);
        layout
    }

    fn record_cache_access(&mut self, hit: bool, collect_performance_metrics: bool) {
        if !collect_performance_metrics {
            return;
        }
        if hit {
            self.cache_hits = self.cache_hits.saturating_add(1);
        } else {
            self.cache_misses = self.cache_misses.saturating_add(1);
        }
        self.refresh_cache_hit_percent();
    }

    fn record_cache_hits(&mut self, hits: u64, collect_performance_metrics: bool) {
        if !collect_performance_metrics {
            return;
        }
        self.cache_hits = self.cache_hits.saturating_add(hits);
        self.refresh_cache_hit_percent();
    }

    fn refresh_cache_hit_percent(&mut self) {
        let accesses = self.cache_hits.saturating_add(self.cache_misses);
        self.performance.cache_hit_percent = self
            .cache_hits
            .saturating_mul(100)
            .checked_div(accesses)
            .unwrap_or(0)
            .min(100) as u8;
    }

    fn record_layout_duration(&mut self, duration: Duration) {
        self.performance.layout_micros = duration_micros(duration);
    }

    fn record_paint_duration(&mut self, duration: Duration) {
        self.performance.paint_micros = duration_micros(duration);
    }

    pub fn performance(&self) -> TerminalLayoutPerformance {
        self.performance
    }

    pub fn release_paint(&mut self) {
        self.paint = None;
        self.pointer = None;
    }

    pub fn clear(&mut self) {
        self.last_frame = None;
        self.frame_timestamps = None;
        self.paint = None;
        self.cursor_row = Weak::new();
        self.cursor_columns = Vec::new();
        self.rows.clear();
        self.recent_row_keys.clear();
        self.reuse_metrics = None;
        self.semantic_roles.clear();
        self.semantic_marks = None;
        self.highlights.clear();
        self.semantic_spans.clear();
        self.command_syntax = Default::default();
        self.semantic_span_count = 0;
        self.links.clear();
        self.pointer = None;
        self.rules = None;
        self.timestamps.clear();
        self.performance = TerminalLayoutPerformance::default();
        self.cache_hits = 0;
        self.cache_misses = 0;
    }
}

fn duration_micros(duration: Duration) -> u64 {
    duration.as_micros().min(u128::from(u64::MAX)) as u64
}

impl<H: 'static> TerminalElement<H> {
    #[allow(dead_code)]
    pub fn new(
        snapshot: TerminalSnapshot,
        selection: Option<TerminalSelection>,
        metrics: TerminalMetrics,
        cursor_visible: bool,
        marked_text: Option<String>,
        search_query: Option<String>,
        search_matches: impl Into<Arc<[TerminalSearchMatch]>>,
        selected_search_match: Option<usize>,
        hovered_link: Option<TerminalLinkRange>,
        input: Option<TerminalElementInput<H>>,
    ) -> Self {
        Self::new_with_images(
            snapshot,
            Vec::new(),
            selection,
            metrics,
            TerminalUiTheme::default(),
            cursor_visible,
            marked_text,
            search_query,
            search_matches,
            selected_search_match,
            hovered_link,
            input,
        )
    }

    pub fn new_with_images(
        snapshot: TerminalSnapshot,
        rendered_images: Vec<TerminalRenderedImage>,
        selection: Option<TerminalSelection>,
        metrics: TerminalMetrics,
        theme: TerminalUiTheme,
        cursor_visible: bool,
        marked_text: Option<String>,
        search_query: Option<String>,
        search_matches: impl Into<Arc<[TerminalSearchMatch]>>,
        selected_search_match: Option<usize>,
        hovered_link: Option<TerminalLinkRange>,
        input: Option<TerminalElementInput<H>>,
    ) -> Self {
        Self::new_with_images_and_bidi(
            snapshot,
            rendered_images,
            selection,
            metrics,
            theme,
            cursor_visible,
            marked_text,
            search_query,
            search_matches,
            selected_search_match,
            hovered_link,
            true,
            input,
        )
    }

    pub fn new_with_images_and_bidi(
        snapshot: TerminalSnapshot,
        rendered_images: Vec<TerminalRenderedImage>,
        selection: Option<TerminalSelection>,
        metrics: TerminalMetrics,
        theme: TerminalUiTheme,
        cursor_visible: bool,
        marked_text: Option<String>,
        search_query: Option<String>,
        search_matches: impl Into<Arc<[TerminalSearchMatch]>>,
        selected_search_match: Option<usize>,
        hovered_link: Option<TerminalLinkRange>,
        bidi_enabled: bool,
        input: Option<TerminalElementInput<H>>,
    ) -> Self {
        let viewport_rows = snapshot.rows;
        let scrollbar_display_offset = snapshot.display_offset as f32;
        Self {
            gutter_buffer_lines: snapshot.scrollback_lines.saturating_add(snapshot.rows),
            snapshot,
            rendered_images,
            selection,
            metrics,
            theme,
            transition_colors: None,
            dilation_settle_row: None,
            cursor_visible,
            cursor_layer: None,
            cursor_trail: None,
            marked_text: marked_text.map(|text| Arc::new(TerminalPreedit::new(text))),
            marked_text_caret_utf16: None,
            search_query,
            search_matches: search_matches.into(),
            search_matches_precomputed: false,
            long_line_horizontal_scroll: None,
            scrollbar_override: None,
            display_selection_spans: None,
            scrollbar_search_matches: None,
            folded_search_markers: None,
            selection_highlight_query: None,
            selected_search_match,
            command_marks: Arc::from([]),
            selected_command_mark_id: None,
            hovered_command_mark_id: None,
            highlight_rules: Arc::from([]),
            compiled_rules: None,
            highlight_rules_signature: 0,
            transient_command_highlight: None,
            transient_command_highlight_signature: 0,
            semantic_coloring: false,
            semantic_scheme: None,
            semantic_shell: SemanticShellDialect::Auto,
            semantic_classification_signature: 0,
            semantic_style_signature: 0,
            hovered_link,
            privacy_peek_cell: None,
            detect_file_paths_as_links: true,
            bidi_enabled,
            input,
            transparent_background: false,
            row_timestamps: None,
            timestamp_precision: oxideterm_settings::TerminalTimestampPrecision::Milliseconds,
            line_numbers_enabled: false,
            line_number_origin: None,
            ghost_text: None,
            layout_cache: None,
            performance_metrics_enabled: false,
            viewport_rows,
            scrollbar_display_offset,
            scrollbar_visible: false,
            scrollbar_active: false,
            scrollbar_opacity: 1.0,
            scrollbar_emphasis: 0.0,
            scroll_y_offset: px(0.0),
            scroll_x_offset: px(0.0),
            command_mark_gutter_width: 0.0,
            command_mark_decorations: true,
            collapsed_commands: CollapsedCommands::default(),
            fold_rotations: HashMap::new(),
        }
    }

    pub fn theme_transition_colors(
        mut self,
        transition_colors: Option<TerminalTransitionColors>,
    ) -> Self {
        self.transition_colors = transition_colors;
        self.refresh_semantic_style_signature();
        self
    }

    pub fn dilation_settle_row(mut self, row: Option<usize>) -> Self {
        self.dilation_settle_row = row;
        self
    }

    pub fn privacy_peek_cell(mut self, cell: Option<(usize, usize)>) -> Self {
        self.privacy_peek_cell = cell;
        self
    }

    pub fn highlight_rules(mut self, rules: impl Into<Arc<[TerminalHighlightRule]>>) -> Self {
        let rules = rules.into();
        if rules.is_empty() && self.highlight_rules.is_empty() {
            return self;
        }
        let mut cache = self.layout_cache.as_ref().map(|c| c.borrow_mut());
        if let Some(hit) = cache
            .as_ref()
            .and_then(|c| c.rules.as_ref())
            .filter(|set| Arc::ptr_eq(&set.source, &rules))
        {
            self.compiled_rules = Some(hit.compiled.clone());
            self.highlight_rules_signature = hit.signature;
        } else {
            let compiled: Arc<[RuntimeHighlightRule]> = build_runtime_rules(&rules).into();
            self.highlight_rules_signature = terminal_highlight_rules_signature(&rules);
            if let Some(cache) = cache.as_mut() {
                cache.rules = Some(RuleSet {
                    source: rules.clone(),
                    compiled: compiled.clone(),
                    signature: self.highlight_rules_signature,
                });
            }
            self.compiled_rules = Some(compiled);
        }
        self.highlight_rules = rules;
        drop(cache);
        self
    }

    pub fn transient_command_highlight(
        mut self,
        highlight: Option<TransientCommandHighlight>,
    ) -> Self {
        self.transient_command_highlight = highlight;
        self.transient_command_highlight_signature = terminal_transient_command_highlight_signature(
            self.transient_command_highlight.as_ref(),
        );
        self
    }

    pub fn semantic_configuration(
        mut self,
        enabled: bool,
        scheme: Arc<CompiledSemanticScheme>,
        shell: SemanticShellDialect,
    ) -> Self {
        // Production rendering supplies all semantic inputs together, so hash the final state once
        // instead of rebuilding the same cache signature after three builder calls.
        self.semantic_coloring = enabled;
        self.semantic_scheme = Some(scheme);
        self.semantic_shell = shell;
        self.refresh_semantic_style_signature();
        self
    }

    fn refresh_semantic_style_signature(&mut self) {
        // Theme transitions run before the pane supplies its effective scheme.
        // Do not initialize Balanced for disabled panes or other schemes.
        if !self.semantic_coloring {
            self.semantic_classification_signature = 0;
            self.semantic_style_signature = 0;
            return;
        }
        let semantic_scheme = self
            .semantic_scheme
            .as_deref()
            .unwrap_or_else(|| compiled_builtin_scheme(SemanticScheme::Balanced));
        self.semantic_classification_signature = terminal_semantic_classification_signature(
            self.semantic_coloring,
            semantic_scheme,
            self.semantic_shell,
        );
        let terminal_palette = self
            .transition_colors
            .as_ref()
            .map_or(self.theme.tokens.terminal, |transition| {
                transition.target_terminal
            });
        self.semantic_style_signature = terminal_semantic_style_signature_from_palette(
            self.semantic_coloring,
            terminal_palette,
            semantic_scheme,
            self.semantic_shell,
        );
    }

    fn semantic_scheme(&self) -> &CompiledSemanticScheme {
        self.semantic_scheme
            .as_deref()
            .unwrap_or_else(|| compiled_builtin_scheme(SemanticScheme::Balanced))
    }

    /// Places the composition caret inside the marked text; `None` keeps it at the end.
    pub fn preedit(mut self, text: Option<Arc<TerminalPreedit>>) -> Self {
        self.marked_text = text;
        self
    }

    pub fn marked_text_caret(mut self, caret_utf16: Option<usize>) -> Self {
        self.marked_text_caret_utf16 = caret_utf16;
        self
    }

    pub fn detect_file_paths_as_links(mut self, enabled: bool) -> Self {
        self.detect_file_paths_as_links = enabled;
        self
    }

    pub fn command_annotations(
        mut self,
        marks: impl Into<Arc<[CommandMarkAnnotation]>>,
        selected_command_mark_id: Option<String>,
        hovered_command_mark_id: Option<String>,
    ) -> Self {
        self.command_marks = marks.into();
        self.selected_command_mark_id = selected_command_mark_id;
        self.hovered_command_mark_id = hovered_command_mark_id;
        self
    }

    pub fn transparent_background(mut self, transparent_background: bool) -> Self {
        self.transparent_background = transparent_background;
        self
    }

    pub fn command_folding(
        mut self,
        collapsed: impl Into<CollapsedCommands>,
        decorations: bool,
        fold_rotations: HashMap<String, f32>,
    ) -> Self {
        self.collapsed_commands = collapsed.into();
        self.command_mark_decorations = decorations;
        self.fold_rotations = fold_rotations;
        self
    }

    pub fn ghost_text(mut self, ghost_text: Option<String>) -> Self {
        self.ghost_text = ghost_text;
        self
    }

    pub fn viewport_rows(mut self, viewport_rows: usize) -> Self {
        self.viewport_rows = viewport_rows;
        self
    }

    pub fn long_line_horizontal_scroll(
        mut self,
        scroll: Option<TerminalLongLineHorizontalScroll>,
    ) -> Self {
        self.long_line_horizontal_scroll = scroll;
        self
    }

    pub fn scrollbar_override(mut self, scrollbar: Option<TerminalScrollbar>) -> Self {
        self.scrollbar_override = scrollbar;
        self
    }

    pub fn display_selection_spans(mut self, spans: Option<Vec<TerminalSelectionRange>>) -> Self {
        if spans.is_some() {
            self.selection = None;
        }
        self.display_selection_spans = spans;
        self
    }

    /// Keep physical markers and their selected index independent of clipped grid hits.
    pub fn display_search_matches(
        mut self,
        matches: impl Into<Arc<[TerminalSearchMatch]>>,
        selected: Option<usize>,
    ) -> Self {
        self.scrollbar_search_matches = Some((self.search_matches, self.selected_search_match));
        self.search_matches = matches.into();
        self.selected_search_match = selected;
        self.search_matches_precomputed = true;
        self
    }

    pub fn folded_search_markers(mut self, lines: Option<Arc<[i32]>>) -> Self {
        self.folded_search_markers = lines;
        self
    }

    pub fn scrollbar_active(mut self, active: bool) -> Self {
        self.scrollbar_active = active;
        self.scrollbar_emphasis = if active { 1.0 } else { 0.0 };
        self
    }

    pub fn scrollbar_visible(mut self, visible: bool) -> Self {
        self.scrollbar_visible = visible;
        self
    }

    pub fn scrollbar_opacity(mut self, opacity: f32) -> Self {
        self.scrollbar_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn scrollbar_emphasis(mut self, emphasis: f32) -> Self {
        self.scrollbar_emphasis = emphasis.clamp(0.0, 1.0);
        self
    }

    pub fn cursor_layer(mut self, layer: Option<gpui::PaintVisibility>) -> Self {
        self.cursor_layer = layer;
        self
    }

    fn paint_cursor_layer(&self, window: &mut Window, paint: impl FnOnce(&mut Window)) {
        if let Some(layer) = &self.cursor_layer {
            layer.paint(window, paint);
        } else if self.cursor_visible {
            paint(window);
        }
    }

    pub fn cursor_trail(
        mut self,
        trail: TerminalCursorTrail,
        update: impl FnMut(&Window, &App) -> Option<TerminalCursorTrail> + 'static,
    ) -> Self {
        self.cursor_trail = Some((trail, Box::new(update)));
        self
    }

    pub fn scrollbar_display_offset(mut self, display_offset_rows: f32) -> Self {
        self.scrollbar_display_offset = display_offset_rows;
        self
    }

    pub fn scroll_y_offset(mut self, scroll_y_offset: Pixels) -> Self {
        self.scroll_y_offset = scroll_y_offset;
        self
    }

    pub fn scroll_x_offset(mut self, scroll_x_offset: Pixels) -> Self {
        self.scroll_x_offset = scroll_x_offset.max(px(0.0));
        self
    }

    pub fn command_mark_gutter_width(mut self, width: f32) -> Self {
        self.command_mark_gutter_width = width.max(0.0);
        self
    }

    pub fn row_timestamps(
        mut self,
        row_timestamps: Option<Arc<TerminalRowTimestampStore>>,
    ) -> Self {
        self.row_timestamps = row_timestamps;
        self
    }

    pub fn timestamp_precision(
        mut self,
        precision: oxideterm_settings::TerminalTimestampPrecision,
    ) -> Self {
        self.timestamp_precision = precision;
        self
    }

    pub fn line_numbers_enabled(mut self, enabled: bool) -> Self {
        self.line_numbers_enabled = enabled;
        self
    }

    /// Physical buffer index of grid line zero. Ordinary frames use their own history.
    pub fn line_number_origin(mut self, origin: Option<usize>) -> Self {
        self.line_number_origin = origin;
        self
    }

    fn numbered_cursor_row(&self) -> Option<usize> {
        // A folded or unwrapped viewport can include history and the live cursor together.
        let row = self.snapshot.cursor_row;
        (row < self.snapshot.lines.len()
            && (self.snapshot.display_offset == 0 || self.line_number_origin.is_some()))
        .then_some(row)
    }

    /// Keep the grid origin aligned with the PTY even when the displayed
    /// snapshot includes smooth-scroll overscan or excludes folded rows.
    pub fn gutter_buffer_lines(mut self, lines: usize) -> Self {
        self.gutter_buffer_lines = lines;
        self
    }

    pub fn selection_highlight_query(mut self, query: Option<Arc<Zeroizing<String>>>) -> Self {
        self.selection_highlight_query = query;
        self
    }

    pub fn precomputed_search_matches(mut self) -> Self {
        // An empty result is still a computed result. This flag prevents the
        // visible-row fallback search from rescanning on every repaint.
        self.search_matches_precomputed = true;
        self
    }

    pub fn layout_cache(mut self, cache: Rc<RefCell<TerminalLayoutCache>>) -> Self {
        self.layout_cache = Some(cache);
        self
    }

    pub fn performance_metrics_enabled(mut self, enabled: bool) -> Self {
        // Timing and cache accounting stay off during normal rendering so diagnostics do not
        // become a permanent cost in the terminal hot path.
        self.performance_metrics_enabled = enabled;
        self
    }

    #[allow(dead_code)]
    fn cursor_background(&self) -> Hsla {
        if let Some(color) = self.snapshot.cursor_background_override() {
            return to_hsla(color);
        }
        let color = to_hsla(terminal_color_from_hex(self.theme.header_foreground));
        self.transition_colors.as_ref().map_or(color, |transition| {
            transition.resolve_row_color(
                TerminalTransitionColorKey::CursorBackground,
                color,
                terminal_background(&self.theme),
            )
        })
    }

    pub fn layout(&self) -> TerminalElementLayout {
        self.layout_for_rows(0..self.painted_row_limit(), None)
    }

    pub fn layout_for_bounds(&self, bounds: Bounds<Pixels>) -> TerminalElementLayout {
        self.layout_for_rows(self.visible_rows_for_bounds(bounds), None)
    }
}

impl<H: crate::TerminalCanvasHost> Element for TerminalElement<H> {
    type RequestLayoutState = ();
    type PrepaintState = Arc<TerminalElementLayout>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        let started = self.performance_metrics_enabled.then(Instant::now);
        let layout = self.cached_layout_for_bounds(bounds);
        if let (Some(started), Some(cache)) = (started, &self.layout_cache) {
            cache.borrow_mut().record_layout_duration(started.elapsed());
        }
        layout
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        layout: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint_started = self.performance_metrics_enabled.then(Instant::now);
        let visible = self.visible_rows_for_bounds(bounds);
        let overlay = self.cursor_overlay(visible.clone());
        // Layouts can be reused while the remaining duration of a frame
        // changes. Schedule one wakeup from the live playback samples.
        if !self.rendered_images.is_empty()
            && window.is_window_active()
            && let Some(delay) = self
                .rendered_images
                .iter()
                .filter(|i| {
                    i.render_image.is_some()
                        && i.snapshot.row < visible.end
                        && i.snapshot.row.saturating_add(i.snapshot.rows) > visible.start
                })
                .filter_map(|i| i.playback.next)
                .min()
        {
            window.request_animation_frame_after(delay, cx);
        }
        // Never hold a RefCell borrow while painting or dispatching viewport callbacks.
        let mut layers = self
            .layout_cache
            .as_ref()
            .and_then(|c| c.borrow_mut().paint.take())
            .unwrap_or_default();
        let same_frame = std::ptr::eq(layers.base.as_ptr(), Arc::as_ptr(layout));
        if !same_frame {
            layers.base = Arc::downgrade(layout);
            for (index, slot) in layers.blink.iter_mut().enumerate() {
                if layout.blinking_rows[index] == 0 {
                    *slot = None;
                } else if slot.is_none() {
                    *slot = Some(interaction::TextBlink::new(window, cx, [500, 250][index]));
                }
            }
        }
        let interaction = &mut layers.interaction;
        let previous_hover = interaction.hover.as_ref().map(|link| link.row);
        // A layout can be computed without ever being painted. Only the
        // actual painted predecessor can authorize indexed scene updates.
        let patch = layout
            .patch
            .as_ref()
            .filter(|(previous, _)| {
                !same_frame
                    && Some(*previous) == layers.frame_key
                    && layers.rows.len() == layout.cached_rows.len()
            })
            .map(|(_, ranges)| ranges.as_ref());
        layers.frame_key = layout.frame_key;
        let had_overlays = !interaction.selections.is_empty()
            || !interaction.selection_matches.is_empty()
            || !interaction.search.rects.is_empty();
        let old_selection_text = interaction.selection_text;
        interaction.update(self, visible, !same_frame);
        let simple_patch = patch.filter(|_| {
            !had_overlays
                && interaction.selections.is_empty()
                && interaction.selection_matches.is_empty()
                && interaction.search.rects.is_empty()
                && layout.command_mark_overlays.is_empty()
        });
        let mut replayed = 0;
        if let Some(input) = &self.input {
            input.sync_viewport(bounds, window);
        }
        if self.hovered_link.is_some() {
            window.set_window_cursor_style(CursorStyle::PointingHand);
        }

        if !self.transparent_background {
            window.paint_quad(fill(bounds, rgb(self.theme.background)));
        }
        let timestamp_gutter_width = terminal_gutter_width(
            &self.metrics,
            self.row_timestamps.is_some(),
            self.timestamp_precision,
            self.line_numbers_enabled,
            self.gutter_buffer_lines,
        );
        let viewport_timestamp_origin =
            bounds.origin + point(px(TERMINAL_CONTENT_PADDING), px(TERMINAL_CONTENT_PADDING));
        // Snap sub-pixel animation offsets to integer device pixels so text
        // baselines and row fills stay crisp at fractional DPI scaling.
        let scroll_y_offset = snap_pixels_to_device(self.scroll_y_offset, window.scale_factor());
        let timestamp_origin = viewport_timestamp_origin + point(px(0.0), scroll_y_offset);
        // Only output moves horizontally; the gutters stay at the viewport edge.
        let grid_gutter_width = timestamp_gutter_width + self.command_mark_gutter_width;
        let viewport_origin = viewport_timestamp_origin + point(px(grid_gutter_width), px(0.0));
        let origin =
            timestamp_origin + point(px(grid_gutter_width) - self.scroll_x_offset, px(0.0));
        let horizontal = self.long_line_horizontal_scroll;
        let gutter_shift = horizontal.map_or(px(0.0), |hs| hs.pinned_offset_px);
        let pinned_origin = horizontal.map_or(origin, |hs| {
            viewport_origin - point(hs.pinned_offset_px, px(0.0))
        });
        let cursor_trail = self.cursor_trail.take();
        let glyph_edge_mode = if cfg!(target_os = "macos")
            && !self.transparent_background
            && layout.images.is_empty()
        {
            let bg_l = terminal_background(&self.theme).l;
            if bg_l >= 0.8 {
                gpui::GlyphEdgeEnhancement::LightBackground
            } else if bg_l <= 0.25 {
                gpui::GlyphEdgeEnhancement::DarkBackground
            } else {
                gpui::GlyphEdgeEnhancement::None
            }
        } else {
            gpui::GlyphEdgeEnhancement::None
        };

        let geometry = (
            origin,
            pinned_origin,
            glyph_edge_mode,
            self.command_mark_decorations,
            self.dilation_settle_row,
            [self.metrics.primary_ascent, self.metrics.primary_descent],
        );
        let same_geometry = layers.geometry == Some(geometry) && self.transition_colors.is_none();
        let stable = same_frame && same_geometry;
        layers.geometry = self.transition_colors.is_none().then_some(geometry);
        let cols = self.snapshot.cols;
        let rows = self.snapshot.lines.len();
        let edge_patch = simple_patch.filter(|_| {
            same_geometry
                && glyph_edge_mode != gpui::GlyphEdgeEnhancement::None
                && (layers.edges.matches(rows, cols)
                    || (layers.edges.is_empty()
                        && !layout.has_edge_exclusions(self.command_mark_decorations, interaction)))
        });
        let mut compare_edges = false;
        if let Some(ranges) = edge_patch {
            if !layout.has_edge_exclusions(self.command_mark_decorations, interaction) {
                layers.edges.reset(0, cols);
            } else {
                for row in ranges.iter().cloned().flatten() {
                    layers.edges.clear_row(row);
                    for rect in &layout.cached_rows[row].layout.backgrounds {
                        layers.edges.exclude(row, rect.col, rect.cells);
                    }
                }
                for rect in &layout.highlight_backgrounds {
                    let i = ranges.partition_point(|range| range.end <= rect.row);
                    if ranges.get(i).is_some_and(|range| range.start <= rect.row) {
                        layers.edges.exclude(rect.row, rect.col, rect.cells);
                    }
                }
            }
        } else if glyph_edge_mode != gpui::GlyphEdgeEnhancement::None
            && (!stable || interaction.damage.iter().any(|&dirty| dirty))
        {
            std::mem::swap(&mut layers.spare_edges, &mut layers.edges);
            layout.glyph_edge_exclusions(
                &mut layers.edges,
                rows,
                cols,
                self.command_mark_decorations,
                interaction,
            );
            compare_edges = !layers.edges.is_empty() || !layers.spare_edges.is_empty();
        }
        // A content edit in another row need not evict this row's scene.
        // The base row identity covers shaping/style and its active-input origin.
        if let Some(ranges) = simple_patch.filter(|_| {
            same_geometry
                && (glyph_edge_mode == gpui::GlyphEdgeEnhancement::None || edge_patch.is_some())
        }) {
            interaction.damage.fill(false);
            for range in ranges {
                interaction.damage[range.clone()].fill(true);
            }
            for row in previous_hover
                .into_iter()
                .chain(interaction.hover.as_ref().map(|link| link.row))
            {
                if let Some(dirty) = interaction.damage.get_mut(row) {
                    *dirty = true;
                }
            }
        } else if same_geometry && !same_frame {
            for (i, row) in layout.cached_rows.iter().enumerate() {
                interaction.damage[row.row] = previous_hover == Some(row.row)
                    || interaction
                        .hover
                        .as_ref()
                        .is_some_and(|link| link.row == row.row)
                    || layers
                        .rows
                        .get(i)
                        .is_none_or(|old| old.as_ptr() != Arc::as_ptr(&row.layout))
                    || (compare_edges
                        && layers.spare_edges.row(row.row) != layers.edges.row(row.row));
            }
        }
        if old_selection_text != interaction.selection_text {
            interaction.damage.fill(true);
        } else if !same_frame && interaction.selection_text.is_some() {
            for rect in &interaction.selections {
                interaction.damage[rect.row] = true;
            }
        }
        if let Some(ranges) = patch {
            for i in ranges.iter().cloned().flatten() {
                layers.rows[i] = Arc::downgrade(&layout.cached_rows[i].layout);
            }
        } else if !same_frame {
            layers.rows.clear();
            layers.rows.extend(
                layout
                    .cached_rows
                    .iter()
                    .map(|row| Arc::downgrade(&row.layout)),
            );
        }
        let glyph_edge_exclusions = (glyph_edge_mode != gpui::GlyphEdgeEnhancement::None
            && !layers.edges.is_empty())
        .then_some(&layers.edges);
        let row_origin = |row: usize| {
            if horizontal.is_some() && self.snapshot.lines.get(row).is_some_and(|r| r.active_input)
            {
                pinned_origin
            } else {
                origin
            }
        };
        let image_origin = |image: &TerminalImageLayout| {
            if horizontal.is_none() {
                return origin;
            }
            let s = &image.image.snapshot;
            let top = s
                .kitty
                .as_ref()
                .map(|k| k.clip_top)
                .or_else(|| s.sixel.as_ref().map(|r| r.clip_top))
                .unwrap_or(0);
            row_origin((s.row + top).saturating_sub(s.clipped_rows))
        };
        let grid_viewport_width = px((f32::from(bounds.size.width) - grid_gutter_width).max(0.0));
        let viewport_mask_bounds = Bounds::new(
            viewport_timestamp_origin,
            size(
                px((f32::from(bounds.size.width) - TERMINAL_CONTENT_PADDING).max(0.0)),
                px(self.viewport_rows as f32 * self.metrics.line_height_f32()),
            ),
        );

        window.with_content_mask(
            Some(ContentMask {
                bounds: viewport_mask_bounds,
            }),
            |window| {
                if (self.row_timestamps.is_some() || self.line_numbers_enabled)
                    && !layout.timestamp_runs.is_empty()
                {
                    let ts_metrics = terminal_timestamp_metrics(&self.metrics);
                    let at = timestamp_origin - point(gutter_shift, px(0.0));
                    window.paint_layer(|window| {
                        let reuse_timestamp = stable && layers.timestamp_origin == Some(at);
                        layers.timestamp_origin = Some(at);
                        layers.timestamps.paint(
                            window,
                            1,
                            |_| reuse_timestamp,
                            |_, window| {
                                paint_text_runs_in_layer(
                                    &layout.timestamp_runs,
                                    at,
                                    &ts_metrics,
                                    gpui::GlyphEdgeEnhancement::None,
                                    None,
                                    window,
                                    cx,
                                )
                            },
                        );
                    });
                    if self.line_numbers_enabled {
                        let pane_focused = self
                            .input
                            .as_ref()
                            .is_some_and(|input| input.focus_handle.is_focused(window));
                        let current_cursor_row =
                            self.numbered_cursor_row().filter(|_| pane_focused);
                        paint_highlighted_line_numbers(
                            &layout.timestamp_runs,
                            &interaction.selections,
                            current_cursor_row,
                            at,
                            &ts_metrics,
                            &self.theme,
                            self.transparent_background,
                            window,
                            cx,
                        );
                    }
                }
            },
        );
        let grid_mask_bounds = Bounds::new(
            viewport_origin - point(gutter_shift, px(0.0)),
            size(
                (grid_viewport_width + gutter_shift).max(px(0.0)),
                px(self.viewport_rows as f32 * self.metrics.line_height_f32()),
            ),
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: grid_mask_bounds,
            }),
            |window| {
                for image in layout
                    .images
                    .iter()
                    .filter(|image| image.image.snapshot.z_index < -1_073_741_824)
                {
                    paint_terminal_image(image, image_origin(image), &self.metrics, window);
                }
                let live_terminal_background = terminal_background(&self.theme);
                let transition_colors = self.transition_colors.as_ref();
                for rect in &layout.backgrounds {
                    paint_terminal_rect(rect, row_origin(rect.row), &self.metrics, window);
                }
                if layout.cached_background_rows != 0 {
                    layers.backgrounds.paint(
                        window,
                        layout.cached_rows.len(),
                        |index| {
                            stable
                                || (same_geometry
                                    && !interaction.damage[layout.cached_rows[index].row])
                        },
                        |index, window| {
                            let row = &layout.cached_rows[index];
                            for rect in &row.layout.backgrounds {
                                paint_terminal_row_rect(
                                    row.row,
                                    rect,
                                    transition_colors,
                                    live_terminal_background,
                                    row_origin(row.row),
                                    &self.metrics,
                                    window,
                                );
                            }
                        },
                    );
                }
                // Highlights stay above all cell backgrounds, including during replay.
                if !layout.highlight_backgrounds.is_empty() {
                    layers.highlights.paint(
                        window,
                        1,
                        |_| stable,
                        |_, window| {
                            for rect in &layout.highlight_backgrounds {
                                paint_terminal_rect(
                                    rect,
                                    row_origin(rect.row),
                                    &self.metrics,
                                    window,
                                );
                            }
                        },
                    );
                }
                for image in layout
                    .images
                    .iter()
                    .filter(|image| (-1_073_741_824..0).contains(&image.image.snapshot.z_index))
                {
                    paint_terminal_image(image, image_origin(image), &self.metrics, window);
                }
                for rect in &interaction.selection_matches {
                    paint_terminal_rect(rect, row_origin(rect.row), &self.metrics, window);
                }
                for rect in &interaction.search.rects {
                    paint_terminal_rect(rect, row_origin(rect.row), &self.metrics, window);
                }
                for overlay in &layout.command_mark_overlays {
                    paint_command_mark_overlay(
                        overlay,
                        viewport_origin + point(px(0.0), scroll_y_offset),
                        grid_viewport_width,
                        &self.metrics,
                        &self.theme,
                        self.command_mark_decorations,
                        window,
                    );
                }
                for rect in interaction
                    .explicit_links
                    .iter()
                    .chain(&interaction.selections)
                {
                    paint_terminal_rect(rect, row_origin(rect.row), &self.metrics, window);
                }
                if let Some((trail, update)) = cursor_trail {
                    paint_cursor_trail(trail, pinned_origin, window, update);
                }
                if !layout.text_runs.is_empty() || !layout.cached_rows.is_empty() {
                    // Establish one viewport-scoped layer for all visible terminal rows so GPUI
                    // can batch glyphs, underlines, and box-drawing quads across rows instead of
                    // splitting GPU draw batches at every row boundary.
                    window.paint_layer(|window| {
                        let mut paint_runs = |runs: &[BatchedTextRun], at| {
                            paint_text_runs_in_layer(
                                runs,
                                at,
                                &self.metrics,
                                glyph_edge_mode,
                                glyph_edge_exclusions,
                                window,
                                cx,
                            );
                        };
                        if horizontal.is_some() {
                            for runs in layout.text_runs.chunk_by(|a, b| a.row == b.row) {
                                paint_runs(runs, row_origin(runs[0].row));
                            }
                        } else {
                            paint_runs(&layout.text_runs, origin);
                        }
                        let mut scratch = paint::FrameRunCache::default();
                        replayed = layers.text.paint(
                            window,
                            layout.cached_rows.len(),
                            |index| {
                                same_geometry && !interaction.damage[layout.cached_rows[index].row]
                            },
                            |index, window| {
                                let cached_row = &layout.cached_rows[index];
                                let hover = interaction
                                    .hover
                                    .as_ref()
                                    .filter(|link| link.row == cached_row.row)
                                    .map_or(&[][..], |_| interaction.link_spans.as_slice());
                                paint_cached_text_runs_in_layer(
                                    &layers.blink,
                                    cached_row.row,
                                    &cached_row.layout.text_runs,
                                    &mut scratch,
                                    hover,
                                    interaction.selection_text.map(|color| {
                                        let spans = &interaction.selections;
                                        let start =
                                            spans.partition_point(|r| r.row < cached_row.row);
                                        let end =
                                            spans.partition_point(|r| r.row <= cached_row.row);
                                        (&spans[start..end], color)
                                    }),
                                    row_origin(cached_row.row),
                                    &self.metrics,
                                    glyph_edge_mode,
                                    glyph_edge_exclusions,
                                    transition_colors,
                                    self.dilation_settle_row,
                                    live_terminal_background,
                                    window,
                                    cx,
                                );
                            },
                        );
                    });
                }
                // A block inverts the existing glyph before IME, suggestions
                // and foreground images. It never splits the underlying text.
                if let Some(cursor) = overlay
                    .cursor
                    .filter(|c| c.shape == TerminalCursorShape::Block)
                {
                    self.paint_cursor_layer(window, |window| {
                        paint_block_cursor(
                            cursor,
                            overlay.cells,
                            layout,
                            self.snapshot.lines[cursor.row]
                                .cells
                                .get(self.snapshot.cursor_col),
                            pinned_origin,
                            &self.metrics,
                            self.cursor_background(),
                            self.snapshot
                                .cursor_text_override()
                                .map(to_hsla)
                                .unwrap_or(live_terminal_background),
                            window,
                            cx,
                        );
                    });
                }
                if let Some(ghost_text) = &overlay.ghost_text {
                    paint_grid_text_run(ghost_text, None, pinned_origin, &self.metrics, window, cx);
                }
                if let Some(marked_text) = &overlay.marked_text {
                    paint_grid_text_run(
                        marked_text,
                        self.marked_text.as_deref(),
                        pinned_origin,
                        &self.metrics,
                        window,
                        cx,
                    );
                }
                for image in layout
                    .images
                    .iter()
                    .filter(|image| image.image.snapshot.z_index >= 0)
                {
                    paint_terminal_image(image, image_origin(image), &self.metrics, window);
                }
                for rect in &layout.highlight_underlines {
                    paint_terminal_underline(rect, row_origin(rect.row), &self.metrics, window);
                }
                for rect in &layout.highlight_outlines {
                    paint_terminal_outline(rect, row_origin(rect.row), &self.metrics, window);
                }
            },
        );
        // Gutter glyphs sit to the left of the grid mask. Keep text clipped to
        // the grid and paint the gutter separately within the full viewport.
        if self.command_mark_gutter_width > 0.0 {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: viewport_mask_bounds,
                }),
                |window| {
                    for overlay in &layout.command_mark_overlays {
                        paint_command_gutter(
                            overlay,
                            pinned_origin,
                            &self.metrics,
                            self.command_mark_gutter_width,
                            &self.theme,
                            window,
                        );
                    }
                },
            );
        }
        if let Some(input) = &self.input {
            let input_origin = viewport_origin
                - point(
                    horizontal.map_or(self.scroll_x_offset, |hs| hs.pinned_offset_px),
                    px(0.0),
                );
            let content_bounds = terminal_content_bounds_for_rows(
                input_origin,
                self.viewport_rows,
                self.snapshot.cols,
                &self.metrics,
            );
            input.register_input(content_bounds, window, cx);
        }
        if let Some(cursor) = overlay
            .cursor
            .filter(|c| c.shape != TerminalCursorShape::Block)
        {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: grid_mask_bounds,
                }),
                |window| {
                    self.paint_cursor_layer(window, |window| {
                        paint_cursor(
                            cursor,
                            overlay.cells,
                            pinned_origin,
                            &self.metrics,
                            self.snapshot
                                .cursor_background_override()
                                .map_or(self.theme.header_foreground, |c| {
                                    u32::from_be_bytes([0, c.r, c.g, c.b])
                                }),
                            window,
                        );
                    });
                },
            );
        }
        if (self.scrollbar_visible || self.scrollbar_opacity > 0.001)
            && self.scrollbar_opacity > 0.001
            && let Some(scrollbar) = self.scrollbar_for_frame()
        {
            paint_scrollbar(
                scrollbar,
                viewport_origin,
                grid_viewport_width,
                self.theme.foreground,
                self.scrollbar_opacity,
                self.scrollbar_emphasis,
                window,
            );
        }
        // Search locations remain visible independently of the transient scroll thumb.
        let marker_x = terminal_scrollbar_x_for_viewport(grid_viewport_width);
        let marker_height = SEARCH_SCROLLBAR_MARKER_HEIGHT
            .min(self.viewport_rows as f32 * self.metrics.line_height_f32());
        for &(top, selected) in &interaction.search.markers {
            let color = if selected {
                self.theme.tokens.ui.accent
            } else {
                self.theme.tokens.ui.warning
            };
            window.paint_quad(fill(
                Bounds::new(
                    viewport_origin + point(marker_x, px(top)),
                    size(px(SCROLLBAR_WIDTH), px(marker_height)),
                ),
                rgb(color),
            ));
        }
        if let Some(horizontal) = horizontal
            && let Some(horizontal_scrollbar) = terminal_horizontal_scrollbar_for_viewport(
                f32::from(grid_viewport_width),
                f32::from(horizontal.max_scroll_px),
                f32::from(horizontal.total_offset_px),
            )
        {
            paint_horizontal_scrollbar(
                horizontal_scrollbar,
                viewport_origin,
                grid_viewport_width,
                bounds.size.height,
                window,
            );
        }
        if let Some(cache) = &self.layout_cache {
            let mut cache = cache.borrow_mut();
            if let Some(started) = paint_started {
                cache.record_paint_duration(started.elapsed());
                cache.performance.text_rows_replayed += replayed as u64;
                cache.performance.text_rows_painted += (layout.cached_rows.len() - replayed) as u64;
            }
            if cache
                .last_frame
                .as_ref()
                .is_some_and(|(_, frame)| Arc::ptr_eq(frame, layout))
            {
                cache.paint = Some(layers);
            }
        }
    }
}

fn snap_pixels_to_device(value: Pixels, scale_factor: f32) -> Pixels {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        return value;
    }
    px((f32::from(value) * scale_factor).round() / scale_factor)
}

#[cfg(test)]
mod tests;
