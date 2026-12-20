// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ActiveSessionSidebarViewMode, SessionRequest, tree_view::Dispatch};
use gpui::{prelude::*, *};
use oxideterm_ssh::NodeId;
use oxideterm_theme::ThemeTokens;
#[derive(Clone)]
struct ActiveSessionDrag {
    id: NodeId,
    parent: Option<NodeId>,
    title: String,
    tokens: ThemeTokens,
}

impl Render for ActiveSessionDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_2()
            .rounded(px(self.tokens.radii.sm))
            .bg(rgb(self.tokens.ui.bg_elevated))
            .text_color(rgb(self.tokens.ui.text))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .child(self.title.clone())
    }
}

pub(super) fn reorderable_session_row(
    row: Div,
    id: NodeId,
    parent: Option<NodeId>,
    title: String,
    tokens: ThemeTokens,
    mode: ActiveSessionSidebarViewMode,
    dispatch: Dispatch,
) -> gpui::Stateful<Div> {
    let drag = ActiveSessionDrag {
        id: id.clone(),
        parent: parent.clone(),
        title,
        tokens,
    };
    let drop_id = id.clone();
    let accent = tokens.ui.accent;
    let base = row.id(SharedString::from(format!("session-reorder-{}", id.0)));
    if mode == ActiveSessionSidebarViewMode::Host {
        // Host groups are derived ordering; dragging here would persist
        // synthetic group parents into session_manual_order.
        return base;
    }
    base.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
        .can_drop(move |value, _, _| {
            value
                .downcast_ref::<ActiveSessionDrag>()
                .is_some_and(|drag| drag.parent == parent && drag.id != id)
        })
        .drag_over::<ActiveSessionDrag>(move |style, _, _, _| style.bg(rgba((accent << 8) | 0x26)))
        .on_drop(move |drag: &ActiveSessionDrag, window, cx| {
            dispatch(
                SessionRequest::Reorder(drag.id.clone(), drop_id.clone()),
                window,
                cx,
            );
            cx.stop_propagation();
        })
}
