use std::cell::{Cell, RefCell};

use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    StyledText, TextLayout, TextRun, Window, div, font, prelude::FluentBuilder, px, rgb,
};
use oxideterm_gpui_ui::{
    scroll::ScrollableElement,
    tauri_ui_font_family,
    text_input::{TextInputAnchor, text_input_anchor_probe},
    text_selection::selectable_text_hit_target,
};

use super::WorkspaceApp;
use super::ime::WorkspaceImeTarget;
use oxideterm_gpui_ui::text_selection::{
    drag,
    fragments::{FragmentUpdate as SelectableTextFragmentUpdate, GroupIndex},
};

pub(crate) trait SelectableTextScrollExt:
    StatefulInteractiveElement + ScrollableElement + Sized
{
    fn selectable_overflow_y_scroll(self, handle: &ScrollHandle) -> Self {
        self.overflow_y_scroll().track_scroll(handle)
    }
}

impl<T> SelectableTextScrollExt for T where T: StatefulInteractiveElement + ScrollableElement + Sized
{}

#[derive(Clone)]
pub(super) struct SelectableTextRenderState {
    workspace: gpui::WeakEntity<WorkspaceApp>,
    ui_font_family: SharedString,
    accent: u32,
    active_group_selection: Option<(u64, Range<usize>)>,
    fragments: Option<Rc<GroupIndex>>,
    pending_updates: Rc<RefCell<SelectableTextFrameUpdates>>,
    flush_scheduled: Rc<Cell<bool>>,
}

#[derive(Default)]
pub(super) struct SelectableTextFrameUpdates {
    anchors: Vec<SelectableTextAnchorUpdate>,
    fragments: Vec<SelectableTextFragmentUpdate>,
}

struct SelectableTextAnchorUpdate {
    id: u64,
    value: String,
    layout: TextLayout,
    anchor: TextInputAnchor,
}

fn begin_selectable_text_frame_flush(flush_scheduled: &Cell<bool>) -> bool {
    !flush_scheduled.replace(true)
}

fn schedule_selectable_text_frame_flush(
    workspace: gpui::WeakEntity<WorkspaceApp>,
    pending_updates: Rc<RefCell<SelectableTextFrameUpdates>>,
    flush_scheduled: Rc<Cell<bool>>,
    window: &mut Window,
    cx: &mut App,
) {
    if !begin_selectable_text_frame_flush(&flush_scheduled) {
        return;
    }

    // Prepaint must not re-enter WorkspaceApp. All regular and virtual-list
    // anchors reported by this frame are committed in one deferred update.
    window.defer(cx, move |_window, cx| {
        flush_scheduled.set(false);
        let updates = std::mem::take(&mut *pending_updates.borrow_mut());
        let _ = workspace.update(cx, |this, cx| {
            this.apply_selectable_text_frame_updates(updates, cx);
        });
    });
}

