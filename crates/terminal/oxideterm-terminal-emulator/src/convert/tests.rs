use oxideterm_terminal_engine::TerminalParser;
use oxideterm_terminal_engine::{event::VoidListener, index::Column};

use super::*;
use crate::TerminalColor;
use oxideterm_terminal_engine::screen::Config;

#[test]
fn snapshot_keeps_wrap_on_a_wide_spacer_before_the_default_tail() {
    let size = TerminalSize {
        cols: 8,
        rows: 1,
        cell_width: 8,
        cell_height: 16,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, "界".as_bytes());
    term.grid_mut()[Line(0)]
        .cell_mut(Column(1))
        .flags
        .insert(Flags::WRAPLINE);
    let row = snapshot_row_from_term(&term, size, &TerminalPalette::default(), 0, 0, &mut None);
    assert!(row.wrapped);
    assert!(row.cells[0].wide);
    assert!(!row.cells[1].style_origin.leading_wide_spacer());
    assert_eq!(row.text(), "界       ");

    // A wide glyph that wraps at column 3 records LEADING_WIDE_CHAR_SPACER on the snapshot cell.
    let wrap_size = TerminalSize {
        cols: 4,
        rows: 2,
        cell_width: 8,
        cell_height: 16,
    };
    let mut wrap_term = Term::new(Config::default(), &wrap_size, VoidListener);
    parser.advance(&mut wrap_term, "abc界".as_bytes());
    let wrapped_row = snapshot_row_from_term(
        &wrap_term,
        wrap_size,
        &TerminalPalette::default(),
        0,
        0,
        &mut None,
    );
    assert!(wrapped_row.wrapped);
    assert!(wrapped_row.cells[3].style_origin.leading_wide_spacer());
    assert!(!wrapped_row.cells[2].style_origin.leading_wide_spacer());

    let graphics = TerminalGraphicsState::default();
    let palette = TerminalPalette::default();
    let before = snapshot_from_term(&wrap_term, wrap_size, &graphics, &palette);
    // Establish the previous cursor on the second row; the first row cannot
    // rely on cursor damage to invalidate its old leading spacer.
    let before =
        incremental_snapshot_from_term(&mut wrap_term, wrap_size, &graphics, &palette, &before);
    parser.advance(&mut wrap_term, b"\rxy");
    let after =
        incremental_snapshot_from_term(&mut wrap_term, wrap_size, &graphics, &palette, &before);
    assert!(!after.lines[0].cells[3].style_origin.leading_wide_spacer());
    assert_snapshot_content_eq(
        &after,
        &snapshot_from_term(&wrap_term, wrap_size, &graphics, &palette),
    );

    // Expanding `❤` over a selected `B` turns column 1 into a wide spacer and must clear selection.
    let mut grapheme_config = Config::default();
    grapheme_config.unicode_width_policy = crate::UnicodeWidthPolicy::Grapheme;
    let mut grapheme_term = Term::new(grapheme_config, &wrap_size, VoidListener);
    parser.advance(&mut grapheme_term, "❤B\x1b[1;2H".as_bytes());
    let before = snapshot_from_term(&grapheme_term, wrap_size, &graphics, &palette);
    crate::selection::set_term_selection(
        &mut grapheme_term,
        Some(crate::TerminalSelectionRange {
            start_line: 0,
            start_col: 1,
            end_line: 0,
            end_col: 1,
            is_block: false,
        }),
    );
    // Re-establish anchor at column 0 (`❤`) with `B` still at column 1, then send VS16.
    parser.advance(&mut grapheme_term, "\x1b[1;1H❤".as_bytes());
    grapheme_term.reset_damage();
    parser.advance(&mut grapheme_term, "\u{fe0f}".as_bytes());
    let _after =
        incremental_snapshot_from_term(&mut grapheme_term, wrap_size, &graphics, &palette, &before);
    assert!(
        grapheme_term.selection.is_none(),
        "selection covering a character overwritten by a wide spacer must be cleared"
    );
}

