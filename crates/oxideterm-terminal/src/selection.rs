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
                    }],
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

    fn select_line(session: &TerminalSession, line: i32) {
        session.set_selection(Some(TerminalSelectionRange {
            start_line: line,
            start_col: 0,
            end_line: line,
            end_col: 3,
            is_block: false,
        }));
    }

    // Consume the fixture feed's damage through the real incremental path so the
    // cursor bookkeeping matches what production wakeups see.
    fn damage_baseline(session: &TerminalSession) -> crate::TerminalSnapshot {
        let seed = session.snapshot();
        session.snapshot_incremental(&seed)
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
        assert!(session.selection().is_none());
    }

    #[test]
    fn selection_survives_a_large_output_batch_and_manual_viewport_scrolling() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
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
        assert_eq!(session.selection().unwrap().start_line, 1);
        session.feed_recording_output(b"\x1b[2K");
        session.feed_recording_output(b"\x1b[2J");
        assert!(session.selection().is_none());
        select_line(&session, 0);
        session.feed_recording_output(b"\x1b[?1049h");
        assert!(session.selection().is_none());
        session.feed_recording_output(b"\x1b[?1049l");
        assert!(session.selection().is_none());
    }

    #[test]
    fn selection_is_cleared_when_output_overwrites_selected_cells() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[2;1HXXXX");
        session.snapshot_incremental(&previous);
        assert!(session.selection().is_none());
    }

    #[test]
    fn selection_survives_output_that_rewrites_other_rows() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[3;1HZZ");
        session.snapshot_incremental(&previous);
        let range = session.selection().unwrap();
        assert_eq!(range.start_line, 1);
        assert_eq!(range.end_line, 1);
    }

    #[test]
    fn selection_survives_output_that_only_moves_the_cursor() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        // The selection covers the cursor's own cell, so only the cursor
        // repaint entry distinguishes this batch from a real overwrite.
        select_line(&session, 2);
        session.feed_recording_output(b"\x1b[1;1H");
        session.snapshot_incremental(&previous);
        assert_eq!(session.selection().unwrap().start_line, 2);
    }

    #[test]
    fn block_selection_survives_writes_outside_its_columns() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        let mut previous = damage_baseline(&session);
        session.set_selection(Some(TerminalSelectionRange {
            start_line: 1,
            start_col: 0,
            end_line: 1,
            end_col: 3,
            is_block: true,
        }));
        session.feed_recording_output(b"\x1b[2;10HZZ");
        previous = session.snapshot_incremental(&previous);
        assert!(session.selection().is_some());
        session.feed_recording_output(b"\x1b[2;2HZ");
        session.snapshot_incremental(&previous);
        assert!(session.selection().is_none());
    }

    #[test]
    fn selection_tracks_streaming_output_without_being_cleared() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // One scroll plus one bottom-row write: the rotated selection keeps its
        // text, so the ambiguous ScrollUp damage must not prune it.
        session.feed_recording_output(b"\r\nnext");
        session.snapshot_incremental(&previous);
        let range = session.selection().unwrap();
        assert_eq!(range.start_line, -1);
        assert_eq!(range.end_line, -1);
    }

    #[test]
    fn scrolled_viewport_selection_is_cleared_by_overwrites() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo\r\nthree\r\nfour\r\nfive");
        session.scroll_to_display_offset(1);
        let previous = damage_baseline(&session);
        // Visible rows are grid lines -1..=1. CUP 2;1 below writes to live
        // row 1 = grid line 1, the bottom visible row, so select that one.
        select_line(&session, 1);
        session.feed_recording_output(b"\x1b[2;1HX");
        session.snapshot_incremental(&previous);
        assert!(session.selection().is_none());
    }

    #[test]
    fn selection_survives_backspace_echo_moves_cursor() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"abc");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // Readline echoes an in-line left arrow as BS; the term repaint-marks
        // the two cells around the moved cursor without rewriting any text.
        session.feed_recording_output(b"\x08");
        session.snapshot_incremental(&previous);
        let range = session.selection().unwrap();
        assert_eq!(
            (range.start_line, range.start_col, range.end_line, range.end_col),
            (0, 0, 0, 3)
        );
    }

    #[test]
    fn selection_survives_style_only_rewrite_of_selected_cells() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"abc");
        let previous = damage_baseline(&session);
        select_line(&session, 0);
        // A repaint that rewrites identical text in a new color changed no
        // text, so the highlight must stay.
        session.feed_recording_output(b"\x1b[1;1H\x1b[31mabc\x1b[0m");
        session.snapshot_incremental(&previous);
        let range = session.selection().unwrap();
        assert_eq!(
            (range.start_line, range.start_col, range.end_line, range.end_col),
            (0, 0, 0, 3)
        );
    }

    #[test]
    fn selection_survives_damage_pending_across_a_full_snapshot() {
        let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
        session.feed_recording_output(b"zero\r\none\r\ntwo");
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
        let range = session.selection().unwrap();
        assert_eq!(
            (range.start_line, range.start_col, range.end_line, range.end_col),
            (1, 0, 1, 3)
        );
    }

    #[test]
    fn multiline_selection_column_boundaries_decide_pruning() {
        // A three-line selection so every clamp branch is exercised: the
        // first line selects right of start_col, the middle line fully, the
        // last line left of end_col.
        for (write, expected_kept) in [
            (&b"\x1b[1;1HX"[..], true),  // line 0, left of the start column
            (b"\x1b[1;3HX", false),      // line 0, inside the start column span
            (b"\x1b[2;1HX", false),      // middle line is selected across all columns
            (b"\x1b[3;8HX", true),       // line 2, right of the end column
            (b"\x1b[3;5HX", false),      // line 2, inside the end column span
        ] {
            let mut session = TerminalSession::recording_playback(12, 3, Default::default(), 100);
            session.feed_recording_output(b"zero\r\none\r\ntwo");
            let previous = damage_baseline(&session);
            session.set_selection(Some(TerminalSelectionRange {
                start_line: 0,
                start_col: 2,
                end_line: 2,
                end_col: 5,
                is_block: false,
            }));
            session.feed_recording_output(write);
            session.snapshot_incremental(&previous);
            match (session.selection(), expected_kept) {
                (Some(range), true) => assert_eq!(
                    (range.start_line, range.start_col, range.end_line, range.end_col),
                    (0, 2, 2, 5),
                    "write {write:?} must keep the selection intact"
                ),
                (None, false) => {}
                (_, kept) => panic!("write {write:?} pruning mismatch, kept={kept}"),
            }
        }
    }
}
