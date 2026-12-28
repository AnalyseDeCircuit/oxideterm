// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! Exports the `Term` type which is a high-level API for the Grid.

use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;
use std::{cmp, mem, ptr, str};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use base64::Engine;
use crate::stream::BASE64 as Base64;
use bitflags::bitflags;
use log::{debug, trace};
use unicode_width::UnicodeWidthChar;

use crate::event::{Event, EventListener};
use crate::grid::{Dimensions, Grid, GridIterator, Scroll};
use crate::index::{self, Boundary, Column, Direction, Line, Point, Side};
use crate::selection::{Selection, SelectionRange, SelectionType};
use crate::screen::cell::{Cell, CellCore, Flags, LineLength};
use crate::screen::color::Colors;
use crate::vi_mode::{ViModeCursor, ViMotion};
use crate::ansi::{
    self, Attr, CharsetIndex, Color, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, NamedColor, NamedMode, NamedPrivateMode, PrivateMode, Rgb,
    StandardCharset,
};

pub mod cell;
mod dec;
pub use dec::{TERMINAL_EMULATION_MODES, TerminalEmulationMode};
pub mod color;
pub mod graphics;
pub mod search;
mod batch;
pub mod damage;
mod handler;
mod sizing;
mod reports;
mod input;
#[cfg(test)]
mod tests;

use batch::{Lines, write_glyph, write_measured_line, write_mixed_prefix};
use damage::TermDamageState;
pub use damage::{LineDamageBounds, TermDamage, TermDamageIterator};
use crate::unicode::{MeasuredLine, char_width_fast, measure_utf8_prefix};
#[cfg(test)]
use crate::unicode::is_simple_wide_lead;
pub use crate::unicode::{grapheme, UnicodeWidthPolicy};

// Secondary device attributes describe the emulated terminal, not this crate's version.
const DA2_COMPAT_VERSION: &str = "0.26.0";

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

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct TermMode: u64 {
        const VT52 = 1 << 32;
        const X10_MOUSE = 1 << 36;
        const MODIFY_OTHER_KEYS_UNMODIFIED = 1 << 37;
        const FORMAT_OTHER_KEYS_CSI_U = 1 << 38;
        const OTHER_KEYS_MASK = 15 << 39;
        const REVERSE_VIDEO = 1 << 33;
        const REVERSE_WRAP = 1 << 34;
        const BACKARROW = 1 << 35;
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
        const MODIFY_OTHER_KEYS       = 1 << 26;
        const MODIFY_OTHER_KEYS_ALL   = 1 << 27;
        const LR_MARGIN              = 1 << 28;
        const PIXEL_MOUSE            = 1 << 29;
        const IN_BAND_RESIZE         = 1 << 30;
        const MIME_PASTE            = 1 << 31;
        const MOUSE_MODE              = Self::MOUSE_REPORT_CLICK.bits() | Self::MOUSE_MOTION.bits() | Self::MOUSE_DRAG.bits() | Self::X10_MOUSE.bits();
        const KITTY_KEYBOARD_PROTOCOL = Self::DISAMBIGUATE_ESC_CODES.bits()
                                      | Self::REPORT_EVENT_TYPES.bits()
                                      | Self::REPORT_ALTERNATE_KEYS.bits()
                                      | Self::REPORT_ALL_KEYS_AS_ESC.bits()
                                      | Self::REPORT_ASSOCIATED_TEXT.bits();
         const ANY                    = u64::MAX;
    }
}