#[test]
fn predecessor_wrap_changes_invalidate_an_unchanged_logical_line() {
    let size = TerminalSize {
        cols: 10,
        rows: 4,
        cell_width: 8,
        cell_height: 16,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"prefix\r\n'abcdefghijklmno'\r\nend");
    let graphics = TerminalGraphicsState::default();
    let palette = TerminalPalette::default();
    let before = snapshot_from_term(&term, size, &graphics, &palette);
    assert_eq!(
        before.logical_context[0].text.trim_end(),
        "'abcdefghijklmno'"
    );
    term.grid_mut()[Line(0)]
        .cell_mut(Column(9))
        .flags
        .insert(Flags::WRAPLINE);
    let after = snapshot_from_term_with_display_offset(
        &term,
        size,
        &graphics,
        &palette,
        0,
        4,
        Some(&before),
    );
    assert_eq!(
        after.logical_context[0].text.trim_end(),
        "prefix    'abcdefghijklmno'"
    );
    assert!(!Arc::ptr_eq(
        &before.logical_context[0].text,
        &after.logical_context[0].text
    ));
    assert_eq!(
        before.logical_context[0].text.member(0).revision,
        after.logical_context[0].text.member(1).revision
    );
}

#[test]
fn incremental_snapshot_keeps_wrapped_history_and_repairs_local_wide_edits() {
    let size = TerminalSize {
        cols: 32,
        rows: 3,
        cell_width: 8,
        cell_height: 16,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut parser = TerminalParser::new();
    let graphics = TerminalGraphicsState::default();
    let palette = TerminalPalette::default();
    let mut prefix = "a".repeat(32 * 80);
    prefix.replace_range(32 * 64 - 3..32 * 64 + 5, "https://");
    parser.advance(&mut term, prefix.as_bytes());
    let before = snapshot_consuming_damage(&mut term, size, &graphics, &palette);
    parser.advance(&mut term, "xyz界last".as_bytes());
    let appended = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &before);
    assert!(appended.logical_context[0].text.may_have_url());
    assert!(std::ptr::eq(
        before.logical_context[0].text.member(0),
        appended.logical_context[0].text.member(0),
    ));
    assert_eq!(
        appended.logical_context[0].text.trim_end(),
        format!("{prefix}xyz界last")
    );
    parser.advance(&mut term, b"\x1b[3;5H");
    let moved = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &appended);
    // CUP addresses the spacer, but the visible cursor covers the wide glyph.
    assert_eq!(term.grid().cursor.point.column, Column(4));
    assert_eq!((moved.cursor_row, moved.cursor_col), (2, 3));
    assert_eq!(appended.lines.as_ptr(), moved.lines.as_ptr());
    parser.advance(&mut term, b"!");
    let edited = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &moved);
    assert_eq!(edited.lines[2].cells[3].ch, ' ');
    assert_eq!(edited.lines[2].cells[4].ch, '!');
    assert_eq!(appended.lines[2].cells[3].ch, '界');
    assert_snapshot_content_eq(
        &edited,
        &snapshot_from_term(&term, size, &graphics, &palette),
    );
    term.grid_mut()[Line(-2)].cell_mut(Column(0)).c = 'X';
    parser.advance(&mut term, b"?");
    let changed = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &edited);
    assert_eq!(changed.logical_context[0].text.as_bytes()[32 * 76], b'X');

    // The live pane can retire an unshared row, but a concurrent reader
    // must retain the old glyphs. Cross a signature block boundary.
    let mut current = changed;
    let cells = current.lines[2].cells.as_ptr();
    parser.advance(&mut term, b"\x1b[3;16HAB");
    let mut next = render_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &palette,
        SnapshotSource::Retiring(&mut current),
    );
    assert_eq!(next.lines[2].cells.as_ptr(), cells);
    assert_eq!(next.lines[2].cells[15].ch, 'A');
    assert_snapshot_content_eq(&next, &snapshot_from_term(&term, size, &graphics, &palette));
    let reader = next.clone();
    parser.advance(&mut term, b"\x1b[3;16HCD");
    let after = render_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &palette,
        SnapshotSource::Retiring(&mut next),
    );
    assert_eq!(reader.lines[2].cells[15].ch, 'A');
    assert_eq!(after.lines[2].cells[15].ch, 'C');
    assert_snapshot_content_eq(
        &after,
        &snapshot_from_term(&term, size, &graphics, &palette),
    );
}

