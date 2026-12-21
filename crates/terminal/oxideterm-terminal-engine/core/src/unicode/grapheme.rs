// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Forward-only Unicode grapheme clustering for DEC Mode 2027 (`CSI ? 2027 h/l`).
//!
//! Unlike provisional-wrap rollback designs, width upgrades (`1 -> 2`) and
//! downgrades (`2 -> 1`) mutate only the live grid forward in place so Sixel,
//! Kitty graphics, shell integration marks, and scrollback always observe a
//! single consistent coordinate space.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use unicode_width::UnicodeWidthStr;

use crate::index::{Column, Line};
use crate::screen::cell::CellRef;

/// Policy controlling DEC Mode 2027 grapheme width behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(rename_all = "lowercase"))]
pub enum UnicodeWidthPolicy {
    /// Always use Codepoint widths and report Mode 2027 as permanently reset (`4`).
    #[default]
    Codepoint,
    /// Start in Codepoint mode for maximum SSH/legacy compatibility and switch
    /// dynamically when applications negotiate DEC Mode 2027 (`?2027h` / `?2027l`).
    Auto,
    /// Always use grapheme widths and report Mode 2027 as permanently set (`3`).
    Grapheme,
}

/// Exact grid cell and post-write cursor position of the last printed character.
///
/// Any explicit cursor motion, erase, scroll, real resize, IRM toggle, or
/// alternate-screen swap clears this anchor so a subsequent combining or
/// Regional Indicator codepoint never merges into an unrelated prior cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GraphemeAnchor {
    pub line: Line,
    pub cell_col: Column,
    pub expected_cursor_col: Column,
    pub expected_needs_wrap: bool,
}

/// Stack-first UTF-8 buffer for evaluating grapheme boundaries without heap
/// allocation on ordinary clusters, spilling to a `String` for very long
/// sequences (up to `MAX_ZEROWIDTH_CHARS`).
enum ClusterBuf {
    Stack { bytes: [u8; 128], len: usize },
    Heap(String),
}

impl ClusterBuf {
    #[inline]
    fn new() -> Self {
        Self::Stack { bytes: [0; 128], len: 0 }
    }

    #[inline]
    fn push(&mut self, c: char) {
        match self {
            Self::Stack { bytes, len } => {
                let mut encoded = [0u8; 4];
                let slice = c.encode_utf8(&mut encoded).as_bytes();
                if *len + slice.len() <= bytes.len() {
                    bytes[*len..*len + slice.len()].copy_from_slice(slice);
                    *len += slice.len();
                    return;
                }
                let mut owned = String::with_capacity(*len + slice.len() + 32);
                // Only valid UTF-8 sequences from `char::encode_utf8` are written.
                if let Ok(existing) = std::str::from_utf8(&bytes[..*len]) {
                    owned.push_str(existing);
                }
                owned.push(c);
                *self = Self::Heap(owned);
            },
            Self::Heap(owned) => owned.push(c),
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        match self {
            Self::Stack { bytes, len } => std::str::from_utf8(&bytes[..*len]).unwrap_or(""),
            Self::Heap(owned) => owned.as_str(),
        }
    }
}

#[inline]
pub(crate) fn is_regional_indicator(c: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
}

#[inline]
pub(crate) fn is_hangul_l(c: char) -> bool {
    ('\u{1100}'..='\u{115f}').contains(&c) || ('\u{a960}'..='\u{a97c}').contains(&c)
}

/// Returns `true` ONLY for characters proven under UAX #29 to never join a
/// preceding ordinary (non-ZWJ, non-Prepend, non-Hangul-L) cell and never start
/// a non-zero-width continuation (ASCII, Latin letters, CJK Unified Ideographs,
/// non-combining Kana, and precomposed Hangul syllables).
///
/// Shared identically by scalar `may_continue_grapheme`, `input_mixed_text`,
/// and `measure_utf8_single_row` so chunking and fast paths always match scalar
/// UAX #29 segmentation.
#[inline]
pub(crate) fn is_grapheme_fast_path_safe(c: char) -> bool {
    c.is_ascii()
        || ('\u{00c0}'..='\u{024f}').contains(&c)
        || ('\u{4e00}'..='\u{9fff}').contains(&c)
        || ('\u{3041}'..='\u{3096}').contains(&c)
        || ('\u{30a1}'..='\u{30fa}').contains(&c)
        || ('\u{ac00}'..='\u{d7a3}').contains(&c)
}

/// Check boundaries only where the cheap scalar classification is inconclusive.
/// Adjacent probes reuse the boundary and Unicode category cached by the cursor.
pub(crate) struct SpanBoundaries<'a> {
    text: &'a str,
    cursor: GraphemeCursor,
}