pub(super) fn selectable_text_id(scope: &str, key: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    scope.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn selectable_document_group_id() -> u64 {
    selectable_text_id("workspace-selectable-document", 0usize)
}

impl WorkspaceApp {
    pub(super) fn begin_selectable_text_frame(&mut self) {
        self.selectable_text_fragments.begin_frame();
    }

    pub(super) fn stop_selectable_text_autoscroll(&mut self) {
        self.selectable_text_scroll.stop();
    }

    pub(super) fn selectable_text_scroll_handle(&self, key: impl Into<String>) -> ScrollHandle {
        self.selectable_text_scroll.handle(key)
    }

    pub(super) fn update_selectable_text_autoscroll(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.read_only_selection_drag_active() {
            self.stop_selectable_text_autoscroll();
            return;
        }

        if self.apply_selectable_text_autoscroll(position, cx) {
            self.selectable_text_scroll
                .schedule(position, cx, Self::continue_drag_scroll);
            cx.notify();
        } else {
            self.stop_selectable_text_autoscroll();
        }
    }

    fn continue_drag_scroll(&mut self, cx: &mut Context<Self>) {
        let Some(position) = self.selectable_text_scroll.take_tick() else {
            return;
        };
        // Stop ticking at the boundary or when the pointer leaves the edge zone.
        // A subsequent pointer move can restart the gesture without a polling timer.
        if self.read_only_selection_drag_active()
            && self.apply_selectable_text_autoscroll(position, cx)
        {
            self.update_read_only_selection_drag_at_position(position, cx);
            if self.read_only_selection_drag_active() {
                self.selectable_text_scroll
                    .schedule(position, cx, Self::continue_drag_scroll);
            }
        }
    }

    fn apply_selectable_text_autoscroll(
        &mut self,
        position: Point<Pixels>,
        cx: &Context<Self>,
    ) -> bool {
        let mut scrolled = false;
        if let Some(delta) = self.selectable_text_ai_chat_autoscroll_delta(position, cx) {
            self.ai
                .state
                .read(cx)
                .chat_ui()
                .message_list_state
                .scroll_by(px(delta));
            scrolled = true;
        }

        // IDE page entities own their scroll state; the root selection adapter
        // borrows those handles only while applying a drag-autoscroll tick.
        let page_handles = {
            let file_manager = self.file_manager.read(cx);
            let sftp = self.sftp_view().read(cx);
            [
                file_manager.preview_document_scroll.clone(),
                file_manager.preview_metadata_scroll.clone(),
                sftp.preview_document_scroll.clone(),
                sftp.font_preview_scroll.clone(),
                sftp.drives_scroll.clone(),
            ]
        };
        let diff_scroll = match self.sftp_view().read(cx).dialog() {
            Some(super::sftp::SftpDialog::Diff { view }) => Some(view.read(cx).document_scroll()),
            _ => None,
        };
        scrolled
            | self
                .selectable_text_scroll
                .scroll(position, diff_scroll.into_iter().chain(page_handles))
    }

    fn selectable_text_ai_chat_autoscroll_delta(
        &self,
        position: Point<Pixels>,
        cx: &App,
    ) -> Option<f32> {
        if !self.ai_sidebar_visible() {
            return None;
        }
        let bounds = self
            .ai
            .state
            .read(cx)
            .chat_ui()
            .message_list_state
            .viewport_bounds();
        drag::edge_delta(bounds, position)
    }

    pub(super) fn render_selectable_text_scoped(
        &self,
        scope: &str,
        key: impl Hash,
        text: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        let value = text.to_string();
        self.render_selectable_text(selectable_text_id(scope, (key, value)), text, color, cx)
    }

    pub(super) fn render_selectable_display_text(
        &self,
        scope: &str,
        key: impl Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        self.render_selectable_text_scoped(scope, (key, text.as_str()), text.clone(), color, cx)
    }

    pub(super) fn render_display_text_with_role(
        &self,
        role: SelectableTextRole,
        scope: &str,
        key: impl Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        let value = text.clone();
        let run = self.selectable_plain_text_run(&value, color);
        match role {
            SelectableTextRole::PlainDocument => {
                self.render_selectable_text_scoped(scope, (key, value.as_str()), text, color, cx)
            }
            SelectableTextRole::RowSafe => self.render_selectable_styled_text_in_group_with_role(
                selectable_document_group_id(),
                selectable_text_id(scope, (key, value.as_str())),
                0,
                text.into(),
                vec![run],
                role,
                cx,
            ),
            SelectableTextRole::NonSelectable => render_non_selectable_styled_text(text, vec![run]),
        }
    }

    pub(super) fn render_display_text_with_role_and_alpha(
        &self,
        role: SelectableTextRole,
        scope: &str,
        key: impl Hash,
        text: impl Into<String>,
        color: u32,
        alpha: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        let value = text.clone();
        let run = self.selectable_plain_text_run_with_font_and_alpha(&value, color, None, alpha);
        match role {
            SelectableTextRole::PlainDocument | SelectableTextRole::RowSafe => {
                // Alpha-bearing labels use the styled path so Tauri opacity semantics survive selection.
                self.render_selectable_styled_text_in_group_with_role(
                    selectable_document_group_id(),
                    selectable_text_id(scope, (key, value.as_str())),
                    0,
                    text.into(),
                    vec![run],
                    role,
                    cx,
                )
            }
            SelectableTextRole::NonSelectable => render_non_selectable_styled_text(text, vec![run]),
        }
    }

    pub(super) fn selectable_text_render_state(
        &self,
        cx: &mut Context<Self>,
    ) -> SelectableTextRenderState {
        self.selectable_text_render_state_for_entity(cx.entity(), cx)
    }

    pub(super) fn selectable_text_render_state_for_entity(
        &self,
        workspace: Entity<Self>,
        cx: &App,
    ) -> SelectableTextRenderState {
        let active_group_selection =
            if let Some(WorkspaceImeTarget::ReadOnlyText(group_id)) = self.active_ime_target(cx) {
                self.ime_selected_range_for_target(WorkspaceImeTarget::ReadOnlyText(group_id), cx)
                    .map(|range| (group_id, range))
            } else {
                None
            };
        self.group_render_state(workspace, active_group_selection)
    }
    fn group_render_state(
        &self,
        workspace: Entity<Self>,
        active_group_selection: Option<(u64, Range<usize>)>,
    ) -> SelectableTextRenderState {
        let fragments = active_group_selection
            .as_ref()
            .map(|(id, _)| self.selectable_text_fragments.index(*id));
        SelectableTextRenderState {
            workspace: workspace.downgrade(),
            ui_font_family: tauri_ui_font_family(
                &self.settings_store.settings().appearance.ui_font_family,
            ),
            accent: self.tokens.ui.accent,
            active_group_selection,
            fragments,
            pending_updates: self.selectable_text_pending_updates.clone(),
            flush_scheduled: self.selectable_text_flush_scheduled.clone(),
        }
    }

    pub(super) fn render_row_safe_selectable_display_text_in_group(
        &self,
        group_id: u64,
        scope: &str,
        key: impl Hash,
        order: usize,
        text: impl Into<String>,
        color: u32,
        font_family: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_row_safe_selectable_display_text_in_group_with_alpha(
            group_id,
            scope,
            key,
            order,
            text,
            color,
            1.0,
            font_family,
            cx,
        )
    }

    pub(super) fn render_row_safe_selectable_display_text_in_group_with_alpha(
        &self,
        group_id: u64,
        scope: &str,
        key: impl Hash,
        order: usize,
        text: impl Into<String>,
        color: u32,
        alpha: f32,
        font_family: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        let fragment_id = selectable_text_id(scope, (key, text.as_str()));
        let run =
            self.selectable_plain_text_run_with_font_and_alpha(&text, color, font_family, alpha);
        self.render_selectable_styled_text_in_group_with_role(
            group_id,
            fragment_id,
            order,
            text.into(),
            vec![run],
            SelectableTextRole::RowSafe,
            cx,
        )
    }

    pub(super) fn begin_selectable_text_group_from_mouse_down(
        &mut self,
        group_id: u64,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.blur_text_inputs(cx);
        window.focus(&self.focus_handle, cx);
        self.begin_ime_selection_from_mouse_down(
            WorkspaceImeTarget::ReadOnlyText(group_id),
            event,
            window,
            cx,
        )
    }

    pub(super) fn render_selectable_text(
        &self,
        id: u64,
        text: impl Into<SharedString>,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_selectable_text_with_style(id, text, color, None, cx)
    }

    pub(super) fn render_selectable_text_with_style(
        &self,
        id: u64,
        text: impl Into<SharedString>,
        color: u32,
        selected_range_override: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = text.into();
        let value = text.to_string();
        if selected_range_override.is_none() {
            let run = self.selectable_plain_text_run(&value, color);
            return self.render_selectable_styled_text_in_group(
                selectable_document_group_id(),
                id,
                0,
                text,
                vec![run],
                cx,
            );
        }

        let target = WorkspaceImeTarget::ReadOnlyText(id);
        let selection_range = selected_range_override.or_else(|| {
            self.ime_selected_range_for_target(target, cx)
                .filter(|range| range.start < range.end)
        });
        let workspace = cx.entity();
        let pending_updates = self.selectable_text_pending_updates.clone();
        let flush_scheduled = self.selectable_text_flush_scheduled.clone();
        let value_for_anchor = value.clone();
        let value_for_mouse = value.clone();
        let run = self.selectable_plain_text_run(&value, color);
        let runs = selection_range
            .map(|range| {
                selected_text_runs(
                    &value,
                    std::slice::from_ref(&run),
                    range,
                    selection_bg(self.tokens.ui.accent),
                )
            })
            .unwrap_or_else(|| vec![run]);
        let styled_text = StyledText::new(text).with_runs(runs);
        let layout = styled_text.layout().clone();
        let hit_target = selectable_text_hit_target(
            layout.clone(),
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.selectable_text_values
                    .insert(id, value_for_mouse.clone());
                this.blur_text_inputs(cx);
                window.focus(&this.focus_handle, cx);
                if this.begin_ime_selection_from_mouse_down(target, event, window, cx) {
                    cx.stop_propagation();
                }
            }),
        );

        text_input_anchor_probe(
            target.anchor_id(),
            div()
                .relative()
                .min_w(px(0.0))
                .text_color(rgb(color))
                .child(styled_text)
                .child(hit_target)
                .on_mouse_move(
                    cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                        this.update_ime_selection_drag_from_mouse_move(event, window, cx);
                    }),
                ),
            move |anchor, window: &mut Window, cx| {
                pending_updates
                    .borrow_mut()
                    .anchors
                    .push(SelectableTextAnchorUpdate {
                        id,
                        value: value_for_anchor,
                        layout,
                        anchor,
                    });
                schedule_selectable_text_frame_flush(
                    workspace.downgrade(),
                    pending_updates,
                    flush_scheduled,
                    window,
                    cx,
                );
            },
        )
        .into_any_element()
    }

    fn selectable_plain_text_run(&self, value: &str, color: u32) -> TextRun {
        self.selectable_plain_text_run_with_font(value, color, None)
    }

    fn selectable_plain_text_run_with_font(
        &self,
        value: &str,
        color: u32,
        font_family: Option<SharedString>,
    ) -> TextRun {
        self.selectable_plain_text_run_with_font_and_alpha(value, color, font_family, 1.0)
    }

    fn selectable_plain_text_run_with_font_and_alpha(
        &self,
        value: &str,
        color: u32,
        font_family: Option<SharedString>,
        alpha: f32,
    ) -> TextRun {
        let mut color: Hsla = rgb(color).into();
        color.a = alpha.clamp(0.0, 1.0);
        TextRun {
            len: value.len(),
            font: font(font_family.unwrap_or_else(|| {
                tauri_ui_font_family(&self.settings_store.settings().appearance.ui_font_family)
            })),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        }
    }

    pub(super) fn render_selectable_styled_text_in_group(
        &self,
        group_id: u64,
        fragment_id: u64,
        order: usize,
        text: SharedString,
        runs: Vec<TextRun>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_selectable_styled_text_in_group_with_role(
            group_id,
            fragment_id,
            order,
            text,
            runs,
            SelectableTextRole::PlainDocument,
            cx,
        )
    }

    fn render_selectable_styled_text_in_group_with_role(
        &self,
        group_id: u64,
        fragment_id: u64,
        order: usize,
        text: SharedString,
        runs: Vec<TextRun>,
        role: SelectableTextRole,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if role == SelectableTextRole::NonSelectable {
            return render_non_selectable_styled_text(text.to_string(), runs);
        }
        let selection = self
            .ime_selected_range_for_target(WorkspaceImeTarget::ReadOnlyText(group_id), cx)
            .map(|range| (group_id, range));
        self.group_render_state(cx.entity(), selection)
            .render_styled_text_in_group(
                role,
                group_id,
                fragment_id,
                order,
                text,
                runs,
                Vec::new(),
                false,
            )
    }

    fn update_selectable_text_anchor(
        &mut self,
        id: u64,
        value: String,
        layout: TextLayout,
        anchor: TextInputAnchor,
        cx: &mut Context<Self>,
    ) {
        let changed = self
            .selectable_text_values
            .get(&id)
            .is_none_or(|stored| stored != &value);
        if changed {
            self.selectable_text_values.insert(id, value);
        }
        self.selectable_text_layouts.insert(id, layout);
        self.update_text_input_anchor(anchor, cx);
    }

    fn apply_selectable_text_frame_updates(
        &mut self,
        updates: SelectableTextFrameUpdates,
        cx: &mut Context<Self>,
    ) {
        for update in updates.anchors {
            self.update_selectable_text_anchor(
                update.id,
                update.value,
                update.layout,
                update.anchor,
                cx,
            );
        }
        if updates.fragments.is_empty() {
            return;
        }
        let active_group = match self.active_ime_target(cx) {
            Some(WorkspaceImeTarget::ReadOnlyText(group_id)) => Some(group_id),
            _ => None,
        };
        if self.selectable_text_fragments.apply(
            updates.fragments,
            selectable_document_group_id(),
            active_group,
        ) {
            cx.notify();
        }
    }
    pub(super) fn selectable_text_group_text(&self, group_id: u64) -> Option<String> {
        self.selectable_text_fragments.text(group_id)
    }
    pub(super) fn selectable_text_group_closest_index_for_position(
        &self,
        group_id: u64,
        position: Point<Pixels>,
    ) -> Option<usize> {
        self.selectable_text_fragments.closest(group_id, position)
    }
    pub(super) fn selectable_text_group_exact_index_for_position(
        &self,
        group_id: u64,
        position: Point<Pixels>,
    ) -> Option<usize> {
        self.selectable_text_fragments.exact(group_id, position)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SelectableTextRole {
    PlainDocument,
    RowSafe,
    NonSelectable,
}

impl SelectableTextRole {
    fn is_interactive(self) -> bool {
        self != Self::NonSelectable
    }
}

fn selectable_text_should_begin_selection(role: SelectableTextRole, click_count: usize) -> bool {
    match role {
        SelectableTextRole::PlainDocument => true,
        SelectableTextRole::RowSafe => click_count <= 1,
        SelectableTextRole::NonSelectable => false,
    }
}

fn selectable_text_should_stop_propagation(role: SelectableTextRole) -> bool {
    role == SelectableTextRole::PlainDocument
}

fn render_non_selectable_styled_text(
    text: impl Into<SharedString>,
    runs: Vec<TextRun>,
) -> AnyElement {
    div()
        .min_w(px(0.0))
        .child(StyledText::new(text.into()).with_runs(runs))
        .into_any_element()
}

impl SelectableTextRenderState {
    pub(super) fn render_display_text_with_role_in_group(
        &self,
        role: SelectableTextRole,
        group_id: u64,
        scope: &str,
        key: impl Hash,
        order: usize,
        text: impl Into<String>,
        color: u32,
        _cx: &mut App,
    ) -> AnyElement {
        let text = text.into();
        let fragment_id = selectable_text_id(scope, (key, text.as_str()));
        self.render_display_text_with_id_in_group(role, group_id, fragment_id, order, text, color)
    }

    pub(super) fn render_display_text_with_id_in_group(
        &self,
        role: SelectableTextRole,
        group_id: u64,
        fragment_id: u64,
        order: usize,
        text: String,
        color: u32,
    ) -> AnyElement {
        let run = TextRun {
            len: text.len(),
            font: font(self.ui_font_family.clone()),
            color: rgb(color).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        };
        match role {
            SelectableTextRole::PlainDocument | SelectableTextRole::RowSafe => self
                .render_styled_text_in_group(
                    role,
                    group_id,
                    fragment_id,
                    order,
                    text.into(),
                    vec![run],
                    Vec::new(),
                    false,
                ),
            SelectableTextRole::NonSelectable => render_non_selectable_styled_text(text, vec![run]),
        }
    }

    pub(super) fn render_styled_text_in_group(
        &self,
        role: SelectableTextRole,
        group_id: u64,
        fragment_id: u64,
        order: usize,
        text: SharedString,
        runs: Vec<TextRun>,
        links: Vec<oxideterm_gpui_markdown::render::MarkdownTextLink>,
        join_previous: bool,
    ) -> AnyElement {
        debug_assert_ne!(role, SelectableTextRole::NonSelectable);
        let target = WorkspaceImeTarget::ReadOnlyText(group_id);
        let value = text.clone();
        let selection_range = self
            .active_group_selection
            .as_ref()
            .filter(|(active_group_id, _)| *active_group_id == group_id)
            .and_then(|(_, range)| {
                self.fragments
                    .as_ref()?
                    .local_range(group_id, fragment_id, range.clone())
            })
            .filter(|range| range.start < range.end);
        let display_runs = selection_range
            .map(|range| selected_text_runs(&value, &runs, range, selection_bg(self.accent)))
            .unwrap_or(runs);
        let workspace = self.workspace.clone();
        let workspace_for_mouse = self.workspace.clone();
        let workspace_for_move = self.workspace.clone();
        let pending_updates = self.pending_updates.clone();
        let flush_scheduled = self.flush_scheduled.clone();
        let value_for_anchor = value.clone();
        let styled_text = StyledText::new(text).with_runs(display_runs);
        let layout = styled_text.layout().clone();
        let link_layout = layout.clone();
        let link_workspace = self.workspace.clone();
        let hit_target = selectable_text_hit_target(
            layout.clone(),
            move |event: &gpui::MouseDownEvent, window, cx| {
                if !selectable_text_should_begin_selection(role, event.click_count) {
                    return;
                }
                let selection_started = workspace_for_mouse.update(cx, |this, cx| {
                    this.selectable_text_fragments
                        .update_text(fragment_id, &value);
                    this.begin_selectable_text_group_from_mouse_down(group_id, event, window, cx)
                });
                if selection_started.unwrap_or(false)
                    && selectable_text_should_stop_propagation(role)
                {
                    // Standalone document text owns a successful selection;
                    // row-safe cells continue bubbling to their parent row.
                    cx.stop_propagation();
                }
            },
        );

        text_input_anchor_probe(
            target.anchor_id(),
            div()
                .relative()
                .min_w(px(0.0))
                // Virtualized RowSafe cells share the same one-line browser table-cell contract.
                .when(role == SelectableTextRole::RowSafe, |text| {
                    text.whitespace_nowrap()
                })
                .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                    if event.click_count != 1 || links.is_empty() {
                        return;
                    }
                    let selecting = link_workspace
                        .upgrade()
                        .and_then(|owner| owner.read(cx).ime_selected_range_for_target(target, cx))
                        .is_some_and(|range| range.start != range.end);
                    if selecting {
                        return;
                    }
                    if let Ok(index) = link_layout.index_for_position(event.position)
                        && let Some(link) = links.iter().find(|link| link.range.contains(&index))
                    {
                        (link.open)(window, cx);
                        cx.stop_propagation();
                    }
                })
                .child(styled_text)
                .when(role.is_interactive(), |element| element.child(hit_target))
                .on_mouse_move(move |event: &gpui::MouseMoveEvent, window, cx| {
                    // Virtual-list rows observe an active drag without owning
                    // the cursor or mouse-down hitbox for their empty width.
                    let _ = workspace_for_move.update(cx, |this, cx| {
                        this.update_ime_selection_drag_from_mouse_move(event, window, cx);
                    });
                }),
            move |anchor, window: &mut Window, cx| {
                pending_updates
                    .borrow_mut()
                    .fragments
                    .push(SelectableTextFragmentUpdate {
                        join_previous,
                        group_id,
                        fragment_id,
                        order,
                        text: value_for_anchor,
                        layout,
                        anchor,
                    });
                schedule_selectable_text_frame_flush(
                    workspace,
                    pending_updates,
                    flush_scheduled,
                    window,
                    cx,
                );
            },
        )
        .into_any_element()
    }
}