fn assert_snapshot_content_eq(actual: &TerminalSnapshot, expected: &TerminalSnapshot) {
    assert_eq!(actual.cols, expected.cols);
    assert_eq!(actual.rows, expected.rows);
    assert_eq!(actual.cursor_col, expected.cursor_col);
    assert_eq!(actual.cursor_row, expected.cursor_row);
    assert_eq!(actual.cursor_shape, expected.cursor_shape);
    assert_eq!(actual.display_offset, expected.display_offset);
    assert_eq!(actual.scrollback_lines, expected.scrollback_lines);
    assert_eq!(actual.lines.len(), expected.lines.len());
    for (actual, expected) in actual.lines.iter().zip(&expected.lines) {
        assert_eq!(actual.source_id, expected.source_id);
        assert_eq!(actual.absolute_line, expected.absolute_line);
        assert_eq!(actual.cells, expected.cells);
        assert_eq!(actual.wrapped, expected.wrapped);
        assert_eq!(actual.active_input, expected.active_input);
        assert_eq!(actual.signature, expected.signature);
    }
    assert_eq!(actual.images, expected.images);
}

#[test]
fn snapshot_preserves_powerline_default_background_through_reverse_video() {
    let size = TerminalSize {
        cols: 4,
        rows: 1,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut parser = TerminalParser::new();
    // Oh My Posh's transparent foreground uses SGR 49 followed by SGR 7.
    // The second cell explicitly requests the same RGB and must remain opaque.
    parser.advance(
        &mut term,
        "\x1b[0m\x1b[36;49m\x1b[7m\u{e0b0}\x1b[0m\x1b[36;48;2;13;15;18m\x1b[7m\u{e0b0}\x1b[27m"
            .as_bytes(),
    );
    let snapshot = snapshot_from_term(
        &term,
        size,
        &TerminalGraphicsState::default(),
        &TerminalPalette::default(),
    );
    let cells = &snapshot.lines[0].cells;
    for cell in &cells[..2] {
        assert_eq!(
            (cell.ch, cell.fg, cell.bg),
            (
                '\u{e0b0}',
                TerminalColor::rgb(13, 15, 18),
                TerminalColor::rgb(0x56, 0xc7, 0xda),
            )
        );
    }
    assert!(cells[0].style_origin.foreground_is_default_background());
    assert!(!cells[1].style_origin.foreground_is_default_background());
    assert!(!cells[2].style_origin.foreground_is_default_background());
}

#[test]
fn stamped_snapshot_consumes_scroll_damage_for_next_incremental_render() {
    // The plugin local-display stamp path takes a full snapshot after the
    // grid scrolled and clears term damage under the same lock. The next
    // render pass must treat the stamped snapshot as an exact baseline: an
    // incremental rebuild without new output has to reproduce it instead of
    // applying the stale scroll a second time, which duplicated the freshly
    // rendered bottom rows on screen.
    let size = TerminalSize {
        cols: 12,
        rows: 6,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    // A fresh term starts fully damaged; production has render cycles
    // before the feed, so consume the initial damage to reach the same
    // incremental ScrollUp state the bug needs.
    term.reset_damage();
    let mut parser = TerminalParser::new();
    // Fill the screen with the cursor walking down every row, then reset
    // damage like a production render cycle would. Text writes do not
    // damage their row; only cursor motion does, so this keeps the later
    // burst's damage limited to the bottom row.
    for index in 0..5 {
        parser.advance(&mut term, format!("row-{index}\r\n").as_bytes());
    }
    term.reset_damage();
    // The burst scrolls three lines in while the cursor never leaves the
    // bottom row, so the pending damage carries a scroll with a narrow
    // dirty set — exactly the state the stamp path must consume.
    for index in 5..8 {
        parser.advance(&mut term, format!("row-{index}\r\n").as_bytes());
    }
    let graphics = TerminalGraphicsState::default();
    let palette = TerminalPalette::default();
    let stamped = snapshot_consuming_damage(&mut term, size, &graphics, &palette);
    // Independent content expectations: the burst scrolled three rows into
    // scrollback, leaving the fill lines shifted up and the burst rows at
    // the bottom below the still-empty cursor line.
    let rendered: Vec<String> = stamped
        .lines
        .iter()
        .map(|line| line.text().trim_end().to_owned())
        .collect();
    assert_eq!(
        rendered,
        vec!["row-3", "row-4", "row-5", "row-6", "row-7", ""]
    );
    let rebuilt = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &stamped);
    assert_snapshot_content_eq(&rebuilt, &stamped);
    assert!(Arc::ptr_eq(
        &rebuilt.lines[0].cells,
        &stamped.lines[0].cells
    ));

    // A reader can see the scroll before it is acknowledged. Even if that
    // newer frame is supplied as the baseline, never shift its rows twice.
    for (line, extra) in [(8, false), (9, true)] {
        parser.advance(&mut term, format!("row-{line}\r\n").as_bytes());
        let mut observed = snapshot_from_term(&term, size, &graphics, &palette);
        for (index, row) in observed.lines.iter_mut().enumerate() {
            row.line_id = index as u64 + 1;
        }
        if extra {
            parser.advance(&mut term, b"row-10\r\n");
        }
        let frame = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &observed);
        let full = snapshot_from_term(&term, size, &graphics, &palette);
        assert_snapshot_content_eq(&frame, &full);
        for row in &frame.lines {
            if row.line_id != 0 {
                assert_eq!(
                    row.source_id,
                    observed.lines[row.line_id as usize - 1].source_id
                );
            }
        }
    }
}

