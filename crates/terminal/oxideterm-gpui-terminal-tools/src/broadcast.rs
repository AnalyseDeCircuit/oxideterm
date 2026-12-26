// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{prelude::*, *};
use oxideterm_editor_core::utf16::replace_utf16;
use oxideterm_gpui_ui::{context_menu::context_menu_event_boundary, icons::LucideIcon};
use oxideterm_i18n::I18n;
use oxideterm_settings::TerminalBroadcastGroup;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::{MAX_PANES_PER_TAB, PaneId, TabKind};
use std::{collections::HashSet, ops::Range};
#[derive(Default)]
/// Keeps broadcast selection semantics together so stale targets cannot widen a command.
pub struct TerminalBroadcastState {
    groups: crate::sync_groups::TerminalSyncGroups,
    selected_group_id: Option<uuid::Uuid>,
    group_editor: Option<TerminalBroadcastGroupEditor>,
    menu_open: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalBroadcastGroupEditKind {
    Create,
    Rename(uuid::Uuid),
}

struct TerminalBroadcastGroupEditor {
    kind: TerminalBroadcastGroupEditKind,
    value: String,
}

#[derive(Clone, Copy)]
pub enum TerminalBroadcastMenuPlacement {
    Bottom(f32),
    Top(f32),
}

#[derive(Clone)]
pub struct TerminalBroadcastEntry {
    pub pane_id: PaneId,
    pub label: String,
    pub kind: TabKind,
    pub saved_connection: Option<oxideterm_settings::TerminalBroadcastTargetRef>,
}
impl TerminalBroadcastState {
    pub fn broadcast_enabled(&self) -> bool {
        self.groups.enabled(self.selected_group_id)
    }

    pub fn broadcast_menu_open(&self) -> bool {
        self.menu_open
    }

    pub fn sync_groups(&self) -> &crate::sync_groups::TerminalSyncGroups {
        &self.groups
    }

    pub fn sync_groups_mut(&mut self) -> &mut crate::sync_groups::TerminalSyncGroups {
        &mut self.groups
    }

    pub fn selected_broadcast_group_id(&self) -> Option<uuid::Uuid> {
        self.selected_group_id
    }

    pub fn broadcast_group_editor(&self) -> Option<(TerminalBroadcastGroupEditKind, &str)> {
        self.group_editor
            .as_ref()
            .map(|editor| (editor.kind, editor.value.as_str()))
    }

    pub fn begin_broadcast_group_create(&mut self) {
        self.group_editor = Some(TerminalBroadcastGroupEditor {
            kind: TerminalBroadcastGroupEditKind::Create,
            value: String::new(),
        });
        self.menu_open = true;
    }

    pub fn begin_broadcast_group_rename(&mut self, group_id: uuid::Uuid, name: String) {
        self.group_editor = Some(TerminalBroadcastGroupEditor {
            kind: TerminalBroadcastGroupEditKind::Rename(group_id),
            value: name,
        });
        self.menu_open = true;
    }

    pub fn replace_broadcast_group_editor_text(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
    ) -> bool {
        let Some(editor) = self.group_editor.as_mut() else {
            return false;
        };
        replace_utf16(&mut editor.value, replacement_range, text);
        true
    }

    pub fn cancel_broadcast_group_edit(&mut self) -> bool {
        self.group_editor.take().is_some()
    }

    pub fn toggle_broadcast(&mut self) {
        self.groups.toggle_enabled(self.selected_group_id);
    }

    pub fn select_broadcast_group(&mut self, group_id: uuid::Uuid, targets: &[PaneId]) {
        self.groups.initialize(Some(group_id), targets);
        self.selected_group_id = Some(group_id);
    }

    pub fn clear_selected_broadcast_group(&mut self) {
        // Selecting the temporary group does not stop any named group.
        self.selected_group_id = None;
        self.groups.initialize(None, &[]);
    }

    pub fn dismiss_broadcast_menu(&mut self) -> bool {
        let was_open = self.menu_open;
        self.menu_open = false;
        self.group_editor = None;
        was_open
    }

    pub fn set_broadcast_menu_open(&mut self, open: bool) {
        self.menu_open = open;
    }

    pub fn toggle_broadcast_target(&mut self, pane_id: PaneId) {
        let group = self.selected_group_id;
        if self
            .groups
            .member(pane_id)
            .is_some_and(|member| member.group == group)
        {
            self.groups.remove(pane_id);
        } else {
            self.groups.add(group, pane_id);
        }
        self.menu_open = true;
    }

