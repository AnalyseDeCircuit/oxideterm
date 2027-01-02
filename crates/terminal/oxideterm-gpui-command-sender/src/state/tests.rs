use gpui::TestAppContext;
use oxideterm_theme::default_tokens;

use super::*;

fn test_context_menu_labels() -> EditorContextMenuLabels {
    EditorContextMenuLabels {
        copy: "Copy".to_string(),
        cut: "Cut".to_string(),
        paste: "Paste".to_string(),
        select_all: "Select all".to_string(),
    }
}

#[gpui::test]
fn expanded_panel_starts_the_task_selected_in_the_strip(cx: &mut TestAppContext) {
    use crate::{ExpandedSender, SenderAction, SenderPanelFrame};
    use gpui::{IntoElement, ParentElement, Render, Styled, Window, div, px, rgb};
    struct Panel(
        Entity<TerminalCommandSenderEntity>,
        Rc<Cell<Option<TerminalCommandSenderId>>>,
    );
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let selection = self.1.clone();
            let frame = SenderPanelFrame {
                tokens: default_tokens(),
                mono_font: "monospace".into(),
                divider: rgb(0xaaaaaa),
                has_background: false,
                current: "test".into(),
                targets: vec![],
                groups: vec![],
            };
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(ExpandedSender::new(
                    self.0.clone(),
                    frame,
                    oxideterm_i18n::I18n::default(),
                    move |a, _, _| {
                        if let SenderAction::Start(id) = a {
                            selection.set(Some(id));
                        }
                    },
                ))
        }
    }
    let start = Rc::new(Cell::new(None));
    let model = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Input".into(),
            "Commands".into(),
            test_context_menu_labels(),
            cx,
        )
    });
    let first = model.update(cx, |m, cx| {
        let first = m.active_document_id();
        m.set_expanded(true, cx);
        m.add_document(cx);
        first
    });
    let (_, w) = cx.add_window_view(|_, _| Panel(model.clone(), start.clone()));
    w.simulate_resize(gpui::size(px(900.), px(450.)));
    w.update(|w, app| w.draw(app).clear(app));
    let tab = w.debug_bounds("sender-task-1").unwrap();
    w.simulate_click(tab.center(), Default::default());
    w.update(|w, app| w.draw(app).clear(app));
    let run = w.debug_bounds("sender-run-action").unwrap();
    assert!(run.top() > tab.bottom());
    assert_eq!(start.get(), None);
    w.simulate_click(run.center(), Default::default());
    assert_eq!(start.get(), Some(first));
}

#[gpui::test]
fn selected_target_receives_raw_frames_until_the_original_task_stops(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".into(),
            "Commands".into(),
            test_context_menu_labels(),
            cx,
        )
    });
    let writes = Rc::new(std::cell::RefCell::new(Vec::new()));
    let candidates = [PaneId(8), PaneId(9)].map(|pane_id| {
        let writes = writes.clone();
        TerminalCommandSenderTarget {
            pane_id,
            write: Rc::new(move |frame, _| {
                let TerminalSenderFrame::RawBytes(bytes) = frame else {
                    panic!("expected raw bytes")
                };
                writes.borrow_mut().push((pane_id, bytes.to_vec()));
                Some(true)
            }),
        }
    });
    let id = sender.update(cx, |s, cx| {
        let id = s.replace_active_text("0d 00\nff".into(), cx);
        s.set_target_scope(id, TerminalCommandSenderTargetScope::Selected, cx);
        s.toggle_selected_target(id, PaneId(9), cx);
        s.set_input_mode(id, TerminalSenderInputMode::Hex, cx);
        assert!(writes.borrow().is_empty());
        assert!(s.start(id, Some(PaneId(8)), candidates.into(), cx));
        s.add_document(cx);
        id
    });
    cx.run_until_parked();
    assert_eq!(&*writes.borrow(), &[(PaneId(9), vec![13, 0])]);
    sender.update(cx, |s, cx| assert!(s.stop(id, cx)));
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(&*writes.borrow(), &[(PaneId(9), vec![13, 0])]);
}

#[test]
fn plan_errors_map_without_retaining_input_details() {
    assert_eq!(
        plan_failure(TerminalSenderPlanError::InvalidHexDigit),
        TerminalCommandSenderFailure::InvalidHex
    );
    assert_eq!(
        plan_failure(TerminalSenderPlanError::EmptyInput),
        TerminalCommandSenderFailure::EmptyInput
    );
}