#[test]
fn snapshot_style_runs_preserve_contrast_attributes_and_link_boundaries() {
    let size = TerminalSize {
        cols: 100,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, "\x1b[37;107mab─cd\x1b[2mef\x1b[7mgh\x1b[0mij\x1b[38;2;1;2;3mkl\x1b[38;5;196mmn\x1b[0m\r\n\x1b]8;;https://one.example\x1b\\ABe\u{301}C\x1b]8;;\x1b\\D\x1b]8;;https://two.example\x1b\\EF\x1b]8;;\x1b\\".as_bytes());
    let snapshot = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    for (source, actual) in term.grid()[Line(0)]
        .iter()
        .take(16)
        .zip(snapshot.lines[0].cells.iter())
    {
        let attrs = attrs_from_flags(source.flags);
        assert_eq!(
            (actual.fg, actual.bg),
            style_colors_for_cell(
                source.fg,
                source.bg,
                source.c,
                attrs,
                &TerminalPalette::default(),
                term.colors(),
            )
        );
        assert_eq!(actual.attrs, attrs);
        assert_eq!(
            actual.style_origin,
            style_origin_for_cell(source.fg, source.bg, attrs)
        );
    }
    let colors = &snapshot.lines[0].cells;
    assert_ne!(
        colors[0].fg, colors[2].fg,
        "decoration glyphs bypass contrast adjustment"
    );
    assert_eq!(colors[2].fg, TerminalColor::rgb(0xd6, 0xda, 0xdf));
    assert_eq!(colors[12].fg, TerminalColor::rgb(1, 2, 3));
    let linked = &snapshot.lines[1].cells;
    assert_eq!(snapshot.lines[1].text().trim_end(), "ABe\u{301}CDEF");
    assert_eq!(
        linked[..7]
            .iter()
            .map(TerminalCell::hyperlink)
            .collect::<Vec<_>>(),
        vec![
            Some("https://one.example"),
            Some("https://one.example"),
            Some("https://one.example"),
            Some("https://one.example"),
            None,
            Some("https://two.example"),
            Some("https://two.example"),
        ]
    );
    assert_eq!(
        linked[..7]
            .iter()
            .map(TerminalCell::zerowidth)
            .collect::<Vec<_>>(),
        vec!["", "", "\u{301}", "", "", "", ""]
    );
    assert!(Arc::ptr_eq(
        linked[0].extra().unwrap(),
        linked[1].extra().unwrap()
    ));
    parser.advance(
        &mut term,
        b"\x1b[2;1H\x1b]8;;https://changed.example\x1b\\Z\x1b]8;;\x1b\\",
    );
    let next = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &snapshot,
    );
    assert_eq!(
        next.lines[1].cells[0].hyperlink(),
        Some("https://changed.example")
    );
    assert_eq!(linked[0].hyperlink(), Some("https://one.example"));
    assert!(next.cursor_at(1, 1));
    assert_eq!(next.lines[1].cells[1], linked[1]);

    parser.advance(
        &mut term,
        b"\x1b[2;1H\x1b[4:1m1\x1b[4:2m2\x1b[4:3;58:2::255:80:80m34\x1b[59;4:4m5\x1b[4:5m6\x1b[0m",
    );
    let underlined = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &next,
    );
    let ul_cells = &underlined.lines[1].cells;
    assert_eq!(
        ul_cells[..6]
            .iter()
            .map(|c| c.attrs.underline_style())
            .collect::<Vec<_>>(),
        vec![
            crate::TerminalUnderlineStyle::Single,
            crate::TerminalUnderlineStyle::Double,
            crate::TerminalUnderlineStyle::Curly,
            crate::TerminalUnderlineStyle::Curly,
            crate::TerminalUnderlineStyle::Dotted,
            crate::TerminalUnderlineStyle::Dashed,
        ]
    );
    assert_eq!(ul_cells[0].underline_color(), None);
    assert_eq!(
        ul_cells[2].underline_color(),
        Some(TerminalColor::rgb(255, 80, 80))
    );
    assert_eq!(
        ul_cells[3].underline_color(),
        Some(TerminalColor::rgb(255, 80, 80))
    );
    assert_eq!(ul_cells[4].underline_color(), None);
    assert!(Arc::ptr_eq(
        ul_cells[2].extra().unwrap(),
        ul_cells[3].extra().unwrap()
    ));
}

