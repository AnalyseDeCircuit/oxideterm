// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    TerminalCommandSenderDocumentSnapshot, TerminalCommandSenderEntity,
    dock::{self, TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT},
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::text_input::{
    TextInputAnchor, TextInputAnchorId, TextInputView, text_input_anchor_probe,
    text_input_with_viewport_and_ghost_text,
};
use oxideterm_theme::ThemeTokens;
use std::ops::Range;
use zeroize::Zeroizing;

pub struct CompactFrame {
    pub tokens: ThemeTokens,
    pub background: Rgba,
    pub quick: Option<bool>,
    pub menu: Option<AnyElement>,
    pub anchor_id: TextInputAnchorId,
    pub caret_visible: bool,
    pub selected_range: Option<Range<usize>>,
    pub active_offset: Option<usize>,
    pub marked_text: Option<Zeroizing<String>>,
    pub ghost_text: Option<String>,
    pub font: SharedString,
    pub font_size: f32,
}

pub trait CompactHost: Sized + 'static {
    fn compact_frame(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> CompactFrame;
    fn focus_input(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>);
    fn drag_input(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>);
    fn update_anchor(&mut self, anchor: TextInputAnchor, cx: &mut Context<Self>);
    fn compact_toolbar_action(
        &mut self,
        action: crate::toolbar::ToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn submit_compact(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

struct CompactView<H: 'static> {
    owner: WeakEntity<H>,
    model: Entity<TerminalCommandSenderEntity>,
    _changes: Subscription,
}

// The window only owns layout and focus. Using keyed window state for the
// compact view itself would forward every draft notification to its parent.
pub struct SenderViews<H: 'static> {
    compact: std::cell::OnceCell<Entity<CompactView<H>>>,
    _chrome: Subscription,
}
impl<H: CompactHost> SenderViews<H> {
    pub fn new(model: &Entity<TerminalCommandSenderEntity>, cx: &mut Context<H>) -> Self {
        let mut chrome = model.read(cx).chrome_state();
        let changes = cx.observe(model, move |_, model, cx| {
            let next = model.read(cx).chrome_state();
            if next != chrome {
                chrome = next;
                cx.notify();
            }
        });
        Self {
            compact: std::cell::OnceCell::new(),
            _chrome: changes,
        }
    }

    pub fn compact(
        &self,
        model: &Entity<TerminalCommandSenderEntity>,
        cx: &mut Context<H>,
    ) -> AnyElement {
        if !model.read(cx).is_visible() && self.compact.get().is_none() {
            return div().into_any_element();
        }
        self.compact
            .get_or_init(|| {
                let owner = cx.weak_entity();
                cx.new(|cx| {
                    let changes = cx.observe(model, |_, model, cx| {
                        let sender = model.read(cx);
                        if sender.is_visible() && !sender.is_expanded() {
                            cx.notify();
                        }
                    });
                    CompactView {
                        owner,
                        model: model.clone(),
                        _changes: changes,
                    }
                })
            })
            .clone()
            .into_any_element()
    }
}

impl<H: CompactHost> Render for CompactView<H> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(snapshot) = self.model.read(cx).active_document_snapshot() else {
            return div().into_any_element();
        };
        let Ok(frame) = self
            .owner
            .update(cx, |host, cx| host.compact_frame(&snapshot, cx))
        else {
            return div().into_any_element();
        };
        let sender = self.model.read(cx);
        let viewport = sender.active_compact_viewport().unwrap_or_default();
        let owner = self.owner.clone();
        let focus = move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |host, cx| host.focus_input(event, window, cx));
        };
        let drag = self.owner.clone();
        let anchor_owner = self.owner.clone();
        let quick_owner = self.owner.clone();
        let submit_owner = self.owner.clone();
        let has_draft = !sender.active_compact_draft().unwrap_or_default().is_empty();
        let submit_button = frame.tokens.is_modern_shell().then(|| {
            dock::compact_submit_button(&frame.tokens, has_draft, false, move |_, window, cx| {
                let _ = submit_owner.update(cx, |host, cx| host.submit_compact(window, cx));
                cx.stop_propagation();
            })
        });
        let input = text_input_anchor_probe(
            frame.anchor_id,
            text_input_with_viewport_and_ghost_text(
                &frame.tokens,
                TextInputView {
                    value: sender.active_compact_draft().unwrap_or_default(),
                    placeholder: sender.compact_placeholder().to_string(),
                    focused: sender.compact_focused(),
                    caret_visible: frame.caret_visible,
                    secret: false,
                    selected_all: false,
                    selected_range: frame.selected_range,
                    marked_text: frame.marked_text.as_ref().map(|s| s.as_str()),
                },
                &viewport,
                frame.active_offset,
                frame.ghost_text.as_deref(),
            )
            .h(px(TERMINAL_SENDER_COMPACT_EDITOR_HEIGHT))
            .px_0()
            .border_0()
            .rounded_none()
            .bg(rgba(0x00000000))
            .font_family(frame.font)
            .text_size(px(frame.font_size))
            .on_mouse_down(MouseButton::Left, focus.clone())
            .on_mouse_move(move |event, window, cx| {
                let _ = drag.update(cx, |host, cx| host.drag_input(event, window, cx));
            }),
            move |anchor, _, cx| {
                let _ = anchor_owner.update(cx, |host, cx| host.update_anchor(anchor, cx));
            },
        );
        dock::compact_sender(
            &frame.tokens,
            frame.background,
            sender.compact_focused(),
            frame.quick,
            frame.menu,
            input,
            focus,
            move |action, window, cx| {
                let _ = quick_owner.update(cx, |host, cx| {
                    host.compact_toolbar_action(action, window, cx)
                });
            },
            submit_button,
        )
    }
}