impl TermMode {
    pub fn other_keys_mask(self) -> u8 {
        ((self & Self::OTHER_KEYS_MASK).bits() >> Self::OTHER_KEYS_MASK.bits().trailing_zeros()) as u8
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
    cell_pixels: (u16, u16),
    area_pixels: Option<(u32, u32)>,
    dec: dec::State,
    legacy_keys: crate::attributes::LegacyKeys,
    terminal_name: Option<Box<str>>,
    sized_bottom: [usize; 2],
    // An off-screen block can return to the viewport on vertical growth.
    sized_used: bool,
    signals: std::sync::OnceLock<crate::signals::Signals>,
    mime: Option<Box<crate::clipboard::Transfer>>,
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
    // Cursor positions and templates live in their respective grids. DECSC
    // also saves the selected charset, origin and wrap modes for each grid.
    saved_modes: [Option<(CharsetIndex, Option<CharsetIndex>, TermMode)>; 2],
    history_identity: u64,
    history_switches: u64,
    full_damage_revision: u64,
    pub(crate) saved_history_clears: usize,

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
    horizontal: Range<usize>,
    mouse_shapes: [Vec<&'static str>; 2],
    last_notification: Option<web_time::Instant>,
    pending_notifications: Vec<(zeroize::Zeroizing<Vec<u8>>, crate::event::NotificationWhen)>,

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
    /// The host supplies its release version; the engine crate is versioned separately.
    pub program_version: Option<&'static str>,

    /// The maximum amount of scrolling history.
    pub scrolling_history: usize,

    /// ConPTY keeps absolute screen coordinates stable when the viewport grows.
    pub conpty: bool,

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
    pub local_resume: bool,

    /// Unicode grapheme width policy for DEC Mode 2027.
    pub unicode_width_policy: UnicodeWidthPolicy,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scrolling_history: 10000,
            conpty: false,
            program_version: None,
            semantic_escape_chars: SEMANTIC_ESCAPE_CHARS.to_owned(),
            default_cursor_style: Default::default(),
            vi_mode_cursor_style: Default::default(),
            kitty_keyboard: Default::default(),
            osc52: Default::default(),
            local_resume: false,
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
    /// A capture replaces visible rows, not the shell's modes, cursor template or history.
    pub fn replace_viewport(&mut self, paint: impl FnOnce(&mut Self)) {
        let rows = self.screen_lines() as i32;
        let mode = self.mode;
        let cursor = std::mem::take(&mut self.grid.cursor);
        let region = std::mem::replace(&mut self.scroll_region, Line(0)..Line(rows));
        let cols = self.columns();
        let horizontal = std::mem::replace(&mut self.horizontal, 0..cols);
        let charset = std::mem::take(&mut self.active_charset);
        self.mode.remove(
            TermMode::ORIGIN
                | TermMode::INSERT
                | TermMode::LR_MARGIN
                | TermMode::VT52
                | TermMode::LINE_WRAP,
        );
        self.clear_grapheme_state();
        self.grid.erase_rows(Line(0)..Line(rows));
        paint(self);
        self.clear_grapheme_state();
        self.active_charset = charset;
        self.grid.cursor = cursor;
        self.scroll_region = region;
        self.horizontal = horizontal;
        self.mode = mode;
        self.mark_fully_damaged();
    }

    /// Restore only the modes known to the provider of the initial screen.
    pub fn restore_viewport_modes(&mut self, mask: TermMode, modes: TermMode)
    where
        T: EventListener,
    {
        if mask.contains(TermMode::ALT_SCREEN)
            && self.mode.contains(TermMode::ALT_SCREEN) != modes.contains(TermMode::ALT_SCREEN)
        {
            self.swap_alt();
        }
        self.mode = (self.mode & !mask) | (modes & mask);
    }

    pub fn position_capture_cursor(&mut self, col: usize, row: usize) {
        self.damage_cursor();
        self.grid.cursor.point = Point::new(
            Line(row.min(self.screen_lines() - 1) as i32),
            Column(col.min(self.columns() - 1)),
        );
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
    }

    #[inline]
    fn partial_width(&self) -> bool {
        self.horizontal.start != 0 || self.horizontal.end != self.columns()
    }

    #[inline]
    fn left_limit(&self) -> usize {
        if self.grid.cursor.point.column.0 < self.horizontal.start { 0 } else { self.horizontal.start }
    }

    #[inline]
    fn write_limit(&self) -> usize {
        if self.dec.line_modes {return self.line_columns(self.grid.cursor.point.line);}
        if self.grid.cursor.point.column.0 >= self.horizontal.end { self.columns() } else { self.horizontal.end }
    }

    fn scroll_rectangle(&mut self, origin: Line, count: usize, down: bool) where T: EventListener {
        let height = (self.scroll_region.end - origin).0 as usize;
        let count = count.min(height);
        if count == 0 { return; }
        let cols = self.horizontal.clone();
        let blank = Cell::from(self.grid.cursor.template.bg);
        // Whole-row rotation would move the side columns and publish bogus
        // history. Split any wide pairs crossing the cuts before moving cells.
        for i in 0..height {
            let line = origin + i;
            self.split_wide_at(line, cols.start);
            self.split_wide_at(line, cols.end);
        }
        for i in 0..height {
            let dest = origin + if down { height - i - 1 } else { i };
            let source = if down { dest - count } else { dest + count };
            if i + count < height {
                for col in cols.clone() {
                    let cell = mem::take(self.grid[source].cell_mut(Column(col)));
                    *self.grid[dest].cell_mut(Column(col)) = cell;
                }
            } else {
                self.grid[dest].cells_mut(cols.clone()).fill(blank.clone());
            }
            self.damage.damage_line(dest.0 as usize, cols.start.saturating_sub(1), cols.end.min(self.columns() - 1));
        }
        self.record_graphics_change(graphics::GraphicsGridChange::ScrollRect {
            alternate: self.mode.contains(TermMode::ALT_SCREEN),
            top: origin.0, bottom: self.scroll_region.end.0, left: cols.start, right: cols.end,
            delta: if down { count as i32 } else { -(count as i32) },
        });
        self.selection = None;
    }

    pub fn graphics_events(&mut self) -> graphics::GraphicsGridEvents {
        let events = self.graphics_events.get_or_insert_with(Default::default).clone();
        events
    }

    /// Advance raster output without writing text or invoking newline-mode carriage returns.
    pub fn advance_graphics_cursor(&mut self, rows: usize, column: usize)
    where
        T: EventListener,
    {
        if rows != 0 && !self.dec.writing_status {
            self.flush_pending_grapheme_prepend();
            self.clear_grapheme_state();
            let line = self.grid.cursor.point.line;
            let margin = self.scroll_region.end;
            let bottom = if line < margin { margin.0 as usize } else { self.page_lines() };
            let distance = bottom.saturating_sub(line.0 as usize + 1);
            self.damage_cursor();
            self.grid.cursor.point.line += rows.min(distance);
            if line < margin && self.horizontal.contains(&self.grid.cursor.point.column.0) {
                let height = ((margin - self.scroll_region.start).0 as usize).max(1);
                // Cursor motion beyond the scrolling area is implementation-defined.
                // Bound work even for a one-line margin and an extremely tall raster.
                let mut scroll = rows.saturating_sub(distance).min(height.saturating_mul(64));
                while scroll != 0 {
                    let n = scroll.min(height);
                    self.scroll_up(n);
                    scroll -= n;
                }
            }
        }
        self.damage_cursor();
        self.grid.cursor.point.column = Column(column.min(self.columns().saturating_sub(1)));
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
    }

    pub fn graphics_position(&self) -> Point {
        self.grid.cursor.point
    }

    pub(crate) fn discard_graphics(&self) {
        self.record_graphics_change(graphics::GraphicsGridChange::DropImages {
            alternate: self.mode.contains(TermMode::ALT_SCREEN),
        });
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
            events.shift_sixel(self.mode.contains(TermMode::ALT_SCREEN), line, start, self.write_limit(), delta);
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
            saved_modes: [None; 2],
            history_identity: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            history_switches: 0,
            full_damage_revision: 0,
            saved_history_clears: 0,
            scroll_region,
            horizontal: 0..num_cols,
            mouse_shapes: Default::default(),
            cell_pixels: dimensions.cell_pixels(),
            area_pixels: None,
            dec: dec::State::default(),
            legacy_keys: Default::default(),
            terminal_name:None,
            sized_bottom: [0; 2],
            sized_used: false,
            signals: Default::default(),
            mime: None,
            last_notification: None,
            pending_notifications: Vec::new(),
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
        self.prepare_damage();
        self.damage_view()
    }

    /// Selection and rendering inspect the same cursor transition before any reset.
    pub fn inspect_damage<R>(&mut self, inspect: impl FnOnce(&Self, TermDamage<'_>) -> R) -> R {
        self.prepare_damage();
        inspect(self, self.damage_view())
    }

    fn prepare_damage(&mut self) {
        // Ensure the entire terminal is damaged after entering insert mode.
        // Leaving is handled in the ansi handler.
        if self.mode.contains(TermMode::INSERT) {
            self.mark_fully_damaged();
        }

        let previous_cursor = mem::replace(&mut self.damage.last_cursor, self.grid.cursor.point);

        if self.damage.full || self.damage.scroll_up >= self.screen_lines() {
            return;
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
    }

    fn damage_view(&self) -> TermDamage<'_> {
        if self.damage.full || self.damage.scroll_up >= self.screen_lines() {
            return TermDamage::Full;
        }
        // The iterator remains viewport-relative. Snapshot consumers decide whether a scroll can
        // be reused at the current display offset or must fall back to full damage.
        let display_offset = self.grid().display_offset();
        let damage = TermDamageIterator::new(self.damage.touched_lines(), display_offset);
        if self.damage.scroll_up > 0 {
            TermDamage::ScrollUp { lines: self.damage.scroll_up, damage }
        } else {
            TermDamage::Partial(damage)
        }
    }

    /// Resets the terminal damage information.
    pub fn reset_damage(&mut self) {
        // A full snapshot may reset damage without first calling damage().
        // The next batched write starts at this cursor, not the last queried one.
        self.damage.last_cursor = self.grid.cursor.point;
        self.damage.reset(self.columns());
    }

    /// Swap a temporary display row without invalidating scrollback revisions.
    pub fn swap_preview_row(&mut self, line: Line, row: &mut crate::grid::Row<Cell>) {
        assert!(line.0 >= 0 && (line.0 as usize) < self.screen_lines() && row.len() == self.columns());
        self.grid.swap_visible_row(line, row);
    }

    /// A speculative row changed without writing to the authoritative grid.
    pub fn damage_preview_row(&mut self, line: Line) {
        if let Ok(row) = usize::try_from(line.0)
            && row < self.screen_lines()
        {
            self.damage.damage_line(row, 0, self.columns() - 1);
        }
    }

    /// Forces the next damage query to report the full viewport, e.g. after palette changes.
    #[inline]
    pub fn mark_fully_damaged(&mut self) {
        self.full_damage_revision = self.full_damage_revision.wrapping_add(1);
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
            self.flush_pending_grapheme_prepend();
            self.apply_unicode_width_policy(self.config.unicode_width_policy);
        }

        // Damage everything on config updates.
        self.mark_fully_damaged();
    }

    /// Update the Unicode grapheme width policy without resetting other terminal state.
    pub fn set_unicode_width_policy(&mut self, policy: UnicodeWidthPolicy) where T: EventListener {
        if self.config.unicode_width_policy == policy {
            return;
        }
        self.flush_pending_grapheme_prepend();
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
        let columns = self.line_columns(line);
        let last = Column(columns - 1);
        let limit = if columns == self.columns() {
            grid_line.line_length()
        } else if grid_line.cell(last).flags.contains(Flags::WRAPLINE) {
            Column(columns)
        } else {
            grid_line.line_length().min(Column(columns))
        };
        let line_length = cmp::min(limit, cols.end + 1);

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

            if !cell.flags.intersects(
                Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER | Flags::MULTI_SPACER,
            ) {
                // Push cells primary character.
                text.push(cell.c);

                // Push zero-width characters.
                for c in cell.zerowidth().into_iter().flatten() {
                    text.push(*c);
                }
            }
        }

        if cols.end >= last
            && (line_length.0 == 0
                || !self.grid[line].cell(line_length - 1).flags.contains(Flags::WRAPLINE))
        {
            text.push('\n');
        }

        // If wide char is not part of the selection, but leading spacer is, include it.
        if line_length.0 == columns
            && grid_line.cell(line_length - 1).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            && include_wrapped_wide
            && line < self.bottommost_line()
        {
            let next = self.grid[line + 1i32].cell(Column(0));
            text.push(next.c);
            if let Some(extra) = next.zerowidth() {
                text.extend(extra.iter().copied());
            }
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
        self.visible_page()
    }

    pub fn history_identity(&self) -> u64 {
        self.history_identity
    }

    pub fn history_switches(&self) -> u64 {
        self.history_switches
    }

    /// A dispatch may consume only a partial control, a protocol reply or
    /// synchronized bytes. None require a new frame until display state moves.
    pub fn display_stamp(&self) -> impl PartialEq + use<T> {
        (
            self.history_switches, self.grid.history_revision(), self.full_damage_revision,
            self.grid.display_offset(), self.grid.cursor.point, self.cursor_style(), self.mode,
            self.mouse_cursor(),
        )
    }

    pub fn mouse_cursor(&self) -> Option<&'static str> {
        self.mouse_shapes[usize::from(self.mode.contains(TermMode::ALT_SCREEN))].last().copied()
    }

    /// Primary-screen annotations survive a resize while an alternate screen is active.
    pub fn primary_grid(&self) -> &Grid<Cell> {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.dec.inactive.first(&self.inactive_grid)
        } else {
            self.dec.pages.first(&self.grid)
        }
    }

