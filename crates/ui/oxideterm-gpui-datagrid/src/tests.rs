// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::{ListOffset, px};
use serde_json::json;
use std::sync::Arc;

fn column(key: &'static str, width: f32) -> DataGridColumn {
    DataGridColumn {
        key: key.into(),
        label: key.into(),
        data_type: None,
        width,
        min_width: 40.,
        max_width: 240.,
        align: DataGridAlign::Left,
        sortable: true,
        is_primary_key: false,
        is_foreign_key: false,
        is_unique: false,
        not_null: false,
        fk_display: None,
        fk_target: None,
        editable: false,
    }
}

#[test]
fn typed_cells_preserve_nulls_exact_digits_and_binary_previews() {
    use DataGridCellKind::*;
    for (input, kind, raw) in [
        (json!(null), Null, None),
        (json!({"$type":"null"}), Null, None),
        (json!(""), Text, Some("")),
        (json!("NULL"), Text, Some("NULL")),
        (
            json!({"$type":"bigint","value":"9223372036854775807"}),
            Int,
            Some("9223372036854775807"),
        ),
        (
            json!({"$type":"decimal","value":"12345678901234567890.00000000000000100"}),
            Decimal,
            Some("12345678901234567890.00000000000000100"),
        ),
        (
            json!({"$type":"binary","preview":"ff 01","byteLength":2,"value":"ignored"}),
            Binary,
            Some("ff 01"),
        ),
        (
            json!({"$type":"blob","preview":"","byteLength":1536}),
            Binary,
            Some("[BLOB 1.5 KiB]"),
        ),
        (
            json!({"$type":"binary","byteLength":1023}),
            Binary,
            Some("[BLOB 1023 B]"),
        ),
        (json!({"$type":"blob"}), Binary, Some("[BLOB]")),
        (
            json!({"$type":"timestamp","value":"2026-06-30T12:34:56.123456Z"}),
            Timestamp,
            Some("2026-06-30T12:34:56.123456Z"),
        ),
        (
            json!({"$type":"json","value":{"a":[1,true]}}),
            Json,
            Some(r#"{"a":[1,true]}"#),
        ),
    ] {
        let cell = DataGridCell::from_json(&input);
        assert_eq!((cell.kind, cell.raw.as_deref()), (kind, raw), "{input}");
        assert_eq!(cell.display.as_ref(), raw.unwrap_or("NULL"), "{input}");
    }
    let cell = DataGridCell::from_json(&json!("a\r\nb\rc\nd\te"));
    assert_eq!(cell.display.as_ref(), "a b c d e");
    assert_eq!(cell.raw.as_deref(), Some("a\r\nb\rc\nd\te"));
    assert_eq!(model::single_line(&"甲🙂乙丙".into(), 3).as_ref(), "甲🙂…");
    assert_eq!(model::single_line(&"甲🙂乙".into(), 3).as_ref(), "甲🙂乙");
}

fn coord(row: usize, col: usize) -> CellCoord {
    CellCoord { row, col }
}

#[test]
fn clipboard_preserves_single_cells_and_quotes_only_special_tsv_fields() {
    let snapshot = DataGridSnapshot {
        columns: vec![column("a", 80.), column("b", 80.), column("c", 80.)],
        rows: vec![
            vec![json!("x\ty\nz"), json!("say \"hi\""), json!(42)],
            vec![json!(null), json!(""), json!("a\nb")],
        ]
        .into_iter()
        .map(|row| row.iter().map(DataGridCell::from_json).collect())
        .collect(),
        ..Default::default()
    };
    let copy =
        |anchor, focus| format_selection_for_clipboard(&snapshot, SelectionRange { anchor, focus });
    assert_eq!(copy(coord(0, 0), coord(0, 0)), "x\ty\nz");
    assert_eq!(copy(coord(1, 0), coord(1, 0)), "NULL");
    assert_eq!(copy(coord(1, 1), coord(1, 1)), "");
    assert_eq!(
        copy(coord(1, 2), coord(0, 0)),
        "\"x\ty\nz\"\t\"say \"\"hi\"\"\"\t42\nNULL\t\t\"a\nb\""
    );
}

#[test]
fn selection_keeps_the_anchor_and_clamps_both_axes() {
    let range = SelectionRange {
        anchor: coord(3, 1),
        focus: coord(1, 2),
    };
    assert_eq!(range.normalized(), (coord(1, 1), coord(3, 2)));
    assert_eq!(range.dimensions(), (3, 2));
    assert!(range.contains(1, 1) && range.contains(3, 2));
    assert!(!range.contains(0, 1) && !range.contains(2, 3));
    assert_eq!(move_focus(range.focus, -5, 8, 4, 5), Some(coord(0, 4)));
    assert_eq!(move_focus(range.focus, 8, -5, 4, 5), Some(coord(3, 0)));
    assert_eq!(
        extend_selection(range, coord(0, 8), 4, 5),
        Some(SelectionRange {
            anchor: coord(3, 1),
            focus: coord(0, 4),
        })
    );
    assert_eq!(
        select_all(4, 5),
        Some(SelectionRange {
            anchor: coord(0, 0),
            focus: coord(3, 4),
        })
    );
    for (rows, cols) in [(0, 0), (0, 1), (1, 0)] {
        assert_eq!(select_all(rows, cols), None);
        assert_eq!(move_focus(range.focus, 1, 1, rows, cols), None);
        assert_eq!(extend_selection(range, coord(1, 1), rows, cols), None);
    }
}

#[test]
fn resized_width_follows_its_key_until_reset_and_scroll_tracks_the_viewport() {
    let mut state = DataGridState::new(
        Arc::new(DataGridSnapshot {
            columns: vec![column("a", 100.), column("b", 80.)],
            ..Default::default()
        }),
        20.,
    );
    state.begin_resize(0, 50.);
    state.update_resize(-100.);
    assert_eq!(state.column_widths[0], 40.);
    state.update_resize(500.);
    assert_eq!(state.column_widths[0], 240.);
    state.update_resize(110.);
    state.finish_resize();
    state.set_snapshot(Arc::default());
    state.set_snapshot(Arc::new(DataGridSnapshot {
        columns: vec![column("b", 90.), column("a", 120.), column("c", 60.)],
        ..Default::default()
    }));
    assert_eq!(state.column_widths, [90., 160., 60.]);
    state.viewport_width = 150.;
    state.set_scroll_x(500.);
    assert_eq!(state.scroll_x, 160.);
    state.reset_column_width(1);
    assert_eq!(state.column_widths, [90., 120., 60.]);
    assert_eq!(state.scroll_x, 120.);
    state.ensure_cell_visible_x(1);
    assert_eq!(state.scroll_x, 90.);
    state.scroll_x_by(-200.);
    assert_eq!(state.scroll_x, 0.);
    state.ensure_cell_visible_x(1);
    assert_eq!(state.scroll_x, 60.);
    state.ensure_cell_visible_x(2);
    assert_eq!(state.scroll_x, 120.);
    let repeated = || {
        Arc::new(DataGridSnapshot {
            columns: vec![column("id", 72.), column("id", 84.)],
            ..Default::default()
        })
    };
    state.set_snapshot(repeated());
    state.begin_resize(1, 0.);
    state.update_resize(20.);
    state.set_snapshot(repeated());
    assert_eq!(state.column_widths, [72., 104.]);
}

#[test]
fn hidden_columns_keep_snapshot_coordinates_across_scrolling_and_reordering() {
    let snapshot = |columns| {
        Arc::new(DataGridSnapshot {
            columns,
            rows: vec![vec![], vec![]],
            ..Default::default()
        })
    };
    let mut state = DataGridState::new(
        snapshot(vec![
            column("a", 80.),
            column("b", 90.),
            column("c", 60.),
            column("d", 100.),
        ]),
        20.,
    );
    state.viewport_width = 100.;
    state.begin_resize(1, 0.);
    state.update_resize(20.);
    state.selection = Some(SelectionRange {
        anchor: coord(0, 0),
        focus: coord(1, 1),
    });
    state.set_hidden_columns(["b".into(), "d".into()].into());
    assert_eq!(state.visible_column_indices(), [0, 2]);
    assert_eq!(state.viewport_columns(100.), (0..2, 0.));
    assert_eq!(
        state.selected_columns(state.select_all_visible().unwrap()),
        &[0, 2]
    );
    let remaining = state.selection.unwrap();
    assert_eq!(remaining.focus, coord(1, 0));
    assert_eq!(state.selected_columns(remaining), &[0]);
    assert_eq!(state.move_focus(coord(0, 0), 1, 1), Some(coord(1, 2)));
    assert_eq!(state.move_focus(coord(1, 2), 0, -1), Some(coord(1, 0)));
    assert_eq!(state.column_x_offset(2), Some(80.));
    assert_eq!(state.max_scroll_x(), 40.);
    state.ensure_cell_visible_x(2);
    assert_eq!(state.scroll_x, 40.);
    assert_eq!(state.hit_test(39.), Some(0));
    assert_eq!(state.hit_test(40.), Some(2));
    state.set_snapshot(snapshot(vec![column("b", 90.), column("c", 60.)]));
    assert_eq!(state.scroll_x, 0.);
    assert_eq!(state.hit_test(0.), Some(1));
    state.set_hidden_columns(["b".into(), "c".into()].into());
    assert_eq!(state.selection, None);
    assert_eq!(state.select_all_visible(), None);
    assert_eq!(state.hit_test(0.), None);
    assert_eq!(state.move_focus(coord(0, 0), 0, 1), None);
    state.set_hidden_columns(Default::default());
    assert_eq!(state.column_widths, [110., 60.]);

    let wide = Arc::new(DataGridSnapshot {
        columns: (0..2000)
            .map(|i| DataGridColumn {
                key: format!("col{i}").into(),
                ..column("wide", 100.)
            })
            .collect(),
        ..Default::default()
    });
    let mut wide = DataGridState::new(wide, 20.);
    assert_eq!(wide.viewport_columns(1000.), (0..10, 0.));
    wide.viewport_width = 1000.;
    wide.set_scroll_x(100050.);
    assert_eq!(wide.viewport_columns(1000.), (1000..1011, -50.));
    assert_eq!(wide.hit_test(50.), Some(1001));
    wide.set_hidden_columns((1..1999).map(|i| format!("col{i}").into()).collect());
    assert_eq!(wide.visible_columns(), &[0, 1999]);
    assert_eq!(wide.hit_test(150.), Some(1999));
}

#[test]
fn refreshed_rows_keep_the_scroll_anchor_and_offscreen_height_hints() {
    let snapshot = |ids: &[u32]| {
        Arc::new(DataGridSnapshot {
            columns: vec![column("id", 80.)],
            rows: ids
                .iter()
                .map(|id| vec![DataGridCell::from_json(&json!(id))])
                .collect(),
            row_keys: ids.iter().map(|id| Some(json!(id))).collect(),
            ..Default::default()
        })
    };
    let mut state = DataGridState::new(snapshot(&[1, 2]), 20.);
    state.selection = Some(SelectionRange {
        anchor: coord(1, 0),
        focus: coord(1, 0),
    });
    state.list_state.scroll_to(ListOffset {
        item_ix: 1,
        offset_in_item: px(3.),
    });
    state.set_snapshot(snapshot(&[3, 1, 2, 4, 5]));
    assert_eq!(state.selection.unwrap().focus, coord(2, 0));
    assert_eq!(state.list_state.logical_scroll_top().item_ix, 2);
    state.list_state.scroll_by(px(20.));
    let top = state.list_state.logical_scroll_top();
    assert_eq!((top.item_ix, top.offset_in_item), (3, px(3.)));
    state.set_snapshot(snapshot(&[4, 5]));
    assert_eq!(state.selection, None);
    assert_eq!(state.list_state.item_count(), 2);
    assert_eq!(state.list_state.logical_scroll_top().item_ix, 0);
}

#[test]
fn third_sort_request_clears_the_column_sort() {
    use DataGridSortDirection::{Asc, Desc};
    let next = DataGridSortDirection::next;
    assert_eq!(next(None), Some(Asc));
    assert_eq!(next(Some(Asc)), Some(Desc));
    assert_eq!(next(Some(Desc)), None);
    let mut state = DataGridState::new(
        Arc::new(DataGridSnapshot {
            columns: vec![column("id", 100.), column("label", 160.)],
            ..Default::default()
        }),
        20.,
    );
    state.viewport_width = 120.;
    state.set_scroll_x(85.);
    let key = gpui::SharedString::from("id");
    let request = state.sort_request(&key);
    assert_eq!(state.sort_request(&key), request);
    assert_eq!(state.sort, None);
    state.replace_snapshot(
        Arc::new(DataGridSnapshot {
            columns: vec![column("id", 75.), column("label", 90.)],
            sort: request,
            ..Default::default()
        }),
        true,
    );
    assert_eq!(state.column_widths, [100., 160.]);
    assert_eq!(state.scroll_x, 85.);
    assert_eq!(state.sort_request(&key).unwrap().direction, Desc);
}

#[gpui::test]
fn editing_and_copy_respect_nulls_hidden_columns_and_focus(cx: &mut gpui::TestAppContext) {
    use std::{cell::RefCell, rc::Rc};
    let mut name = column("name", 120.);
    name.editable = true;
    let snapshot = Arc::new(DataGridSnapshot {
        columns: vec![name, column("secret", 80.), column("count", 70.)],
        rows: vec![vec![json!(null), json!("hidden"), json!(7)]]
            .into_iter()
            .map(|row| row.iter().map(DataGridCell::from_json).collect())
            .collect(),
        ..Default::default()
    });
    let (grid, cx) = cx.add_window_view(|_, cx| {
        DataGridView::new(
            snapshot,
            oxideterm_theme::default_tokens(),
            "monospace".into(),
            Some(200.),
            DataGridLabels {
                counts: "1 × 3".into(),
                selected: "{{count}}".into(),
            },
            cx,
        )
    });
    let edits = Rc::new(RefCell::new(Vec::new()));
    let log = edits.clone();
    let _sub = cx.update(|w, app| {
        let sub = app.subscribe(&grid, move |_, event: &DataGridEvent, _| {
            if let DataGridEvent::CellEdited { row, col, value } = event {
                log.borrow_mut().push((*row, *col, value.clone()));
            }
        });
        grid.update(app, |g, cx| {
            g.set_hidden_columns(["secret".into()].into(), cx);
            g.start_editing_cell(0, 0, w, cx);
        });
        sub
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.update(|w, app| grid.update(app, |g, cx| g.start_editing_cell(0, 0, w, cx)));
    cx.run_until_parked();
    cx.update(|w, app| {
        w.draw(app).clear(app);
        app.write_to_clipboard(gpui::ClipboardItem::new_string("first\r\nsecond".into()));
    });
    cx.simulate_keystrokes("secondary-v");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        &*edits.borrow(),
        &[(0, 0, Some(gpui::SharedString::from("first\r\nsecond")))]
    );
    cx.update(|w, app| grid.update(app, |g, cx| g.start_editing_cell(99, 0, w, cx)));
    cx.run_until_parked();
    let prior = cx.update(|_, app| GridCopyTicket::begin(app));
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    cx.run_until_parked();
    cx.update(|_, app| {
        assert!(!prior.current(app));
        assert_eq!(
            app.read_from_clipboard().unwrap().text().as_deref(),
            Some("NULL\t7")
        )
    });
}

#[gpui::test]
fn resize_guide_spans_the_grid_and_keeps_the_editor_active(cx: &mut gpui::TestAppContext) {
    use crate::view::{GRID_HEADER_HEIGHT, GRID_ROW_HEIGHT};
    use gpui::{MouseButton, point};
    use oxideterm_gpui_ui::surface::color_with_alpha;

    let tokens = oxideterm_theme::default_tokens();
    let ui = tokens.ui;
    let hover = gpui::Background::from(color_with_alpha(ui.accent, 0x99));
    let active = gpui::Background::from(gpui::rgb(ui.accent));
    let tint = gpui::Background::from(color_with_alpha(
        ui.accent,
        if ui.is_light() { 0x09 } else { 0x0c },
    ));
    let first_width = 100.;
    let snapshot = Arc::new(DataGridSnapshot {
        columns: vec![
            DataGridColumn {
                editable: true,
                ..column("name", first_width)
            },
            column("id", 90.),
        ],
        rows: (0..12)
            .map(|i| {
                vec![
                    DataGridCell::from_json(&json!("abc")),
                    DataGridCell::from_json(&json!(i)),
                ]
            })
            .collect(),
        show_row_numbers: true,
        ..Default::default()
    });
    let (grid, cx) = cx.add_window_view(|_, cx| {
        DataGridView::new(
            snapshot,
            tokens,
            "monospace".into(),
            Some(240.),
            DataGridLabels {
                counts: "12 × 2".into(),
                selected: "{{count}}".into(),
            },
            cx,
        )
    });
    cx.update(|w, app| grid.update(app, |g, cx| g.start_editing_cell(0, 0, w, cx)));
    // Locate the focused header before hovering: the row-number gutter can change width.
    let header_right = cx.update(|w, app| {
        w.draw(app).clear(app);
        let scale = w.scale_factor();
        let inside = point(px(95.), px(GRID_HEADER_HEIGHT * 0.5)).scale(scale);
        let header = w
            .painted_quads()
            .into_iter()
            .find(|q| q.bounds.size.width.0 == first_width * scale && q.bounds.contains(&inside))
            .expect("focused first header");
        header.bounds.right().0 / scale
    });
    let handle = point(px(header_right - 3.), px(GRID_HEADER_HEIGHT * 0.5));
    let target = point(handle.x + px(40.), px(124.));
    cx.simulate_mouse_move(handle, None, Default::default());
    let edge = cx.update(|w, app| {
        w.draw(app).clear(app);
        let scale = w.scale_factor();
        let guide = w
            .painted_quads()
            .into_iter()
            .find(|q| q.background == hover && q.bounds.size.height.0 > 160. * scale)
            .expect("hover guide")
            .bounds;
        assert_eq!(guide.size.width.0, scale);
        assert_eq!(guide.right().0, header_right * scale);
        assert!(guide.top().0 < 3. * scale && guide.bottom().0 < 216. * scale);
        guide.right().0
    });
    cx.simulate_mouse_down(handle, MouseButton::Left, Default::default());
    cx.update(|w, app| w.draw(app).clear(app));
    cx.simulate_mouse_move(target, MouseButton::Left, Default::default());
    cx.update(|w, app| {
        w.draw(app).clear(app);
        let scale = w.scale_factor();
        let quads = w.painted_quads();
        let guide = quads
            .iter()
            .find(|q| q.background == active && q.bounds.size.height.0 > 160. * scale)
            .expect("drag guide")
            .bounds;
        assert_eq!(guide.size.width.0, 2. * scale);
        assert_eq!(guide.right().0, edge + 40. * scale);
        let tinted = |x, y| {
            quads.iter().any(|q| {
                q.background == tint && q.bounds.contains(&point(px(x), px(y)).scale(scale))
            })
        };
        assert!(tinted(95., 124.));
        assert!(!tinted(95., GRID_HEADER_HEIGHT + GRID_ROW_HEIGHT * 0.5));
        assert!(!tinted(22., 124.) && !tinted(200., 124.));
    });
    cx.simulate_mouse_up(target, MouseButton::Left, Default::default());
    cx.update(|w,app| {
        w.draw(app).clear(app);
        assert!(grid.read(app).is_editing());
        assert!(!w.painted_quads().iter().any(|q| q.bounds.contains(&target.scale(w.scale_factor())) && q.background == tint));
    });
    cx.simulate_mouse_move(point(target.x, handle.y), None, Default::default());
    cx.update(|w, app| {
        w.draw(app).clear(app);
        assert!(
            w.painted_quads()
                .iter()
                .any(|q| q.background == hover
                    && q.bounds.right().0 == edge + 40. * w.scale_factor())
        );
    });
}

#[gpui::test]
fn wide_grid_formats_the_viewport_and_cancels_a_drag_at_its_anchor(cx: &mut gpui::TestAppContext) {
    use gpui::{MouseButton, point};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Numbers(AtomicUsize);
    impl DataGridSource for Numbers {
        fn row_count(&self) -> usize {
            5000
        }
        fn cell(&self, row: usize, col: usize, _: &DataGridColumn) -> Option<DataGridCell> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Some(DataGridCell::from_json(&json!(row * 100 + col)))
        }
    }

    let source = Arc::new(Numbers(AtomicUsize::new(0)));
    let snapshot = Arc::new(DataGridSnapshot {
        columns: (0..100)
            .map(|i| DataGridColumn {
                key: format!("c{i}").into(),
                ..column("n", 100.)
            })
            .collect(),
        source: Some(source.clone()),
        ..Default::default()
    });
    let (_grid, cx) = cx.add_window_view(|_, cx| {
        DataGridView::new(
            snapshot,
            oxideterm_theme::default_tokens(),
            "monospace".into(),
            Some(240.),
            DataGridLabels {
                counts: "".into(),
                selected: "".into(),
            },
            cx,
        )
    });
    cx.update(|window, app| window.draw(app).clear(app));
    let calls = source.0.load(Ordering::Relaxed);
    eprintln!("5000 × 100: {calls} cell conversions on initial draw");
    assert!(
        (1..500).contains(&calls),
        "unexpected cell conversions: {calls}"
    );

    let start = point(px(30.), px(76.));
    let end = point(px(230.), px(2000.));
    let pointer = point(px(30.), px(12.));
    cx.simulate_mouse_move(pointer, None, Default::default());
    cx.update(|window, app| {
        window.draw(app).clear(app);
        let hover = oxideterm_gpui_ui::surface::control_soft_hover_color(
            &oxideterm_theme::default_tokens(),
        );
        let point = pointer.scale(window.scale_factor());
        let quads = window.painted_quads();
        let painted = quads
            .iter()
            .find(|q| q.background == gpui::Background::from(hover) && q.bounds.contains(&point))
            .unwrap_or_else(|| {
                panic!(
                    "missing header hover at {point:?}: {:?}",
                    quads
                        .iter()
                        .filter(|q| q.bounds.contains(&point))
                        .map(|q| (q.bounds, q.background.as_solid()))
                        .collect::<Vec<_>>()
                )
            });
        assert_eq!(painted.bounds.size.width.0, 100. * window.scale_factor());
    });
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_keystrokes("ctrl-c");
    let anchor = cx.update(|_, app| app.read_from_clipboard().unwrap().text().unwrap());
    assert_eq!(anchor.parse::<usize>().unwrap() % 100, 0);
    cx.update(|window, app| window.draw(app).clear(app));
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    cx.simulate_keystrokes("ctrl-c");
    cx.update(|_, app| {
        let text = app.read_from_clipboard().unwrap().text().unwrap();
        assert!(text.lines().count() > 2, "drag must reach the lower edge");
        assert_eq!(text.lines().next().unwrap().split('\t').count(), 3);
    });
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    cx.simulate_keystrokes("ctrl-c");
    cx.update(|_, app| assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), anchor));
}