#[gpui::test]
fn compact_and_expanded_inputs_sync_only_when_layout_changes(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".to_string(),
            "Commands".to_string(),
            test_context_menu_labels(),
            cx,
        )
    });
    sender.update(cx, |sender, cx| {
        sender.replace_active_compact_text("echo compact".to_string(), cx);
        sender.set_expanded(true, cx);
    });
    let editor = sender
        .read_with(cx, |sender, _cx| {
            sender
                .active_document_snapshot()
                .map(|snapshot| snapshot.editor)
        })
        .expect("active sender editor");
    assert_eq!(
        editor.read_with(cx, |editor, _cx| editor.buffer().text()),
        "echo compact"
    );

    editor.update(cx, |editor, cx| {
        editor.replace_text_external("echo expanded".to_string(), cx);
    });
    sender.update(cx, |sender, cx| sender.set_expanded(false, cx));
    sender.read_with(cx, |sender, _cx| {
        assert_eq!(sender.active_compact_draft(), Some("echo expanded"));
    });
}

#[gpui::test]
fn multiline_text_auto_expands_compact_sender_and_preserves_lines(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".to_string(),
            "Commands".to_string(),
            test_context_menu_labels(),
            cx,
        )
    });

    sender.update(cx, |sender, cx| {
        sender.replace_active_text("echo single".to_string(), cx);
        assert!(!sender.is_expanded());
        assert_eq!(sender.active_compact_draft(), Some("echo single"));
    });

    let multiline = "vllm serve /models/qwen \\\n  --host 0.0.0.0 \\\n  --port 1234";
    sender.update(cx, |sender, cx| {
        sender.replace_active_text(multiline.to_string(), cx);
        assert!(sender.is_expanded());
    });
    let editor = sender
        .read_with(cx, |sender, _cx| {
            sender
                .active_document_snapshot()
                .map(|snapshot| snapshot.editor)
        })
        .expect("active sender editor");
    assert_eq!(
        editor.read_with(cx, |editor, _cx| editor.buffer().text()),
        multiline
    );

    sender.update(cx, |sender, cx| {
        sender.set_expanded(false, cx);
        sender.replace_active_text("docker run".to_string(), cx);
        assert!(!sender.is_expanded());
        sender.append_active_text("--rm \\\n  alpine", true, cx);
        assert!(sender.is_expanded());
    });
    assert_eq!(
        editor.read_with(cx, |editor, _cx| editor.buffer().text()),
        "docker run --rm \\\n  alpine"
    );
}

#[gpui::test]
fn compact_suggestion_selection_starts_at_the_directional_edge(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".to_string(),
            "Commands".to_string(),
            test_context_menu_labels(),
            cx,
        )
    });

    sender.update(cx, |sender, cx| {
        let mode = CompactSuggestionMode::History;
        assert_eq!(
            sender.move_compact_suggestion_selection(3, true, mode, cx),
            Some(0)
        );
        assert_eq!(
            sender.move_compact_suggestion_selection(3, true, mode, cx),
            Some(1)
        );
        assert_eq!(
            sender.move_compact_suggestion_selection(3, false, mode, cx),
            Some(0)
        );
        sender.dismiss_compact_suggestions();
        assert_eq!(
            sender.move_compact_suggestion_selection(3, false, mode, cx),
            Some(2)
        );
    });
}

#[gpui::test]
fn set_visible_toggles_visibility_without_collapsing_expanded_sender(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".to_string(),
            "Commands".to_string(),
            test_context_menu_labels(),
            cx,
        )
    });

    sender.update(cx, |sender, cx| {
        assert!(sender.is_visible());
        assert!(!sender.set_visible(false, cx));
        assert!(!sender.is_visible());
        assert!(!sender.set_visible(false, cx));
        assert!(sender.set_visible(true, cx));
        assert!(sender.is_visible());
        assert!(!sender.is_expanded());

        sender.set_expanded(true, cx);
        assert!(sender.is_expanded());
        // Calling set_visible(true) when already expanded must keep expanded layout.
        assert!(sender.set_visible(true, cx));
        assert!(sender.is_expanded());
        assert!(!sender.set_visible(false, cx));
        assert!(!sender.is_visible());
    });
}

#[gpui::test]
fn added_sender_document_inherits_synced_editor_appearance(cx: &mut TestAppContext) {
    let sender = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Command".to_string(),
            "Commands".to_string(),
            test_context_menu_labels(),
            cx,
        )
    });

    sender.update(cx, |sender, cx| {
        sender.sync_editor_appearance(
            default_tokens(),
            "JetBrains Mono".to_string(),
            16.0,
            1.5,
            true,
            cx,
        );
        sender.set_expanded(true, cx);
        sender.add_document(cx);
    });

    let docs = sender.read_with(cx, |sender, _| sender.document_snapshots());
    assert_eq!(docs.len(), 2);
    let first_line_height = docs[0]
        .editor
        .read_with(cx, |editor, _| editor.line_height());
    let second_line_height = docs[1]
        .editor
        .read_with(cx, |editor, _| editor.line_height());
    assert!((first_line_height - 24.0).abs() < 0.01);
    assert!((second_line_height - first_line_height).abs() < 0.01);
}

