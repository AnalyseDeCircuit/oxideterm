//! Exports the `Term` type which is a high-level API for the Grid.

use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;
use std::{cmp, mem, ptr, slice, str};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as Base64;
use bitflags::bitflags;
use log::{debug, trace};
use unicode_width::UnicodeWidthChar;

use crate::event::{Event, EventListener};
use crate::grid::{Dimensions, Grid, GridIterator, Scroll};
use crate::index::{self, Boundary, Column, Direction, Line, Point, Side};
use crate::selection::{Selection, SelectionRange, SelectionType};
use crate::term::cell::{Cell, CellCore, Flags, LineLength};
use crate::term::color::Colors;
use crate::vi_mode::{ViModeCursor, ViMotion};
use crate::vte::ansi::{
    self, Attr, CharsetIndex, Color, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, NamedColor, NamedMode, NamedPrivateMode, PrivateMode, Rgb,
    StandardCharset,
};

pub mod cell;
pub mod color;
pub mod grapheme;
pub mod graphics;
pub mod search;
#[cfg(any(
    all(target_arch = "aarch64", target_feature = "neon"),
    all(target_arch = "x86_64", target_feature = "sse2"),
))]
mod wide;

pub use grapheme::UnicodeWidthPolicy;

/// Minimum number of columns.
///
/// A minimum of 2 is necessary to hold fullwidth unicode characters.
pub const MIN_COLUMNS: usize = 2;

/// Minimum number of visible lines.
pub const MIN_SCREEN_LINES: usize = 1;

/// Max size of the window title stack.
const TITLE_STACK_MAX_DEPTH: usize = 4096;

/// Default semantic escape characters.
pub const SEMANTIC_ESCAPE_CHARS: &str = ",│`|:\"' ()[]{}<>\t";

/// Max size of the keyboard modes.
const KEYBOARD_MODE_STACK_MAX_DEPTH: usize = TITLE_STACK_MAX_DEPTH;

/// Default tab interval, corresponding to terminfo `it` value.
const INITIAL_TABSTOPS: usize = 8;

#[inline(always)]
pub(crate) fn char_width_fast(c: char) -> Option<usize> {
    let code = c as u32;
    if (0x20..=0x7e).contains(&code)
        || (0x00c0..=0x00ff).contains(&code)
        || (0x0391..=0x03a1).contains(&code)
        || (0x03a3..=0x03ce).contains(&code)
        || (0x0400..=0x045f).contains(&code)
    {
        return Some(1);
    }
    // Common East Asian fullwidth ranges verified exhaustively against unicode_width.
    if (0x4e00..=0x9fff).contains(&code)
        || (0xac00..=0xd7a3).contains(&code)
        || (0x3041..=0x3096).contains(&code)
        || (0x30a0..=0x30ff).contains(&code)
        || (0xff01..=0xff60).contains(&code)
    {
        return Some(2);
    }
    c.width()
}

// In validated UTF-8 these entire lead-byte ranges are independent CJK
// ideographs or precomposed Hangul syllables. Other triples need a scalar check.
#[inline]
fn is_simple_wide_lead(byte: u8) -> bool {
    matches!(byte, 0xe5..=0xe9 | 0xeb..=0xec)
}

#[inline]
fn measure_utf8_single_row(
    line: &str,
    columns: usize,
    grapheme_cluster: bool,
) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut boundaries = grapheme_cluster.then(|| grapheme::SpanBoundaries::new(line));
    // Consume only a proven prefix. A short or interrupted run resumes the
    // normal width loop without a SIMD eligibility check on every scalar.
    #[cfg(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    ))]
    let prefix = wide::measure_prefix(line, columns);
    #[cfg(not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "x86_64", target_feature = "sse2"),
    )))]
    let prefix = 0;
    let mut i = prefix;
    let mut wide_count = prefix / 3;
    let mut cols = 2 * wide_count;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte < 0x80 {
            if byte == 0 {
                return None;
            }
            cols += 1;
            i += 1;
        } else if byte == 0xc3 {
            // U+00C0..=U+00FF: Latin-1 Supplement letters, all width 1.
            cols += 1;
            i += 2;
        } else if is_simple_wide_lead(byte) {
            cols += 2;
            wide_count += 1;
            i += 3;
        } else {
            let c = line[i..].chars().next().unwrap();
            let width = match char_width_fast(c) {
                Some(w @ (1 | 2)) if c != '\u{10eeee}' => w,
                _ => return None,
            };
            if let Some(boundaries) = &mut boundaries
                && !grapheme::is_grapheme_fast_path_safe(c)
                && !boundaries.independent(c, i + c.len_utf8())
            {
                return None;
            }
            cols += width;
            wide_count += usize::from(width == 2);
            i += c.len_utf8();
        }
        if cols > columns {
            return None;
        }
    }
    Some((cols, wide_count))
}

// Specialize once per span, not once per character. Owned cells still handle
// hyperlinks, combining marks and independent underline colors.
trait SpanCell: Clone {
    fn flags(&self) -> Flags;
    fn set_glyph(&mut self, c: char, flags: Flags);
}

impl SpanCell for CellCore {
    #[inline]
    fn flags(&self) -> Flags { self.flags }
    #[inline]
    fn set_glyph(&mut self, c: char, flags: Flags) {
        self.c = c;
        self.flags = flags;
    }
}

impl SpanCell for Cell {
    #[inline]
    fn flags(&self) -> Flags { self.flags }
    #[inline]
    fn set_glyph(&mut self, c: char, flags: Flags) {
        self.c = c;
        self.flags = flags;
    }
}

#[inline]
fn write_glyph<C: SpanCell>(cells: &mut [C], template: &C, c: char, width: usize) {
    let flags = template.flags();
    let mut glyph = template.clone();
    if width == 2 {
        glyph.set_glyph(c, flags | Flags::WIDE_CHAR);
        let mut spacer = template.clone();
        spacer.set_glyph(' ', flags | Flags::WIDE_CHAR_SPACER);
        cells[1] = spacer;
    } else {
        glyph.set_glyph(c, flags);
    }
    cells[0] = glyph;
}

fn write_fresh_line(
    row: &mut crate::grid::Row<Cell>, line: &str, cols: usize, wide_count: usize, template: &Cell,
) {
    fn fill<C: SpanCell>(cells: &mut [C], line: &str, wide_count: usize, template: &C) {
        // Only measured, independent one- and two-column characters reach
        // a fresh row. Uniform widths need no second Unicode lookup.
        if wide_count == 0 && line.len() == cells.len() {
            for (dst, byte) in cells.iter_mut().zip(line.bytes()) {
                let mut cell = template.clone();
                cell.set_glyph(char::from(byte), template.flags());
                *dst = cell;
            }
        } else if wide_count == 0 {
            for (dst, c) in cells.iter_mut().zip(line.chars()) {
                let mut cell = template.clone();
                cell.set_glyph(c, template.flags());
                *dst = cell;
            }
        } else if cells.len() == 2 * wide_count {
            for (pair, c) in cells.chunks_exact_mut(2).zip(line.chars()) {
                write_glyph(pair, template, c, 2);
            }
        } else {
            let mut col = 0;
            for c in line.chars() {
                let width = char_width_fast(c).unwrap_or(1);
                write_glyph(&mut cells[col..], template, c, width);
                col += width;
            }
        }
    }
    if template.extra.is_none() && let Some(cells) = row.core_cells_mut(0..cols) {
        let core = CellCore::plain(template);
        #[cfg(any(
            all(target_arch = "aarch64", target_feature = "neon"),
            all(target_arch = "x86_64", target_feature = "sse2"),
        ))]
        if wide_count >= wide::LANES {
            if cols == 2 * wide_count {
                let mut pairs = cells.chunks_exact_mut(2);
                wide::decode(line, cols, |c| write_glyph(pairs.next().unwrap(), &core, c, 2));
                debug_assert_eq!(pairs.len(), 0);
                return;
            }
            if wide::simple_runs(line, cols, wide_count) {
                let mut col = 0;
                wide::runs(line, |run, ascii| {
                    if ascii {
                        for byte in run.bytes() {
                            let mut cell = core;
                            cell.c = char::from(byte);
                            cells[col] = cell;
                            col += 1;
                        }
                    } else {
                        wide::decode(run, run.len() / 3 * 2, |c| {
                            write_glyph(&mut cells[col..], &core, c, 2);
                            col += 2;
                        });
                    }
                });
                debug_assert_eq!(col, cols);
                return;
            }
        }
        fill(cells, line, wide_count, &core);
    } else {
        fill(row.cells_mut(0..cols), line, wide_count, template);
    }
}

fn write_mixed_prefix<const GRAPHEME: bool>(
    row: &mut crate::grid::Row<Cell>, start: usize, template: &Cell,
    chars: &mut str::Chars<'_>, slow: &mut Option<char>, last_width: &mut usize,
) -> usize {
    fn fill<const GRAPHEME: bool, C: SpanCell>(
        cells: &mut [C], template: &C, chars: &mut str::Chars<'_>,
        slow: &mut Option<char>, last_width: &mut usize,
    ) -> usize {
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        let mut used = 0;
        let text = chars.as_str();
        let mut boundaries = GRAPHEME.then(|| grapheme::SpanBoundaries::new(text));
        while let Some(c) = chars.next() {
            let width = match char_width_fast(c) {
                Some(w @ (1 | 2)) if c != '\u{10eeee}' => w,
                _ => {
                    *slow = Some(c);
                    break;
                },
            };
            // At the start of a fragment the previous base may be in the grid,
            // outside the string available to the boundary cursor.
            if let Some(boundaries) = &mut boundaries
                && !grapheme::is_grapheme_fast_path_safe(c)
                && (used == 0 || !boundaries.independent(c, text.len() - chars.as_str().len()))
            {
                *slow = Some(c);
                break;
            }
            if used + width > cells.len()
                || cells[used].flags().intersects(wide)
                || (width == 2 && cells[used + 1].flags().intersects(wide))
            {
                *slow = Some(c);
                break;
            }
            write_glyph(&mut cells[used..], template, c, width);
            used += width;
            if GRAPHEME {
                *last_width = width;
            }
        }
        used
    }

    if template.extra.is_none()
        && let Some(count) = row.write_core_prefix(start, |cells| {
            fill::<GRAPHEME, _>(cells, &CellCore::plain(template), chars, slow, last_width)
        })
    {
        return count;
    }
    row.write_prefix(start, |cells| fill::<GRAPHEME, _>(cells, template, chars, slow, last_width))
}

#[inline]
fn next_ascii_line<'a>(text: &'a str, offset: &mut usize) -> &'a str {
    // The parser validates the CRLF framing before forwarding a line batch.
    let relative_end = text[*offset..].find('\r').unwrap();
    let line_end = *offset + relative_end;
    debug_assert_eq!(text.as_bytes().get(line_end + 1), Some(&b'\n'));
    let line = &text[*offset..line_end];
    *offset = line_end + 2;
    line
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct TermMode: u32 {
        const NONE                    = 0;
        const SHOW_CURSOR             = 1;
        const APP_CURSOR              = 1 << 1;
        const APP_KEYPAD              = 1 << 2;
        const MOUSE_REPORT_CLICK      = 1 << 3;
        const BRACKETED_PASTE         = 1 << 4;
        const SGR_MOUSE               = 1 << 5;
        const MOUSE_MOTION            = 1 << 6;
        const LINE_WRAP               = 1 << 7;
        const LINE_FEED_NEW_LINE      = 1 << 8;
        const ORIGIN                  = 1 << 9;
        const INSERT                  = 1 << 10;
        const FOCUS_IN_OUT            = 1 << 11;
        const ALT_SCREEN              = 1 << 12;
        const MOUSE_DRAG              = 1 << 13;
        const UTF8_MOUSE              = 1 << 14;
        const ALTERNATE_SCROLL        = 1 << 15;
        const VI                      = 1 << 16;
        const URGENCY_HINTS           = 1 << 17;
        const DISAMBIGUATE_ESC_CODES  = 1 << 18;
        const REPORT_EVENT_TYPES      = 1 << 19;
        const REPORT_ALTERNATE_KEYS   = 1 << 20;
        const REPORT_ALL_KEYS_AS_ESC  = 1 << 21;
        const REPORT_ASSOCIATED_TEXT  = 1 << 22;
        const REPORT_COLOR_SCHEME     = 1 << 23;
        const WIN32_INPUT             = 1 << 24;
        const GRAPHEME_CLUSTER        = 1 << 25;
        const MOUSE_MODE              = Self::MOUSE_REPORT_CLICK.bits() | Self::MOUSE_MOTION.bits() | Self::MOUSE_DRAG.bits();
        const KITTY_KEYBOARD_PROTOCOL = Self::DISAMBIGUATE_ESC_CODES.bits()
                                      | Self::REPORT_EVENT_TYPES.bits()
                                      | Self::REPORT_ALTERNATE_KEYS.bits()
                                      | Self::REPORT_ALL_KEYS_AS_ESC.bits()
                                      | Self::REPORT_ASSOCIATED_TEXT.bits();
         const ANY                    = u32::MAX;
    }
}

impl From<KeyboardModes> for TermMode {
    fn from(value: KeyboardModes) -> Self {
        let mut mode = Self::empty();

        let disambiguate_esc_codes = value.contains(KeyboardModes::DISAMBIGUATE_ESC_CODES);
        mode.set(TermMode::DISAMBIGUATE_ESC_CODES, disambiguate_esc_codes);

        let report_event_types = value.contains(KeyboardModes::REPORT_EVENT_TYPES);
        mode.set(TermMode::REPORT_EVENT_TYPES, report_event_types);

        let report_alternate_keys = value.contains(KeyboardModes::REPORT_ALTERNATE_KEYS);
        mode.set(TermMode::REPORT_ALTERNATE_KEYS, report_alternate_keys);

        let report_all_keys_as_esc = value.contains(KeyboardModes::REPORT_ALL_KEYS_AS_ESC);
        mode.set(TermMode::REPORT_ALL_KEYS_AS_ESC, report_all_keys_as_esc);

        let report_associated_text = value.contains(KeyboardModes::REPORT_ASSOCIATED_TEXT);
        mode.set(TermMode::REPORT_ASSOCIATED_TEXT, report_associated_text);

        mode
    }
}

impl Default for TermMode {
    fn default() -> TermMode {
        TermMode::SHOW_CURSOR
            | TermMode::LINE_WRAP
            | TermMode::ALTERNATE_SCROLL
            | TermMode::URGENCY_HINTS
    }
}

/// Convert a terminal point to a viewport relative point.
#[inline]
pub fn point_to_viewport(display_offset: usize, point: Point) -> Option<Point<usize>> {
    let viewport_line = point.line.0 + display_offset as i32;
    usize::try_from(viewport_line).ok().map(|line| Point::new(line, point.column))
}

/// Convert a viewport relative point to a terminal point.
#[inline]
pub fn viewport_to_point(display_offset: usize, point: Point<usize>) -> Point {
    let line = Line(point.line as i32) - display_offset;
    Point::new(line, point.column)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDamageBounds {
    /// Damaged line number.
    pub line: usize,

    /// Leftmost damaged column.
    pub left: usize,

    /// Rightmost damaged column.
    pub right: usize,
}

impl LineDamageBounds {
    #[inline]
    pub fn new(line: usize, left: usize, right: usize) -> Self {
        Self { line, left, right }
    }

    #[inline]
    pub fn undamaged(line: usize, num_cols: usize) -> Self {
        Self { line, left: num_cols, right: 0 }
    }

    #[inline]
    pub fn reset(&mut self, num_cols: usize) {
        *self = Self::undamaged(self.line, num_cols);
    }

    #[inline]
    pub fn expand(&mut self, left: usize, right: usize) {
        self.left = cmp::min(self.left, left);
        self.right = cmp::max(self.right, right);
    }

    #[inline]
    pub fn is_damaged(&self) -> bool {
        self.left <= self.right
    }
}

/// Terminal damage information collected since the last [`Term::reset_damage`] call.
#[derive(Debug)]
pub enum TermDamage<'a> {
    /// The entire terminal is damaged.
    Full,

    /// The full viewport scrolled upward, with additional row damage collected around it.
    ScrollUp {
        /// Number of rows shifted upward.
        lines: usize,
        /// Rows touched before or after the scroll operation.
        damage: TermDamageIterator<'a>,
    },

    /// Iterator over damaged lines in the terminal.
    Partial(TermDamageIterator<'a>),
}

/// Iterator over the terminal's viewport damaged lines.
#[derive(Clone, Debug)]
pub struct TermDamageIterator<'a> {
    line_damage: slice::Iter<'a, LineDamageBounds>,
    display_offset: usize,
}

impl<'a> TermDamageIterator<'a> {
    pub fn new(line_damage: &'a [LineDamageBounds], display_offset: usize) -> Self {
        // Live rows below the scrolled viewport stay reportable: overwrites
        // there must stay visible to damage consumers (selection pruning)
        // even while the rows themselves are off-screen. Consumers map the
        // entries to visible snapshot rows and filter out-of-range ones.
        Self { display_offset, line_damage: line_damage.iter() }
    }
}

impl Iterator for TermDamageIterator<'_> {
    type Item = LineDamageBounds;

    fn next(&mut self) -> Option<Self::Item> {
        self.line_damage.find_map(|line| {
            line.is_damaged().then_some(LineDamageBounds::new(
                line.line + self.display_offset,
                line.left,
                line.right,
            ))
        })
    }
}

/// State of the terminal damage.
struct TermDamageState {
    graphics: Option<graphics::GraphicsGridEvents>,
    /// Hint whether terminal should be damaged entirely regardless of the actual damage changes.
    full: bool,

    /// Accumulated full-viewport upward scroll since the last damage reset.
    scroll_up: usize,

    /// Information about damage on terminal lines.
    lines: Vec<LineDamageBounds>,

    /// Old terminal cursor point.
    last_cursor: Point,
}

impl TermDamageState {
    fn new(num_cols: usize, num_lines: usize) -> Self {
        let lines =
            (0..num_lines).map(|line| LineDamageBounds::undamaged(line, num_cols)).collect();

        Self { full: true, scroll_up: 0, lines, last_cursor: Default::default(), graphics: None }
    }

    #[inline]
    fn resize(&mut self, num_cols: usize, num_lines: usize) {
        // Reset point, so old cursor won't end up outside of the viewport.
        self.last_cursor = Default::default();
        self.full = true;
        self.scroll_up = 0;

        self.lines.clear();
        self.lines.reserve(num_lines);
        for line in 0..num_lines {
            self.lines.push(LineDamageBounds::undamaged(line, num_cols));
        }
    }

    /// Damage point inside of the viewport.
    #[inline]
    fn damage_point(&mut self, point: Point<usize>) {
        self.damage_line(point.line, point.column.0, point.column.0);
    }

    /// Expand `line`'s damage to span at least `left` to `right` column.
    #[inline]
    fn damage_line(&mut self, line: usize, left: usize, right: usize) {
        if let Some(events) = &self.graphics { events.dirty_row(line as i32); }
        self.lines[line].expand(left, right);
    }

    /// Reset information about terminal damage.
    fn reset(&mut self, num_cols: usize) {
        self.full = false;
        self.scroll_up = 0;
        self.lines.iter_mut().for_each(|line| line.reset(num_cols));
    }

    /// Record a scroll without adding work to the per-cell damage path.
    #[inline]
    fn scroll_up(&mut self, lines: usize) {
        // Compatibility and viewport-size checks are deferred until damage is consumed. Keeping
        // this to one branch-free accumulation avoids taxing terminal parsing for render policy.
        self.scroll_up = self.scroll_up.wrapping_add(lines);
    }
}

/// Aggregate line counts for the history benchmark; never retain terminal content.
#[cfg(feature = "bench")]
#[derive(Debug, Default)]
pub struct BatchStats {
    pub ascii_lines: usize,
    pub utf8_lines: usize,
    pub batch_scroll_rows: usize,
    pub direct_history_rows: usize,
}

pub struct Term<T> {
    #[cfg(feature = "bench")]
    pub batch_stats: BatchStats,

    /// Terminal focus controlling the cursor shape.
    pub is_focused: bool,

    /// Cursor for keyboard selection.
    pub vi_mode_cursor: ViModeCursor,

    pub selection: Option<Selection>,

    /// Currently active grid.
    ///
    /// Tracks the screen buffer currently in use. While the alternate screen buffer is active,
    /// this will be the alternate grid. Otherwise it is the primary screen buffer.
    grid: Grid<Cell>,

    /// Currently inactive grid.
    ///
    /// Opposite of the active grid. While the alternate screen buffer is active, this will be the
    /// primary grid. Otherwise it is the alternate screen buffer.
    inactive_grid: Grid<Cell>,
    history_identity: u64,
    history_switches: u64,

    /// Index into `charsets`, pointing to what ASCII is currently being mapped to.
    active_charset: CharsetIndex,