#[test]
fn incremental_snapshot_reuses_undamaged_rows() {
    let size = TerminalSize {
        cols: 8,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let previous = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    assert!(Arc::ptr_eq(
        &previous.lines[1].cells,
        &previous.lines[2].cells
    ));
    assert_ne!(previous.lines[1].source_id, previous.lines[2].source_id);
    term.reset_damage();

    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"changed");
    let next = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &previous,
    );
    let full = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    assert!(!Arc::ptr_eq(&previous.lines[0].cells, &next.lines[0].cells));
    assert!(Arc::ptr_eq(&previous.lines[2].cells, &next.lines[2].cells));
    assert_snapshot_content_eq(&next, &full);

    let palette = TerminalPalette::default();
    parser.advance(&mut term, b"\x1b[K\x1b[J");
    let erased = incremental_snapshot_from_term(&mut term, size, &graphics, &palette, &next);
    for (old, new) in next.lines.iter().zip(&erased.lines) {
        assert!(Arc::ptr_eq(&old.cells, &new.cells));
    }
    // Splitting one wrapped line must not reclassify a separate wrapped
    // URL, and the incremental digest must match a newly captured viewport.
    let wide_size = TerminalSize { rows: 10, ..size };
    let mut wrapped = Term::new(Config::default(), &wide_size, VoidListener);
    parser.advance(&mut wrapped, b"12345678A\x1b[6;1Hhttps://a\x1b[1;1H");
    let base = snapshot_consuming_damage(&mut wrapped, wide_size, &graphics, &palette);
    let _ = base.lines.layout_signature(0..10);
    parser.advance(&mut wrapped, b"\x1b[2KZ");
    let split = incremental_snapshot_from_term(&mut wrapped, wide_size, &graphics, &palette, &base);
    let fresh = snapshot_from_term(&wrapped, wide_size, &graphics, &palette);
    assert_snapshot_content_eq(&split, &fresh);
    assert_eq!(
        split.lines.layout_signature(0..10),
        fresh.lines.layout_signature(0..10)
    );
    assert_eq!(
        split.lines.layout_edit(&(0..10)).unwrap().ranges.as_ref(),
        &[0..2]
    );
    assert_eq!(split.logical_context[0].text.trim_end(), "https://a");
    assert!(Arc::ptr_eq(
        &base.logical_context[1],
        &split.logical_context[0]
    ));

    let mut changed = palette;
    changed.background.r ^= 0xff;
    let recolored = incremental_snapshot_from_term(&mut term, size, &graphics, &changed, &erased);
    assert_snapshot_content_eq(
        &recolored,
        &snapshot_from_term(&term, size, &graphics, &changed),
    );
    parser.advance(&mut term, b"\x1b[?5h");
    let reversed = incremental_snapshot_from_term(&mut term, size, &graphics, &changed, &recolored);
    for (before, after) in recolored.lines.iter().zip(&reversed.lines) {
        for (old, new) in before.cells.iter().zip(after.cells.iter()) {
            assert_eq!((new.fg, new.bg), (old.bg, old.fg));
        }
    }
    parser.advance(&mut term, b"\x1b[?5l");
    let reset = incremental_snapshot_from_term(&mut term, size, &graphics, &changed, &reversed);
    assert_snapshot_content_eq(&reset, &recolored);
}