    pub fn clipboard_deadline(&self) -> Option<web_time::Instant> {
        self.mime.as_ref()?.deadline()
    }

    pub fn expire_clipboard(&mut self) where T: EventListener {
        if let Some(mime)=self.mime.as_mut(){mime.expire(&self.event_proxy);}
    }

    /// Forget peer-owned capabilities before reusing a terminal for a different stream.
    pub fn finish_peer(&mut self) {
        self.clear_downloads();
        self.mime = None;
        self.signals.take();
        self.mode
            .remove(TermMode::IN_BAND_RESIZE | TermMode::MIME_PASTE | TermMode::PIXEL_MOUSE);
    }

    pub fn resize_generation(&self) -> u64 {
        self.resize_generation
    }

    /// The shell observer has a read-only grid and has already selected the
    /// authoritative prompt producer. No command text crosses this boundary.
    pub fn shell_command_started(&self) where T: EventListener {
        self.signals.get_or_init(Default::default).command_started(&self.event_proxy);
    }

    pub fn shell_command_finished(&self, code: Option<i32>) where T: EventListener {
        if let Some(signals) = self.signals.get() {
            signals.command_finished(&self.event_proxy, code);
        }
    }

    /// Alternate-screen scrolling must not move primary-screen annotations.
    pub fn primary_scrolled_out_lines(&self) -> usize {
        self.primary_grid().scrolled_out_lines()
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
            .saturating_add(self.page_memory_bytes())
    }