    /// Tabstops.
    tabs: TabStops,

    /// Mode flags.
    mode: TermMode,

    /// Scroll region.
    ///
    /// Range going from top to bottom of the terminal, indexed from the top of the viewport.
    scroll_region: Range<Line>,

    /// Modified terminal colors.
    colors: Colors,

    /// Current style of the cursor.
    cursor_style: Option<CursorStyle>,

    /// Proxy for sending events to the event loop.
    event_proxy: T,

    /// Current title of the window.
    title: Option<String>,

    /// Stack of saved window titles. When a title is popped from this stack, the `title` for the
    /// term is set.
    title_stack: Vec<Option<String>>,

    /// The stack for the keyboard modes.
    keyboard_mode_stack: Vec<KeyboardModes>,

    /// Currently inactive keyboard mode stack.
    inactive_keyboard_mode_stack: Vec<KeyboardModes>,

    /// Information about damaged cells.
    damage: TermDamageState,
    resize_generation: u64,
    graphics_events: Option<graphics::GraphicsGridEvents>,
    last_grapheme_anchor: Option<grapheme::GraphemeAnchor>,
    pending_grapheme_prepend: Vec<char>,
    /// Evicted tail cell(s) from an INSERT-mode width-2 shift so an immediate `2 -> 1`
    /// grapheme narrowing (e.g. VS15) restores either the single cell evicted from `cols - 2`
    /// or the complete wide pair originally at `cols - 3..=cols - 2`.
    insert_evicted_tail: Option<(Cell, Option<Cell>)>,

    /// Config directly for the terminal.
    config: Config,
}

/// Configuration options for the [`Term`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The maximum amount of scrolling history.
    pub scrolling_history: usize,

    /// Default cursor style to reset the cursor to.
    pub default_cursor_style: CursorStyle,

    /// Cursor style for Vi mode.
    pub vi_mode_cursor_style: Option<CursorStyle>,

    /// The characters which terminate semantic selection.
    ///
    /// The default value is [`SEMANTIC_ESCAPE_CHARS`].
    pub semantic_escape_chars: String,

    /// Whether to enable kitty keyboard protocol.
    pub kitty_keyboard: bool,

    /// OSC52 support mode.
    pub osc52: Osc52,

    /// Unicode grapheme width policy for DEC Mode 2027.
    pub unicode_width_policy: UnicodeWidthPolicy,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scrolling_history: 10000,
            semantic_escape_chars: SEMANTIC_ESCAPE_CHARS.to_owned(),
            default_cursor_style: Default::default(),
            vi_mode_cursor_style: Default::default(),
            kitty_keyboard: Default::default(),
            osc52: Default::default(),
            unicode_width_policy: Default::default(),
        }
    }
}

/// OSC 52 behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(rename_all = "lowercase"))]
pub enum Osc52 {
    /// The handling of the escape sequence is disabled.
    Disabled,
    /// Only copy sequence is accepted.
    ///
    /// This option is the default as a compromise between entirely
    /// disabling it (the most secure) and allowing `paste` (the less secure).
    #[default]
    OnlyCopy,
    /// Only paste sequence is accepted.
    OnlyPaste,
    /// Both are accepted.
    CopyPaste,
}

impl<T> Term<T> {
    pub fn graphics_events(&mut self) -> graphics::GraphicsGridEvents {
        let events = self.graphics_events.get_or_insert_with(Default::default).clone();
        events
    }

    /// Advance raster output without writing text or invoking newline-mode carriage returns.
    pub fn advance_graphics_cursor(&mut self, rows: usize, column: usize)
    where
        T: EventListener,
    {
        for _ in 0..rows {
            self.linefeed();
        }
        self.damage_cursor();
        self.grid.cursor.point.column = Column(column.min(self.columns().saturating_sub(1)));
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
    }

    pub fn capture_sixel_background(&self) {
        if let Some(events) = &self.graphics_events {
            events.capture_sixel_background(self.grid.cursor.template.bg);
        }
    }

    fn record_graphics_change(&self, change: graphics::GraphicsGridChange) {
        if let Some(events) = &self.graphics_events { events.record(change); }
    }

    #[inline]
    fn erase_sixel(&self, top: i32, bottom: i32, left: usize, right: usize) {
        if let Some(events) = &self.graphics_events {
            events.erase_sixel(self.mode.contains(TermMode::ALT_SCREEN), top, bottom, left, right);
        }
    }

    fn shift_sixel_columns(&self, line: i32, start: usize, count: usize, insert: bool) {
        if let Some(events) = &self.graphics_events {
            let delta = if insert { count as i32 } else { -(count as i32) };
            events.shift_sixel(self.mode.contains(TermMode::ALT_SCREEN), line, start, self.columns(), delta);
        }
    }
    #[inline]
    pub fn scroll_display(&mut self, scroll: Scroll)
    where
        T: EventListener,
    {
        let old_display_offset = self.grid.display_offset();
        self.grid.scroll_display(scroll);
        self.event_proxy.send_event(Event::MouseCursorDirty);

        // Clamp vi mode cursor to the viewport.
        let viewport_start = -(self.grid.display_offset() as i32);
        let viewport_end = viewport_start + self.bottommost_line().0;
        let vi_cursor_line = &mut self.vi_mode_cursor.point.line.0;
        *vi_cursor_line = cmp::min(viewport_end, cmp::max(viewport_start, *vi_cursor_line));
        self.vi_mode_recompute_selection();

        // Damage everything if display offset changed.
        if old_display_offset != self.grid().display_offset() {
            self.mark_fully_damaged();
        }
    }

    pub fn new<D: Dimensions>(config: Config, dimensions: &D, event_proxy: T) -> Term<T> {
        let num_cols = dimensions.columns();
        let num_lines = dimensions.screen_lines();

        let history_size = config.scrolling_history;
        let grid = Grid::new(num_lines, num_cols, history_size);
        let inactive_grid = Grid::new(num_lines, num_cols, 0);

        let tabs = TabStops::new(grid.columns());

        let scroll_region = Line(0)..Line(grid.screen_lines() as i32);

        // Initialize terminal damage, covering the entire terminal upon launch.
        let damage = TermDamageState::new(num_cols, num_lines);

        let mut mode = TermMode::default();
        if config.unicode_width_policy == UnicodeWidthPolicy::Grapheme {
            mode.insert(TermMode::GRAPHEME_CLUSTER);
        }

        Term {
            #[cfg(feature = "bench")]
            batch_stats: BatchStats::default(),
            inactive_grid,
            history_identity: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            history_switches: 0,
            scroll_region,
            event_proxy,
            damage,
            resize_generation: 0,
            graphics_events: None,
            last_grapheme_anchor: None,
            pending_grapheme_prepend: Vec::new(),
            insert_evicted_tail: None,
            config,
            grid,
            tabs,
            inactive_keyboard_mode_stack: Default::default(),
            keyboard_mode_stack: Default::default(),
            active_charset: Default::default(),
            vi_mode_cursor: Default::default(),
            cursor_style: Default::default(),
            colors: color::Colors::default(),
            title_stack: Default::default(),
            is_focused: Default::default(),
            selection: Default::default(),
            title: Default::default(),
            mode,
        }
    }

    /// Collect the information about the changes in the lines, which
    /// could be used to minimize the amount of drawing operations.
    ///
    /// The user controlled elements, like `Vi` mode cursor and `Selection` are **not** part of the
    /// collected damage state. Those could easily be tracked by comparing their old and new
    /// value between adjacent frames.
    ///
    /// After reading damage [`reset_damage`] should be called.
    ///
    /// [`reset_damage`]: Self::reset_damage
    #[must_use]
    pub fn damage(&mut self) -> TermDamage<'_> {
        // Ensure the entire terminal is damaged after entering insert mode.
        // Leaving is handled in the ansi handler.
        if self.mode.contains(TermMode::INSERT) {
            self.mark_fully_damaged();
        }

        let previous_cursor = mem::replace(&mut self.damage.last_cursor, self.grid.cursor.point);

        if self.damage.full || self.damage.scroll_up >= self.screen_lines() {
            return TermDamage::Full;
        }

        // Add information about old cursor position and new one if they are not the same, so we
        // cover everything that was produced by `Term::input`.
        if self.damage.last_cursor != previous_cursor {
            // Cursor coordinates are always inside viewport even if you have `display_offset`.
            let point = Point::new(previous_cursor.line.0 as usize, previous_cursor.column);
            self.damage.damage_point(point);
        }

        // Always damage current cursor.
        self.damage_cursor();

