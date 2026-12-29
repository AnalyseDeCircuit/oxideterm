use super::snapshot::*;
use crate::selection::*;
use oxideterm_terminal_emulator::TerminalSnapshot;

fn wide_snapshot(text: &str) -> TerminalSnapshot {
    let row = row_from_text_with_wide_spacers(text);
    let mut snapshot = test_snapshot(0, 0);
    snapshot.cols = row.cells.len().max(40);
    snapshot.rows = 1;
    snapshot.lines = vec![row].into();
    snapshot
}

#[test]
fn word_selection_covers_shell_tokens_urls_and_soft_wrapped_rows() {
    let mut wrapped = multirow_snapshot(&["hello", "world"]);
    wrapped.cols = 5;
    wrapped.lines[0].wrapped = true;
    wrapped.lines[0].refresh_signature();
    for (snapshot, (row, col), expected) in [
        (
            selection_snapshot("cargo test ./crates/oxideterm-gpui-app"),
            (0, 15),
            Some(((0, 11), (0, 37))),
        ),
        (selection_snapshot("echo (hello)"), (0, 5), None),
        (
            selection_snapshot("first&&second"),
            (0, 1),
            Some(((0, 0), (0, 4))),
        ),
        (
            selection_snapshot("first&&second"),
            (0, 8),
            Some(((0, 7), (0, 12))),
        ),
        (selection_snapshot("first&&second"), (0, 5), None),
        (
            selection_snapshot("open https://example.com/docs)."),
            (0, 13),
            Some(((0, 5), (0, 28))),
        ),
        (
            selection_snapshot("https://a.test/path."),
            (0, 19),
            Some(((0, 0), (0, 18))),
        ),
        (
            selection_snapshot("URL=https://example.com/docs"),
            (0, 14),
            Some(((0, 4), (0, 27))),
        ),
        (
            selection_snapshot("URL=https://[::1]:65535/docs."),
            (0, 28),
            Some(((0, 4), (0, 27))),
        ),
        (
            selection_snapshot("[docs](https://example.org/wiki/Foo_(bar))."),
            (0, 42),
            Some(((0, 7), (0, 40))),
        ),
        (
            selection_snapshot("[http://[::1]]"),
            (0, 10),
            Some(((0, 1), (0, 12))),
        ),
        (
            selection_snapshot("[docs](https://example.org/wiki/Foo_(bar))."),
            (0, 37),
            Some(((0, 7), (0, 40))),
        ),
        (
            selection_snapshot("[docs](https://example.org/wiki/Foo_(bar))."),
            (0, 2),
            Some(((0, 1), (0, 4))),
        ),
        (
            selection_snapshot("[https://a.test](https://b.test)"),
            (0, 10),
            Some(((0, 1), (0, 14))),
        ),
        (
            selection_snapshot("[https://a.test](https://b.test)"),
            (0, 25),
            Some(((0, 17), (0, 30))),
        ),
        (
            selection_snapshot("[a](https://a.test)[b](https://b.test)"),
            (0, 31),
            Some(((0, 23), (0, 36))),
        ),
        (
            selection_snapshot("echo $HOME --color=always"),
            (0, 7),
            Some(((0, 5), (0, 9))),
        ),
        (
            selection_snapshot("echo $HOME --color=always"),
            (0, 15),
            Some(((0, 11), (0, 24))),
        ),
        (wrapped, (1, 1), Some(((0, 0), (1, 4)))),
        (
            wide_snapshot("echo abc你好def"),
            (0, 9),
            Some(((0, 5), (0, 14))),
        ),
        (wide_snapshot("echo 你好 "), (0, 8), Some(((0, 5), (0, 8)))),
    ] {
        let selection = word_selection_at_point(&snapshot, TerminalPoint { row, col });
        let actual = selection.map(|selection| {
            let (start, end) = selection.normalized();
            ((start.line, start.col), (end.line, end.col))
        });
        assert_eq!(
            actual, expected,
            "row {row}, col {col}: {:?}",
            snapshot.lines
        );
    }

    let wide = wide_snapshot("echo abc你好def");
    let selection = word_selection_at_point(&wide, TerminalPoint { row: 0, col: 9 })
        .expect("wide spacer word selection");
    assert_eq!(
        selected_text_for_selection(&wide, selection).as_deref(),
        Some("abc你好def")
    );

    // A wide glyph that wrapped from column 3 leaves a leading wide spacer at row 0 col 3;
    // double-clicking the wrapped glyph selects across the spacer and copies without a phantom space.
    let mut wrapped_wide = test_snapshot(0, 0);
    wrapped_wide.cols = 4;
    wrapped_wide.rows = 2;
    let mut row0 = row_from_text("abc ", 4);
    row0.cells_mut()[3].style_origin = row0.cells[3].style_origin.with_leading_wide_spacer();
    row0.wrapped = true;
    row0.refresh_signature();
    let mut row1 = row_from_text_with_wide_spacers("好d");
    row1.absolute_line = 1;
    row1.refresh_signature();
    wrapped_wide.lines = vec![row0, row1].into();
    let selection = word_selection_at_point(&wrapped_wide, TerminalPoint { row: 1, col: 1 })
        .expect("wrapped leading-wide spacer word selection");
    assert_eq!(
        selected_text_for_selection(&wrapped_wide, selection).as_deref(),
        Some("abc好d")
    );
}