    pub fn retain_live_broadcast_targets(&mut self, live_panes: &HashSet<PaneId>) {
        self.groups.retain_panes(live_panes);
    }

    pub fn filter_broadcast_targets(&self, source: PaneId, candidates: Vec<PaneId>) -> Vec<PaneId> {
        let Some(group) = self.groups.target_group(source) else {
            return Vec::new();
        };
        candidates
            .into_iter()
            .filter(|pane| {
                *pane != source
                    && self
                        .groups
                        .member(*pane)
                        .is_some_and(|m| m.group == group && !m.isolated)
            })
            .collect()
    }
}
const TERMINAL_BROADCAST_MENU_WIDTH: f32 = 340.0;
const TERMINAL_BROADCAST_MENU_MAX_HEIGHT: f32 = 520.0;
fn terminal_broadcast_menu_left_for_trigger_right(trigger_right: f32) -> f32 {
    (trigger_right - TERMINAL_BROADCAST_MENU_WIDTH).max(12.0)
}
fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}
pub fn valid_name(
    groups: &[TerminalBroadcastGroup],
    edit_kind: TerminalBroadcastGroupEditKind,
    name: &str,
) -> bool {
    let name = name.trim();
    !name.is_empty()
        && groups.iter().all(|group| {
            matches!(
                edit_kind,
                TerminalBroadcastGroupEditKind::Rename(group_id)
                    if group.id == group_id
            ) || !group.name.eq_ignore_ascii_case(name)
        })
}
pub enum BroadcastAction {
    Create,
    Temporary,
    Rename(uuid::Uuid),
    Delete(uuid::Uuid),
    Select(uuid::Uuid),
    Commit,
    Cancel,
    Tile,
    Toggle,
    Isolate(PaneId),
    Member(PaneId),
}
pub trait BroadcastHost: Sized + 'static {
    fn broadcast_action(
        &mut self,
        action: BroadcastAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn render_terminal_broadcast_menu_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        hover_bg: Option<gpui::Rgba>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui::Div;
}
pub struct BroadcastMenu<'a> {
    pub state: &'a TerminalBroadcastState,
    pub groups: &'a [TerminalBroadcastGroup],
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub entries: Vec<TerminalBroadcastEntry>,
    pub active_pane_id: Option<PaneId>,
    pub trigger_right: Option<f32>,
    pub can_tile: bool,
    pub placement: TerminalBroadcastMenuPlacement,
}
impl BroadcastMenu<'_> {
    pub fn render<W: BroadcastHost>(
        self,
        host: &W,
        group_editor: Option<(bool, AnyElement)>,
        cx: &Context<W>,
    ) -> AnyElement {
        let Self {
            state,
            groups,
            tokens,
            i18n,
            entries,
            active_pane_id,
            trigger_right,
            can_tile,
            placement,
        } = self;
        let selected_group_id = state.selected_broadcast_group_id();
        let anchor_left = trigger_right.map(terminal_broadcast_menu_left_for_trigger_right);
        let theme = tokens.ui;

        let mut menu = {
            use oxideterm_gpui_ui::{
                SurfaceKind, SurfaceOptions, SurfacePadding, scroll::ScrollableElement,
                semantic_surface,
            };
            context_menu_event_boundary({
                let menu = semantic_surface(
                    tokens,
                    SurfaceOptions::new(SurfaceKind::ElevatedPopover).padding(SurfacePadding::None),
                )
                .absolute()
                .w(px(TERMINAL_BROADCAST_MENU_WIDTH))
                .max_h(px(TERMINAL_BROADCAST_MENU_MAX_HEIGHT))
                .p(px(6.0))
                .text_size(px(12.0));
                if let Some(left) = anchor_left {
                    menu.left(px(left))
                } else {
                    menu.right(px(12.0))
                }
            })
            .overflow_y_scrollbar()
            .id("terminal-broadcast-menu-scroll")
        }
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.0))
                .py(px(4.0))
                .text_size(px(11.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.broadcast.groups"))
                .child(
                    div()
                        .h(px(24.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .rounded(px(tokens.radii.sm))
                        .cursor_pointer()
                        .hover(|button| button.bg(rgb(theme.bg_hover)))
                        .child(render_lucide_icon(
                            LucideIcon::Plus,
                            12.0,
                            rgb(theme.accent),
                        ))
                        .child(i18n.t("terminal.broadcast.create_group"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, window, cx| {
                                this.broadcast_action(BroadcastAction::Create, window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                ),
        );
        menu = match placement {
            TerminalBroadcastMenuPlacement::Bottom(offset) => menu.bottom(px(offset)),
            TerminalBroadcastMenuPlacement::Top(offset) => menu.top(px(offset)),
        };

        if groups.is_empty() && group_editor.is_none() {
            menu = menu.child(
                div()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .text_size(px(11.0))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("terminal.broadcast.no_groups")),
            );
        }

        menu = menu.child(
            div()
                .h(px(30.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .rounded(px(tokens.radii.md))
                .cursor_pointer()
                .when(selected_group_id.is_none(), |row| {
                    row.bg(rgba((theme.accent << 8) | 0x1f))
                })
                .hover(|row| row.bg(rgb(theme.bg_hover)))
                .child(if selected_group_id.is_none() {
                    render_lucide_icon(LucideIcon::Check, 12.0, rgb(theme.accent))
                } else {
                    div().size(px(12.0)).into_any_element()
                })
                .child(i18n.t("terminal.broadcast.temporary_group"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        this.broadcast_action(BroadcastAction::Temporary, window, cx);
                        cx.stop_propagation();
                    }),
                ),
        );

        let counts = state.sync_groups().counts();
        let names: std::collections::HashMap<_, _> = groups.iter().map(|g| (g.id, g)).collect();
        for group in groups {
            let group_id = group.id;
            let selected = selected_group_id == Some(group_id);
            let member_count = counts.get(&Some(group_id)).copied().unwrap_or_default();
            let name = group.name.clone();
            menu = menu.child(
                div()
                    .h(px(30.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(8.0))
                    .rounded(px(tokens.radii.md))
                    .cursor_pointer()
                    .when(selected, |row| row.bg(rgba((theme.accent << 8) | 0x1f)))
                    .hover(|row| row.bg(rgb(theme.bg_hover)))
                    .child(if selected {
                        render_lucide_icon(LucideIcon::Check, 12.0, rgb(theme.accent))
                    } else {
                        div().size(px(12.0)).into_any_element()
                    })
                    .child(div().flex_1().truncate().child(name))
                    .child({
                        let sync_enabled = state.sync_groups().enabled(Some(group_id));
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(if sync_enabled {
                                theme.accent
                            } else {
                                theme.text_muted
                            }))
                            .child(i18n.t(if sync_enabled {
                                "terminal.broadcast.sync_enabled"
                            } else {
                                "terminal.broadcast.sync_disabled"
                            }))
                    })
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(theme.text_muted))
                            .child(member_count.to_string()),
                    )
                    .child(
                        div()
                            .size(px(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens.radii.sm))
                            .hover(|button| button.bg(rgb(theme.bg_panel)))
                            .child(render_lucide_icon(
                                LucideIcon::Pencil,
                                11.0,
                                rgb(theme.text_muted),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, window, cx| {
                                    this.broadcast_action(
                                        BroadcastAction::Rename(group_id),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .size(px(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens.radii.sm))
                            .hover(|button| button.bg(rgba((theme.error << 8) | 0x22)))
                            .child(render_lucide_icon(
                                LucideIcon::Trash2,
                                11.0,
                                rgb(theme.error),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, window, cx| {
                                    this.broadcast_action(
                                        BroadcastAction::Delete(group_id),
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            this.broadcast_action(BroadcastAction::Select(group_id), window, cx);
                            cx.stop_propagation();
                        }),
                    ),
            );
        }

        if let Some((valid, field)) = group_editor {
            menu = menu.child(
                div()
                    .mt(px(4.0))
                    .px(px(6.0))
                    .pb(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(field)
                    .child(
                        div()
                            .size(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens.radii.sm))
                            .when(valid, |button| {
                                button
                                    .cursor_pointer()
                                    .hover(|button| button.bg(rgb(theme.bg_hover)))
                            })
                            .child(render_lucide_icon(
                                LucideIcon::Save,
                                12.0,
                                rgb(if valid {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, window, cx| {
                                    if valid {
                                        this.broadcast_action(BroadcastAction::Commit, window, cx);
                                    }
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .size(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(tokens.radii.sm))
                            .cursor_pointer()
                            .hover(|button| button.bg(rgb(theme.bg_hover)))
                            .child(render_lucide_icon(
                                LucideIcon::X,
                                12.0,
                                rgb(theme.text_muted),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, window, cx| {
                                    this.broadcast_action(BroadcastAction::Cancel, window, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            );
        }

        menu = menu.child(
            div()
                .px(px(6.0))
                .py(px(4.0))
                .child(sync_button(
                    tokens,
                    i18n.t("terminal.broadcast.tile_selected"),
                    can_tile,
                    |this, _, window, cx| {
                        this.broadcast_action(BroadcastAction::Tile, window, cx);
                        cx.stop_propagation();
                    },
                    cx,
                ))
                .when(!can_tile, |row| {
                    row.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(theme.text_muted))
                            .child(
                                i18n.t("terminal.broadcast.tile_selection_hint")
                                    .replace("{{max}}", &MAX_PANES_PER_TAB.to_string()),
                            ),
                    )
                }),
        );
        let enabled = state.broadcast_enabled();
        let selected_count = counts.get(&selected_group_id).copied().unwrap_or_default();
        menu = menu.child(
            div()
                .border_t_1()
                .border_color(rgb(theme.border))
                .mt(px(4.0))
                .p(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .child(i18n.t("terminal.broadcast.group_members"))
                .child(sync_button(
                    tokens,
                    i18n.t(if enabled {
                        "terminal.broadcast.pause_group"
                    } else {
                        "terminal.broadcast.start_group"
                    }),
                    selected_count > 0,
                    |this, _, window, cx| {
                        this.broadcast_action(BroadcastAction::Toggle, window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    },
                    cx,
                )),
        );
        menu = menu.child(
            div()
                .px(px(6.0))
                .pb(px(6.0))
                .text_size(px(11.0))
                .text_color(rgb(theme.text_muted))
                .child(i18n.t("terminal.broadcast.members_hint")),
        );
        if entries.is_empty() {
            menu = menu.child(
                div()
                    .p(px(8.0))
                    .child(i18n.t("terminal.broadcast.no_targets")),
            );
        }
        for entry in entries {
            let pane_id = entry.pane_id;
            let member = state.sync_groups().member(pane_id);
            let checked = member.is_some_and(|member| member.group == selected_group_id);
            let other_group = member.filter(|member| member.group != selected_group_id);
            let row = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(5.0))
                .child(if checked {
                    render_lucide_icon(LucideIcon::Check, 12.0, rgb(theme.accent))
                } else {
                    div().size(px(12.0)).into_any_element()
                })
                .child(div().flex_1().min_w_0().truncate().child(entry.label))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(10.0))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("#{}", pane_id.0)),
                )
                .when(Some(pane_id) == active_pane_id, |row| {
                    row.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(theme.accent))
                            .child(i18n.t("terminal.broadcast.current")),
                    )
                })
                .when_some(other_group, |row, member| {
                    row.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgb(theme.text_muted))
                            .child(
                                member
                                    .group
                                    .and_then(|id| names.get(&id))
                                    .map(|g| g.name.clone())
                                    .unwrap_or_else(|| {
                                        i18n.t("terminal.broadcast.temporary_group")
                                    }),
                            ),
                    )
                })
                .when(checked, |row| {
                    row.child(sync_button(
                        tokens,
                        i18n.t(if member.is_some_and(|member| member.isolated) {
                            "terminal.broadcast.resume_member"
                        } else {
                            "terminal.broadcast.isolate_member"
                        }),
                        true,
                        move |this, _, window, cx| {
                            this.broadcast_action(BroadcastAction::Isolate(pane_id), window, cx);
                            cx.stop_propagation();
                        },
                        cx,
                    ))
                });
            menu = menu.child(host.render_terminal_broadcast_menu_action(
                row,
                other_group.is_some(),
                false,
                Some(rgb(theme.bg_hover)),
                move |this, _, window, cx| {
                    this.broadcast_action(BroadcastAction::Member(pane_id), window, cx);
                },
                cx,
            ));
        }

        menu.into_any_element()
    }
}
pub fn sync_button<W: BroadcastHost>(
    tokens: &ThemeTokens,
    label: String,
    enabled: bool,
    listener: impl Fn(&mut W, &MouseDownEvent, &mut Window, &mut Context<W>) + 'static,
    cx: &Context<W>,
) -> gpui::Div {
    oxideterm_gpui_ui::button::toolbar_action_button(
        tokens,
        label,
        None,
        oxideterm_gpui_ui::button::ToolbarButtonOptions {
            button: oxideterm_gpui_ui::button::ButtonOptions {
                variant: oxideterm_gpui_ui::button::ButtonVariant::Ghost,
                disabled: !enabled,
                ..Default::default()
            },
            height: Some(22.0),
            padding_x: Some(6.0),
            ..Default::default()
        },
        cx.listener(listener),
    )
}