        // The iterator remains viewport-relative. Snapshot consumers decide whether a scroll can
        // be reused at the current display offset or must fall back to full damage.
        let display_offset = self.grid().display_offset();
        let damage = TermDamageIterator::new(&self.damage.lines, display_offset);
        if self.damage.scroll_up > 0 {
            TermDamage::ScrollUp { lines: self.damage.scroll_up, damage }
        } else {
            TermDamage::Partial(damage)
        }
    }

    /// Resets the terminal damage information.
    pub fn reset_damage(&mut self) {
        self.damage.reset(self.columns());
    }

    /// Forces the next damage query to report the full viewport, e.g. after palette changes.
    #[inline]
    pub fn mark_fully_damaged(&mut self) {
        self.damage.full = true;
        if let Some(events) = &self.graphics_events
            && events.has_placeholders()
        {
            for line in 0..self.screen_lines() { events.dirty_row(line as i32); }
        }
    }

    /// Set new options for the [`Term`].
    pub fn set_options(&mut self, options: Config)
    where
        T: EventListener,
    {
        let old_config = mem::replace(&mut self.config, options);

        let title_event = match &self.title {
            Some(title) => Event::Title(title.clone()),
            None => Event::ResetTitle,
        };

        self.event_proxy.send_event(title_event);

        self.resize_primary_history();

        if self.config.kitty_keyboard != old_config.kitty_keyboard {
            self.keyboard_mode_stack = Vec::new();
            self.inactive_keyboard_mode_stack = Vec::new();
            self.mode.remove(TermMode::KITTY_KEYBOARD_PROTOCOL);
        }

        if self.config.unicode_width_policy != old_config.unicode_width_policy {
            self.apply_unicode_width_policy(self.config.unicode_width_policy);
        }

        // Damage everything on config updates.
        self.mark_fully_damaged();
    }

    /// Update the Unicode grapheme width policy without resetting other terminal state.
    pub fn set_unicode_width_policy(&mut self, policy: UnicodeWidthPolicy) {
        if self.config.unicode_width_policy == policy {
            return;
        }
        self.config.unicode_width_policy = policy;
        self.apply_unicode_width_policy(policy);
    }

    fn apply_unicode_width_policy(&mut self, policy: UnicodeWidthPolicy) {
        self.clear_grapheme_state();
        match policy {
            UnicodeWidthPolicy::Auto | UnicodeWidthPolicy::Codepoint => {
                self.mode.remove(TermMode::GRAPHEME_CLUSTER);
            },
            UnicodeWidthPolicy::Grapheme => {
                self.mode.insert(TermMode::GRAPHEME_CLUSTER);
            },
        }
    }

    #[inline]
    fn clear_grapheme_state(&mut self) {
        self.last_grapheme_anchor = None;
        self.pending_grapheme_prepend.clear();
        self.insert_evicted_tail = None;
    }

    /// Resize the primary history without replaying title or keyboard configuration changes.
    pub fn set_scrollback_limit(&mut self, lines: usize) -> bool {
        if self.config.scrolling_history == lines {
            return false;
        }
        self.config.scrolling_history = lines;
        self.resize_primary_history();
        self.mark_fully_damaged();
        true
    }

    fn resize_primary_history(&mut self) {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.inactive_grid.update_history(self.config.scrolling_history);
        } else {
            self.grid.update_history(self.config.scrolling_history);
        }
        let primary = if self.mode.contains(TermMode::ALT_SCREEN) { &self.inactive_grid } else { &self.grid };
        self.record_graphics_change(graphics::GraphicsGridChange::TrimHistory { topmost: primary.topmost_line().0 });
    }

    /// Convert the active selection to a String.
    pub fn selection_to_string(&self) -> Option<String> {
        let selection_range = self.selection.as_ref().and_then(|s| s.to_range(self))?;
        let SelectionRange { start, end, .. } = selection_range;

        let mut res = String::new();

        match self.selection.as_ref() {
            Some(Selection { ty: SelectionType::Block, .. }) => {
                for line in (start.line.0..end.line.0).map(Line::from) {
                    res += self
                        .line_to_string(line, start.column..end.column, start.column.0 != 0)
                        .trim_end();
                    res += "\n";
                }

                res += self.line_to_string(end.line, start.column..end.column, true).trim_end();
            },
            Some(Selection { ty: SelectionType::Lines, .. }) => {
                res = self.bounds_to_string(start, end) + "\n";
            },
            _ => {
                res = self.bounds_to_string(start, end);
            },
        }

        Some(res)
    }

    /// Convert range between two points to a String.
    pub fn bounds_to_string(&self, start: Point, end: Point) -> String {
        let mut res = String::new();

        for line in (start.line.0..=end.line.0).map(Line::from) {
            let start_col = if line == start.line { start.column } else { Column(0) };
            let end_col = if line == end.line { end.column } else { self.last_column() };

            res += &self.line_to_string(line, start_col..end_col, line == end.line);
        }

        res.strip_suffix('\n').map(str::to_owned).unwrap_or(res)
    }

    /// Convert a single line in the grid to a String.
    fn line_to_string(
        &self,
        line: Line,
        mut cols: Range<Column>,
        include_wrapped_wide: bool,
    ) -> String {
        let mut text = String::new();

        let grid_line = &self.grid[line];
        let line_length = cmp::min(grid_line.line_length(), cols.end + 1);

        // Include wide char when trailing spacer is selected.
        if grid_line.cell(cols.start).flags.contains(Flags::WIDE_CHAR_SPACER) {
            cols.start -= 1;
        }

        let mut tab_mode = false;
        for column in (cols.start.0..line_length.0).map(Column::from) {
            let cell = grid_line.cell(column);

            // Skip over cells until next tab-stop once a tab was found.
            if tab_mode {
                if self.tabs[column] || cell.c != ' ' {
                    tab_mode = false;
                } else {
                    continue;
                }
            }

            if cell.c == '\t' {
                tab_mode = true;
            }

            if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                // Push cells primary character.
                text.push(cell.c);

                // Push zero-width characters.
                for c in cell.zerowidth().into_iter().flatten() {
                    text.push(*c);
                }
            }
        }

        if cols.end >= self.columns() - 1
            && (line_length.0 == 0
                || !self.grid[line].cell(line_length - 1).flags.contains(Flags::WRAPLINE))
        {
            text.push('\n');
        }

        // If wide char is not part of the selection, but leading spacer is, include it.
        if line_length == self.columns()
            && line_length.0 >= 2
            && grid_line.cell(line_length - 1).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            && include_wrapped_wide
        {
            text.push(self.grid[line - 1i32].cell(Column(0)).c);
        }

        text
    }

    /// Terminal content required for rendering.
    #[inline]
    pub fn renderable_content(&self) -> RenderableContent<'_>
    where
        T: EventListener,
    {
        RenderableContent::new(self)
    }

    /// Access to the raw grid data structure.
    pub fn grid(&self) -> &Grid<Cell> {
        &self.grid
    }

    pub fn history_identity(&self) -> u64 {
        self.history_identity
    }

    pub fn history_switches(&self) -> u64 {
        self.history_switches
    }

    /// Primary-screen annotations survive a resize while an alternate screen is active.
    pub fn primary_grid(&self) -> &Grid<Cell> {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            &self.inactive_grid
        } else {
            &self.grid
        }
    }

    pub fn resize_generation(&self) -> u64 {
        self.resize_generation
    }

    /// Alternate-screen scrolling must not move primary-screen annotations.
    pub fn primary_scrolled_out_lines(&self) -> usize {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.inactive_grid.scrolled_out_lines()
        } else {
            self.grid.scrolled_out_lines()
        }
    }

    /// Mutable access to the raw grid data structure.
    pub fn grid_mut(&mut self) -> &mut Grid<Cell> {
        &mut self.grid
    }

    /// Approximate total bytes retained by both primary and alternate grids.
    pub fn memory_bytes(&self) -> usize {
        mem::size_of::<Self>()
            .saturating_add(self.grid.memory_bytes())
            .saturating_add(self.inactive_grid.memory_bytes())
    }

    /// Start a new shell's modes without erasing the preceding session's output.
    pub fn reset_session_preserving_history(&mut self)
    where
        T: EventListener,
    {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.swap_alt();
        }
        let empty = Grid::new(self.screen_lines(), self.columns(), 0);
        let mut grid = mem::replace(&mut self.grid, empty);
        self.reset_state();
        grid.cursor.template = Cell::default();
        grid.cursor.charsets = Default::default();
        grid.cursor.input_needs_wrap = false;
        grid.saved_cursor = grid.cursor.clone();
        self.grid = grid;
        // Login screens may move to the origin before drawing. Archive the old viewport first.
        self.grid.clear_viewport();
        self.grid.cursor.point = Point::default();
        self.grid.saved_cursor = self.grid.cursor.clone();
        self.mark_fully_damaged();
    }

    /// Resize terminal to new dimensions.
    pub fn resize<S: Dimensions>(&mut self, size: S) {
        let old_cols = self.columns();
        let old_lines = self.screen_lines();

        let num_cols = size.columns();
        let num_lines = size.screen_lines();

        if old_cols == num_cols && old_lines == num_lines {
            debug!("Term::resize dimensions unchanged");
            return;
        }
        self.clear_grapheme_state();

        debug!("New num_cols is {num_cols} and num_lines is {num_lines}");
        self.resize_generation = self.resize_generation.wrapping_add(1);

        // Move vi mode cursor with the content.
        let history_size = self.history_size();
        let mut delta = num_lines as i32 - old_lines as i32;
        let min_delta = cmp::min(0, num_lines as i32 - self.grid.cursor.point.line.0 - 1);
        delta = cmp::min(cmp::max(delta, min_delta), history_size as i32);
        self.vi_mode_cursor.point.line += delta;

        let is_alt = self.mode.contains(TermMode::ALT_SCREEN);
        let old_graphics = self.graphics_events.as_ref().map(|events| {
            [(&self.grid, is_alt), (&self.inactive_grid, !is_alt)].map(|(grid, screen)| {
                let anchors = events.anchors(screen);
                let points = anchors.into_iter().map(|(id, point)| {
                    (id, grid.logical_position(point))
                }).collect::<Vec<_>>();
                (screen, points)
            })
        });
        self.grid.resize(!is_alt, num_lines, num_cols);
        self.inactive_grid.resize(is_alt, num_lines, num_cols);
        if let (Some(events), Some(old)) = (&self.graphics_events, old_graphics) {
            for (screen, points) in old {
                if points.is_empty() { continue; }
                let grid = if screen == is_alt { &self.grid } else { &self.inactive_grid };
                events.reflow(screen, grid, &points);
            }
        }

        // Invalidate selection and tabs only when necessary.
        if old_cols != num_cols {
            self.selection = None;

            // Recreate tabs list.
            self.tabs.resize(num_cols);
        } else if let Some(selection) = self.selection.take() {
            let max_lines = cmp::max(num_lines, old_lines) as i32;
            let range = Line(0)..Line(max_lines);
            self.selection = selection.rotate(self, &range, -delta);
        }

        // Clamp vi cursor to viewport.
        let vi_point = self.vi_mode_cursor.point;
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let viewport_bottom = viewport_top + self.bottommost_line();
        self.vi_mode_cursor.point.line =
            cmp::max(cmp::min(vi_point.line, viewport_bottom), viewport_top);
        self.vi_mode_cursor.point.column = cmp::min(vi_point.column, self.last_column());

        // Reset scrolling region.
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);

        // Resize damage information.
        self.damage.resize(num_cols, num_lines);
    }

    /// Active terminal modes.
    #[inline]
    pub fn mode(&self) -> &TermMode {
        &self.mode
    }

    /// Swap primary and alternate screen buffer.
    pub fn swap_alt(&mut self) {
        self.clear_grapheme_state();
        self.history_switches = self.history_switches.wrapping_add(1);
        if !self.mode.contains(TermMode::ALT_SCREEN) {
            // Set alt screen cursor to the current primary screen cursor.
            self.inactive_grid.cursor = self.grid.cursor.clone();

            // Drop information about the primary screens saved cursor.
            self.grid.saved_cursor = self.grid.cursor.clone();

            // Reset alternate screen contents.
            self.inactive_grid.reset_region(..);
        }

        mem::swap(&mut self.keyboard_mode_stack, &mut self.inactive_keyboard_mode_stack);
        let keyboard_mode =
            self.keyboard_mode_stack.last().copied().unwrap_or(KeyboardModes::NO_MODE).into();
        self.set_keyboard_mode(keyboard_mode, KeyboardModesApplyBehavior::Replace);

        mem::swap(&mut self.grid, &mut self.inactive_grid);
        self.mode ^= TermMode::ALT_SCREEN;
        self.record_graphics_change(graphics::GraphicsGridChange::Screen { alternate: self.mode.contains(TermMode::ALT_SCREEN) });
        self.selection = None;
        self.mark_fully_damaged();
    }

    /// Scroll screen down.
    ///
    /// Text moves down; clear at bottom
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_down_relative(&mut self, origin: Line, mut lines: usize) {
        self.clear_grapheme_state();
        trace!("Scrolling down relative: origin={origin}, lines={lines}");

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);
        lines = cmp::min(lines, (self.scroll_region.end - origin).0 as usize);

        let region = origin..self.scroll_region.end;

        // Scroll selection.
        self.selection =
            self.selection.take().and_then(|s| s.rotate(self, &region, -(lines as i32)));

        // Scroll vi mode cursor.
        let line = &mut self.vi_mode_cursor.point.line;
        if region.start <= *line && region.end > *line {
            *line = cmp::min(*line + lines, region.end - 1);
        }

        // Scroll between origin and bottom
        self.grid.scroll_down(&region, lines);
        self.record_graphics_change(graphics::GraphicsGridChange::Scroll { alternate: self.mode.contains(TermMode::ALT_SCREEN), start: origin.0, end: self.scroll_region.end.0, delta: lines as i32, topmost: self.grid.topmost_line().0, history: false });
        self.mark_fully_damaged();
    }

    /// Scroll screen up
    ///
    /// Text moves up; clear at top
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_up_relative(&mut self, origin: Line, mut lines: usize) {
        self.clear_grapheme_state();
        trace!("Scrolling up relative: origin={origin}, lines={lines}");

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);

        let region = origin..self.scroll_region.end;

        self.grid.scroll_up(&region, lines);
        self.finish_scroll_up(region, lines);
    }

    fn finish_scroll_up(&mut self, region: Range<Line>, lines: usize) {
        // Both normal scrolling and direct history writes move the same rows.
        // Rotation depends on the screen dimensions, not on the old history size.
        self.selection = self.selection.take().and_then(|s| s.rotate(self, &region, lines as i32));
        self.record_graphics_change(graphics::GraphicsGridChange::Scroll { alternate: self.mode.contains(TermMode::ALT_SCREEN), start: region.start.0, end: region.end.0, delta: -(lines as i32), topmost: self.grid.topmost_line().0, history: region.start.0 == 0 && region.end.0 == self.screen_lines() as i32 && !self.mode.contains(TermMode::ALT_SCREEN) });

        // Scroll vi mode cursor.
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let top = if region.start == 0 { viewport_top } else { region.start };
        let line = &mut self.vi_mode_cursor.point.line;
        if (top <= *line) && region.end > *line {
            *line = cmp::max(*line - lines, top);
        }
        if region.start == 0 && region.end == Line(self.screen_lines() as i32) {
            // Full-screen upward scrolling preserves retained row identity. Keep only the
            // aggregate transform so snapshot consumers can reuse those rows without charging
            // every parsed cell for generation bookkeeping.
            self.damage.scroll_up(lines);
        } else {
            self.mark_fully_damaged();
        }
    }

    fn deccolm(&mut self)
    where
        T: EventListener,
    {
        // Setting 132 column font makes no sense, but run the other side effects.
        // Clear scrolling region.
        self.set_scrolling_region(1, None);

        // Clear grid.
        self.grid.reset_region(..);
        self.mark_fully_damaged();
    }

    #[inline]
    pub fn exit(&mut self)
    where
        T: EventListener,
    {
        self.event_proxy.send_event(Event::Exit);
    }

    /// Toggle the vi mode.
    #[inline]
    pub fn toggle_vi_mode(&mut self)
    where
        T: EventListener,
    {
        self.mode ^= TermMode::VI;

        if self.mode.contains(TermMode::VI) {
            let display_offset = self.grid.display_offset() as i32;
            if self.grid.cursor.point.line > self.bottommost_line() - display_offset {
                // Move cursor to top-left if terminal cursor is not visible.
                let point = Point::new(Line(-display_offset), Column(0));
                self.vi_mode_cursor = ViModeCursor::new(point);
            } else {
                // Reset vi mode cursor position to match primary cursor.
                self.vi_mode_cursor = ViModeCursor::new(self.grid.cursor.point);
            }
        }

        // Update UI about cursor blinking state changes.
        self.event_proxy.send_event(Event::CursorBlinkingChange);
    }

    /// Move vi mode cursor.
    #[inline]
    pub fn vi_motion(&mut self, motion: ViMotion)
    where
        T: EventListener,
    {
        // Require vi mode to be active.
        if !self.mode.contains(TermMode::VI) {
            return;
        }

        // Move cursor.
        self.vi_mode_cursor = self.vi_mode_cursor.motion(self, motion);
        self.vi_mode_recompute_selection();
    }

    /// Move vi cursor to a point in the grid.
    #[inline]
    pub fn vi_goto_point(&mut self, point: Point)
    where
        T: EventListener,
    {
        // Move viewport to make point visible.
        self.scroll_to_point(point);

        // Move vi cursor to the point.
        self.vi_mode_cursor.point = point;

        self.vi_mode_recompute_selection();
    }

    /// Update the active selection to match the vi mode cursor position.
    #[inline]
    fn vi_mode_recompute_selection(&mut self) {
        // Require vi mode to be active.
        if !self.mode.contains(TermMode::VI) {
            return;
        }

        // Update only if non-empty selection is present.
        if let Some(selection) = self.selection.as_mut().filter(|s| !s.is_empty()) {
            selection.update(self.vi_mode_cursor.point, Side::Left);
            selection.include_all();
        }
    }

    /// Scroll display to point if it is outside of viewport.
    pub fn scroll_to_point(&mut self, point: Point)
    where
        T: EventListener,
    {
        let display_offset = self.grid.display_offset() as i32;
        let screen_lines = self.grid.screen_lines() as i32;

        if point.line < -display_offset {
            let lines = point.line + display_offset;
            self.scroll_display(Scroll::Delta(-lines.0));
        } else if point.line >= (screen_lines - display_offset) {
            let lines = point.line + display_offset - screen_lines + 1i32;
            self.scroll_display(Scroll::Delta(-lines.0));
        }
    }

    /// Jump to the end of a wide cell.
    pub fn expand_wide(&self, mut point: Point, direction: Direction) -> Point {
        let flags = self.grid[point.line].cell(point.column).flags;

        match direction {
            Direction::Right
                if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                    && point.line + 1 < Line(self.screen_lines() as i32)
                    && self.grid[point.line + 1i32].cell(Column(0)).flags.contains(Flags::WIDE_CHAR) =>
            {
                point.column = Column(1);
                point.line += 1;
            },
            Direction::Right if flags.contains(Flags::WIDE_CHAR) => {
                point.column = cmp::min(point.column + 1, self.last_column());
            },
            Direction::Left if flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) => {
                if flags.contains(Flags::WIDE_CHAR_SPACER) {
                    point.column -= 1;
                }

                let prev = point.sub(self, Boundary::Grid, 1);
                if self.grid.cell(prev).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                    point = prev;
                }
            },
            _ => (),
        }

        point
    }

    #[inline]
    pub fn semantic_escape_chars(&self) -> &str {
        &self.config.semantic_escape_chars
    }

    #[cfg(test)]
    pub(crate) fn set_semantic_escape_chars(&mut self, semantic_escape_chars: &str) {
        self.config.semantic_escape_chars = semantic_escape_chars.into();
    }

    /// Active terminal cursor style.
    ///
    /// While vi mode is active, this will automatically return the vi mode cursor style.
    #[inline]
    pub fn cursor_style(&self) -> CursorStyle {
        let cursor_style = self.cursor_style.unwrap_or(self.config.default_cursor_style);

        if self.mode.contains(TermMode::VI) {
            self.config.vi_mode_cursor_style.unwrap_or(cursor_style)
        } else {
            cursor_style
        }
    }

    pub fn colors(&self) -> &Colors {
        &self.colors
    }

    /// Insert a linebreak at the current cursor position.
    ///
    /// Returns the grid `Line` where the source row now lives when wrapping
    /// preserved it above the cursor, or `None` when no preserved predecessor
    /// row exists (e.g. `LINE_WRAP` disabled, below the scroll region at screen
    /// bottom, or a 1-row non-top scroll region cleared in place).
    #[inline]
    fn wrapline(&mut self) -> Option<Line>
    where
        T: EventListener,
    {
        if !self.mode.contains(TermMode::LINE_WRAP) {
            return None;
        }

        trace!("Wrapping input");

        let before_line = self.grid.cursor.point.line;
        let column = self.grid.cursor.point.column;
        let next = before_line + 1;
        let source_line = if next >= self.scroll_region.end {
            if next == self.scroll_region.end {
                let region_lines = self.scroll_region.end.0 - self.scroll_region.start.0;
                if region_lines >= 2 {
                    self.grid[before_line].mark_wrapped(column);
                    self.linefeed();
                    Some(before_line - 1i32)
                } else if self.scroll_region.start == Line(0) {
                    self.grid[before_line].mark_wrapped(column);
                    self.linefeed();
                    (self.grid.topmost_line() < Line(0)).then_some(Line(-1))
                } else {
                    // 1-row non-top scroll region clears its sole row in place;
                    // the row above is unrelated and must not receive a spacer flag.
                    self.linefeed();
                    None
                }
            } else if next < self.screen_lines() {
                self.grid[before_line].mark_wrapped(column);
                self.linefeed();
                Some(before_line)
            } else {
                None
            }
        } else {
            self.grid[before_line].mark_wrapped(column);
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
            Some(before_line)
        };

        self.grid.cursor.point.column = Column(0);
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
        source_line
    }

    /// Write an already charset-mapped glyph. Mapping or correcting it again
    /// through `cell_mut` would expand an otherwise compact screen row.
    #[inline(always)]
    fn write_at_cursor(&mut self, c: char) {
        let fg = self.grid.cursor.template.fg;
        let bg = self.grid.cursor.template.bg;
        let flags = self.grid.cursor.template.flags;
        let extra = self.grid.cursor.template.extra.clone();

        if let Some(events) = &self.graphics_events
            && events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN)) {
            let point = self.grid.cursor.point;
            let flags = self.grid[point.line].cell(point.column).flags;
            let left = point.column.0.saturating_sub(usize::from(flags.contains(Flags::WIDE_CHAR_SPACER)));
            let right = (point.column.0 + 1 + usize::from(flags.contains(Flags::WIDE_CHAR))).min(self.columns());
            self.erase_sixel(point.line.0, point.line.0 + 1, left, right);
        }
        let point = self.grid.cursor.point;
        if extra.is_none()
            && let Some(cells) = self.grid[point.line].core_cells_mut(point.column.0..point.column.0 + 1)
            && !cells[0].flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER)
        {
            cells[0] = CellCore::plain(&Cell { c, fg, bg, flags, extra: None });
            return;
        }
        let mut cursor_cell = self.grid.cursor_cell();

        // Clear all related cells when overwriting a fullwidth cell.
        if cursor_cell.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
            // Remove wide char and spacer.
            let wide = cursor_cell.flags.contains(Flags::WIDE_CHAR);
            let point = self.grid.cursor.point;
            if wide && point.column < self.last_column() {
                self.grid[point.line].cell_mut(point.column + 1).flags.remove(Flags::WIDE_CHAR_SPACER);
            } else if point.column > 0 {
                self.grid[point.line].cell_mut(point.column - 1).clear_wide();
            }

            // Remove leading spacers.
            if point.column <= 1 && point.line != self.topmost_line() {
                let column = self.last_column();
                self.grid[point.line - 1i32].cell_mut(column).flags.remove(Flags::LEADING_WIDE_CHAR_SPACER);
            }

            cursor_cell = self.grid.cursor_cell();
        }

        cursor_cell.c = c;
        cursor_cell.fg = fg;
        cursor_cell.bg = bg;
        cursor_cell.flags = flags;
        cursor_cell.extra = extra;
    }

    #[inline]
    fn damage_cursor(&mut self) {
        // The normal cursor coordinates are always in viewport.
        let point =
            Point::new(self.grid.cursor.point.line.0 as usize, self.grid.cursor.point.column);
        self.damage.damage_point(point);
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: TermMode, apply: KeyboardModesApplyBehavior) {
        let active_mode = self.mode & TermMode::KITTY_KEYBOARD_PROTOCOL;
        self.mode &= !TermMode::KITTY_KEYBOARD_PROTOCOL;
        let new_mode = match apply {
            KeyboardModesApplyBehavior::Replace => mode,
            KeyboardModesApplyBehavior::Union => active_mode.union(mode),
            KeyboardModesApplyBehavior::Difference => active_mode.difference(mode),
        };
        trace!("Setting keyboard mode to {new_mode:?}");
        self.mode |= new_mode;
    }
}