#[gpui::test]
fn syntax_highlight_picker_opens_and_updates_active_sender(cx: &mut TestAppContext) {
    use crate::dock::{DockGutterBackdrop, DockMeasurements, SenderLayout};
    use crate::{ExpandedSender, SenderPanelFrame};
    use gpui::{IntoElement, Render, Styled, Window, div, px, rgb};
    struct Panel(Entity<TerminalCommandSenderEntity>, DockMeasurements);
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut tokens = default_tokens();
            tokens.apply_shell_style(oxideterm_theme::UiShellStyle::Modern);
            let layout = SenderLayout::read(self.0.read(cx));
            let frame = SenderPanelFrame {
                tokens,
                mono_font: "monospace".into(),
                divider: rgb(0xaaaaaa),
                has_background: false,
                current: "test".into(),
                targets: vec![],
                groups: vec![],
            };
            let sender = layout.reveal(
                tokens,
                layout.expanded_panel(
                    &tokens,
                    rgb(0xaaaaaa),
                    false,
                    self.0.clone(),
                    ExpandedSender::new(
                        self.0.clone(),
                        frame,
                        oxideterm_i18n::I18n::default(),
                        |_, _, _| {},
                    )
                    .into_any_element(),
                    |_, _, _| {},
                    |_, _, _| {},
                ),
            );
            let bottom = self.1.stack(
                &tokens,
                DockGutterBackdrop::Opaque,
                None,
                div().h(px(30.)).into_any_element(),
                div().into_any_element(),
                sender,
            );
            self.1
                .clone()
                .wrap(div().size_full().bg(rgb(0x111111)), bottom, |el| el)
        }
    }
    let model = cx.new(|cx| {
        TerminalCommandSenderEntity::new(
            default_tokens(),
            "Input".into(),
            "Commands".into(),
            test_context_menu_labels(),
            cx,
        )
    });
    let dock = DockMeasurements::new(
        Rc::new(Cell::new(500.0)),
        model.read_with(cx, |m, _| m.available_height.clone()),
    );
    let (_, w) = cx.add_window_view(|_, _| Panel(model.clone(), dock));
    w.simulate_resize(gpui::size(px(900.), px(600.)));
    w.update(|w, app| w.draw(app).clear(app));
    w.update(|_, app| model.update(app, |m, cx| m.set_expanded(true, cx)));
    for _ in 0..30 {
        w.executor().advance_clock(Duration::from_millis(32));
        w.update(|w, app| w.draw(app).clear(app));
    }
    let trigger = w
        .debug_bounds("terminal-sender-syntax-trigger")
        .expect("syntax trigger bounds");
    assert!(trigger.size.width > px(10.0) && trigger.size.height > px(10.0));
    w.simulate_click(trigger.center(), Default::default());
    for _ in 0..15 {
        w.executor().advance_clock(Duration::from_millis(32));
        w.update(|w, app| w.draw(app).clear(app));
    }
    let menu = w
        .debug_bounds("terminal-sender-syntax-menu")
        .expect("syntax menu bounds");
    w.update(|w, _| {
        let scene = w.rendered_scene();
        let scale = w.scale_factor();
        let menu_quads = scene
            .quads
            .iter()
            .filter(|q| {
                q.bounds.origin.x >= (menu.left() - px(4.)).scale(scale)
                    && q.bounds.origin.y >= (menu.top() - px(4.)).scale(scale)
                    && q.bounds.right() <= (menu.right() + px(4.)).scale(scale)
                    && q.bounds.bottom() <= (menu.bottom() + px(4.)).scale(scale)
            })
            .count();
        assert!(menu_quads > 0);
    });
    // Click the third option (Plain = 0, Bash = 1, Zsh = 2) inside the popup.
    let option_point = gpui::point(menu.left() + px(40.0), menu.top() + px(70.0));
    w.simulate_click(option_point, Default::default());
    w.update(|w, app| w.draw(app).clear(app));
    let lang = w.update(|_, app| {
        model
            .read(app)
            .active_document_snapshot()
            .and_then(|d| d.syntax_language)
    });
    assert_eq!(lang, Some(LanguageId::Zsh));
    assert!(w.debug_bounds("terminal-sender-syntax-menu").is_none());
}