fn selection_bg(accent: u32) -> Hsla {
    let mut color: Hsla = rgb(accent).into();
    color.a = 0.25;
    color
}

fn selected_text_runs(
    text: &str,
    runs: &[TextRun],
    selection_range: Range<usize>,
    selection_bg: Hsla,
) -> Vec<TextRun> {
    oxideterm_gpui_ui::text_selection::selected_text_runs(
        runs,
        byte_index_for_utf16(text, selection_range.start)
            ..byte_index_for_utf16(text, selection_range.end),
        selection_bg,
    )
}

fn byte_index_for_utf16(value: &str, offset: usize) -> usize {
    let mut utf16_count = 0;
    for (byte_index, ch) in value.char_indices() {
        if utf16_count >= offset {
            return byte_index;
        }
        utf16_count += ch.len_utf16();
    }
    value.len()
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn selectable_text_roles_preserve_selection_and_bubbling_policy() {
        for (role, click_count, should_select, should_stop_propagation) in [
            (SelectableTextRole::RowSafe, 1, true, false),
            (SelectableTextRole::RowSafe, 2, false, false),
            (SelectableTextRole::PlainDocument, 2, true, true),
            (SelectableTextRole::NonSelectable, 1, false, false),
        ] {
            assert_eq!(
                selectable_text_should_begin_selection(role, click_count),
                should_select
            );
            assert_eq!(
                selectable_text_should_stop_propagation(role),
                should_stop_propagation
            );
        }
    }

    #[test]
    fn selectable_text_frame_flush_is_scheduled_once_until_commit() {
        let flush_scheduled = Cell::new(false);

        assert!(begin_selectable_text_frame_flush(&flush_scheduled));
        assert!(!begin_selectable_text_frame_flush(&flush_scheduled));

        flush_scheduled.set(false);
        assert!(begin_selectable_text_frame_flush(&flush_scheduled));
    }
}