impl<'a> SpanBoundaries<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self { text, cursor: GraphemeCursor::new(0, text.len(), true) }
    }

    /// The caller must resolve any anchor from a previous input span first.
    pub(crate) fn independent(&mut self, c: char, end: usize) -> bool {
        self.cursor.set_cursor(end - c.len_utf8());
        if self.cursor.is_boundary(self.text, 0) != Ok(true) {
            return false;
        }
        // A packet boundary is not proof that a Prepend character can be emitted.
        if end == self.text.len() {
            return !is_prepend(c);
        }
        self.cursor.set_cursor(end);
        self.cursor.is_boundary(self.text, 0) == Ok(true)
    }
}

#[inline]
pub(crate) fn cell_has_zerowidth(cell: CellRef<'_>) -> bool {
    cell.zerowidth().is_some_and(|zw| !zw.is_empty())
}

/// Returns `true` when `cell` could legally absorb a following fast-path-safe
/// non-ASCII character (Hangul L followed by LV/LVT under GB6, ZWJ under GB11,
/// or a prior cluster with attached codepoints such as ZWJ/Virama).
///
/// Does not depend on non-text `CellExtra` metadata such as OSC 8 hyperlinks.
#[inline]
pub(crate) fn cell_may_continue_with_fast_path_char(cell: CellRef<'_>) -> bool {
    cell_has_zerowidth(cell)
        || cell.c == '\u{200d}'
        || is_regional_indicator(cell.c)
        || is_hangul_l(cell.c)
}

/// Returns `true` when `c` has the UAX #29 `Prepend` property (GB9b), which
/// binds to the *following* base character rather than attaching backward.
#[inline]
pub(crate) fn is_prepend(c: char) -> bool {
    if is_grapheme_fast_path_safe(c) {
        return false;
    }
    let mut buf = ClusterBuf::new();
    buf.push(c);
    buf.push('a');
    let sample = buf.as_str();
    let mut graphemes = UnicodeSegmentation::graphemes(sample, true);
    graphemes.next().is_some_and(|first| first.len() == sample.len())
}

#[inline]
fn may_continue_grapheme(prev_cell: CellRef<'_>, next: char) -> bool {
    if next.is_ascii() {
        return false;
    }
    if cell_may_continue_with_fast_path_char(prev_cell) {
        return true;
    }
    !is_grapheme_fast_path_safe(next)
}

/// Tests whether `next` extends `prev_cell` under UAX #29 extended grapheme
/// cluster rules. When it joins, returns the cluster's target terminal column
/// width (`1` or `2`).
pub(crate) fn grapheme_continuation_width(prev_cell: CellRef<'_>, next: char) -> Option<usize> {
    if !may_continue_grapheme(prev_cell, next) {
        return None;
    }
    let mut buf = ClusterBuf::new();
    buf.push(prev_cell.c);
    if let Some(zerowidth) = prev_cell.zerowidth() {
        for &zw in zerowidth {
            buf.push(zw);
        }
    }
    buf.push(next);

    let cluster = buf.as_str();
    let mut graphemes = UnicodeSegmentation::graphemes(cluster, true);
    let first = graphemes.next()?;
    if first.len() != cluster.len() || graphemes.next().is_some() {
        return None;
    }

    Some(cluster_display_width(cluster))
}