impl<T: EventListener> Term<T> {
    #[inline]
    fn record_grapheme_anchor(&mut self, line: Line, cell_col: Column) {
        if self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
            self.last_grapheme_anchor = Some(grapheme::GraphemeAnchor {
                line,
                cell_col,
                expected_cursor_col: self.grid.cursor.point.column,
                expected_needs_wrap: self.grid.cursor.input_needs_wrap,
            });
        }
    }

    #[inline]
    fn last_grapheme_may_continue_with_fast_path_char(&self) -> bool {
        let Some(anchor) = self.last_grapheme_anchor else {
            return false;
        };
        if anchor.line != self.grid.cursor.point.line
            || anchor.expected_cursor_col != self.grid.cursor.point.column
            || anchor.expected_needs_wrap != self.grid.cursor.input_needs_wrap
            || anchor.cell_col.0 >= self.columns()
        {
            return false;
        }
        grapheme::cell_may_continue_with_fast_path_char(self.grid[anchor.line].cell(anchor.cell_col))
    }

    fn flush_pending_grapheme_prepend(&mut self) {
        if self.pending_grapheme_prepend.is_empty() {
            return;
        }
        let pending = mem::take(&mut self.pending_grapheme_prepend);
        let width = grapheme::slice_display_width(&pending);
        self.write_grapheme_sequence(&pending, width);
    }

    fn capture_insert_wide_evicted_tail(row: &[Cell], col: usize) -> Option<(Cell, Option<Cell>)> {
        let cols = row.len();
        if col + 2 >= cols {
            return None;
        }
        if cols >= 3 && cols - 3 >= col && row[cols - 3].flags.contains(Flags::WIDE_CHAR) {
            // A wide pair at `cols - 3..=cols - 2` gets orphaned at `cols - 1` by a 2-column
            // shift, but fits intact at `cols - 2..=cols - 1` if narrowed back to 1 column.
            return Some((row[cols - 3].clone(), Some(row[cols - 2].clone())));
        }
        if !row[cols - 2].flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
            return Some((row[cols - 2].clone(), None));
        }
        None
    }

    fn write_grapheme_sequence(&mut self, chars: &[char], width: usize) {
        let Some(&base_char) = chars.first() else {
            return;
        };
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
        }

        let columns = self.columns();
        self.insert_evicted_tail = None;
        if self.mode.contains(TermMode::INSERT) && self.grid.cursor.point.column + width < columns {
            let line = self.grid.cursor.point.line;
            let col = self.grid.cursor.point.column;
            self.shift_sixel_columns(line.0, col.0, width, true);
            let row = self.grid[line].as_mut_slice();
            if width == 2 {
                self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(row, col.0);
            }
            for c_idx in (col.0..(columns - width)).rev() {
                row[c_idx + width] = mem::take(&mut row[c_idx]);
            }
            for blank in &mut row[col.0..(col.0 + width)] {
                *blank = Cell::default();
            }
            if row[columns - 1].flags.contains(Flags::WIDE_CHAR) {
                let tail_bg = row[columns - 1].bg;
                row[columns - 1] = Cell { bg: tail_bg, ..Cell::default() };
            }
        }

        let mut written_col = self.grid.cursor.point.column;
        if width == 1 {
            self.write_at_cursor(base_char);
        } else if columns < 2 {
            self.grid.cursor.input_needs_wrap = true;
            return;
        } else if self.grid.cursor.point.column + 1 < columns && self.try_write_wide_pair(base_char) {
            self.grid.cursor.point.column += 1;
        } else {
            let mut wrapped_source_line = None;
            if self.grid.cursor.point.column + 1 >= columns {
                if self.mode.contains(TermMode::LINE_WRAP) {
                    // Use `write_at_cursor(' ')` so overwriting half of an existing wide glyph
                    // or a Sixel image at the right margin runs normal wide-cell repair and erase.
                    let blank_bg = self.grid.cursor.template.bg;
                    let saved_template = mem::replace(
                        &mut self.grid.cursor.template,
                        Cell { bg: blank_bg, ..Cell::default() },
                    );
                    self.write_at_cursor(' ');
                    self.grid.cursor.template = saved_template;
                    wrapped_source_line = self.wrapline();
                    written_col = Column(0);
                    if self.mode.contains(TermMode::INSERT) && 2 < columns {
                        let new_line = self.grid.cursor.point.line;
                        self.shift_sixel_columns(new_line.0, 0, 2, true);
                        let row = self.grid[new_line].as_mut_slice();
                        self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(row, 0);
                        for c_idx in (0..(columns - 2)).rev() {
                            row[c_idx + 2] = mem::take(&mut row[c_idx]);
                        }
                        row[0] = Cell::default();
                        row[1] = Cell::default();
                        if row[columns - 1].flags.contains(Flags::WIDE_CHAR) {
                            let tail_bg = row[columns - 1].bg;
                            row[columns - 1] = Cell { bg: tail_bg, ..Cell::default() };
                        }
                    }
                } else {
                    self.grid.cursor.input_needs_wrap = true;
                    return;
                }
            }

            // Write full width glyph to current cursor cell.
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR);
            self.write_at_cursor(base_char);
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR);

            // Write spacer to cell following the wide glyph.
            self.grid.cursor.point.column += 1;
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR_SPACER);
            self.write_at_cursor(' ');
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR_SPACER);

            if let Some(source_line) = wrapped_source_line {
                let last_col = self.last_column();
                self.grid[source_line]
                    .cell_mut(last_col)
                    .flags
                    .insert(Flags::LEADING_WIDE_CHAR_SPACER);
            }
        }

        let final_written_line = self.grid.cursor.point.line;
        if chars.len() > 1 {
            let cell = self.grid[final_written_line].cell_mut(written_col);
            for &extra in &chars[1..] {
                cell.push_zerowidth(extra);
            }
        }

        if self.grid.cursor.point.column + 1 < columns {
            self.grid.cursor.point.column += 1;
        } else {
            self.grid.cursor.input_needs_wrap = true;
        }
        self.record_grapheme_anchor(final_written_line, written_col);
    }

    /// Forward-only in-place grapheme continuation for DEC Mode 2027.
    ///
    /// Returns `true` when `c` was merged into the preceding grapheme cell.
    fn try_continue_grapheme_cluster(&mut self, c: char) -> bool {
        let Some(anchor) = self.last_grapheme_anchor else {
            return false;
        };
        if anchor.line != self.grid.cursor.point.line
            || anchor.expected_cursor_col != self.grid.cursor.point.column
            || anchor.expected_needs_wrap != self.grid.cursor.input_needs_wrap
            || anchor.cell_col.0 >= self.columns()
        {
            self.clear_grapheme_state();
            return false;
        }
        let prev_cell = self.grid[anchor.line].cell(anchor.cell_col);
        if prev_cell.zerowidth().map_or(0, |z| z.len()) >= cell::MAX_ZEROWIDTH_CHARS {
            // Do not silently swallow additional characters once the cell's zerowidth buffer is full.
            self.clear_grapheme_state();
            return false;
        }
        let Some(new_width) = grapheme::grapheme_continuation_width(prev_cell, c) else {
            return false;
        };
        let old_width = if prev_cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let cols = self.columns();

        self.grid[anchor.line].cell_mut(anchor.cell_col).push_zerowidth(c);

        match (old_width, new_width) {
            (1, 2) if anchor.cell_col.0 + 1 < cols => {
                let (fg, bg, base_flags) = {
                    let cell = self.grid[anchor.line].cell_mut(anchor.cell_col);
                    cell.flags.insert(Flags::WIDE_CHAR);
                    (cell.fg, cell.bg, cell.flags & !Flags::WIDE_CHAR)
                };
                if self.mode.contains(TermMode::INSERT) && anchor.cell_col.0 + 2 < cols {
                    // Shift trailing cells right by 1 without rotating the evicted tail cell back
                    // into `shift_start` (which could be a WIDE_CHAR_SPACER that causes
                    // `write_at_cursor` to wipe the wide glyph we are expanding).
                    let shift_start = anchor.cell_col.0 + 1;
                    self.shift_sixel_columns(anchor.line.0, shift_start, 1, true);
                    let row = self.grid[anchor.line].as_mut_slice();
                    for col in (shift_start..(cols - 1)).rev() {
                        row[col + 1] = mem::take(&mut row[col]);
                    }
                    row[shift_start] = Cell::default();
                    if row[cols - 1].flags.contains(Flags::WIDE_CHAR) {
                        let tail_bg = row[cols - 1].bg;
                        row[cols - 1] = Cell { bg: tail_bg, ..Cell::default() };
                    }
                }
                let saved_template = mem::replace(
                    &mut self.grid.cursor.template,
                    Cell {
                        c: ' ',
                        fg,
                        bg,
                        flags: base_flags | Flags::WIDE_CHAR_SPACER,
                        extra: None,
                    },
                );
                self.grid.cursor.point.column = Column(anchor.cell_col.0 + 1);
                self.grid.cursor.input_needs_wrap = false;
                self.write_at_cursor(' ');
                self.grid.cursor.template = saved_template;
                if anchor.cell_col.0 + 2 < cols {
                    self.grid.cursor.point.column = Column(anchor.cell_col.0 + 2);
                    self.grid.cursor.input_needs_wrap = false;
                } else {
                    self.grid.cursor.point.column = Column(cols - 1);
                    self.grid.cursor.input_needs_wrap = true;
                }
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, anchor.cell_col.0 + 2);
                let damage_right = if self.mode.contains(TermMode::INSERT) {
                    cols - 1
                } else {
                    anchor.cell_col.0 + 1
                };
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, damage_right);
                self.record_grapheme_anchor(anchor.line, anchor.cell_col);
            },
            (1, 2) if cols >= 2 && self.mode.contains(TermMode::LINE_WRAP) => {
                let (moved_c, moved_fg, moved_bg, base_flags, moved_extra) = {
                    let cell = self.grid[anchor.line].cell(anchor.cell_col);
                    (cell.c, cell.fg, cell.bg, cell.flags & !Flags::WIDE_CHAR, cell.extra.cloned())
                };
                {
                    let cell = self.grid[anchor.line].cell_mut(anchor.cell_col);
                    cell.c = ' ';
                    cell.extra = None;
                    cell.flags = base_flags;
                }
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, cols);
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, anchor.cell_col.0);

                // Forward wrap onto the next row; never rolls back history or scroll state.
                let wrapped_source_line = self.wrapline();
                let new_line = self.grid.cursor.point.line;
                self.insert_evicted_tail = None;
                if self.mode.contains(TermMode::INSERT) && 2 < cols {
                    self.shift_sixel_columns(new_line.0, 0, 2, true);
                    let row = self.grid[new_line].as_mut_slice();
                    self.insert_evicted_tail = Self::capture_insert_wide_evicted_tail(row, 0);
                    for col in (0..(cols - 2)).rev() {
                        row[col + 2] = mem::take(&mut row[col]);
                    }
                    row[0] = Cell::default();
                    row[1] = Cell::default();
                    if row[cols - 1].flags.contains(Flags::WIDE_CHAR) {
                        let tail_bg = row[cols - 1].bg;
                        row[cols - 1] = Cell { bg: tail_bg, ..Cell::default() };
                    }
                }
                let saved_template = mem::replace(
                    &mut self.grid.cursor.template,
                    Cell {
                        c: moved_c,
                        fg: moved_fg,
                        bg: moved_bg,
                        flags: base_flags | Flags::WIDE_CHAR,
                        extra: moved_extra,
                    },
                );
                self.write_at_cursor(moved_c);

                self.grid.cursor.point.column = Column(1);
                self.grid.cursor.template = Cell {
                    c: ' ',
                    fg: moved_fg,
                    bg: moved_bg,
                    flags: base_flags | Flags::WIDE_CHAR_SPACER,
                    extra: None,
                };
                self.write_at_cursor(' ');
                self.grid.cursor.template = saved_template;

                // Install LEADING_WIDE_CHAR_SPACER only when wrap actually preserved the source
                // row above the cursor, and after writing the wide pair so clearing a pre-existing
                // wide char at (new_line, 0) cannot strip our new leading spacer flag.
                if let Some(source_line) = wrapped_source_line {
                    let last_col = self.last_column();
                    self.grid[source_line]
                        .cell_mut(last_col)
                        .flags
                        .insert(Flags::LEADING_WIDE_CHAR_SPACER);
                }

                if 2 < cols {
                    self.grid.cursor.point.column = Column(2);
                    self.grid.cursor.input_needs_wrap = false;
                } else {
                    self.grid.cursor.point.column = Column(cols - 1);
                    self.grid.cursor.input_needs_wrap = true;
                }
                let damage_right = if self.mode.contains(TermMode::INSERT) { cols - 1 } else { 1 };
                self.damage.damage_line(new_line.0 as usize, 0, damage_right);
                self.record_grapheme_anchor(new_line, Column(0));
            },
            (2, 1) if anchor.cell_col.0 + 1 < cols => {
                self.grid[anchor.line].cell_mut(anchor.cell_col).flags.remove(Flags::WIDE_CHAR);
                let spacer_col = anchor.cell_col.0 + 1;
                let spacer_bg = self.grid[anchor.line].cell(Column(spacer_col)).bg;
                // Release the spacer using its own background and empty `extra` so intervening
                // SGR or OSC 8 hyperlink template updates do not bleed onto the cleared cell.
                let clean_blank = Cell { bg: spacer_bg, ..Cell::default() };
                // Erase the old wide glyph's Sixel coverage BEFORE shifting right-hand columns left
                // so a shifted Sixel slice at `spacer_col` is not immediately erased.
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, anchor.cell_col.0 + 2);
                if self.mode.contains(TermMode::INSERT) && spacer_col + 1 < cols {
                    self.shift_sixel_columns(anchor.line.0, spacer_col, 1, false);
                    let row = self.grid[anchor.line].as_mut_slice();
                    for col in spacer_col..(cols - 1) {
                        row[col] = mem::take(&mut row[col + 1]);
                    }
                    match self.insert_evicted_tail.take() {
                        Some((wide_base, Some(wide_spacer)))
                            if cols >= 2 && spacer_col <= cols - 2 =>
                        {
                            row[cols - 2] = wide_base;
                            row[cols - 1] = wide_spacer;
                        },
                        Some((single, None)) => {
                            row[cols - 1] = single;
                        },
                        _ => {
                            row[cols - 1] = clean_blank;
                        },
                    }
                } else {
                    self.insert_evicted_tail = None;
                    *self.grid[anchor.line].cell_mut(Column(spacer_col)) = clean_blank;
                }
                self.grid.cursor.point.column = Column(spacer_col);
                self.grid.cursor.input_needs_wrap = false;
                let damage_right = if self.mode.contains(TermMode::INSERT) {
                    cols - 1
                } else {
                    spacer_col
                };
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, damage_right);
                self.record_grapheme_anchor(anchor.line, anchor.cell_col);
            },
            _ => {
                let right = (anchor.cell_col.0 + old_width).min(cols);
                self.erase_sixel(anchor.line.0, anchor.line.0 + 1, anchor.cell_col.0, right);
                self.damage.damage_line(anchor.line.0 as usize, anchor.cell_col.0, right - 1);
            },
        }
        true
    }

    /// A character to be displayed.
    #[inline(never)]
    fn input_character(&mut self, c: char) {
        let mapped = self.grid.cursor.charsets[self.active_charset].map(c);
        let grapheme_mode = self.mode.contains(TermMode::GRAPHEME_CLUSTER);
        if grapheme_mode && mapped != '\u{10eeee}' {
            if self.pending_grapheme_prepend.is_empty() {
                if self.try_continue_grapheme_cluster(mapped) {
                    return;
                }
                if grapheme::is_prepend(mapped) {
                    // UAX #29 GB9b: Prepend characters bind to the following base character,
                    // regardless of whether the Prepend scalar itself reports width 0 or 1.
                    self.last_grapheme_anchor = None;
                    self.insert_evicted_tail = None;
                    self.pending_grapheme_prepend.push(mapped);
                    return;
                }
            } else {
                if grapheme::is_prepend(mapped) {
                    if self.pending_grapheme_prepend.len() < cell::MAX_ZEROWIDTH_CHARS {
                        self.pending_grapheme_prepend.push(mapped);
                        return;
                    }
                    self.flush_pending_grapheme_prepend();
                    self.pending_grapheme_prepend.push(mapped);
                    return;
                }
                if let Some(width) =
                    grapheme::pending_prepend_joins(&self.pending_grapheme_prepend, mapped)
                {
                    let mut cluster = mem::take(&mut self.pending_grapheme_prepend);
                    cluster.push(mapped);
                    // Non-Prepend follower (base or combining mark) terminates the pending
                    // Prepend buffer; commit it now so subsequent chars use normal continuation
                    // and break cleanly after `\u{0605}\u{0301}` before `A`.
                    self.write_grapheme_sequence(&cluster, width);
                    return;
                }
                self.flush_pending_grapheme_prepend();
            }
        }

        // Number of cells the char will occupy.
        let width = match mapped.width() {
            Some(width) => width,
            None => return,
        };

        // Handle zero-width characters.
        if width == 0 {
            // Get previous column.
            let mut column = self.grid.cursor.point.column;
            if !self.grid.cursor.input_needs_wrap {
                column.0 = column.saturating_sub(1);
            }

            // Put zerowidth characters over first fullwidth character cell.
            let line = self.grid.cursor.point.line;
            if self.grid[line].cell(column).flags.contains(Flags::WIDE_CHAR_SPACER) {
                column.0 = column.saturating_sub(1);
            }

            self.grid[line].cell_mut(column).push_zerowidth(mapped);
            let width = if self.grid[line].cell(column).flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
            let right = (column.0 + width).min(self.columns());
            self.erase_sixel(line.0, line.0 + 1, column.0, right);
            // A zero-width mark mutates the cell behind the cursor without
            // moving the cursor onto it, so without explicit damage both
            // repaint and selection pruning miss the change.
            self.damage.damage_line(line.0 as usize, column.0, right - 1);
            return;
        }

        self.write_grapheme_sequence(&[mapped], width);
    }

    #[inline]
    fn try_write_wide_pair(&mut self, c: char) -> bool {
        if self.mode.contains(TermMode::INSERT)
            || self.graphics_events.as_ref().is_some_and(|events| {
                events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
        {
            return false;
        }

        let point = self.grid.cursor.point;
        let template = self.grid.cursor.template.clone();
        if template.extra.is_none()
            && let Some(pair) = self.grid[point.line].core_cells_mut(point.column.0..point.column.0 + 2)
        {
            if (pair[0].flags | pair[1].flags).intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            ) {
                return false;
            }
            write_glyph(pair, &CellCore::plain(&template), c, 2);
            return true;
        }
        let pair = self.grid[point.line].cells_mut(point.column.0..point.column.0 + 2);
        // Overwriting half a wide glyph can also require repairing a neighboring row.
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        if (pair[0].flags | pair[1].flags).intersects(wide) {
            return false;
        }
        pair[0] = Cell { c, flags: template.flags | Flags::WIDE_CHAR, ..template.clone() };
        pair[1] = Cell { c: ' ', flags: template.flags | Flags::WIDE_CHAR_SPACER, ..template };
        true
    }

    #[inline(never)]
    fn input_mixed_text(&mut self, text: &str) {
        let mut chars = text.chars();
        let wide = Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
        if !self.mode.contains(TermMode::LINE_WRAP)
            || self.mode.contains(TermMode::INSERT)
            || self.grid.cursor.charsets[self.active_charset] != StandardCharset::Ascii
            || self.grid.cursor.template.flags.intersects(wide)
            || self.damage.graphics.is_some()
            || self.graphics_events.as_ref().is_some_and(|events| {
                events.has_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
        {
            chars.for_each(|c| self.input(c));
            return;
        }

        let columns = self.columns();
        let template = self.grid.cursor.template.clone();
        if !self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
            // Keep the default Codepoint hot path completely free of grapheme checks.
            while !chars.as_str().is_empty() {
                let point = self.grid.cursor.point;
                let mut slow = None;
                if self.grid.cursor.input_needs_wrap {
                    slow = chars.next();
                } else {
                    let written = write_mixed_prefix::<false>(
                        &mut self.grid[point.line], point.column.0, &template, &mut chars, &mut slow, &mut 0,
                    );
                    let end = point.column.0 + written;
                    self.grid.cursor.point.column = Column(end.min(columns - 1));
                    self.grid.cursor.input_needs_wrap = end == columns;
                }
                if let Some(c) = slow {
                    self.input(c);
                    if c == '\u{10eeee}' && self.damage.graphics.is_some() {
                        chars.for_each(|c| self.input(c));
                        return;
                    }
                }
            }
            return;
        }

        while !chars.as_str().is_empty() {
            let point = self.grid.cursor.point;
            let mut slow = None;
            if self.grid.cursor.input_needs_wrap
                || !self.pending_grapheme_prepend.is_empty()
                || self.last_grapheme_may_continue_with_fast_path_char()
            {
                // A combining mark, pending Prepend, Hangul L, Indic Virama, RI, or ZWJ
                // follower still belongs to the scalar grapheme path.
                slow = chars.next();
            } else {
                let mut last_char_width = 0usize;
                let written = write_mixed_prefix::<true>(
                    &mut self.grid[point.line], point.column.0, &template, &mut chars,
                    &mut slow, &mut last_char_width,
                );
                let end = point.column.0 + written;
                self.grid.cursor.point.column = Column(end.min(columns - 1));
                self.grid.cursor.input_needs_wrap = end == columns;
                if written > 0 {
                    let last_cell_col = Column(end.saturating_sub(last_char_width));
                    self.record_grapheme_anchor(point.line, last_cell_col);
                }
            }
            if let Some(c) = slow {
                self.input(c);
                if c == '\u{10eeee}' && self.damage.graphics.is_some() {
                    chars.for_each(|c| self.input(c));
                    return;
                }
            }
        }
    }

    // Keep placeholder bookkeeping out of the ordinary scalar writer.
    fn input_graphics_character(&mut self, c: char) {
        if c == '\u{10eeee}' && let Some(events) = &self.graphics_events {
            events.enable_placeholders();
            self.damage.graphics = Some(events.clone());
        }
        if let Some(events) = &self.damage.graphics { events.dirty_row(self.grid.cursor.point.line.0); }
        self.input_character(c);
        if let Some(events) = &self.damage.graphics { events.dirty_row(self.grid.cursor.point.line.0); }
    }

    // The allocation is shared across runs, but all deferred rows must
    // reach history before a wrapping record can move the cursor again.
    fn input_ascii_run<'a>(
        &mut self, text: &'a str, mut line_count: usize,
        pending: &mut std::collections::VecDeque<&'a str>,
    ) {
        debug_assert!(pending.is_empty());
        if line_count == 1 {
            self.input_ascii(&text[..text.len() - 2]);
            self.carriage_return();
            self.linefeed();
            return;
        }
        let full_scroll_region = Line(0)..Line(self.screen_lines() as i32);
        let mut text_offset = 0;
        // A PTY read often starts partway through a line. Only that first
        // fragment needs cursor-aware writes; its CRLF aligns the rest.
        if self.grid.cursor.input_needs_wrap || self.grid.cursor.point.column != Column(0) {
            self.input_ascii(next_ascii_line(text, &mut text_offset));
            self.carriage_return();
            self.linefeed();
            line_count -= 1;
        }
        let lines_before_scroll = (self.bottommost_line() - self.grid.cursor.point.line).0 as usize;
        let leading_lines = line_count.min(lines_before_scroll);

        for _ in 0..leading_lines {
            let line = next_ascii_line(text, &mut text_offset);
            self.input_ascii(line);
            self.carriage_return();
            self.linefeed();
        }

        let batch_capacity = self.screen_lines() - 1;
        let bottom_line = self.bottommost_line();
        let template = self.grid.cursor.template.clone();
        let mut remaining_lines = line_count - leading_lines;
        let mut original_rows = self.screen_lines();
        // Only rows beyond the original screen can bypass dense storage.
        pending.reserve_exact(remaining_lines.saturating_sub(original_rows).min(batch_capacity));
        while remaining_lines > 0 {
            let batch_lines = remaining_lines.min(batch_capacity);
            let original = original_rows.min(batch_lines);
            let deferred = batch_lines - original;
            // Only the old cursor row may have a suffix or a wide cell to repair.
            let prewritten = usize::from(original_rows == self.screen_lines());
            if prewritten != 0 {
                self.input_ascii(next_ascii_line(text, &mut text_offset));
                self.carriage_return();
            }
            if deferred == 0 {
                self.scroll_up(batch_lines);
            } else {
                self.grid.scroll_up_ascii(&full_scroll_region, batch_lines, &template, |i| {
                    i.checked_sub(original).map(|index| pending[index])
                });
                pending.drain(..deferred);
                self.finish_scroll_up(full_scroll_region.clone(), batch_lines);
            }
            #[cfg(feature = "bench")]
            {
                self.batch_stats.batch_scroll_rows += batch_lines;
                self.batch_stats.direct_history_rows += deferred.min(self.grid.history_size());
            }
            let first_line = bottom_line - batch_lines as i32;

            for offset in prewritten..batch_lines {
                let line = next_ascii_line(text, &mut text_offset);
                let line_index = first_line + offset as i32;
                self.erase_sixel(line_index.0, line_index.0 + 1, 0, line.len());
                if let Some(events) = &self.damage.graphics { events.dirty_row(line_index.0); }
                // This fresh row will cross the top before the call returns.
                if (line_index.0 as usize) < remaining_lines - batch_lines {
                    pending.push_back(line);
                    continue;
                }
                write_fresh_line(&mut self.grid[line_index], line, line.len(), 0, &template);
            }

            original_rows -= original;
            remaining_lines -= batch_lines;
        }

        debug_assert!(pending.is_empty());
        debug_assert_eq!(text_offset, text.len());
        self.clear_grapheme_state();
    }

    /// Only host palette changes notify subscribers; application OSC changes do not.
    pub fn notify_palette_changed(&mut self) {
        if self.mode.contains(TermMode::REPORT_COLOR_SCHEME) {
            self.private_device_status(996);
        }
    }
}

impl<T> Dimensions for Term<T> {
    #[inline]
    fn columns(&self) -> usize {
        self.grid.columns()
    }

    #[inline]
    fn screen_lines(&self) -> usize {
        self.grid.screen_lines()
    }

    #[inline]
    fn total_lines(&self) -> usize {
        self.grid.total_lines()
    }
}

impl<T: EventListener> Handler for Term<T> {
    #[inline]
    fn input(&mut self, c: char) {
        if c == '\u{10eeee}' || self.damage.graphics.is_some() {
            self.input_graphics_character(c);
        } else {
            self.input_character(c);
        }
    }

    /// Write printable text without splitting UTF-8 or losing terminal cell boundaries.
    fn input_text(&mut self, text: &str) {
        if text.is_ascii() {
            self.input_ascii(text);
        } else {
            self.input_mixed_text(text);
        }
    }

    // Line batches have already passed the parser's printable ASCII scan.
    fn input_ascii(&mut self, text: &str) {
        debug_assert!(text.is_ascii());
        let active_charset = self.grid.cursor.charsets[self.active_charset];
        if !self.pending_grapheme_prepend.is_empty()
            || !self.mode.contains(TermMode::LINE_WRAP)
            || self.mode.contains(TermMode::INSERT)
            || self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            )
        {
            for character in text.chars() {
                self.input(character);
            }
            return;
        }

        let bytes = text.as_bytes();
        let columns = self.columns();
        let mut processed = 0;
        while processed < bytes.len() {
            if self.grid.cursor.input_needs_wrap {
                self.wrapline();
            }

            let line = self.grid.cursor.point.line;
            let start = self.grid.cursor.point.column.0;
            let write_len = (columns - start).min(bytes.len() - processed);
            if let Some(events) = &self.damage.graphics { events.dirty_row(line.0); }
            let end = start + write_len;
            self.erase_sixel(line.0, line.0 + 1, start, end);

            let template = self.grid.cursor.template.clone();
            let row_fresh = self.grid[line].occupied_len() == 0;
            let src = &bytes[processed..processed + write_len];
            let mut written = 0;
            if active_charset == StandardCharset::Ascii && template.extra.is_none()
                && let Some(cells) = self.grid[line].core_cells_mut(start..end)
            {
                let mut core = CellCore::plain(&template);
                let count = if row_fresh { write_len } else {
                    cells.iter().position(|cell| cell.flags.intersects(
                        Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER,
                    )).unwrap_or(write_len)
                };
                for (cell, &byte) in cells[..count].iter_mut().zip(src) {
                    core.c = char::from(byte);
                    *cell = core;
                }
                written = count;
            } else {
                let cells = self.grid[line].cells_mut(start..end);
                for (cell, &byte) in cells.iter_mut().zip(src) {
                    if !row_fresh && cell.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
                        break;
                    }
                    written += 1;
                    cell.c = active_charset.map(char::from(byte));
                    cell.fg = template.fg;
                    cell.bg = template.bg;
                    cell.flags = template.flags;
                    cell.extra.clone_from(&template.extra);
                }
            }