    /// Start a new shell's modes without erasing the preceding session's output.
    pub fn reset_session_preserving_history(&mut self)
    where
        T: EventListener,
    {
        self.clear_grapheme_state();
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.swap_alt();
        }
        if let Some(signals) = self.signals.take() {
            signals.reset(&self.event_proxy, true);
        }
        self.restore_first_page();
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
    fn report_geometry(&self)
    where
        T: EventListener,
    {
        if !self.mode.contains(TermMode::IN_BAND_RESIZE) {
            return;
        }
        let (width, height) = self.cell_pixels;
        let (rows, cols) = (self.screen_lines(), self.columns());
        let (w,h)=self.area_pixels.unwrap_or_else(||(
            (cols as u32).saturating_mul(u32::from(width)), (rows as u32).saturating_mul(u32::from(height))));
        self.send_dec_reply(format!("\x1b[48;{rows};{cols};{h};{w}t"));
    }

    pub fn resize<S: Dimensions>(&mut self, size: S)
    where
        T: EventListener,
    {
        self.resize_with_area(size,None);
    }

    pub fn resize_with_area<S: Dimensions>(&mut self, size:S, area:Option<(u32,u32)>)
    where T:EventListener {
        let old_area=mem::replace(&mut self.area_pixels,area);
        let old_cols = self.columns();
        let old_lines = self.screen_lines();

        let num_cols = size.columns();
        let num_lines = size.screen_lines();

        if old_cols != num_cols || old_lines != num_lines {
            self.flush_pending_grapheme_prepend();
            self.clear_grapheme_state();
        }
        let old_pixels = mem::replace(&mut self.cell_pixels, size.cell_pixels());
        if old_pixels != self.cell_pixels || old_cols != num_cols || old_lines != num_lines {
            self.record_graphics_change(graphics::GraphicsGridChange::Geometry {
                cols: num_cols, rows: num_lines, cells: self.cell_pixels,
            });
        }
        if old_cols == num_cols && old_lines == num_lines {
            if old_pixels != self.cell_pixels || old_area != self.area_pixels {
                self.report_geometry();
            }
            debug!("Term::resize dimensions unchanged");
            return;
        }
        debug!("New num_cols is {num_cols} and num_lines is {num_lines}");
        let status = self.dec.status;
        let writing_status = self.dec.writing_status;
        let status_cells = if status == 2 && num_lines >= 2 {
            let y=self.bottommost_line();
            Some(self.grid[y].cells_mut(0..old_cols.min(num_cols)).to_vec())
        } else { None };
        self.address_status(false);
        let status_cursor = self.dec.status_cursor.take();
        if status != 0 { self.status_display(0); }
        self.resize_pages(num_lines, num_cols);
        self.resize_generation = self.resize_generation.wrapping_add(1);

        // Move vi mode cursor with the content.
        let grow_below = self.config.conpty && num_lines > old_lines;
        let mut delta = if grow_below { 0 } else { num_lines as i32 - old_lines as i32 };
        let min_delta = cmp::min(0, num_lines as i32 - self.grid.cursor.point.line.0 - 1);
        delta = cmp::min(cmp::max(delta, min_delta), self.history_size() as i32);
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
        // ConPTY applications can redraw at the old absolute row without first
        // repainting the screen. Keep that row stable even when the primary
        // screen is hidden behind an alternate screen during the resize.
        if grow_below {
            let primary = if is_alt { &mut self.inactive_grid } else { &mut self.grid };
            primary.grow_lines_below(num_lines);
        }
        self.grid.resize(!is_alt, num_lines, num_cols);
        self.inactive_grid.resize(is_alt, num_lines, num_cols);
        if let (Some(events), Some(old)) = (&self.graphics_events, old_graphics) {
            for (screen, points) in old {
                if points.is_empty() && !events.has_placeholders() { continue; }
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
        self.horizontal = 0..self.columns();

        // Resize damage information.
        self.damage.resize(num_cols, num_lines);
        if self.sized_used {
            self.repair_sizing();
        }
        self.refresh_line_modes();
        if status != 0 {
            self.status_display(status);
            if let Some(mut cells)=status_cells {
                let y=self.bottommost_line();
                if let Some(cell)=cells.last_mut() && cell.flags.contains(Flags::WIDE_CHAR) {
                    *cell=Cell::default();
                }
                self.grid[y].cells_mut(0..cells.len()).clone_from_slice(&cells);
                self.dec.status_cursor=status_cursor;
            }
            self.address_status(writing_status);
        }
        self.report_geometry();
    }

    /// Active terminal modes.
    #[inline]
    pub fn set_legacy_keys(&mut self, keys:crate::attributes::LegacyKeys) {
        self.legacy_keys=keys;
    }

    pub fn set_terminal_name(&mut self, name:Option<&str>) {
        self.terminal_name=name.map(str::trim).filter(|s| !s.is_empty() && s.len()<=128
            && s.bytes().all(|b| b.is_ascii_alphanumeric()||b"+._-".contains(&b))).map(Into::into);
    }

    pub fn mode(&self) -> &TermMode {
        &self.mode
    }

    /// Swap primary and alternate screen buffer.
    pub fn swap_alt(&mut self) where T: EventListener {
        self.switch_screen(NamedPrivateMode::SwapScreenAndSetRestoreCursor);
    }

    fn save_cursor_modes(&mut self) {
        let index = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        self.saved_modes[index] = Some((self.active_charset, self.dec.gr, self.mode));
    }

    fn restore_cursor_modes(&mut self) {
        let index = usize::from(self.mode.contains(TermMode::ALT_SCREEN));
        let (gl, gr, modes) = self.saved_modes[index]
            .unwrap_or((CharsetIndex::G0, None, TermMode::LINE_WRAP));
        self.active_charset = gl;
        self.dec.gr = gr;
        self.dec.shift = None;
        let mask = TermMode::ORIGIN | TermMode::LINE_WRAP;
        self.mode = (self.mode & !mask) | (modes & mask);
        // Margins may have changed while the cursor was saved, including
        // during an alternate-screen session.
        if self.mode.contains(TermMode::ORIGIN) {
            let point = &mut self.grid.cursor.point;
            point.line = point.line.clamp(self.scroll_region.start, self.scroll_region.end - 1);
            point.column.0 = point.column.0.clamp(self.horizontal.start, self.horizontal.end - 1);
        }
    }

    fn switch_screen(&mut self, request: NamedPrivateMode) where T: EventListener {
        self.flush_pending_grapheme_prepend();
        self.address_status(false);
        mem::swap(&mut self.dec.pages, &mut self.dec.inactive);
        self.clear_grapheme_state();
        self.history_switches = self.history_switches.wrapping_add(1);
        let alternate = !self.mode.contains(TermMode::ALT_SCREEN);
        let save = request == NamedPrivateMode::SwapScreenAndSetRestoreCursor;
        let clear_alternate = if alternate { save } else { request == NamedPrivateMode::AlternateScreenClear };
        // 47 and 1047 switch buffers without saving/restoring the cursor.
        if alternate || !save {
            self.inactive_grid.cursor = self.grid.cursor.clone();
        }
        if alternate && save {
            self.save_cursor_modes();
            self.grid.saved_cursor = self.grid.cursor.clone();
        }
        if clear_alternate {
            let alt = if alternate { &mut self.inactive_grid } else { &mut self.grid };
            alt.reset_region(..);
        }

        mem::swap(&mut self.keyboard_mode_stack, &mut self.inactive_keyboard_mode_stack);
        self.refresh_keyboard_mode();

        mem::swap(&mut self.grid, &mut self.inactive_grid);
        self.refresh_line_modes();
        self.mode ^= TermMode::ALT_SCREEN;
        if !alternate && save {
            self.restore_cursor_modes();
        }
        self.record_graphics_change(graphics::GraphicsGridChange::Screen { alternate, clear_alternate });
        self.selection = None;
        self.mark_fully_damaged();
    }

    /// Scroll screen down.
    ///
    /// Text moves down; clear at bottom
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_down_relative(&mut self, origin: Line, mut lines: usize) where T: EventListener {
        if self.has_sizing(){self.scroll_sizing(origin,lines,true);}
        self.clear_grapheme_state();
        trace!("Scrolling down relative: origin={origin}, lines={lines}");

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);
        lines = cmp::min(lines, (self.scroll_region.end - origin).0 as usize);
        if self.partial_width() {
            self.scroll_rectangle(origin, lines, true);
            return;
        }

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
        if self.dec.line_modes {self.refresh_line_modes();}
        self.record_graphics_change(graphics::GraphicsGridChange::Scroll { alternate: self.mode.contains(TermMode::ALT_SCREEN), start: origin.0, end: self.scroll_region.end.0, delta: lines as i32, topmost: self.grid.topmost_line().0, history: false });
        self.mark_fully_damaged();
    }

    /// Scroll screen up
    ///
    /// Text moves up; clear at top
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_up_relative(&mut self, origin: Line, mut lines: usize) where T: EventListener {
        if self.has_sizing(){self.scroll_sizing(origin,lines,false);}
        self.clear_grapheme_state();
        trace!("Scrolling up relative: origin={origin}, lines={lines}");
        if self.partial_width() {
            self.scroll_rectangle(origin, lines, false);
            return;
        }

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);

        let region = origin..self.scroll_region.end;

        self.grid.scroll_up(&region, lines);
        if self.dec.line_modes {
            self.refresh_line_modes();
        }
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
        self.horizontal = 0..self.columns();
        self.mode.remove(TermMode::LR_MARGIN);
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

        // A rectangular scroll must not join unrelated side columns during reflow.
        if self.partial_width() {
            let left = self.left_limit();
            self.linefeed();
            self.grid.cursor.point.column = Column(left);
            self.grid.cursor.input_needs_wrap = false;
            self.damage_cursor();
            return None;
        }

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
            } else if next < self.page_lines() {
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

    fn clear_leading_spacer(&mut self, line: Line) {
        if line == self.topmost_line() { return; }
        let previous = line - 1i32;
        let last = self.last_column();
        if self.grid[previous].cell(last).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            self.grid[previous].cell_mut(last).flags.remove(Flags::LEADING_WIDE_CHAR_SPACER);
            // A cursor-only damage report would miss the other half of this wrap.
            if previous.0 >= 0 {
                self.damage.damage_line(previous.0 as usize, last.0, last.0);
            } else {
                self.mark_fully_damaged();
            }
        }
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
            } else if !wide && point.column > 0 && !flags.contains(Flags::WIDE_CHAR_SPACER)
                && self.grid[point.line].cell(point.column - 1).flags.contains(Flags::WIDE_CHAR)
            {
                self.grid[point.line].cell_mut(point.column - 1).clear_wide();
            }

            // Remove leading spacers.
            if point.column <= 1 {
                self.clear_leading_spacer(point.line);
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
    fn refresh_keyboard_mode(&mut self) {
        // The stack owns the flags. Input readers only need the existing mode word.
        let flags = self.keyboard_mode_stack.last().copied().unwrap_or_default();
        self.mode.remove(TermMode::KITTY_KEYBOARD_PROTOCOL);
        self.mode.insert(flags.into());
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
        let shape = if !vi_mode && (!term.mode().contains(TermMode::SHOW_CURSOR)
            || term.dec.pages.visible != term.dec.pages.active) {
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
    /// use oxideterm_terminal_engine_core::screen::test::mock_term;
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
