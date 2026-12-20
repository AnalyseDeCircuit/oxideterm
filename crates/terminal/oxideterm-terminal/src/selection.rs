pub use oxideterm_terminal_emulator::TerminalSelectionRange;
pub(crate) use oxideterm_terminal_emulator::selection::{set_term_selection, term_selection};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TerminalSession;

    #[test]
    fn history_readers_preserve_unicode_links_and_search_positions_after_resize() {
        let mut session = TerminalSession::recording_playback(120, 3, Default::default(), 100);
        session.feed_recording_output(
            "\x1b[31m界e\u{301} \x1b]8;;https://example.test\x1b\\link\x1b]8;;\x1b\\\x1b[0m\r\none\r\ntwo\r\nthree".as_bytes(),
        );
        let original = session.snapshot_with_display_offset(1, 3, None).lines[0].source_id;
        for cols in [120, 60, 240, 120] {
            session.resize_with_cell_size(cols, 3, 0, 0).unwrap();
            assert_eq!(session.buffer_text(), "界e\u{301} link\none\ntwo\nthree");
            let matches = session
                .search_source()
                .unwrap()
                .search_matches("link", &|| false);
            assert_eq!(
                matches,
                [crate::TerminalSearchMatch {
                    line: -1,
                    start_col: 4,
                    end_col: 8,
                    ranges: vec![crate::TerminalSearchRange {
                        line: -1,
                        start_col: 4,
                        end_col: 8
                    }]
                    .into(),
                }]
            );
            let snapshot = session.snapshot_with_display_offset(1, 3, None);
            let row = &snapshot.lines[0];
            assert_eq!(row.source_id, original);
            assert_eq!(row.cells[0].ch, '界');
            assert!(row.cells[0].wide);
            assert_eq!(row.cells[2].zerowidth(), "\u{301}");
            assert_eq!(row.cells[4].hyperlink(), Some("https://example.test"));
            assert!(row.cells[0].style_origin.foreground_explicit());
        }
    }

    fn seeded_session(cols: usize, text: &[u8]) -> TerminalSession {
        let mut session = TerminalSession::recording_playback(cols, 3, Default::default(), 100);
        session.feed_recording_output(text);
        session
    }

    fn select_range(
        session: &TerminalSession,
        start_line: i32,
        start_col: usize,
        end_line: i32,
        end_col: usize,
        is_block: bool,
    ) {
        session.set_selection(Some(TerminalSelectionRange {
            start_line,
            start_col,
            end_line,
            end_col,
            is_block,
        }));
    }

    fn select_line(session: &TerminalSession, line: i32) {
        select_range(session, line, 0, line, 3, false);
    }

    // Consume the fixture feed's damage through the real incremental path so the
    // cursor bookkeeping matches what production wakeups see.
    fn damage_baseline(session: &TerminalSession) -> crate::TerminalSnapshot {
        let seed = session.snapshot();
        session.snapshot_incremental(&seed)
    }

    fn assert_selection(
        session: &TerminalSession,
        expected: Option<(i32, usize, i32, usize)>,
        context: &str,
    ) {
        let actual = session.selection().map(|range| {
            (
                range.start_line,
                range.start_col,
                range.end_line,
                range.end_col,
            )
        });
        assert_eq!(actual, expected, "{context}");
    }

    #[test]
    fn selection_tracks_scrolling_when_history_is_full_and_expires_on_eviction() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 2);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        select_line(&session, 1);
        session.feed_recording_output(b"\r\nthree\r\nfour\r\nfive");
        assert_eq!(session.snapshot().scrollback_lines, 2);
        assert_eq!(session.selection().unwrap().start_line, -2);
        session.feed_recording_output(b"\r\nsix");
        assert_selection(&session, None, "eviction must expire the selection");
    }

    #[test]
    fn selection_survives_a_large_output_batch_and_manual_viewport_scrolling() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        select_line(&session, 1);
        session.feed_recording_output(&b"\r\nnext".repeat(40));
        let range = session.selection().unwrap();
        assert_eq!(range.start_line, -39);
        session.scroll_to_display_offset(40);
        assert_eq!(session.selection(), Some(range));
        session.scroll_to_display_offset(0);
        assert_eq!(session.selection(), Some(range));
    }

    #[test]
    fn selection_obeys_partial_scroll_regions_and_terminal_resets() {
        let mut session = TerminalSession::recording_playback(12, 4, Default::default(), 20);
        session.feed_recording_output(b"zero\r\none\r\ntwo\r\nthree");
        select_line(&session, 2);
        session.feed_recording_output(b"\x1b[2;4r\x1b[S");
        assert_selection(
            &session,
            Some((1, 0, 1, 3)),
            "region scroll rotates the selection",
        );
        session.feed_recording_output(b"\x1b[2K");
        session.feed_recording_output(b"\x1b[2J");
        assert_selection(&session, None, "EL/ED must clear the intersected selection");
        select_line(&session, 0);
        session.feed_recording_output(b"\x1b[?1049h");
        assert_selection(&session, None, "entering the alternate screen clears");
        session.feed_recording_output(b"\x1b[?1049l");
        assert_selection(
            &session,
            None,
            "leaving the alternate screen keeps it cleared",
        );
    }

    #[test]
    fn selection_is_cleared_when_output_overwrites_selected_cells() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[2;1HXXXX");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "an in-place overwrite must clear the selection",
        );
    }

    #[test]
    fn selection_survives_output_that_rewrites_other_rows() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[3;1HZZ");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((1, 0, 1, 3)),
            "writes outside the selected rows must keep the selection",
        );
    }

    #[test]
    fn selection_survives_output_that_only_moves_the_cursor() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        // The selection covers the cursor's own cell, so only the cursor
        // repaint entry distinguishes this batch from a real overwrite.
        select_line(&session, 2);
        session.feed_recording_output(b"\x1b[1;1H");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((2, 0, 2, 3)),
            "cursor repaint marks must not clear the selection",
        );
    }

    #[test]
    fn block_selection_survives_writes_outside_its_columns() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let mut previous = damage_baseline(&session);
        // Span two rows so a non-block bug (full-width row 0, col-0 start on row 1) fails.
        select_range(&session, 0, 1, 1, 3, true);
        session.feed_recording_output(b"\x1b[1;10HZZ");
        previous = session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((0, 1, 1, 3)),
            "writes right of the block columns on row 0 must keep it",
        );
        session.feed_recording_output(b"\x1b[2;1HZ");
        previous = session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((0, 1, 1, 3)),
            "writes left of the block columns on row 1 must keep it",
        );
        session.feed_recording_output(b"\x1b[2;2HZ");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "writes inside the block columns must clear it",
        );
    }

    #[test]
    fn selection_tracks_streaming_output_without_being_cleared() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // One scroll plus one bottom-row write: the rotated selection keeps its
        // text, so the ambiguous ScrollUp damage must not prune it.
        session.feed_recording_output(b"\r\nnext");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((-1, 0, -1, 3)),
            "scrolling must carry the selection along, not clear it",
        );
    }

    #[test]
    fn scrolled_viewport_selection_is_cleared_by_overwrites() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo\r\nthree\r\nfour\r\nfive");
        session.scroll_to_display_offset(1);
        let previous = damage_baseline(&session);
        // Visible rows are grid lines -1..=1. CUP 2;1 below writes to live
        // row 1 = grid line 1, the bottom visible row, so select that one.
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[2;1HX");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "a scrolled viewport still prunes overwrites",
        );
    }

    #[test]
    fn selection_survives_backspace_echo_moves_cursor() {
        let mut session = seeded_session(12, b"abc");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // Readline echoes an in-line left arrow as BS; the term repaint-marks
        // the two cells around the moved cursor without rewriting any text.
        session.feed_recording_output(b"\x08");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((0, 0, 0, 3)),
            "backspace echo must not clear the selection",
        );
    }

    #[test]
    fn selection_survives_style_only_rewrite_of_selected_cells() {
        let mut session = seeded_session(12, b"abc");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // A repaint that rewrites identical text in a new color changed no
        // text, so the highlight must stay.
        session.feed_recording_output(b"\x1b[1;1H\x1b[31mabc\x1b[0m");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((0, 0, 0, 3)),
            "a style-only rewrite must not clear the selection",
        );
    }

    #[test]
    fn selection_survives_damage_pending_across_a_full_snapshot() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        // Consume the initial full damage so the next batch accumulates
        // precise entries, like a terminal between two render ticks.
        let _ = damage_baseline(&session);
        // This batch's damage stays pending across the full snapshot below,
        // the way scroll-wheel and reveal paths publish without consuming it.
        session.feed_recording_output(b"\x1b[2;1Hbeta");
        let published = session.snapshot();
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[3;1Hzz");
        session.snapshot_incremental(&published);
        assert_selection(
            &session,
            Some((1, 0, 1, 3)),
            "stale damage from before a full snapshot must not clear a newer selection",
        );
    }

    #[test]
    fn multiline_selection_column_boundaries_decide_pruning() {
        // A three-line selection so every clamp branch is exercised: the
        // first line selects right of start_col, the middle line fully, the
        // last line left of end_col.
        let cases: &[(&[u8], Option<(i32, usize, i32, usize)>)] = &[
            (b"\x1b[1;1HX", Some((0, 2, 2, 5))), // line 0, left of the start column
            (b"\x1b[1;3HX", None),               // line 0, inside the start column span
            (b"\x1b[2;1HX", None),               // middle line is selected across all columns
            (b"\x1b[3;8HX", Some((0, 2, 2, 5))), // line 2, right of the end column
            (b"\x1b[3;5HX", None),               // line 2, inside the end column span
        ];
        for &(write, expected) in cases {
            let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
            let previous = damage_baseline(&session);
            select_range(&session, 0, 2, 2, 5, false);
            session.feed_recording_output(write);
            session.snapshot_incremental(&previous);
            assert_selection(&session, expected, &format!("write {write:?}"));
        }
    }

    #[test]
    fn selection_is_cleared_when_a_scrolling_batch_overwrites_it() {
        let mut session = seeded_session(12, b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // One batch overwrites the selected row and then scrolls it into
        // scrollback; the same bytes split across two frames clear through
        // partial damage, so the combined batch must clear too.
        session.feed_recording_output(b"\x1b[1;1HXX\x1b[3;1H\n");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "overwrite plus scroll in one batch must clear the selection",
        );
    }

    #[test]
    fn off_screen_live_row_overwrite_clears_selection() {
        let mut session = seeded_session(12, b"a\r\nb\r\nc\r\nd");
        select_line(&session, 2);
        session.scroll_to_display_offset(1);
        let previous = damage_baseline(&session);
        // CUP addresses the live screen, so row 3 is the live bottom line that
        // the scrolled viewport no longer shows; the write must still end the
        // selection before the row scrolls back into view.
        session.feed_recording_output(b"\x1b[3;1HX");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "overwrites of off-screen live rows must still clear the selection",
        );
    }

    #[test]
    fn off_screen_cursor_moves_keep_selection() {
        let mut session = seeded_session(12, b"a\r\nb\r\nc\r\nd");
        select_line(&session, 2);
        session.scroll_to_display_offset(1);
        let previous = damage_baseline(&session);
        // Moving the off-screen cursor repaint-marks the cells it leaves and
        // arrives at, without writing any text.
        session.feed_recording_output(b"\x1b[3;3H");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((2, 0, 2, 3)),
            "off-screen cursor repaint marks must not clear the selection",
        );
    }

    #[test]
    fn multiline_selection_survives_trailing_blank_erase() {
        let mut session = seeded_session(12, b"ab\r\ncd\r\nef");
        let previous = damage_baseline(&session);
        select_range(&session, 0, 0, 2, 1, false);
        // ECH past the last column only erases blanks; the erase helper
        // reports the span inclusive of an out-of-range column bound.
        session.feed_recording_output(b"\x1b[2;3H\x1b[99X");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            Some((0, 0, 2, 1)),
            "erasing trailing blanks must not clear the selection",
        );
    }

    #[test]
    fn selection_starting_on_wide_spacer_clears_when_spacer_is_overwritten() {
        let mut session = seeded_session(12, "界B".as_bytes());
        let previous = damage_baseline(&session);
        // Select from the trailing half of the wide glyph through B.
        select_range(&session, 0, 1, 0, 2, false);
        session.feed_recording_output(b"\x1b[1;2HX");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "overwriting the trailing half of a selected wide glyph must clear it",
        );
    }

    #[test]
    fn standalone_combining_mark_clears_selection() {
        let mut session = seeded_session(12, b"abc");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // A zero-width mark mutates the selected cell without moving the
        // cursor onto it.
        session.feed_recording_output("\u{0301}".as_bytes());
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "a combining mark appended to selected text must clear it",
        );
    }

    #[test]
    fn wrap_only_change_clears_multiline_selection() {
        let mut session = seeded_session(4, b"ABCD\r\nE");
        let previous = damage_baseline(&session);
        select_range(&session, 0, 0, 1, 0, false);
        // Same cells, but the hard break becomes an auto-wrap: the copied
        // text joins differently even though no cell changed.
        session.feed_recording_output(b"\x1b[1;1HABCDE");
        session.snapshot_incremental(&previous);
        assert_selection(
            &session,
            None,
            "a wrap-only change must clear a line-spanning selection",
        );
    }
}