#[test]
fn snapshot_source_identity_follows_output_rows_during_scroll() {
    let size = TerminalSize {
        cols: 8,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"one\r\ntwo\r\nthree\r\nfour");
    let previous = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    parser.advance(&mut term, b"\r\nfive");
    let next = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    assert_eq!(next.lines[0].source_id, previous.lines[1].source_id);
    assert_eq!(next.lines[1].source_id, previous.lines[2].source_id);
}

#[test]
fn incremental_snapshot_reuses_unchanged_rows_after_output_scroll() {
    let size = TerminalSize {
        cols: 16,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"one\r\ntwo\r\nprompt");
    let initial = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    // Consume startup full damage so this assertion covers the steady output path.
    let previous = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &initial,
    );

    // Cursor travel covers the unchanged middle row before the scroll.
    parser.advance(&mut term, b"\x1b[A\x1b[B-completed\r\nnext");
    let next = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &previous,
    );
    let full = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    assert!(Arc::ptr_eq(&previous.lines[1].cells, &next.lines[0].cells));
    assert!(!Arc::ptr_eq(&previous.lines[2].cells, &next.lines[1].cells));
    assert_snapshot_content_eq(&next, &full);
}

#[test]
fn incremental_snapshot_preserves_rows_across_multiple_output_scrolls() {
    let size = TerminalSize {
        cols: 16,
        rows: 5,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"zero\r\none\r\ntwo\r\nthree\r\nprompt");
    let initial = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    let previous = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &initial,
    );

    parser.advance(&mut term, b"-completed\r\nnext-a\r\nnext-b");
    let next = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &previous,
    );
    let full = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    assert!(Arc::ptr_eq(&previous.lines[2].cells, &next.lines[0].cells));
    assert!(Arc::ptr_eq(&previous.lines[3].cells, &next.lines[1].cells));
    assert!(next.lines[2].text().starts_with("prompt-completed"));
    assert_snapshot_content_eq(&next, &full);

    // A deferred reader can miss entire batches, a screen switch and a resize.
    // Compare each resumed frame with the grid, including source identities.
    let mut previous = next;
    let mut viewport = size;
    term.scroll_display(Scroll::Delta(2));
    for (bytes, cols, rows) in [
        ("\r\n回看\r\nmore\r\n日志\r\nagain", 16, 5),
        ("\x1b[?1049h\x1b[2Jalternate", 16, 5),
        ("\x1b[?1049l\r\nwide 界\r\nnext", 10, 4),
        ("\r\na\r\nb\r\nc\r\nd\r\ne\r\nf", 18, 6),
    ] {
        parser.advance(&mut term, bytes.as_bytes());
        if (cols, rows) != (viewport.cols, viewport.rows) {
            viewport.cols = cols;
            viewport.rows = rows;
            term.resize(viewport);
        }
        let palette = TerminalPalette::default();
        let frame =
            incremental_snapshot_from_term(&mut term, viewport, &graphics, &palette, &previous);
        assert_snapshot_content_eq(
            &frame,
            &snapshot_from_term(&term, viewport, &graphics, &palette),
        );
        previous = frame;
    }
}