/// Tests whether `pending + [next]` forms a single UAX #29 grapheme cluster and
/// returns its display width (`1` or `2`) if so.
pub(crate) fn pending_prepend_joins(pending: &[char], next: char) -> Option<usize> {
    let mut buf = ClusterBuf::new();
    for &p in pending {
        buf.push(p);
    }
    buf.push(next);
    let cluster = buf.as_str();
    let mut graphemes = UnicodeSegmentation::graphemes(cluster, true);
    let first = graphemes.next()?;
    if first.len() != cluster.len() || graphemes.next().is_some() {
        return None;
    }
    Some(cluster_display_width(cluster))
}

pub(crate) fn slice_display_width(chars: &[char]) -> usize {
    let mut buf = ClusterBuf::new();
    for &ch in chars {
        buf.push(ch);
    }
    cluster_display_width(buf.as_str())
}

pub(crate) fn cluster_display_width(cluster: &str) -> usize {
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return 1;
    };
    // UTS #51 emoji keycap sequence requires the exact ordered prefix `[0-9#*] + VS16 + U+20E3`.
    if matches!(first, '0'..='9' | '#' | '*') && chars.as_str().starts_with("\u{fe0f}\u{20e3}") {
        return 2;
    }
    // Regional indicator flag pairs always occupy 2 columns.
    if is_regional_indicator(first) && chars.next().is_some_and(is_regional_indicator) {
        return 2;
    }
    // Delegate Emoji_Presentation, VS15/VS16, ZWJ, CJK, Indic, and Hangul width
    // resolution to unicode-width 0.2's UAX #11 / UTS #51 tables.
    cluster.width().clamp(1, 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::VoidListener;
    use crate::grid::Dimensions;
    use crate::index::{Column, Direction, Line, Point};
    use crate::screen::cell::{Flags, MAX_ZEROWIDTH_CHARS};
    use crate::screen::{Config, Term, TermMode};
    use crate::vte::ansi::{Color, Handler, NamedColor, NamedPrivateMode, Processor};

    struct Size(usize, usize);
    impl Dimensions for Size {
        fn columns(&self) -> usize {
            self.0
        }
        fn screen_lines(&self) -> usize {
            self.1
        }
        fn total_lines(&self) -> usize {
            self.1
        }
    }

    fn feed(term: &mut Term<VoidListener>, bytes: &[u8]) {
        let mut parser: Processor = Processor::new();
        parser.advance(term, bytes);
    }

    #[test]
    fn default_policy_stays_codepoint_and_auto_toggles_on_mode_2027() {
        let mut default_term = Term::new(Config::default(), &Size(20, 4), VoidListener);
        assert!(!default_term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        // Default Codepoint policy ignores Mode 2027 enable requests.
        feed(&mut default_term, b"\x1b[?2027h");
        assert!(!default_term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        feed(&mut default_term, "❤\u{fe0f}A".as_bytes());
        assert_eq!(default_term.grid()[Line(0)].cell(Column(0)).c, '❤');
        assert!(!default_term.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(default_term.grid()[Line(0)].cell(Column(1)).c, 'A');

        // Auto policy starts in Codepoint mode and toggles dynamically on `?2027h` / `?2027l`.
        let auto_config = Config {
            unicode_width_policy: UnicodeWidthPolicy::Auto,
            ..Config::default()
        };
        let mut term = Term::new(auto_config, &Size(20, 4), VoidListener);
        assert!(!term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        feed(&mut term, "❤\u{fe0f}A".as_bytes());
        assert!(!term.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(0)].cell(Column(1)).c, 'A');

        feed(&mut term, b"\x1b[?2027h\r\n");
        assert!(term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        feed(&mut term, "❤\u{fe0f}A".as_bytes());
        assert_eq!(term.grid()[Line(1)].cell(Column(0)).c, '❤');
        assert!(term.grid()[Line(1)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert!(term.grid()[Line(1)].cell(Column(1)).flags.contains(Flags::WIDE_CHAR_SPACER));
        assert_eq!(term.grid()[Line(1)].cell(Column(2)).c, 'A');

        feed(&mut term, b"\x1b[?2027l");
        assert!(!term.mode().contains(TermMode::GRAPHEME_CLUSTER));
    }

    #[test]
    fn grapheme_mode_handles_zwj_flags_keycaps_vs15_indic_gb9a_hangul_prepend_and_overflow() {
        let config = Config {
            unicode_width_policy: UnicodeWidthPolicy::Grapheme,
            ..Config::default()
        };
        let mut term = Term::new(config.clone(), &Size(32, 7), VoidListener);
        assert!(term.mode().contains(TermMode::GRAPHEME_CLUSTER));

        // ZWJ family emoji (7 codepoints), Regional Indicator flag + 3rd RI starting a new cluster.
        feed(&mut term, "👨\u{200d}👩\u{200d}👧\u{200d}👦🇺🇸🇺X".as_bytes());
        assert_eq!(term.grid()[Line(0)].cell(Column(0)).c, '👨');
        assert!(term.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(0)].cell(Column(2)).c, '🇺');
        assert!(term.grid()[Line(0)].cell(Column(2)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(0)].cell(Column(2)).zerowidth(), Some(&['🇸'][..]));
        assert_eq!(term.grid()[Line(0)].cell(Column(4)).c, '🇺');
        assert!(!term.grid()[Line(0)].cell(Column(4)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(0)].cell(Column(5)).c, 'X');

        // Non-emoji text and out-of-order keycap (`1 + U+20E3 + VS16`) must not widen.
        feed(&mut term, b"\r\n");
        feed(&mut term, "界\u{fe0e}α\u{200d}β\u{1f700}\u{fe0f}1\u{20e3}\u{fe0f}Q".as_bytes());
        assert!(term.grid()[Line(1)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(1)].cell(Column(2)).c, 'α');
        assert!(!term.grid()[Line(1)].cell(Column(2)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(1)].cell(Column(3)).c, 'β');
        assert_eq!(term.grid()[Line(1)].cell(Column(4)).c, '\u{1f700}');
        assert!(!term.grid()[Line(1)].cell(Column(4)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(1)].cell(Column(5)).c, '1');
        assert!(!term.grid()[Line(1)].cell(Column(5)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(1)].cell(Column(6)).c, 'Q');

        // Emoji + VS15 narrows cleanly without inheriting later SGR background or OSC 8 hyperlink.
        feed(&mut term, b"\r\n");
        feed(&mut term, "♈".as_bytes());
        feed(&mut term, b"\x1b[41m\x1b]8;;https://example.com\x1b\\");
        feed(&mut term, "\u{fe0e}".as_bytes());
        assert!(!term.grid()[Line(2)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        let freed = term.grid()[Line(2)].cell(Column(1));
        assert_eq!(freed.c, ' ');
        assert_eq!(freed.bg, Color::Named(NamedColor::Background));
        assert!(freed.hyperlink().is_none());
        feed(&mut term, b"\x1b]8;;\x1b\\\x1b[0m");

        // GB9a SpacingMark (`का`), GB9c (`क्ष`), GB6 (`ᄀ가`), and GB9b Prepend (`A\u{0605}B`,
        // positive-width `\u{0600}C`, `\u{0605}\u{0301}D`, and DEC charset `ESC ( 0` `\u{0605}q`).
        feed(&mut term, b"\r\n");
        feed(
            &mut term,
            "👋🏽1\u{fe0f}\u{20e3}\u{0915}\u{093e}\u{0915}\u{094d}\u{0937}\u{1100}\u{ac00}A\u{0605}B\u{0600}C\u{0605}\u{0301}D".as_bytes(),
        );
        assert!(term.grid()[Line(3)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert!(term.grid()[Line(3)].cell(Column(2)).flags.contains(Flags::WIDE_CHAR));
        // `का` (0915 + 093E GB9a SpacingMark) stays in one cell regardless of chunking/links.
        assert_eq!(term.grid()[Line(3)].cell(Column(4)).c, '\u{0915}');
        assert_eq!(term.grid()[Line(3)].cell(Column(4)).zerowidth(), Some(&['\u{093e}'][..]));
        // `क्ष` (0915 + 094D + 0937) and `ᄀ가` (1100 + AC00).
        let next_col = if term.grid()[Line(3)].cell(Column(4)).flags.contains(Flags::WIDE_CHAR) {
            6
        } else {
            5
        };
        assert_eq!(term.grid()[Line(3)].cell(Column(next_col)).c, '\u{0915}');
        assert_eq!(
            term.grid()[Line(3)].cell(Column(next_col)).zerowidth(),
            Some(&['\u{094d}', '\u{0937}'][..])
        );
        let hangul_col = next_col + 2;
        assert_eq!(term.grid()[Line(3)].cell(Column(hangul_col)).c, '\u{1100}');
        assert_eq!(
            term.grid()[Line(3)].cell(Column(hangul_col)).zerowidth(),
            Some(&['\u{ac00}'][..])
        );
        let a_col = hangul_col + 2;
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col)).c, 'A');
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col)).zerowidth(), None);
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col + 1)).c, '\u{0605}');
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col + 1)).zerowidth(), Some(&['B'][..]));
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col + 2)).c, '\u{0600}');
        assert_eq!(term.grid()[Line(3)].cell(Column(a_col + 2)).zerowidth(), Some(&['C'][..]));
        let after_0600 = a_col
            + 2
            + if term.grid()[Line(3)].cell(Column(a_col + 2)).flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
        assert_eq!(term.grid()[Line(3)].cell(Column(after_0600)).c, '\u{0605}');
        assert_eq!(
            term.grid()[Line(3)].cell(Column(after_0600)).zerowidth(),
            Some(&['\u{0301}'][..])
        );
        assert_eq!(term.grid()[Line(3)].cell(Column(after_0600 + 1)).c, 'D');

        // DEC Special Graphics maps `q` -> `─` even after a Prepend character.
        feed(&mut term, "\r\n\x1b(0\u{0605}q\x1b(B".as_bytes());
        assert_eq!(term.grid()[Line(4)].cell(Column(0)).c, '\u{0605}');
        assert_eq!(term.grid()[Line(4)].cell(Column(0)).zerowidth(), Some(&['─'][..]));

        // Long cluster (> 128 bytes) spills cleanly, and hitting MAX_ZEROWIDTH_CHARS (256)
        // never silently drops a following visible emoji.
        let mut overflow_term = Term::new(config, &Size(10, 2), VoidListener);
        let mut full = String::from("👩");
        for _ in 0..(MAX_ZEROWIDTH_CHARS - 1) {
            full.push('\u{0301}');
        }
        full.push('\u{200d}');
        full.push('👩');
        feed(&mut overflow_term, full.as_bytes());
        assert_eq!(overflow_term.grid()[Line(0)].cell(Column(0)).c, '👩');
        assert_eq!(overflow_term.grid()[Line(0)].cell(Column(2)).c, '👩');
    }

    #[test]
    fn grapheme_mode_handles_wrap_scroll_regions_insert_mode_resize_and_one_column_grids() {
        let config = Config {
            unicode_width_policy: UnicodeWidthPolicy::Grapheme,
            ..Config::default()
        };
        let mut term = Term::new(config.clone(), &Size(4, 3), VoidListener);

        // Pre-populate row 1 col 0 with a wide char, then wrap `abc❤️Z` from row 0.
        feed(&mut term, "\x1b[2;1H界\x1b[1;1Habc❤\u{fe0f}Z".as_bytes());
        assert!(
            term.grid()[Line(0)]
                .cell(Column(3))
                .flags
                .contains(Flags::LEADING_WIDE_CHAR_SPACER)
        );
        assert_eq!(term.grid()[Line(1)].cell(Column(0)).c, '❤');
        assert!(term.grid()[Line(1)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(1)].cell(Column(2)).c, 'Z');

        // Bottom of scroll region wraps & scrolls while keeping the same line index;
        // narrowing `♈\u{fe0e}` keeps LEADING_WIDE_CHAR_SPACER for copy but does not bridge `expand_wide`.
        feed(&mut term, "\x1b[3;1Habc♈\u{fe0e}Z".as_bytes());
        assert_eq!(term.grid()[Line(2)].cell(Column(0)).c, '♈');
        assert!(!term.grid()[Line(2)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(term.grid()[Line(2)].cell(Column(1)).c, 'Z');
        assert_eq!(
            term.expand_wide(Point::new(Line(1), Column(3)), Direction::Right),
            Point::new(Line(1), Column(3))
        );

        // Out-of-scroll-region bottom row wrap and 1-row non-top scroll region (`CSI 3;4 r`
        // clamped to 3 rows) must NOT mark the unrelated row above as a spacer.
        let mut region_term = Term::new(config.clone(), &Size(4, 3), VoidListener);
        feed(&mut region_term, b"\x1b[2;1HABCD\x1b[1;2r\x1b[3;4H");
        feed(&mut region_term, "❤\u{fe0f}".as_bytes());
        assert_eq!(region_term.grid()[Line(1)].cell(Column(3)).c, 'D');
        assert!(
            !region_term.grid()[Line(1)]
                .cell(Column(3))
                .flags
                .contains(Flags::LEADING_WIDE_CHAR_SPACER)
        );
        let mut one_row_region = Term::new(config.clone(), &Size(4, 3), VoidListener);
        feed(&mut one_row_region, b"\x1b[2;1HABCD\x1b[3;4r\x1b[3;4H");
        feed(&mut one_row_region, "❤\u{fe0f}".as_bytes());
        assert_eq!(one_row_region.grid()[Line(1)].cell(Column(3)).c, 'D');
        assert!(
            !one_row_region.grid()[Line(1)]
                .cell(Column(3))
                .flags
                .contains(Flags::LEADING_WIDE_CHAR_SPACER)
        );

        // Native wide-char wrap overwriting the right spacer of an existing wide char in default
        // Codepoint mode must repair the left half of `界` rather than leaving a broken wide cell.
        let mut overwrite_wide = Term::new(Config::default(), &Size(4, 2), VoidListener);
        feed(&mut overwrite_wide, "ab界\x1b[1;4H好".as_bytes());
        assert_eq!(overwrite_wide.grid()[Line(0)].cell(Column(2)).c, ' ');
        assert!(!overwrite_wide.grid()[Line(0)].cell(Column(2)).flags.contains(Flags::WIDE_CHAR));
        assert!(
            overwrite_wide.grid()[Line(0)]
                .cell(Column(3))
                .flags
                .contains(Flags::LEADING_WIDE_CHAR_SPACER)
        );
        assert_eq!(overwrite_wide.grid()[Line(1)].cell(Column(0)).c, '好');

        // Positive-width Prepend (`U+0600`) must flush before Mode 2027 disable rather than disappearing.
        let mut auto_term = Term::new(
            Config {
                unicode_width_policy: UnicodeWidthPolicy::Auto,
                ..Config::default()
            },
            &Size(10, 2),
            VoidListener,
        );
        feed(&mut auto_term, "\x1b[?2027h\u{0600}\x1b[?2027lX".as_bytes());
        assert_eq!(auto_term.grid()[Line(0)].cell(Column(0)).c, '\u{0600}');
        assert_eq!(auto_term.grid()[Line(0)].cell(Column(1)).c, 'X');

        // Same-size resize must not break an active grapheme cluster.
        let mut resize_term = Term::new(config.clone(), &Size(10, 2), VoidListener);
        feed(&mut resize_term, "❤".as_bytes());
        resize_term.resize(Size(10, 2));
        feed(&mut resize_term, "\u{fe0f}A".as_bytes());
        assert!(resize_term.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(resize_term.grid()[Line(0)].cell(Column(2)).c, 'A');

        // INSERT mode (CSI 4 h): 1 -> 2 over trailing wide char (`ABC界`) must not wipe `❤️`,
        // and 2 -> 1 narrowing must restore both single (`ABCDEF`) and wide (`ABC界X`) tails.
        let mut insert_term = Term::new(config.clone(), &Size(6, 2), VoidListener);
        feed(&mut insert_term, "ABC界\x1b[1;1H\x1b[4h".as_bytes());
        feed(&mut insert_term, "❤\u{fe0f}".as_bytes());
        assert_eq!(insert_term.grid()[Line(0)].cell(Column(0)).c, '❤');
        assert!(insert_term.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(insert_term.grid()[Line(0)].cell(Column(2)).c, 'A');
        assert_eq!(insert_term.grid()[Line(0)].cell(Column(4)).c, 'C');

        let mut narrow_insert = Term::new(config.clone(), &Size(6, 2), VoidListener);
        feed(&mut narrow_insert, b"ABCDEF\x1b[1;1H\x1b[4h");
        feed(&mut narrow_insert, "♈\u{fe0e}".as_bytes());
        assert_eq!(narrow_insert.grid()[Line(0)].cell(Column(0)).c, '♈');
        assert!(!narrow_insert.grid()[Line(0)].cell(Column(0)).flags.contains(Flags::WIDE_CHAR));
        assert_eq!(narrow_insert.grid()[Line(0)].cell(Column(1)).c, 'A');
        assert_eq!(narrow_insert.grid()[Line(0)].cell(Column(5)).c, 'E');

        let mut narrow_wide_insert = Term::new(config.clone(), &Size(6, 2), VoidListener);
        feed(&mut narrow_wide_insert, "ABC界X\x1b[1;1H\x1b[4h".as_bytes());
        feed(&mut narrow_wide_insert, "♈\u{fe0e}".as_bytes());
        assert_eq!(narrow_wide_insert.grid()[Line(0)].cell(Column(0)).c, '♈');
        assert_eq!(narrow_wide_insert.grid()[Line(0)].cell(Column(3)).c, 'C');
        assert_eq!(narrow_wide_insert.grid()[Line(0)].cell(Column(4)).c, '界');
        assert!(narrow_wide_insert.grid()[Line(0)].cell(Column(4)).flags.contains(Flags::WIDE_CHAR));
        assert!(
            narrow_wide_insert.grid()[Line(0)]
                .cell(Column(5))
                .flags
                .contains(Flags::WIDE_CHAR_SPACER)
        );

        // 1-column terminal must never panic when expanding a grapheme cluster.
        let mut tiny = Term::new(config, &Size(1, 2), VoidListener);
        feed(&mut tiny, "❤\u{fe0f}A".as_bytes());
        assert_eq!(tiny.grid()[Line(1)].cell(Column(0)).c, 'A');
    }

    #[test]
    fn policy_enforces_permanent_decrqm_states_for_codepoint_and_grapheme() {
        let responses = std::cell::RefCell::new(Vec::<String>::new());
        struct Collector<'a>(&'a std::cell::RefCell<Vec<String>>);
        impl crate::event::EventListener for Collector<'_> {
            fn send_event(&self, event: crate::event::Event) {
                if let crate::event::Event::PtyWrite(text) = event {
                    self.0.borrow_mut().push(text);
                }
            }
        }
        let config = Config {
            unicode_width_policy: UnicodeWidthPolicy::Codepoint,
            ..Config::default()
        };
        let mut term = Term::new(config, &Size(10, 2), Collector(&responses));
        term.set_private_mode(NamedPrivateMode::GraphemeCluster.into());
        assert!(!term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        term.report_private_mode(NamedPrivateMode::GraphemeCluster.into());

        term.set_unicode_width_policy(UnicodeWidthPolicy::Grapheme);
        term.unset_private_mode(NamedPrivateMode::GraphemeCluster.into());
        assert!(term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        term.report_private_mode(NamedPrivateMode::GraphemeCluster.into());

        term.set_unicode_width_policy(UnicodeWidthPolicy::Auto);
        term.report_private_mode(NamedPrivateMode::GraphemeCluster.into());
        term.set_private_mode(NamedPrivateMode::GraphemeCluster.into());
        assert!(term.mode().contains(TermMode::GRAPHEME_CLUSTER));
        term.report_private_mode(NamedPrivateMode::GraphemeCluster.into());
        assert_eq!(
            responses.borrow().as_slice(),
            ["\x1b[?2027;4$y", "\x1b[?2027;3$y", "\x1b[?2027;2$y", "\x1b[?2027;1$y"]
        );
    }
}