#[test]
fn free_type_matching_pair_handles_nesting_escaping_width_and_wrapping() {
    let snapshot = selection_snapshot("echo outer(inner[chosen])");
    let selection = matching_pair_selection_at_point(&snapshot, TerminalPoint { row: 0, col: 19 })
        .expect("matching pair selection");

    assert_eq!(
        selected_text_for_selection(&snapshot, selection).as_deref(),
        Some("chosen")
    );

    let snapshot = selection_snapshot(r#"echo ("ignored )" real\) value)"#);
    let selection = matching_pair_selection_at_point(&snapshot, TerminalPoint { row: 0, col: 25 })
        .expect("outer matching pair selection");

    assert_eq!(
        selected_text_for_selection(&snapshot, selection).as_deref(),
        Some(r#""ignored )" real\) value"#)
    );

    let snapshot = wide_snapshot("(你好)");
    let selection = matching_pair_selection_at_point(&snapshot, TerminalPoint { row: 0, col: 3 })
        .expect("wide matching pair selection");

    assert_eq!(
        selected_text_for_selection(&snapshot, selection).as_deref(),
        Some("你好")
    );

    let mut snapshot = multirow_snapshot(&["(abc", "def)"]);
    snapshot.cols = 4;
    snapshot.lines[0].wrapped = true;
    snapshot.lines[0].refresh_signature();
    let selection = matching_pair_selection_at_point(&snapshot, TerminalPoint { row: 1, col: 1 })
        .expect("wrapped matching pair selection");

    assert_eq!(
        selected_text_for_selection(&snapshot, selection).as_deref(),
        Some("abcdef")
    );

    let mut wrapped_pair = test_snapshot(0, 0);
    wrapped_pair.cols = 4;
    wrapped_pair.rows = 2;
    let mut row0 = row_from_text("ab( ", 4);
    row0.cells_mut()[3].style_origin = row0.cells[3].style_origin.with_leading_wide_spacer();
    row0.wrapped = true;
    row0.refresh_signature();
    let mut row1 = row_from_text_with_wide_spacers("好)");
    row1.absolute_line = 1;
    row1.refresh_signature();
    wrapped_pair.lines = vec![row0, row1].into();
    let selection =
        matching_pair_selection_at_point(&wrapped_pair, TerminalPoint { row: 1, col: 0 })
            .expect("wrapped leading-wide spacer matching pair selection");
    assert_eq!(
        selected_text_for_selection(&wrapped_pair, selection).as_deref(),
        Some("好")
    );
}

#[test]
fn line_selection_handles_trimmed_and_wrapped_lines() {
    let snapshot = selection_snapshot("pwd   ");
    let selection = line_selection_at_point(&snapshot, TerminalPoint { row: 0, col: 1 })
        .expect("line selection");

    assert_eq!(
        selection.normalized(),
        (
            TerminalGridPoint { line: 0, col: 0 },
            TerminalGridPoint { line: 0, col: 2 }
        )
    );

    let mut snapshot = multirow_snapshot(&["hello", "world", "next"]);
    snapshot.cols = 5;
    snapshot.lines[0].wrapped = true;
    snapshot.lines[0].refresh_signature();

    let selection = line_selection_at_point(&snapshot, TerminalPoint { row: 1, col: 2 })
        .expect("line selection");

    assert_eq!(
        selection.normalized(),
        (
            TerminalGridPoint { line: 0, col: 0 },
            TerminalGridPoint { line: 1, col: 4 }
        )
    );

    let wide_line = wide_snapshot("echo 你好   ");
    let selection = line_selection_at_point(&wide_line, TerminalPoint { row: 0, col: 1 })
        .expect("wide line selection");
    assert_eq!(
        selection.normalized(),
        (
            TerminalGridPoint { line: 0, col: 0 },
            TerminalGridPoint { line: 0, col: 8 }
        )
    );
}

#[test]
fn selected_text_preserves_selection_modes_wrapping_and_scrollback() {
    let mut soft_wrapped = multirow_snapshot(&["hello", "world", "next"]);
    soft_wrapped.cols = 5;
    soft_wrapped.lines[0].wrapped = true;
    soft_wrapped.lines[0].refresh_signature();
    let mut cross_page_wrapped = soft_wrapped.clone();
    cross_page_wrapped.rows = 2;
    cross_page_wrapped.display_offset = 1;
    cross_page_wrapped.scrollback_lines = 1;
    let mut cross_page = multirow_snapshot(&["old-a", "old-b", "now-a", "now-b"]);
    cross_page.rows = 2;
    cross_page.display_offset = 2;
    cross_page.scrollback_lines = 2;
    let mut cross_page_block = multirow_snapshot(&["abcdef", "ghijkl", "mnopqr", "stuvwx"]);
    cross_page_block.rows = 2;
    cross_page_block.display_offset = 2;
    cross_page_block.scrollback_lines = 2;
    let mut combining = selection_snapshot("e");
    combining.lines[0].cells_mut()[0].set_zerowidth("\u{301}".to_string());
    combining.lines[0].refresh_signature();

    for (case, snapshot, mode, (start_line, start_col), (end_line, end_col), expected) in [
        (
            "soft wrap",
            soft_wrapped,
            TerminalSelectionMode::Simple,
            (0, 0),
            (1, 4),
            "helloworld",
        ),
        (
            "hard wrap",
            multirow_snapshot(&["hello", "world"]),
            TerminalSelectionMode::Simple,
            (0, 0),
            (1, 4),
            "hello\nworld",
        ),
        (
            "line ending",
            selection_snapshot("pwd   "),
            TerminalSelectionMode::Lines,
            (0, 0),
            (0, 2),
            "pwd\n",
        ),
        (
            "rectangle",
            multirow_snapshot(&["abcdef", "ghijkl", "mnopqr"]),
            TerminalSelectionMode::Block,
            (0, 1),
            (2, 3),
            "bcd\nhij\nnop",
        ),
        (
            "reversed cross page",
            cross_page,
            TerminalSelectionMode::Simple,
            (1, 4),
            (-2, 0),
            "old-a\nold-b\nnow-a\nnow-b",
        ),
        (
            "cross page rectangle",
            cross_page_block,
            TerminalSelectionMode::Block,
            (-2, 1),
            (1, 3),
            "bcd\nhij\nnop\ntuv",
        ),
        (
            "cross page soft wrap",
            cross_page_wrapped,
            TerminalSelectionMode::Simple,
            (-1, 0),
            (1, 3),
            "helloworld\nnext",
        ),
        (
            "combining mark",
            combining,
            TerminalSelectionMode::Lines,
            (0, 0),
            (0, 0),
            "e\u{301}\n",
        ),
    ] {
        let selection = TerminalSelection {
            anchor: TerminalGridPoint {
                line: start_line,
                col: start_col,
            },
            head: TerminalGridPoint {
                line: end_line,
                col: end_col,
            },
            mode,
        };
        assert_eq!(
            selected_text_for_selection(&snapshot, selection).as_deref(),
            Some(expected),
            "{case}"
        );
    }
}

#[test]
fn selection_snapshot_requests_only_ranges_outside_the_viewport() {
    let mut snapshot = multirow_snapshot(&["visible-a", "visible-b"]);
    snapshot.scrollback_lines = 4;
    let selection = TerminalSelection {
        anchor: TerminalGridPoint { line: 1, col: 3 },
        head: TerminalGridPoint { line: -3, col: 1 },
        mode: TerminalSelectionMode::Simple,
    };

    assert_eq!(
        snapshot_request_for_selection(&snapshot, selection),
        Some(TerminalSelectionSnapshotRequest {
            display_offset: 3,
            rows: 5,
        })
    );

    let snapshot = multirow_snapshot(&["visible-a", "visible-b"]);
    let selection = TerminalSelection {
        anchor: TerminalGridPoint { line: 0, col: 0 },
        head: TerminalGridPoint { line: 1, col: 3 },
        mode: TerminalSelectionMode::Simple,
    };

    assert_eq!(snapshot_request_for_selection(&snapshot, selection), None);
}