#[test]
fn scroll_snapshot_reuses_overlapping_viewport_rows() {
    let size = TerminalSize {
        cols: 8,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"one\r\ntwo\r\nthree\r\nfour");
    let previous = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    // This fixture represents an already painted frame, with its damage consumed.
    let _ = term.damage();
    term.reset_damage();

    let next = scroll_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        1,
        &previous,
    );
    let full = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());

    assert!(Arc::ptr_eq(&previous.lines[0].cells, &next.lines[1].cells));
    assert_snapshot_content_eq(&next, &full);

    // Another frame has acknowledged an edit. The older viewport still has
    // matching row identities, but cannot lend the previous revision's text.
    let palette = TerminalPalette::default();
    parser.advance(&mut term, b"\x1b[1;1HTWO\x1b[3;1H");
    let _published = snapshot_consuming_damage(&mut term, size, &graphics, &palette);
    let live = scroll_snapshot_from_term(&mut term, size, &graphics, &palette, -1, &next);
    assert_eq!(live.lines[0].text().trim_end(), "TWO");
    assert!(Arc::ptr_eq(&next.lines[2].cells, &live.lines[1].cells));

    // Compare the archived display against the original screen, not a
    // second call through the same packed-history conversion.
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut parser = TerminalParser::new();
    parser.advance(&mut term, "a界b\r\nplain".as_bytes());
    let palette = TerminalPalette::default();
    let screen = snapshot_consuming_damage(&mut term, size, &graphics, &palette);
    parser.advance(&mut term, b"\r\nrow3\r\nrow4\r\nrow5");
    let history =
        snapshot_from_term_with_display_offset(&term, size, &graphics, &palette, 2, 3, None);
    assert_eq!(history.lines[0].cells, screen.lines[0].cells);
    assert_eq!(history.lines[1].cells, screen.lines[1].cells);
    assert!(history.lines[0].cells[1].wide);
    assert_eq!(history.lines[0].cells[3].ch, 'b');
}

#[test]
fn incremental_snapshot_clears_the_previous_cursor_cell() {
    let size = TerminalSize {
        cols: 8,
        rows: 3,
        cell_width: 0,
        cell_height: 0,
    };
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let graphics = TerminalGraphicsState::default();
    let previous = snapshot_from_term(&term, size, &graphics, &TerminalPalette::default());
    term.reset_damage();

    let mut parser = TerminalParser::new();
    parser.advance(&mut term, b"\r\n");
    let next = incremental_snapshot_from_term(
        &mut term,
        size,
        &graphics,
        &TerminalPalette::default(),
        &previous,
    );

    assert!(!next.cursor_at(0, 0));
    assert!(next.cursor_at(1, 0));
    assert!(!next.cursor_at(2, 0));
    // Publishing the cursor move must neither alter the old frame nor leave a stale cache key.
    assert!(previous.cursor_at(0, 0));
    assert!(!previous.cursor_at(1, 0));
    // Moving the active input range changes semantics, not any painted cells.
    for (old, new) in previous.lines.iter().zip(&next.lines) {
        assert!(std::sync::Arc::ptr_eq(&old.cells, &new.cells));
    }
    assert_ne!(next.lines[0].signature, previous.lines[0].signature);
    assert_ne!(next.lines[1].signature, previous.lines[1].signature);
    assert_snapshot_content_eq(
        &next,
        &snapshot_from_term(&term, size, &graphics, &TerminalPalette::default()),
    );
}