            if written < write_len {
                // Repair the first overlapping wide cell at its actual cursor position.
                // Completed cells need neither a second scan nor scalar rewriting.
                self.grid.cursor.point.column = Column(start + written);
                processed += written;
                self.input(bytes[processed] as char);
                processed += 1;
                continue;
            }

            processed += write_len;
            if end == columns {
                self.grid.cursor.point.column = self.last_column();
                self.grid.cursor.input_needs_wrap = true;
            } else {
                self.grid.cursor.point.column = Column(end);
            }
            if write_len > 0 && self.mode.contains(TermMode::GRAPHEME_CLUSTER) {
                self.record_grapheme_anchor(line, Column(end - 1));
            }
        }
    }

    /// Complete printable ASCII lines terminated by carriage return and line feed.
    fn input_text_lines(&mut self, text: &str, line_count: usize, max_line_length: usize) {
        #[cfg(feature = "bench")]
        {
            self.batch_stats.ascii_lines += line_count;
        }
        let active_charset = self.grid.cursor.charsets[self.active_charset];
        let full_scroll_region = Line(0)..Line(self.screen_lines() as i32);
        // Scroll-before-write batching is equivalent only for images that scroll with text.
        let supports_batch = active_charset == StandardCharset::Ascii
            && self.pending_grapheme_prepend.is_empty()
            && !self.graphics_events.as_ref().is_some_and(|e| e.has_fixed_sixel(self.mode.contains(TermMode::ALT_SCREEN)))
            && self.mode.contains(TermMode::LINE_WRAP)
            && !self.mode.contains(TermMode::INSERT)
            && self.scroll_region == full_scroll_region
            && self.screen_lines() > 1
            && line_count >= 2
            && !self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            );

        if !supports_batch {
            let mut text_offset = 0;
            for _ in 0..line_count {
                let line = next_ascii_line(text, &mut text_offset);
                self.input_ascii(line);
                self.carriage_return();
                self.linefeed();
            }
            debug_assert_eq!(text_offset, text.len());
            return;
        }

        let columns = self.columns();
        let mut pending = std::collections::VecDeque::new();
        if max_line_length <= columns {
            return self.input_ascii_run(text, line_count, &mut pending);
        }

        // Only mixed-width groups need a second look at record boundaries.
        let mut start = 0;
        let mut offset = 0;
        let mut short_lines = 0;
        while offset < text.len() {
            let end = offset;
            let line = next_ascii_line(text, &mut offset);
            if line.len() <= columns {
                short_lines += 1;
                continue;
            }
            if short_lines != 0 {
                self.input_ascii_run(&text[start..end], short_lines, &mut pending);
                short_lines = 0;
            }
            self.input_ascii(line);
            self.carriage_return();
            self.linefeed();
            start = offset;
        }
        if short_lines != 0 {
            self.input_ascii_run(&text[start..], short_lines, &mut pending);
        }
    }

    /// Complete printable UTF-8 lines terminated by carriage return and line feed.
    fn input_utf8_lines(&mut self, text: &str, mut line_count: usize) {
        #[cfg(feature = "bench")]
        {
            self.batch_stats.utf8_lines += line_count;
        }
        let active_charset = self.grid.cursor.charsets[self.active_charset];
        let full_scroll_region = Line(0)..Line(self.screen_lines() as i32);
        let supports_batch = active_charset == StandardCharset::Ascii
            && self.pending_grapheme_prepend.is_empty()
            && self.damage.graphics.is_none()
            && !self.graphics_events.as_ref().is_some_and(|e| {
                e.has_fixed_sixel(self.mode.contains(TermMode::ALT_SCREEN))
            })
            && self.mode.contains(TermMode::LINE_WRAP)
            && !self.mode.contains(TermMode::INSERT)
            && self.scroll_region == full_scroll_region
            && self.screen_lines() > 1
            && line_count >= 2
            && !self.grid.cursor.template.flags.intersects(
                Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            );

        if !supports_batch {
            let mut text_offset = 0;
            for _ in 0..line_count {
                let line = next_ascii_line(text, &mut text_offset);
                self.input_text(line);
                self.carriage_return();
                self.linefeed();
            }
            debug_assert_eq!(text_offset, text.len());
            return;
        }

        let mut text_offset = 0;
        if self.grid.cursor.input_needs_wrap || self.grid.cursor.point.column != Column(0) {
            self.input_text(next_ascii_line(text, &mut text_offset));
            self.carriage_return();
            self.linefeed();
            line_count -= 1;
        }
        let lines_before_scroll = (self.bottommost_line() - self.grid.cursor.point.line).0 as usize;
        let leading_lines = line_count.min(lines_before_scroll);

        for _ in 0..leading_lines {
            let line = next_ascii_line(text, &mut text_offset);
            self.input_text(line);
            self.carriage_return();
            self.linefeed();
        }

        let columns = self.columns();
        let grapheme_cluster = self.mode.contains(TermMode::GRAPHEME_CLUSTER);
        let batch_capacity = self.screen_lines() - 1;
        // Keep one batch for history, one to scroll now, and one to tell
        // which of the current rows will leave the screen before the run ends.
        let window = batch_capacity.saturating_mul(3);
        let mut fast_lines = std::collections::VecDeque::with_capacity(
            (line_count - leading_lines).min(window),
        );
        while text_offset < text.len() {
            // A wrap or multi-scalar cluster affects only its own line. CRLF
            // restores the left margin and clears any pending grapheme anchor.
            fast_lines.clear();
            let mut exception = None;
            let bottom_line = self.bottommost_line();
            let template = self.grid.cursor.template.clone();
            let mut original_rows = self.screen_lines();
            let mut previous = 0;

            loop {
                while fast_lines.len() < window && exception.is_none() && text_offset < text.len() {
                    let line = next_ascii_line(text, &mut text_offset);
                    if self.damage.graphics.is_none()
                        && let Some((cols, wide_count)) =
                            measure_utf8_single_row(line, columns, grapheme_cluster)
                    {
                        fast_lines.push_back((line, cols, wide_count));
                    } else {
                        exception = Some(line);
                    }
                }

                let remaining_lines = fast_lines.len() - previous;
                if remaining_lines == 0 {
                    break;
                }
                let batch_lines = remaining_lines.min(batch_capacity);
                let original = original_rows.min(batch_lines);
                let deferred = batch_lines - original;
                let prewritten = usize::from(original_rows == self.screen_lines());
                if prewritten != 0 {
                    let (line, _, _) = fast_lines[0];
                    self.input_text(line);
                    self.carriage_return();
                }
                if deferred == 0 {
                    self.scroll_up(batch_lines);
                } else {
                    // Each new scroll displaces the corresponding row from
                    // the previous batch, except for the prewritten cursor row.
                    debug_assert_eq!(previous, batch_capacity);
                    self.grid.scroll_up_utf8(&full_scroll_region, batch_lines, &template, |i| {
                        (i >= original).then(|| fast_lines[i])
                    });
                    self.finish_scroll_up(full_scroll_region.clone(), batch_lines);
                }
                #[cfg(feature = "bench")]
                {
                    self.batch_stats.batch_scroll_rows += batch_lines;
                    self.batch_stats.direct_history_rows += deferred.min(self.grid.history_size());
                }
                let first_line = bottom_line - batch_lines as i32;

                // Rows packed on the next scroll need no cell writes. Only
                // a graphics observer needs their individual erase events.
                let hidden = remaining_lines.saturating_sub(batch_capacity).min(batch_lines);
                let start = if self.graphics_events.is_some() { prewritten } else { prewritten.max(hidden) };
                for offset in start..batch_lines {
                    let (line, cols, wide_count) = fast_lines[previous + offset];
                    let line_index = first_line + offset as i32;
                    self.erase_sixel(line_index.0, line_index.0 + 1, 0, cols);
                    if offset < hidden {
                        continue;
                    }
                    write_fresh_line(&mut self.grid[line_index], line, cols, wide_count, &template);
                }

                if remaining_lines == batch_lines {
                    break;
                }
                original_rows -= original;
                fast_lines.drain(..previous);
                previous = batch_lines;
            }

            if let Some(line) = exception {
                self.input_text(line);
                self.carriage_return();
                self.linefeed();
            }
        }
        debug_assert_eq!(text_offset, text.len());
        self.clear_grapheme_state();
    }

    #[inline]
    fn decaln(&mut self) {
        self.clear_grapheme_state();
        trace!("Decalnning");
        self.erase_sixel(0, self.screen_lines() as i32, 0, self.columns());

        for line in (0..self.screen_lines()).map(Line::from) {
            for column in 0..self.columns() {
                let cell = self.grid[line].cell_mut(Column(column));
                *cell = Cell::default();
                cell.c = 'E';
            }
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn goto(&mut self, line: i32, col: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        let line = Line(line);
        let col = Column(col);

        trace!("Going to: line={line}, col={col}");
        let (y_offset, max_y) = if self.mode.contains(TermMode::ORIGIN) {
            (self.scroll_region.start, self.scroll_region.end - 1)
        } else {
            (Line(0), self.bottommost_line())
        };

        self.damage_cursor();
        self.grid.cursor.point.line = cmp::max(cmp::min(line + y_offset, max_y), Line(0));
        self.grid.cursor.point.column = cmp::min(col, self.last_column());
        self.damage_cursor();
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn goto_line(&mut self, line: i32) {
        trace!("Going to line: {line}");
        self.goto(line, self.grid.cursor.point.column.0)
    }

    #[inline]
    fn goto_col(&mut self, col: usize) {
        trace!("Going to column: {col}");
        self.goto(self.grid.cursor.point.line.0, col)
    }

    #[inline]
    fn insert_blank(&mut self, count: usize) {
        self.clear_grapheme_state();
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure inserting within terminal bounds
        let count = cmp::min(count, self.columns() - cursor.point.column.0);

        let source = cursor.point.column;

        let line = cursor.point.line;
        self.shift_sixel_columns(line.0, source.0, count, true);
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);

        self.grid[line].shift_cells(source.0, count, true, bg.into());
    }

    #[inline]
    fn move_up(&mut self, lines: usize) {
        trace!("Moving up: {lines}");

        let line = self.grid.cursor.point.line - lines;
        let column = self.grid.cursor.point.column;
        self.goto(line.0, column.0)
    }

    #[inline]
    fn move_down(&mut self, lines: usize) {
        trace!("Moving down: {lines}");

        let line = self.grid.cursor.point.line + lines;
        let column = self.grid.cursor.point.column;
        self.goto(line.0, column.0)
    }

    #[inline]
    fn move_forward(&mut self, cols: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving forward: {cols}");
        let last_column = cmp::min(self.grid.cursor.point.column + cols, self.last_column());

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, self.grid.cursor.point.column.0, last_column.0);

        self.grid.cursor.point.column = last_column;
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn move_backward(&mut self, cols: usize) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving backward: {cols}");
        let column = self.grid.cursor.point.column.saturating_sub(cols);

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, column, self.grid.cursor.point.column.0);

        self.grid.cursor.point.column = Column(column);
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn identify_terminal(&mut self, intermediate: Option<char>) {
        match intermediate {
            None => {
                trace!("Reporting primary device attributes");
                let text = if self.graphics_events.as_ref().is_some_and(|e| e.sixel_enabled()) {
                    String::from("\x1b[?62;4c")
                } else {
                    String::from("\x1b[?6c")
                };
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            Some('>') => {
                trace!("Reporting secondary device attributes");
                let version = version_number(env!("CARGO_PKG_VERSION"));
                let text = format!("\x1b[>0;{version};1c");
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            _ => debug!("Unsupported device attributes intermediate"),
        }
    }

    #[inline]
    fn report_keyboard_mode(&mut self) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Reporting active keyboard mode");
        let current_mode =
            self.keyboard_mode_stack.last().unwrap_or(&KeyboardModes::NO_MODE).bits();
        let text = format!("\x1b[?{current_mode}u");
        self.event_proxy.send_event(Event::PtyWrite(text));
    }

    #[inline]
    fn push_keyboard_mode(&mut self, mode: KeyboardModes) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Pushing `{mode:?}` keyboard mode into the stack");

        if self.keyboard_mode_stack.len() >= KEYBOARD_MODE_STACK_MAX_DEPTH {
            let removed = self.title_stack.remove(0);
            trace!(
                "Removing '{removed:?}' from bottom of keyboard mode stack that exceeds its \
                 maximum depth"
            );
        }

        self.keyboard_mode_stack.push(mode);
        self.set_keyboard_mode(mode.into(), KeyboardModesApplyBehavior::Replace);
    }

    #[inline]
    fn pop_keyboard_modes(&mut self, to_pop: u16) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Attempting to pop {to_pop} keyboard modes from the stack");
        let new_len = self.keyboard_mode_stack.len().saturating_sub(to_pop as usize);
        self.keyboard_mode_stack.truncate(new_len);

        // Reload active mode.
        let mode = self.keyboard_mode_stack.last().copied().unwrap_or(KeyboardModes::NO_MODE);
        self.set_keyboard_mode(mode.into(), KeyboardModesApplyBehavior::Replace);
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: KeyboardModes, apply: KeyboardModesApplyBehavior) {
        if !self.config.kitty_keyboard {
            return;
        }

        self.set_keyboard_mode(mode.into(), apply);
    }

    #[inline]
    fn device_status(&mut self, arg: usize) {
        trace!("Reporting device status: {arg}");
        match arg {
            5 => {
                let text = String::from("\x1b[0n");
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            6 => {
                let pos = self.grid.cursor.point;
                let text = format!("\x1b[{};{}R", pos.line + 1, pos.column + 1);
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            _ => debug!("unknown device status query: {arg}"),
        };
    }

    #[inline]
    fn private_device_status(&mut self, arg: usize) {
        if arg == 996 {
            self.event_proxy.send_event(Event::ColorSchemeRequest);
        }
    }

    #[inline]
    fn move_down_and_cr(&mut self, lines: usize) {
        trace!("Moving down and cr: {lines}");

        let line = self.grid.cursor.point.line + lines;
        self.goto(line.0, 0)
    }

    #[inline]
    fn move_up_and_cr(&mut self, lines: usize) {
        trace!("Moving up and cr: {lines}");

        let line = self.grid.cursor.point.line - lines;
        self.goto(line.0, 0)
    }

    /// Insert tab at cursor position.
    #[inline]
    fn put_tab(&mut self, mut count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        // A tab after the last column is the same as a linebreak.
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
            return;
        }

        while self.grid.cursor.point.column < self.columns() && count != 0 {
            count -= 1;

            let c = self.grid.cursor.charsets[self.active_charset].map('\t');
            let cell = self.grid.cursor_cell();
            if cell.c == ' ' {
                cell.c = c;
            }

            loop {
                if (self.grid.cursor.point.column + 1) == self.columns() {
                    break;
                }

                self.grid.cursor.point.column += 1;

                if self.tabs[self.grid.cursor.point.column] {
                    break;
                }
            }
        }
    }

    /// Backspace.
    #[inline]
    fn backspace(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Backspace");

        if self.grid.cursor.point.column > Column(0) {
            let line = self.grid.cursor.point.line.0 as usize;
            let column = self.grid.cursor.point.column.0;
            self.grid.cursor.point.column -= 1;
            self.grid.cursor.input_needs_wrap = false;
            self.damage.damage_line(line, column - 1, column);
        }
    }

    /// Carriage return.
    #[inline]
    fn carriage_return(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Carriage return");
        let new_col = 0;
        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, new_col, self.grid.cursor.point.column.0);
        self.grid.cursor.point.column = Column(new_col);
        self.grid.cursor.input_needs_wrap = false;
    }

    /// Linefeed.
    #[inline]
    fn linefeed(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Linefeed");
        let next = self.grid.cursor.point.line + 1;
        if next == self.scroll_region.end {
            self.scroll_up(1);
        } else if next < self.screen_lines() {
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
            self.damage_cursor();
        }
    }

    /// Set current position as a tabstop.
    #[inline]
    fn bell(&mut self) {
        trace!("Bell");
        self.event_proxy.send_event(Event::Bell);
    }

    #[inline]
    fn substitute(&mut self) {
        trace!("[unimplemented] Substitute");
    }

    /// Run LF/NL.
    ///
    /// LF/NL mode has some interesting history. According to ECMA-48 4th
    /// edition, in LINE FEED mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause only movement of the active position in
    /// > the direction of the line progression.
    ///
    /// In NEW LINE mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause movement to the line home position on
    /// > the following line, the following form, etc. In the case of LF this is
    /// > referred to as the New Line (NL) option.
    ///
    /// Additionally, ECMA-48 4th edition says that this option is deprecated.
    /// ECMA-48 5th edition only mentions this option (without explanation)
    /// saying that it's been removed.
    ///
    /// As an emulator, we need to support it since applications may still rely
    /// on it.
    #[inline]
    fn newline(&mut self) {
        self.linefeed();

        if self.mode.contains(TermMode::LINE_FEED_NEW_LINE) {
            self.carriage_return();
        }
    }

    #[inline]
    fn set_horizontal_tabstop(&mut self) {
        trace!("Setting horizontal tabstop");
        self.tabs[self.grid.cursor.point.column] = true;
    }

    #[inline]
    fn scroll_up(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        self.scroll_up_relative(origin, lines);
    }

    #[inline]
    fn scroll_down(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        self.scroll_down_relative(origin, lines);
    }

    #[inline]
    fn insert_blank_lines(&mut self, lines: usize) {
        trace!("Inserting blank {lines} lines");

        let origin = self.grid.cursor.point.line;
        if self.scroll_region.contains(&origin) {
            self.scroll_down_relative(origin, lines);
        }
    }

    #[inline]
    fn delete_lines(&mut self, lines: usize) {
        let origin = self.grid.cursor.point.line;
        let lines = cmp::min(self.screen_lines() - origin.0 as usize, lines);

        trace!("Deleting {lines} lines");

        if lines > 0 && self.scroll_region.contains(&origin) {
            self.scroll_up_relative(origin, lines);
        }
    }

    #[inline]
    fn erase_chars(&mut self, count: usize) {
        self.clear_grapheme_state();
        let cursor = &self.grid.cursor;

        trace!("Erasing chars: count={}, col={}", count, cursor.point.column);

        let start = cursor.point.column;
        let end = cmp::min(start + count, Column(self.columns()));

        // Cleared cells have current background color set.
        let bg = self.grid.cursor.template.bg;
        let line = cursor.point.line;
        self.erase_sixel(line.0, line.0 + 1, start.0, end.0);
        self.damage.damage_line(line.0 as usize, start.0, end.0);
        self.grid[line].clear_cells(start.0..end.0, bg);
    }

    #[inline]
    fn delete_chars(&mut self, count: usize) {
        self.clear_grapheme_state();
        let columns = self.columns();
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure deleting within terminal bounds.
        let count = cmp::min(count, columns - cursor.point.column.0);

        let start = cursor.point.column.0;
        let line = cursor.point.line;
        self.shift_sixel_columns(line.0, start, count, false);
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);
        self.grid[line].shift_cells(start, count, false, bg.into());
    }

    #[inline]
    fn move_backward_tabs(&mut self, count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving backward {count} tabs");

        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col == 0 {
                break;
            }

            for i in (0..(col.0)).rev() {
                if self.tabs[index::Column(i)] {
                    col = index::Column(i);
                    break;
                }
            }
            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, self.grid.cursor.point.column.0, old_col);
    }

    #[inline]
    fn move_forward_tabs(&mut self, count: u16) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Moving forward {count} tabs");

        let num_cols = self.columns();
        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col == num_cols - 1 {
                break;
            }

            for i in col.0 + 1..num_cols {
                col = index::Column(i);
                if self.tabs[col] {
                    break;
                }
            }

            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, old_col, self.grid.cursor.point.column.0);
    }

    #[inline]
    fn save_cursor_position(&mut self) {
        trace!("Saving cursor position");

        self.grid.saved_cursor = self.grid.cursor.clone();
    }

    #[inline]
    fn restore_cursor_position(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Restoring cursor position");

        self.damage_cursor();
        self.grid.cursor = self.grid.saved_cursor.clone();
        self.damage_cursor();
    }

    #[inline]
    fn clear_line(&mut self, mode: ansi::LineClearMode) {
        self.clear_grapheme_state();
        trace!("Clearing line: {mode:?}");

        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;
        let point = cursor.point;

        let (left, right) = match mode {
            ansi::LineClearMode::Right if cursor.input_needs_wrap => return,
            ansi::LineClearMode::Right => (point.column, Column(self.columns())),
            ansi::LineClearMode::Left => (Column(0), point.column + 1),
            ansi::LineClearMode::All => (Column(0), Column(self.columns())),
        };

        self.damage.damage_line(point.line.0 as usize, left.0, right.0 - 1);
        self.erase_sixel(point.line.0, point.line.0 + 1, left.0, right.0);

        self.grid[point.line].clear_cells(left.0..right.0, bg);

        let range = self.grid.cursor.point.line..=self.grid.cursor.point.line;
        self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
    }

    /// Set the indexed color value.
    #[inline]
    fn set_color(&mut self, index: usize, color: Rgb) {
        trace!("Setting color[{index}] = {color:?}");

        // Damage terminal if the color changed and it's not the cursor.
        if index != NamedColor::Cursor as usize && self.colors[index] != Some(color) {
            self.mark_fully_damaged();
        }

        self.colors[index] = Some(color);
    }

    /// Respond to a color query escape sequence.
    #[inline]
    fn dynamic_color_sequence(&mut self, prefix: String, index: usize, terminator: &str) {
        trace!("Requested write of escape sequence for color code {prefix}: color[{index}]");

        let terminator = terminator.to_owned();
        self.event_proxy.send_event(Event::ColorRequest(
            index,
            Arc::new(move |color| {
                format!(
                    "\x1b]{};rgb:{1:02x}{1:02x}/{2:02x}{2:02x}/{3:02x}{3:02x}{4}",
                    prefix, color.r, color.g, color.b, terminator
                )
            }),
        ));
    }

    /// Reset the indexed color to original value.
    #[inline]
    fn reset_color(&mut self, index: usize) {
        trace!("Resetting color[{index}]");

        // Damage terminal if the color changed and it's not the cursor.
        if index != NamedColor::Cursor as usize && self.colors[index].is_some() {
            self.mark_fully_damaged();
        }

        self.colors[index] = None;
    }

    /// Store data into clipboard.
    #[inline]
    fn clipboard_store(&mut self, clipboard: u8, base64: &[u8]) {
        if !matches!(self.config.osc52, Osc52::OnlyCopy | Osc52::CopyPaste) {
            debug!("Denied osc52 store");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        if let Ok(bytes) = Base64.decode(base64) {
            if let Ok(text) = String::from_utf8(bytes) {
                self.event_proxy.send_event(Event::ClipboardStore(clipboard_type, text));
            }
        }
    }

    /// Load data from clipboard.
    #[inline]
    fn clipboard_load(&mut self, clipboard: u8, terminator: &str) {
        if !matches!(self.config.osc52, Osc52::OnlyPaste | Osc52::CopyPaste) {
            debug!("Denied osc52 load");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        let terminator = terminator.to_owned();

        self.event_proxy.send_event(Event::ClipboardLoad(
            clipboard_type,
            Arc::new(move |text| {
                let base64 = Base64.encode(text);
                format!("\x1b]52;{};{}{}", clipboard as char, base64, terminator)
            }),
        ));
    }

    #[inline]
    fn clear_screen(&mut self, mode: ansi::ClearMode) {
        self.clear_grapheme_state();
        trace!("Clearing screen: {mode:?}");
        if matches!(mode, ansi::ClearMode::All | ansi::ClearMode::Saved) {
            self.record_graphics_change(graphics::GraphicsGridChange::Clear { alternate: self.mode.contains(TermMode::ALT_SCREEN), history: matches!(mode, ansi::ClearMode::Saved) });
        }
        let bg = self.grid.cursor.template.bg;

        let screen_lines = self.screen_lines();

        match mode {
            ansi::ClearMode::Above => {
                let cursor = self.grid.cursor.point;
                self.erase_sixel(0, cursor.line.0, 0, self.columns());
                self.erase_sixel(cursor.line.0, cursor.line.0 + 1, 0, cursor.column.0 + 1);

                // If clearing more than one line.
                if cursor.line > 0 {
                    // Fully clear all lines before the current line.
                    self.grid.reset_region(..cursor.line);
                }

                // Clear up to the current column in the current line.
                let end = cmp::min(cursor.column + 1, Column(self.columns()));
                self.grid[cursor.line].clear_cells(0..end.0, bg);

                let range = Line(0)..=cursor.line;
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::Below => {
                let cursor = self.grid.cursor.point;
                let columns = self.columns();
                self.erase_sixel(cursor.line.0, cursor.line.0 + 1, cursor.column.0, columns);
                self.erase_sixel(cursor.line.0 + 1, screen_lines as i32, 0, columns);
                self.grid[cursor.line].clear_cells(cursor.column.0..columns, bg);

                if (cursor.line.0 as usize) < screen_lines - 1 {
                    self.grid.reset_region((cursor.line + 1)..);
                }

                let range = cursor.line..Line(screen_lines as i32);
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::All => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    self.grid.reset_region(..);
                } else {
                    let old_offset = self.grid.display_offset();

                    let scrolled = self.grid.clear_viewport();
                    if scrolled > 0 {
                        self.record_graphics_change(graphics::GraphicsGridChange::Scroll { alternate: false, start: 0, end: screen_lines as i32, delta: -(scrolled as i32), topmost: self.grid.topmost_line().0, history: true });
                    }

                    // Compute number of lines scrolled by clearing the viewport.
                    let lines = self.grid.display_offset().saturating_sub(old_offset);

                    self.vi_mode_cursor.point.line =
                        (self.vi_mode_cursor.point.line - lines).grid_clamp(self, Boundary::Grid);
                }

                self.selection = None;
            },
            ansi::ClearMode::Saved if self.history_size() > 0 => {
                self.grid.clear_history();

                self.vi_mode_cursor.point.line =
                    self.vi_mode_cursor.point.line.grid_clamp(self, Boundary::Cursor);

                self.selection = self.selection.take().filter(|s| !s.intersects_range(..Line(0)));
            },
            // We have no history to clear.
            ansi::ClearMode::Saved => (),
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn clear_tabs(&mut self, mode: ansi::TabulationClearMode) {
        trace!("Clearing tabs: {mode:?}");
        match mode {
            ansi::TabulationClearMode::Current => {
                self.tabs[self.grid.cursor.point.column] = false;
            },
            ansi::TabulationClearMode::All => {
                self.tabs.clear_all();
            },
        }
    }

    /// Reset all important fields in the term struct.
    #[inline]
    fn reset_state(&mut self) {
        self.record_graphics_change(graphics::GraphicsGridChange::Reset);
        if self.mode.contains(TermMode::ALT_SCREEN) {
            mem::swap(&mut self.grid, &mut self.inactive_grid);
        }
        self.active_charset = Default::default();
        self.cursor_style = None;
        self.grid.reset();
        self.inactive_grid.reset();
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);
        self.tabs = TabStops::new(self.columns());
        self.title_stack = Vec::new();
        self.title = None;
        self.selection = None;
        self.vi_mode_cursor = Default::default();
        self.keyboard_mode_stack = Default::default();
        self.inactive_keyboard_mode_stack = Default::default();

        // Preserve vi mode across resets.
        self.mode &= TermMode::VI;
        self.mode.insert(TermMode::default());
        self.apply_unicode_width_policy(self.config.unicode_width_policy);

        self.event_proxy.send_event(Event::CursorBlinkingChange);
        self.mark_fully_damaged();
    }

    #[inline]
    fn reverse_index(&mut self) {
        self.flush_pending_grapheme_prepend();
        self.clear_grapheme_state();
        trace!("Reversing index");
        // If cursor is at the top.
        if self.grid.cursor.point.line == self.scroll_region.start {
            self.scroll_down(1);
        } else {
            self.damage_cursor();
            self.grid.cursor.point.line = cmp::max(self.grid.cursor.point.line - 1, Line(0));
            self.damage_cursor();
        }
    }

    #[inline]
    fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        trace!("Setting hyperlink: {hyperlink:?}");
        self.grid.cursor.template.set_hyperlink(hyperlink.map(|e| e.into()));
    }

    /// Set a terminal attribute.
    #[inline]
    fn terminal_attribute(&mut self, attr: Attr) {
        trace!("Setting attribute: {attr:?}");
        let cursor = &mut self.grid.cursor;
        match attr {
            Attr::Foreground(color) => cursor.template.fg = color,
            Attr::Background(color) => cursor.template.bg = color,
            Attr::UnderlineColor(color) => cursor.template.set_underline_color(color),
            Attr::Reset => {
                cursor.template.fg = Color::Named(NamedColor::Foreground);
                cursor.template.bg = Color::Named(NamedColor::Background);
                cursor.template.flags = Flags::empty();
                cursor.template.set_underline_color(None);
            },
            Attr::Reverse => cursor.template.flags.insert(Flags::INVERSE),
            Attr::CancelReverse => cursor.template.flags.remove(Flags::INVERSE),
            Attr::Bold => cursor.template.flags.insert(Flags::BOLD),
            Attr::CancelBold => cursor.template.flags.remove(Flags::BOLD),
            Attr::Dim => cursor.template.flags.insert(Flags::DIM),
            Attr::CancelBoldDim => cursor.template.flags.remove(Flags::BOLD | Flags::DIM),
            Attr::Italic => cursor.template.flags.insert(Flags::ITALIC),
            Attr::CancelItalic => cursor.template.flags.remove(Flags::ITALIC),
            Attr::Underline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::UNDERLINE);
            },
            Attr::DoubleUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DOUBLE_UNDERLINE);
            },
            Attr::Undercurl => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::UNDERCURL);
            },
            Attr::DottedUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DOTTED_UNDERLINE);
            },
            Attr::DashedUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DASHED_UNDERLINE);
            },
            Attr::CancelUnderline => cursor.template.flags.remove(Flags::ALL_UNDERLINES),
            Attr::Hidden => cursor.template.flags.insert(Flags::HIDDEN),
            Attr::CancelHidden => cursor.template.flags.remove(Flags::HIDDEN),
            Attr::Strike => cursor.template.flags.insert(Flags::STRIKEOUT),
            Attr::CancelStrike => cursor.template.flags.remove(Flags::STRIKEOUT),
            _ => {
                debug!("Term got unhandled attr: {attr:?}");
            },
        }
    }

    #[inline]
    fn set_private_mode(&mut self, mode: PrivateMode) {
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                if self.graphics_events.as_ref().is_some_and(|e| e.set_sixel_mode(mode, true)) {
                    return;
                }
                debug!("Ignoring unknown mode {mode} in set_private_mode");
                return;
            },
        };

        trace!("Setting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.insert(TermMode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if !self.mode.contains(TermMode::ALT_SCREEN) {
                    self.swap_alt();
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.insert(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.insert(TermMode::APP_CURSOR),
            // Mouse protocols are mutually exclusive.
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_REPORT_CLICK);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_DRAG);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_MOTION);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.insert(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.insert(TermMode::BRACKETED_PASTE),
            NamedPrivateMode::ReportColorScheme => self.mode.insert(TermMode::REPORT_COLOR_SCHEME),
            NamedPrivateMode::Win32Input => self.mode.insert(TermMode::WIN32_INPUT),
            // Mouse encodings are mutually exclusive.
            NamedPrivateMode::SgrMouse => {
                self.mode.remove(TermMode::UTF8_MOUSE);
                self.mode.insert(TermMode::SGR_MOUSE);
            },
            NamedPrivateMode::Utf8Mouse => {
                self.mode.remove(TermMode::SGR_MOUSE);
                self.mode.insert(TermMode::UTF8_MOUSE);
            },
            NamedPrivateMode::AlternateScroll => self.mode.insert(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.insert(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.insert(TermMode::ORIGIN);
                self.goto(0, 0);
            },
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = true;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::GraphemeCluster => {
                if self.config.unicode_width_policy != UnicodeWidthPolicy::Codepoint {
                    self.mode.insert(TermMode::GRAPHEME_CLUSTER);
                }
            },
        }
    }

    #[inline]
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                if self.graphics_events.as_ref().is_some_and(|e| e.set_sixel_mode(mode, false)) {
                    return;
                }
                debug!("Ignoring unknown mode {mode} in unset_private_mode");
                return;
            },
        };

        trace!("Unsetting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.remove(TermMode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    self.swap_alt();
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.remove(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.remove(TermMode::APP_CURSOR),
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(TermMode::MOUSE_REPORT_CLICK);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(TermMode::MOUSE_DRAG);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MOTION);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.remove(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.remove(TermMode::BRACKETED_PASTE),
            NamedPrivateMode::ReportColorScheme => self.mode.remove(TermMode::REPORT_COLOR_SCHEME),
            NamedPrivateMode::Win32Input => self.mode.remove(TermMode::WIN32_INPUT),
            NamedPrivateMode::SgrMouse => self.mode.remove(TermMode::SGR_MOUSE),
            NamedPrivateMode::Utf8Mouse => self.mode.remove(TermMode::UTF8_MOUSE),
            NamedPrivateMode::AlternateScroll => self.mode.remove(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.remove(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => self.mode.remove(TermMode::ORIGIN),
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = false;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
            NamedPrivateMode::GraphemeCluster => {
                if self.config.unicode_width_policy != UnicodeWidthPolicy::Grapheme {
                    self.flush_pending_grapheme_prepend();
                    self.mode.remove(TermMode::GRAPHEME_CLUSTER);
                    self.clear_grapheme_state();
                }
            },
        }
    }

    #[inline]
    fn graphics_attribute(&mut self, item: u16, action: u16, value: [u16; 2]) {
        if let Some(response) = self
            .graphics_events
            .as_ref()
            .and_then(|e| e.sixel_attribute(item, action, value))
        {
            self.event_proxy.send_event(Event::PtyWrite(response));
        }
    }

    fn report_private_mode(&mut self, mode: PrivateMode) {
        trace!("Reporting private mode {mode:?}");
        let state = match mode {
            PrivateMode::Named(mode) => match mode {
                NamedPrivateMode::CursorKeys => self.mode.contains(TermMode::APP_CURSOR).into(),
                NamedPrivateMode::Origin => self.mode.contains(TermMode::ORIGIN).into(),
                NamedPrivateMode::LineWrap => self.mode.contains(TermMode::LINE_WRAP).into(),
                NamedPrivateMode::BlinkingCursor => {
                    let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                    style.blinking.into()
                },
                NamedPrivateMode::ShowCursor => self.mode.contains(TermMode::SHOW_CURSOR).into(),
                NamedPrivateMode::ReportMouseClicks => {
                    self.mode.contains(TermMode::MOUSE_REPORT_CLICK).into()
                },
                NamedPrivateMode::ReportCellMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_DRAG).into()
                },
                NamedPrivateMode::ReportAllMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_MOTION).into()
                },
                NamedPrivateMode::ReportFocusInOut => {
                    self.mode.contains(TermMode::FOCUS_IN_OUT).into()
                },
                NamedPrivateMode::Utf8Mouse => self.mode.contains(TermMode::UTF8_MOUSE).into(),
                NamedPrivateMode::SgrMouse => self.mode.contains(TermMode::SGR_MOUSE).into(),
                NamedPrivateMode::AlternateScroll => {
                    self.mode.contains(TermMode::ALTERNATE_SCROLL).into()
                },
                NamedPrivateMode::UrgencyHints => {
                    self.mode.contains(TermMode::URGENCY_HINTS).into()
                },
                NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                    self.mode.contains(TermMode::ALT_SCREEN).into()
                },
                NamedPrivateMode::BracketedPaste => {
                    self.mode.contains(TermMode::BRACKETED_PASTE).into()
                },
                NamedPrivateMode::SyncUpdate => ModeState::Reset,
                NamedPrivateMode::GraphemeCluster => match self.config.unicode_width_policy {
                    UnicodeWidthPolicy::Codepoint => ModeState::PermanentlyReset,
                    UnicodeWidthPolicy::Grapheme => ModeState::PermanentlySet,
                    UnicodeWidthPolicy::Auto => {
                        self.mode.contains(TermMode::GRAPHEME_CLUSTER).into()
                    },
                },
                NamedPrivateMode::ReportColorScheme => {
                    self.mode.contains(TermMode::REPORT_COLOR_SCHEME).into()
                },
                NamedPrivateMode::ColumnMode => ModeState::NotSupported,
                NamedPrivateMode::Win32Input => self.mode.contains(TermMode::WIN32_INPUT).into(),
            },
            PrivateMode::Unknown(mode) => self.graphics_events.as_ref()
                .and_then(|e| e.sixel_mode(mode))
                .map(ModeState::from)
                .unwrap_or(ModeState::NotSupported),
        };

        self.event_proxy.send_event(Event::PtyWrite(format!(
            "\x1b[?{};{}$y",
            mode.raw(),
            state as u8,
        )));
    }

    #[inline]
    fn set_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in set_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => {
                self.flush_pending_grapheme_prepend();
                self.clear_grapheme_state();
                self.mode.insert(TermMode::INSERT);
            },
            NamedMode::LineFeedNewLine => self.mode.insert(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn unset_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in unset_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => {
                self.flush_pending_grapheme_prepend();
                self.clear_grapheme_state();
                self.mode.remove(TermMode::INSERT);
                self.mark_fully_damaged();
            },
            NamedMode::LineFeedNewLine => self.mode.remove(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn report_mode(&mut self, mode: ansi::Mode) {
        trace!("Reporting mode {mode:?}");
        let state = match mode {
            ansi::Mode::Named(mode) => match mode {
                NamedMode::Insert => self.mode.contains(TermMode::INSERT).into(),
                NamedMode::LineFeedNewLine => {
                    self.mode.contains(TermMode::LINE_FEED_NEW_LINE).into()
                },
            },
            ansi::Mode::Unknown(_) => ModeState::NotSupported,
        };

        self.event_proxy.send_event(Event::PtyWrite(format!(
            "\x1b[{};{}$y",
            mode.raw(),
            state as u8,
        )));
    }

    #[inline]
    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        // Fallback to the last line as default.
        let bottom = bottom.unwrap_or_else(|| self.screen_lines());

        if top >= bottom {
            debug!("Invalid scrolling region: ({top};{bottom})");
            return;
        }

        // Bottom should be included in the range, but range end is not
        // usually included. One option would be to use an inclusive
        // range, but instead we just let the open range end be 1
        // higher.
        let start = Line(top as i32 - 1);
        let end = Line(bottom as i32);

        trace!("Setting scrolling region: ({start};{end})");

        let screen_lines = Line(self.screen_lines() as i32);
        self.scroll_region.start = cmp::min(start, screen_lines);
        self.scroll_region.end = cmp::min(end, screen_lines);
        self.goto(0, 0);
    }

    #[inline]
    fn set_keypad_application_mode(&mut self) {
        trace!("Setting keypad application mode");
        self.mode.insert(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn unset_keypad_application_mode(&mut self) {
        trace!("Unsetting keypad application mode");
        self.mode.remove(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn configure_charset(&mut self, index: CharsetIndex, charset: StandardCharset) {
        trace!("Configuring charset {index:?} as {charset:?}");
        self.grid.cursor.charsets[index] = charset;
    }

    #[inline]
    fn set_active_charset(&mut self, index: CharsetIndex) {
        trace!("Setting active charset {index:?}");
        self.active_charset = index;
    }

    #[inline]
    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        trace!("Setting cursor style {style:?}");
        self.cursor_style = style;

        // Notify UI about blinking changes.
        self.event_proxy.send_event(Event::CursorBlinkingChange);
    }

    #[inline]
    fn set_cursor_shape(&mut self, shape: CursorShape) {
        trace!("Setting cursor shape {shape:?}");

        let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
        style.shape = shape;
    }

    #[inline]
    fn set_title(&mut self, title: Option<String>) {
        trace!("Setting title to '{title:?}'");

        self.title.clone_from(&title);

        let title_event = match title {
            Some(title) => Event::Title(title),
            None => Event::ResetTitle,
        };

        self.event_proxy.send_event(title_event);
    }

    #[inline]
    fn push_title(&mut self) {
        trace!("Pushing '{:?}' onto title stack", self.title);

        if self.title_stack.len() >= TITLE_STACK_MAX_DEPTH {
            let removed = self.title_stack.remove(0);
            trace!(
                "Removing '{removed:?}' from bottom of title stack that exceeds its maximum depth"
            );
        }

        self.title_stack.push(self.title.clone());
    }

    #[inline]
    fn pop_title(&mut self) {
        trace!("Attempting to pop title from stack...");

        if let Some(popped) = self.title_stack.pop() {
            trace!("Title '{popped:?}' popped from stack");
            self.set_title(popped);
        }
    }

    #[inline]
    fn text_area_size_pixels(&mut self) {
        self.event_proxy.send_event(Event::TextAreaSizeRequest(Arc::new(move |window_size| {
            let height = window_size.num_lines * window_size.cell_height;
            let width = window_size.num_cols * window_size.cell_width;
            format!("\x1b[4;{height};{width}t")
        })));
    }

    #[inline]
    fn text_area_size_chars(&mut self) {
        let text = format!("\x1b[8;{};{}t", self.screen_lines(), self.columns());
        self.event_proxy.send_event(Event::PtyWrite(text));
    }
}

/// The state of the [`Mode`] and [`PrivateMode`].
#[repr(u8)]
#[derive(Debug, Clone, Copy)]
enum ModeState {
    /// The mode is not supported.
    NotSupported = 0,
    /// The mode is currently set.
    Set = 1,
    /// The mode is currently not set.
    Reset = 2,
    /// The mode is permanently set.
    PermanentlySet = 3,
    /// The mode is permanently reset.
    PermanentlyReset = 4,
}

impl From<bool> for ModeState {
    fn from(value: bool) -> Self {
        if value { Self::Set } else { Self::Reset }
    }
}

/// Terminal version for escape sequence reports.
///
/// This returns the current terminal version as a unique number based on alacritty_terminal's
/// semver version. The different versions are padded to ensure that a higher semver version will
/// always report a higher version number.
fn version_number(mut version: &str) -> usize {
    if let Some(separator) = version.rfind('-') {
        version = &version[..separator];
    }

    let mut version_number = 0;

    let semver_versions = version.split('.');
    for (i, semver_version) in semver_versions.rev().enumerate() {
        let semver_number = semver_version.parse::<usize>().unwrap_or(0);
        version_number += usize::pow(100, i as u32) * semver_number;
    }

    version_number
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardType {
    Clipboard,
    Selection,
}

struct TabStops {
    tabs: Vec<bool>,
}

impl TabStops {
    #[inline]
    fn new(columns: usize) -> TabStops {
        TabStops { tabs: (0..columns).map(|i| i % INITIAL_TABSTOPS == 0).collect() }
    }

    /// Remove all tabstops.
    #[inline]
    fn clear_all(&mut self) {
        unsafe {
            ptr::write_bytes(self.tabs.as_mut_ptr(), 0, self.tabs.len());
        }
    }

    /// Increase tabstop capacity.
    #[inline]
    fn resize(&mut self, columns: usize) {
        let mut index = self.tabs.len();
        self.tabs.resize_with(columns, || {
            let is_tabstop = index % INITIAL_TABSTOPS == 0;
            index += 1;
            is_tabstop
        });
    }
}

impl Index<Column> for TabStops {
    type Output = bool;

    fn index(&self, index: Column) -> &bool {
        &self.tabs[index.0]
    }
}

impl IndexMut<Column> for TabStops {
    fn index_mut(&mut self, index: Column) -> &mut bool {
        self.tabs.index_mut(index.0)
    }
}

/// Terminal cursor rendering information.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RenderableCursor {
    pub shape: CursorShape,
    pub point: Point,
}

impl RenderableCursor {
    fn new<T>(term: &Term<T>) -> Self {
        // Cursor position.
        let vi_mode = term.mode().contains(TermMode::VI);
        let mut point = if vi_mode { term.vi_mode_cursor.point } else { term.grid.cursor.point };
        if term.grid.cell(point).flags.contains(Flags::WIDE_CHAR_SPACER) {
            point.column -= 1;
        }

        // Cursor shape.
        let shape = if !vi_mode && !term.mode().contains(TermMode::SHOW_CURSOR) {
            CursorShape::Hidden
        } else {
            term.cursor_style().shape
        };

        Self { shape, point }
    }
}

/// Visible terminal content.
///
/// This contains all content required to render the current terminal view.
pub struct RenderableContent<'a> {
    pub display_iter: GridIterator<'a, Cell>,
    pub selection: Option<SelectionRange>,
    pub cursor: RenderableCursor,
    pub display_offset: usize,
    pub colors: &'a color::Colors,
    pub mode: TermMode,
}

impl<'a> RenderableContent<'a> {
    fn new<T>(term: &'a Term<T>) -> Self {
        Self {
            display_iter: term.grid().display_iter(),
            display_offset: term.grid().display_offset(),
            cursor: RenderableCursor::new(term),
            selection: term.selection.as_ref().and_then(|s| s.to_range(term)),
            colors: &term.colors,
            mode: *term.mode(),
        }
    }
}

/// Terminal test helpers.
pub mod test {
    use super::*;

    #[cfg(feature = "serde")]
    use serde::{Deserialize, Serialize};

    use crate::event::VoidListener;

    #[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
    pub struct TermSize {
        pub columns: usize,
        pub screen_lines: usize,
    }

    impl TermSize {
        pub fn new(columns: usize, screen_lines: usize) -> Self {
            Self { columns, screen_lines }
        }
    }

    impl Dimensions for TermSize {
        fn total_lines(&self) -> usize {
            self.screen_lines()
        }

        fn screen_lines(&self) -> usize {
            self.screen_lines
        }

        fn columns(&self) -> usize {
            self.columns
        }
    }

    /// Construct a terminal from its content as string.
    ///
    /// A `\n` will break line and `\r\n` will break line without wrapping.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use alacritty_terminal::term::test::mock_term;
    ///
    /// // Create a terminal with the following cells:
    /// //
    /// // [h][e][l][l][o] <- WRAPLINE flag set
    /// // [:][)][ ][ ][ ]
    /// // [t][e][s][t][ ]
    /// mock_term(
    ///     "\
    ///     hello\n:)\r\ntest",
    /// );
    /// ```
    pub fn mock_term(content: &str) -> Term<VoidListener> {
        let lines: Vec<&str> = content.split('\n').collect();
        let num_cols = lines
            .iter()
            .map(|line| line.chars().filter(|c| *c != '\r').map(|c| c.width().unwrap()).sum())
            .max()
            .unwrap_or(0);

        // Create terminal with the appropriate dimensions.
        let size = TermSize::new(num_cols, lines.len());
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Fill terminal with content.
        for (line, text) in lines.iter().enumerate() {
            let line = Line(line as i32);
            if !text.ends_with('\r') && line + 1 != lines.len() {
                term.grid[line].cell_mut(Column(num_cols - 1)).flags.insert(Flags::WRAPLINE);
            }

            let mut index = 0;
            for c in text.chars().take_while(|c| *c != '\r') {
                term.grid[line].cell_mut(Column(index)).c = c;

                // Handle fullwidth characters.
                let width = c.width().unwrap();
                if width == 2 {
                    term.grid[line].cell_mut(Column(index)).flags.insert(Flags::WIDE_CHAR);
                    term.grid[line].cell_mut(Column(index + 1)).flags.insert(Flags::WIDE_CHAR_SPACER);
                }

                index += width;
            }
        }

        term
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::mem;

    use crate::event::VoidListener;
    use crate::grid::{Grid, Scroll};
    use crate::index::{Column, Point, Side};
    use crate::selection::{Selection, SelectionType};
    use crate::term::cell::{Cell, Flags};
    use crate::term::test::TermSize;
    use crate::vte::ansi::{self, CharsetIndex, Handler, StandardCharset};

    #[test]
    fn win32_input_mode_negotiates_reports_and_resets() {
        struct Replies(std::cell::RefCell<Vec<String>>);
        impl EventListener for Replies {
            fn send_event(&self, event: Event) {
                if let Event::PtyWrite(reply) = event {
                    self.0.borrow_mut().push(reply);
                }
            }
        }
        let mut term = Term::new(Config::default(), &TermSize::new(80, 24), Replies(Default::default()));
        let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
        parser.advance(&mut term, b"\x1b[?9001$p\x1b[?9001h\x1b[?9001$p");
        assert!(term.mode().contains(TermMode::WIN32_INPUT));
        parser.advance(&mut term, b"\x1b[?9001l\x1b[?9001$p");
        assert!(!term.mode().contains(TermMode::WIN32_INPUT));
        parser.advance(&mut term, b"\x1b[?9001h\x1bc\x1b[?9001$p");
        assert!(!term.mode().contains(TermMode::WIN32_INPUT));
        assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[?9001;2$y", "\x1b[?9001;1$y", "\x1b[?9001;2$y", "\x1b[?9001;2$y"]);
    }

    fn assert_batch_input_matches_scalar(
        size: &TermSize,
        text: &str,
        setup: impl Fn(&mut Term<VoidListener>),
    ) {
        let mut scalar = Term::new(Config::default(), size, VoidListener);
        let mut batch = Term::new(Config::default(), size, VoidListener);
        setup(&mut scalar);
        setup(&mut batch);
        scalar.reset_damage();
        batch.reset_damage();

        for character in text.chars() {
            scalar.input(character);
        }
        batch.input_text(text);

        assert_eq!(batch.grid.cursor, scalar.grid.cursor);
        assert_eq!(batch.history_size(), scalar.history_size());
        assert_eq!(batch.grid.display_offset(), scalar.grid.display_offset());
        let top_line = -(scalar.history_size() as i32);
        for line in top_line..scalar.screen_lines() as i32 {
            assert_eq!(batch.grid[Line(line)], scalar.grid[Line(line)]);
            assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
        }
        assert_eq!(batch.damage.full, scalar.damage.full);
        assert_eq!(batch.damage.lines, scalar.damage.lines);
    }

    fn assert_batch_line_input_matches_scalar(
        mut config: Config,
        size: &TermSize,
        text: &str,
        setup: impl Fn(&mut Term<VoidListener>),
    ) {
        let mut scalar = Term::new(config.clone(), size, VoidListener);
        let mut batch = Term::new(mem::take(&mut config), size, VoidListener);
        setup(&mut scalar);
        setup(&mut batch);
        scalar.reset_damage();
        batch.reset_damage();

        for character in text.chars() {
            match character {
                '\r' => scalar.carriage_return(),
                '\n' => scalar.linefeed(),
                _ => scalar.input(character),
            }
        }
        let lines = text.split_terminator("\r\n");
        let line_count = lines.clone().count();
        let max_line_length = lines.map(str::len).max().unwrap_or(0);
        batch.input_text_lines(text, line_count, max_line_length);

        assert_eq!(batch.grid.cursor, scalar.grid.cursor);
        assert!(batch.vi_mode_cursor == scalar.vi_mode_cursor);
        assert_eq!(batch.history_size(), scalar.history_size());
        assert_eq!(batch.grid.scrolled_out_lines(), scalar.grid.scrolled_out_lines());
        assert_eq!(batch.grid.display_offset(), scalar.grid.display_offset());
        let top_line = -(scalar.history_size() as i32);
        for line in top_line..scalar.screen_lines() as i32 {
            assert_eq!(batch.grid[Line(line)], scalar.grid[Line(line)]);
            assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
        }
        assert_eq!(batch.damage.full, scalar.damage.full);
        assert_eq!(batch.damage.scroll_up, scalar.damage.scroll_up);
        if !batch.damage.full && batch.damage.scroll_up == 0 {
            // Scroll damage implicitly replaces every newly exposed row. The scalar path also
            // records cell bounds for those rows, while the batched path relies on that stronger
            // scroll contract, so raw line bounds need only match when no scroll occurred.
            assert_eq!(batch.damage.lines, scalar.damage.lines);
        }
    }

    #[test]
    fn batch_ascii_input_matches_scalar_wrapping_scrolling_and_style() {
        let size = TermSize::new(8, 3);
        assert_batch_input_matches_scalar(&size, "abcdef", |_| {});
        assert_batch_input_matches_scalar(&size, "0123456789abcdefghijklmnopqrstuvwxyz", |term| {
            term.grid.cursor.template.fg = Color::Indexed(42);
            term.grid.cursor.template.bg = Color::Indexed(17);
            term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
            term.grid.cursor.template.set_hyperlink(Some(crate::term::cell::Hyperlink::new(
                Some("batch-test"),
                "https://example.com".to_owned(),
            )));
        });
    }

    #[test]
    fn insert_and_delete_move_overlapping_spans_and_clear_with_current_background() {
        let mut term = Term::new(Config::default(), &TermSize::new(10, 2), VoidListener);
        term.input_text("abcdefghij");
        term.goto(0, 2);
        term.grid.cursor.template.bg = Color::Indexed(37);
        term.insert_blank(3);
        let text = |row: &crate::grid::Row<Cell>| row.iter().map(|cell| cell.c).collect::<String>();
        assert_eq!(text(&term.grid[Line(0)]), "ab   cdefg");
        assert_eq!(term.grid[Line(0)].cell(Column(4)).bg, Color::Indexed(37));
        term.delete_chars(4);
        let row = &term.grid[Line(0)];
        assert_eq!(text(row), "abdefg    ");
        assert!(row.iter().skip(6).all(|cell| cell == Cell::from(Color::Indexed(37))));
        term.erase_chars(2);
        assert_eq!(text(&term.grid[Line(0)]), "ab  fg    ");
    }

    #[test]
    fn wide_pair_overwrite_repairs_both_neighbors_and_wraps_combining_text() {
        let mut term = Term::new(Config::default(), &TermSize::new(4, 2), VoidListener);
        term.grid.cursor.template.bg = Color::Indexed(42);
        term.input('中');
        term.input('文');
        term.goto(0, 1);
        term.input('界');

        // The new glyph covers the spacer of 中 and the head of 文.
        let row = &term.grid[Line(0)];
        for (col, (c, flags)) in [
            (' ', Flags::empty()),
            ('界', Flags::WIDE_CHAR),
            (' ', Flags::WIDE_CHAR_SPACER),
            (' ', Flags::empty()),
        ].into_iter().enumerate() {
            let cell = row.cell(Column(col));
            assert_eq!((cell.c, cell.flags, cell.bg), (c, flags, Color::Indexed(42)));
        }

        // One free column is not enough: leave a wrap marker, and attach the
        // combining mark to the glyph on the next line, not to its spacer.
        term.input('語');
        term.input('\u{301}');
        assert_eq!(term.grid[Line(0)].cell(Column(3)).flags,
            Flags::LEADING_WIDE_CHAR_SPACER | Flags::WRAPLINE);
        let row = &term.grid[Line(1)];
        let glyph = row.cell(Column(0));
        assert_eq!((glyph.c, glyph.flags, glyph.zerowidth()), ('語', Flags::WIDE_CHAR, Some(&['\u{301}'][..])));
        assert_eq!(row.cell(Column(1)).flags, Flags::WIDE_CHAR_SPACER);
        assert_eq!(term.grid.cursor.point, Point::new(Line(1), Column(2)));
    }

    #[test]
    fn batch_input_preserves_complex_terminal_state() {
        let size = TermSize::new(8, 3);
        assert_batch_input_matches_scalar(&size, "ASCII中文e\u{301}", |_| {});
        for text in ["jklmnop", "jk中語"] {
            assert_batch_input_matches_scalar(&size, text, |term| {
                term.configure_charset(
                    CharsetIndex::G0,
                    StandardCharset::SpecialCharacterAndLineDrawing,
                );
            });
        }
        for text in ["insert", "insert中文"] {
            assert_batch_input_matches_scalar(&size, text, |term| {
                term.mode.insert(TermMode::INSERT);
            });
        }
        for columns in [2, 8, 120] {
            let size = TermSize::new(columns, 3);
            for start in 0..columns {
                for text in ["x", "overlap", "0123456789abcdefghijklmnop", "é中文e\u{301}🦀Δ한"] {
                    assert_batch_input_matches_scalar(&size, text, |term| {
                        for c in "a界e\u{301}中b文界".chars() {
                            term.input(c);
                        }
                        term.goto(0, start);
                        term.grid.cursor.template.fg = Color::Indexed(42);
                        term.grid.cursor.template.set_hyperlink(Some(
                            crate::term::cell::Hyperlink::new(
                                Some("wide-overwrite"), "https://example.com".into(),
                            ),
                        ));
                    });
                }
            }
        }
    }

    #[test]
    fn batch_dec_charset_matches_scalar_mapping_and_wrapping() {
        let text: String = (0x20u8..=0x7e).map(char::from).collect();
        for columns in [2, 7, 80] {
            assert_batch_input_matches_scalar(&TermSize::new(columns, 3), &text, |term| {
                term.configure_charset(
                    CharsetIndex::G0,
                    StandardCharset::SpecialCharacterAndLineDrawing,
                );
                term.grid
                    .cursor
                    .template
                    .flags
                    .insert(Flags::BOLD | Flags::UNDERLINE);
            });
        }
    }

    #[test]
    fn batch_ascii_lines_match_scalar_scrolling_history_and_style() {
        let size = TermSize::new(8, 3);
        let text = "1\r\ncolored \r\nmid   \r\n\r\nabcXXXXX\r\n        \r\n12345678\r\nseven\r\nend\r\n";
        for history in [0, 1, 5, 30] {
            for styled in [false, true] {
                let config = Config { scrolling_history: history, ..Config::default() };
                assert_batch_line_input_matches_scalar(config, &size, text, |term| {
                    // The cursor row is not fresh: its suffix must survive the first write.
                    term.goto(2, 0);
                    term.input_text("old tail");
                    term.carriage_return();
                    if styled {
                        term.grid.cursor.template.fg = Color::Indexed(42);
                        term.grid.cursor.template.bg = Color::Indexed(17);
                        term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
                        term.grid.cursor.template.set_hyperlink(Some(crate::term::cell::Hyperlink::new(
                            Some("batch-line-test"), "https://example.com".to_owned(),
                        )));
                    }
                });
            }
        }
    }

    #[test]
    fn batch_ascii_lines_match_scalar_without_scrollback() {
        let size = TermSize::new(6, 2);
        let config = Config { scrolling_history: 0, ..Config::default() };
        assert_batch_line_input_matches_scalar(
            config,
            &size,
            "one\r\ntwo\r\nthree\r\nfour\r\n",
            |_| {},
        );
    }

    #[test]
    fn batch_ascii_lines_match_scalar_across_partial_and_wrapped_input() {
        let size = TermSize::new(6, 3);
        assert_batch_line_input_matches_scalar(
            Config::default(),
            &size,
            "abcdefgh\r\nsecond\r\nthird\r\n",
            |term| term.input('界'),
        );
        for prefix in ["ab", "abcdef"] {
            assert_batch_line_input_matches_scalar(
                Config::default(), &size, "cdef\r\nsecond\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\n",
                |term| {
                    term.goto(2, 0);
                    term.input_text(prefix);
                },
            );
        }

        // Both short runs cross the top of the screen. Pending history rows
        // must not be reused across a wrap, even with a tiny history limit.
        let before = "cdef\r\nsecond\r\n\r\nfourth\r\n5   \r\nsixth\r\n7\r\n";
        let after = "eight\r\nnine\r\n10\r\n11\r\n12\r\n13\r\n14\r\n";
        let wide = "several physical rows\r\n";
        for text in [
            format!("{wide}{before}{after}"),
            format!("{before}{wide}{after}"),
            format!("{before}{wide}{wide}{after}"),
            format!("{before}{after}{wide}"),
        ] {
            for history in [0, 1, 2, 64] {
                let config = Config { scrolling_history: history, ..Config::default() };
                assert_batch_line_input_matches_scalar(config, &size, &text, |term| {
                    term.goto(2, 0);
                    term.input_text("abcdef");
                    term.grid.cursor.template.bg = Color::Indexed(17);
                });
            }
        }
    }

    #[test]
    fn char_width_fast_matches_unicode_width_for_all_scalars() {
        for code in 0..=0x10ffffu32 {
            if let Some(c) = char::from_u32(code) {
                assert_eq!(
                    char_width_fast(c),
                    c.width(),
                    "mismatch for U+{code:04X}"
                );
                // The mixed-run byte budget relies on this lower bound.
                if c.len_utf8() < 3 {
                    assert_ne!(c.width(), Some(2), "short wide glyph U+{code:04X}");
                }
                if is_simple_wide_lead(c.encode_utf8(&mut [0; 4]).as_bytes()[0]) {
                    assert_eq!(c.width(), Some(2), "U+{code:04X}");
                    assert!(grapheme::is_grapheme_fast_path_safe(c), "U+{code:04X}");
                }
            }
        }
    }

    #[test]
    fn batch_utf8_lines_match_scalar_scrolling_history_and_style() {
        use crate::grid::CellView;
        use UnicodeWidthPolicy::{Codepoint, Grapheme};
        let text = concat!(
            "中文1\r\n日本語 🚀 \r\n한국어Δοκιμή\r\ncafé naïve\r\n汉字满格测试八字\r\n",
            "e\u{301} combining\r\n超长一行超过十六列宽度测试汉字\r\nend中文\r\n",
            "🇫🇷 👩\u{200d}💻\r\n\u{0605}x\r\nक\u{093e} \u{1100}가\r\n",
            "ЖΩ 🌿中\r\nעברית\r\nالعربية\r\nΔ🌐\r\n終わり\r\n",
        );
        // Cross several lookahead windows before and after a cluster.
        // Different records expose off-by-one history rotation.
        let windowed = concat!(
            "甲乙丙丁\r\nαβγδε\r\n第六行\r\n\r\n語🚀字\r\nnarrowé\r\n7\r\n8\r\n九十\r\n",
            "✈\u{fe0f}a\u{301}\r\n",
            "1界\r\n2é\r\n三四五六\r\n末  \r\nΔΩδ\r\n中文かな\r\n7界\r\n8字\r\n",
            "全角文字\r\nrésumé\r\n",
        );
        // Full-width rows reach both direct history and the fresh screen.
        // An odd remaining column and a combining mark require normal repair.
        let wide_rows = concat!(
            "首行\r\n甲乙丙丁戊己庚辛\r\n文字かな한국，。\r\n跨越🚀四字节字符\r\n",
            "123456789012345界\r\n全角文字e\u{301}\r\n",
            "空\r\n历史记录整行中文\r\n一二三四五六七八\r\n标点，。收尾测试\r\n",
            "倒数第二行的文字\r\n最后一行恰好满列\r\n",
        );
        let log_rows = concat!(
            "cursor\r\n",
            "INFO: 服务器收到新的连接请求 host=1\r\n",
            "A一二三四五六七八9九十甲乙丙丁戊己\r\n",
            "WARN 载入用户配置发生错误，正在重试 🚀\r\n",
            "中文连续八个汉字e\u{301}\r\n",
            "0\r\n1\r\n2\r\n3\r\n",
            "[OK] 首次连接验证已经完成   \r\n",
            "t=1 重新连接远程服务器成功 ok\r\n",
        );
        // Independent glyphs outside the cheap ranges must remain batchable.
        assert_eq!(measure_utf8_single_row("ЖΩ 🌿中", 7, true), Some((7, 2)));
        for (history, text, columns) in [0, 1, 5, 30].into_iter().flat_map(|h| {
            [(h, text, 16), (h, windowed, 16), (h, wide_rows, 16), (h, log_rows, 48)]
        }) {
            let size = TermSize::new(columns, 3);
            for (styled, unicode_width_policy) in [
                (false, Codepoint), (true, Codepoint), (false, Grapheme), (true, Grapheme),
            ] {
                let config = Config {
                    scrolling_history: history,
                    unicode_width_policy,
                    ..Config::default()
                };
                let mut batch = Term::new(config.clone(), &size, VoidListener);
                let mut scalar = Term::new(config, &size, VoidListener);
                for term in [&mut batch, &mut scalar] {
                    term.goto(2, 0);
                    term.input_text("old界tail");
                    term.carriage_return();
                    if styled {
                        term.grid.cursor.template.fg = Color::Indexed(42);
                        term.grid.cursor.template.bg = Color::Indexed(17);
                        term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
                        if text == wide_rows {
                            term.grid.cursor.template.set_underline_color(Some(Color::Indexed(7)));
                            term.grid.cursor.template.set_hyperlink(Some(crate::term::cell::Hyperlink::new(
                                Some("wide-row"), "https://example.com".to_owned(),
                            )));
                        }
                    }
                }
                let line_count = text.matches("\r\n").count();
                batch.input_utf8_lines(text, line_count);
                for line in text.split_inclusive("\r\n") {
                    for c in line.strip_suffix("\r\n").unwrap().chars() {
                        scalar.input(c);
                    }
                    scalar.carriage_return();
                    scalar.linefeed();
                }
                assert_eq!(batch.grid.cursor.point, scalar.grid.cursor.point);
                assert_eq!(
                    batch.grid.cursor.input_needs_wrap,
                    scalar.grid.cursor.input_needs_wrap
                );
                assert_eq!(batch.grid.history_size(), scalar.grid.history_size());
                for line in -(batch.grid.history_size() as i32)..batch.screen_lines() as i32 {
                    let b: Vec<Cell> = batch.grid[Line(line)].iter().map(|c| c.into_owned()).collect();
                    let s: Vec<Cell> = scalar.grid[Line(line)].iter().map(|c| c.into_owned()).collect();
                    assert_eq!(b, s, "line={line} history={history} styled={styled} mode={unicode_width_policy:?}");
                    assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
                }
            }
        }
    }

    #[test]
    fn batch_lines_keep_the_scrolled_view_and_selection_on_retained_text() {
        for line in ["ascii", "界面"] {
            let mut term = Term::new(
                Config { scrolling_history: 16, ..Config::default() },
                &TermSize::new(8, 3),
                VoidListener,
            );
            term.input_text_lines("A\r\nkeep\r\nC\r\nD\r\n", 4, 4);
            term.scroll_display(Scroll::Top);
            let mut selection = Selection::new(
                SelectionType::Simple, Point::new(Line(-1), Column(0)), Side::Left,
            );
            selection.update(Point::new(Line(-1), Column(3)), Side::Right);
            term.selection = Some(selection);
            let output = format!("{line}\r\n").repeat(12);
            if line.is_ascii() {
                term.input_text_lines(&output, 12, line.len());
            } else {
                term.input_utf8_lines(&output, 12);
            }
            assert_eq!(term.selection_to_string().as_deref(), Some("keep"));
            assert_eq!(term.grid.display_offset(), 14);
            assert_eq!(term.grid[Line(-14)].cell(Column(0)).c, 'A');
            assert_eq!(term.grid[Line(-10)].cell(Column(0)).c, line.chars().next().unwrap());
        }
    }

    #[test]
    fn scroll_display_page_up() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Scrollable amount to top is 11.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
        assert_eq!(term.grid.display_offset(), 10);

        // Scrollable amount to top is 1.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
        assert_eq!(term.grid.display_offset(), 11);

        // Scrollable amount to top is 0.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
        assert_eq!(term.grid.display_offset(), 11);
    }

    #[test]
    fn scroll_display_page_down() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Change display_offset to topmost.
        term.grid_mut().scroll_display(Scroll::Top);
        term.vi_mode_cursor = ViModeCursor::new(Point::new(Line(-11), Column(0)));

        // Scrollable amount to bottom is 11.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
        assert_eq!(term.grid.display_offset(), 1);

        // Scrollable amount to bottom is 1.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
        assert_eq!(term.grid.display_offset(), 0);

        // Scrollable amount to bottom is 0.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
        assert_eq!(term.grid.display_offset(), 0);
    }

    #[test]
    fn simple_selection_works() {
        let size = TermSize::new(5, 5);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let grid = term.grid_mut();
        for i in 0..4 {
            if i == 1 {
                continue;
            }

            grid[Line(i)].cell_mut(Column(0)).c = '"';

            for j in 1..4 {
                grid[Line(i)].cell_mut(Column(j)).c = 'a';
            }

            grid[Line(i)].cell_mut(Column(4)).c = '"';
        }
        grid[Line(2)].cell_mut(Column(0)).c = ' ';
        grid[Line(2)].cell_mut(Column(4)).c = ' ';
        grid[Line(2)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);
        grid[Line(3)].cell_mut(Column(0)).c = ' ';

        // Multiple lines contain an empty line.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Point { line: Line(0), column: Column(0) },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(2), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\"aaa\"\n\n aaa ")));

        // A wrapline.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Point { line: Line(2), column: Column(0) },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from(" aaa  aaa\"")));
    }

    #[test]
    fn semantic_selection_works() {
        let size = TermSize::new(5, 3);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut grid: Grid<Cell> = Grid::new(3, 5, 0);
        for i in 0..5 {
            for j in 0..2 {
                grid[Line(j)].cell_mut(Column(i)).c = 'a';
            }
        }
        grid[Line(0)].cell_mut(Column(0)).c = '"';
        grid[Line(0)].cell_mut(Column(3)).c = '"';
        grid[Line(1)].cell_mut(Column(2)).c = '"';
        grid[Line(0)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);

        let mut escape_chars = String::from("\"");

        mem::swap(&mut term.grid, &mut grid);
        mem::swap(&mut term.config.semantic_escape_chars, &mut escape_chars);

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(0), column: Column(1) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aa")));
        }

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(0), column: Column(4) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
        }

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(1), column: Column(1) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
        }
    }

    #[test]
    fn line_selection_works() {
        let size = TermSize::new(5, 1);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut grid: Grid<Cell> = Grid::new(1, 5, 0);
        for i in 0..5 {
            grid[Line(0)].cell_mut(Column(i)).c = 'a';
        }
        grid[Line(0)].cell_mut(Column(0)).c = '"';
        grid[Line(0)].cell_mut(Column(3)).c = '"';

        mem::swap(&mut term.grid, &mut grid);

        term.selection = Some(Selection::new(
            SelectionType::Lines,
            Point { line: Line(0), column: Column(3) },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("\"aa\"a\n")));
    }

    #[test]
    fn block_selection_works() {
        let size = TermSize::new(5, 5);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let grid = term.grid_mut();
        for i in 1..4 {
            grid[Line(i)].cell_mut(Column(0)).c = '"';

            for j in 1..4 {
                grid[Line(i)].cell_mut(Column(j)).c = 'a';
            }

            grid[Line(i)].cell_mut(Column(4)).c = '"';
        }
        grid[Line(2)].cell_mut(Column(2)).c = ' ';
        grid[Line(2)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);
        grid[Line(3)].cell_mut(Column(4)).c = ' ';

        term.selection = Some(Selection::new(
            SelectionType::Block,
            Point { line: Line(0), column: Column(3) },
            Side::Left,
        ));

        // The same column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(3) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\na\na\na")));

        // The first column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(0) }, Side::Left);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\n\"aa\n\"a\n\"aa")));

        // The last column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\na\"\na\"\na")));
    }

    /// Check that the grid can be serialized back and forth losslessly.
    ///
    /// This test is in the term module as opposed to the grid since we want to
    /// test this property with a T=Cell.
    #[test]
    #[cfg(feature = "serde")]
    fn grid_serde() {
        let grid: Grid<Cell> = Grid::new(24, 80, 0);
        let serialized = serde_json::to_string(&grid).expect("ser");
        let deserialized = serde_json::from_str::<Grid<Cell>>(&serialized).expect("de");

        assert_eq!(deserialized, grid);
    }

    #[test]
    fn input_line_drawing_character() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let cursor = Point::new(Line(0), Column(0));
        term.configure_charset(CharsetIndex::G0, StandardCharset::SpecialCharacterAndLineDrawing);
        term.input('a');

        assert_eq!(term.grid().cell(cursor).c, '▒');
    }

    #[test]
    fn clearing_viewport_keeps_history_position() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Change the display area.
        term.scroll_display(Scroll::Top);

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the viewport.
        term.clear_screen(ansi::ClearMode::All);

        assert_eq!(term.grid.display_offset(), 10);
    }

    #[test]
    fn clearing_viewport_with_vi_mode_keeps_history_position() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        // Change the display area and the vi cursor position.
        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the viewport.
        term.clear_screen(ansi::ClearMode::All);

        assert_eq!(term.grid.display_offset(), 10);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-5), Column(3)));
    }

    #[test]
    fn clearing_scrollback_resets_display_offset() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Change the display area.
        term.scroll_display(Scroll::Top);

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the scrollback buffer.
        term.clear_screen(ansi::ClearMode::Saved);

        assert_eq!(term.grid.display_offset(), 0);
    }

    #[test]
    fn clearing_scrollback_sets_vi_cursor_into_viewport() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        // Change the display area and the vi cursor position.
        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the scrollback buffer.
        term.clear_screen(ansi::ClearMode::Saved);

        assert_eq!(term.grid.display_offset(), 0);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(3)));
    }

    #[test]
    fn clear_saved_lines() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Add one line of scrollback.
        term.grid.scroll_up(&(Line(0)..Line(1)), 1);

        // Clear the history.
        term.clear_screen(ansi::ClearMode::Saved);

        // Make sure that scrolling does not change the grid.
        let mut scrolled_grid = term.grid.clone();
        scrolled_grid.scroll_display(Scroll::Top);

        // Truncate grids for comparison.
        scrolled_grid.truncate();
        term.grid.truncate();

        assert_eq!(term.grid, scrolled_grid);
    }

    #[test]
    fn vi_cursor_keep_pos_on_scrollback_buffer() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point.line = Line(-11);

        term.linefeed();
        assert_eq!(term.vi_mode_cursor.point.line, Line(-12));
    }

    #[test]
    fn grow_lines_updates_active_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Increase visible lines.
        size.screen_lines = 30;
        term.resize(size);

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
    }

    #[test]
    fn grow_lines_updates_inactive_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Enter alt screen.
        term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        // Increase visible lines.
        size.screen_lines = 30;
        term.resize(size);

        // Leave alt screen.
        term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
    }

    #[test]
    fn shrink_lines_updates_active_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Increase visible lines.
        size.screen_lines = 5;
        term.resize(size);

        assert_eq!(term.history_size(), 15);
        assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
    }

    #[test]
    fn shrink_lines_updates_inactive_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Enter alt screen.
        term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        // Increase visible lines.
        size.screen_lines = 5;
        term.resize(size);

        // Leave alt screen.
        term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        assert_eq!(term.history_size(), 15);
        assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
    }

    #[test]
    fn damage_public_usage() {
        let size = TermSize::new(10, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        // Reset terminal for partial damage tests since it's initialized as fully damaged.
        term.reset_damage();

        // Test that we damage input form [`Term::input`].

        let left = term.grid.cursor.point.column.0;
        term.input('d');
        term.input('a');
        term.input('m');
        term.input('a');
        term.input('g');
        term.input('e');
        let right = term.grid.cursor.point.column.0;

        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::ScrollUp { .. } => {
                panic!("Expected partial damage, however got scrolling damage")
            },
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        assert_eq!(damaged_lines.next(), Some(LineDamageBounds { line: 0, left, right }));
        assert_eq!(damaged_lines.next(), None);
        term.reset_damage();

        // Create scrollback.
        for _ in 0..20 {
            term.newline();
        }

        match term.damage() {
            TermDamage::Full => (),
            TermDamage::ScrollUp { .. } => {
                panic!("Expected Full damage, however got scrolling damage")
            },
            TermDamage::Partial(_) => panic!("Expected Full damage, however got Partial "),
        };
        term.reset_damage();

        term.scroll_display(Scroll::Delta(10));
        term.reset_damage();

        // Damage on live rows below the scrolled viewport is reported at
        // display-offset-shifted rows; consumers drop rows outside their
        // visible window.
        for idx in 0..term.columns() {
            term.goto(idx as i32, idx);
        }
        let display_offset = term.grid().display_offset();
        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::ScrollUp { .. } => {
                panic!("Expected partial damage, however got scrolling damage")
            },
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        let mut off_screen_writes = 0;
        for bounds in &mut damaged_lines {
            assert!(bounds.line >= display_offset);
            off_screen_writes += 1;
        }
        assert!(off_screen_writes > 0);

        // Scroll back into the viewport, so we have 2 visible lines which terminal can write
        // to.
        term.scroll_display(Scroll::Delta(-2));
        term.reset_damage();

        term.goto(0, 0);
        term.goto(1, 0);
        term.goto(2, 0);
        let display_offset = term.grid().display_offset();
        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::ScrollUp { .. } => {
                panic!("Expected partial damage, however got scrolling damage")
            },
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset, left: 0, right: 0 })
        );
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset + 1, left: 0, right: 0 })
        );
        // The write past the visible window is reported as well.
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset + 2, left: 0, right: 0 })
        );
        // The repaint mark the cursor left behind on its pre-move row.
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset + 9, left: 9, right: 9 })
        );
        assert_eq!(damaged_lines.next(), None);
    }

    #[test]
    fn damage_cursor_movements() {
        let size = TermSize::new(10, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let num_cols = term.columns();
        // Reset terminal for partial damage tests since it's initialized as fully damaged.
        term.reset_damage();

        term.goto(1, 1);

        // NOTE While we can use `[Term::damage]` to access terminal damage information, in the
        // following tests we will be accessing `term.damage.lines` directly to avoid adding extra
        // damage information (like cursor and Vi cursor), which we're not testing.

        assert_eq!(term.damage.lines[0], LineDamageBounds { line: 0, left: 0, right: 0 });
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
        term.damage.reset(num_cols);

        term.move_forward(3);
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 4 });
        term.damage.reset(num_cols);

        term.move_backward(8);
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 0, right: 4 });
        term.goto(5, 5);
        term.damage.reset(num_cols);

        term.backspace();
        term.backspace();
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 5 });
        term.damage.reset(num_cols);

        term.move_up(1);
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
        assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.move_down(1);
        term.move_down(1);
        assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.wrapline();
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 0 });
        term.move_forward(3);
        term.move_up(1);
        term.damage.reset(num_cols);

        term.linefeed();
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.carriage_return();
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 3 });
        term.damage.reset(num_cols);

        term.erase_chars(5);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 5 });
        term.damage.reset(num_cols);

        term.delete_chars(3);
        let right = term.columns() - 1;
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
        term.move_forward(term.columns());
        term.damage.reset(num_cols);

        term.move_backward_tabs(1);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
        term.save_cursor_position();
        term.goto(1, 1);
        term.damage.reset(num_cols);

        term.restore_cursor_position();
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::All);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::Left);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 8 });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::Right);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
        term.damage.reset(num_cols);

        term.reverse_index();
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 8, right: 8 });
    }

    #[test]
    fn full_viewport_scroll_damage_accumulates_until_an_incompatible_change() {
        let size = TermSize::new(10, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        term.goto(9, 0);
        term.reset_damage();

        term.newline();
        term.newline();
        match term.damage() {
            TermDamage::ScrollUp { lines, .. } => assert_eq!(lines, 2),
            _ => panic!("Expected accumulated full-viewport scrolling damage"),
        }

        term.set_color(1, Rgb::default());
        assert!(matches!(term.damage(), TermDamage::Full));
    }

    #[test]
    fn full_damage() {
        let size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        assert!(term.damage.full);
        for _ in 0..20 {
            term.newline();
        }
        term.reset_damage();

        term.clear_screen(ansi::ClearMode::Above);
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_display(Scroll::Top);
        assert!(term.damage.full);
        term.reset_damage();

        // Sequential call to scroll display without doing anything shouldn't damage.
        term.scroll_display(Scroll::Top);
        assert!(!term.damage.full);
        term.reset_damage();

        term.set_options(Config::default());
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_down_relative(Line(5), 2);
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_up_relative(Line(3), 2);
        assert!(term.damage.full);
        term.reset_damage();

        term.deccolm();
        assert!(term.damage.full);
        term.reset_damage();

        term.decaln();
        assert!(term.damage.full);
        term.reset_damage();

        term.set_mode(NamedMode::Insert.into());
        // Just setting `Insert` mode shouldn't mark terminal as damaged.
        assert!(!term.damage.full);
        term.reset_damage();

        let color_index = 257;
        term.set_color(color_index, Rgb::default());
        assert!(term.damage.full);
        term.reset_damage();

        // Setting the same color once again shouldn't trigger full damage.
        term.set_color(color_index, Rgb::default());
        assert!(!term.damage.full);

        term.reset_color(color_index);
        assert!(term.damage.full);
        term.reset_damage();

        // We shouldn't trigger fully damage when cursor gets update.
        term.set_color(NamedColor::Cursor as usize, Rgb::default());
        assert!(!term.damage.full);

        // However requesting terminal damage should mark terminal as fully damaged in `Insert`
        // mode.
        let _ = term.damage();
        assert!(term.damage.full);
        term.reset_damage();

        term.unset_mode(NamedMode::Insert.into());
        assert!(term.damage.full);
        term.reset_damage();

        // Keep this as a last check, so we don't have to deal with restoring from alt-screen.
        term.swap_alt();
        assert!(term.damage.full);
        term.reset_damage();

        let size = TermSize::new(10, 10);
        term.resize(size);
        assert!(term.damage.full);
    }

    #[test]
    fn window_title() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Title None by default.
        assert_eq!(term.title, None);

        // Title can be set.
        term.set_title(Some("Test".into()));
        assert_eq!(term.title, Some("Test".into()));

        // Title can be pushed onto stack.
        term.push_title();
        term.set_title(Some("Next".into()));
        assert_eq!(term.title, Some("Next".into()));
        assert_eq!(term.title_stack.first().unwrap(), &Some("Test".into()));

        // Title can be popped from stack and set as the window title.
        term.pop_title();
        assert_eq!(term.title, Some("Test".into()));
        assert!(term.title_stack.is_empty());

        // Title stack doesn't grow infinitely.
        for _ in 0..4097 {
            term.push_title();
        }
        assert_eq!(term.title_stack.len(), 4096);

        // Title and title stack reset when terminal state is reset.
        term.push_title();
        term.reset_state();
        assert_eq!(term.title, None);
        assert!(term.title_stack.is_empty());

        // Title stack pops back to default.
        term.title = None;
        term.push_title();
        term.set_title(Some("Test".into()));
        term.pop_title();
        assert_eq!(term.title, None);

        // Title can be reset to default.
        term.title = Some("Test".into());
        term.set_title(None);
        assert_eq!(term.title, None);
    }

    #[test]
    fn parse_cargo_version() {
        assert!(version_number(env!("CARGO_PKG_VERSION")) >= 10_01);
        assert_eq!(version_number("0.0.1-dev"), 1);
        assert_eq!(version_number("0.1.2-dev"), 1_02);
        assert_eq!(version_number("1.2.3-dev"), 1_02_03);
        assert_eq!(version_number("999.99.99"), 9_99_99_99);
    }
}
