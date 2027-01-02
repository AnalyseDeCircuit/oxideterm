use crate::state::{AiConversationFilter, AiConversationLiveStatus};
use oxideterm_ai::{
    AiConversationSessionScope, ai_conversation_session_scope, search_in_memory_conversations,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkbenchTimeSection {
    Pinned,
    Today,
    Yesterday,
    Last7Days,
    Earlier,
}

impl WorkbenchTimeSection {
    fn label_key(self) -> &'static str {
        match self {
            Self::Pinned => "ai.chat.section_pinned",
            Self::Today => "ai.chat.today",
            Self::Yesterday => "ai.chat.yesterday",
            Self::Last7Days => "ai.chat.section_last_7_days",
            Self::Earlier => "ai.chat.section_earlier",
        }
    }
}

pub struct WorkbenchConversationRow {
    pub id: Arc<str>,
    pub title: String,
    pub cli_origin: bool,
    pub pinned: bool,
    pub archived: bool,
    pub active: bool,
    pub turn_count: usize,
    pub updated_at_ms: i64,
    pub host_label: Option<String>,
    pub live: AiConversationLiveStatus,
    pub snippet: Option<String>,
}

pub fn workbench_visible_rows(
    ai: &AiWorkspaceEntity,
    current_scope: Option<&AiConversationSessionScope>,
) -> Vec<WorkbenchConversationRow> {
    let chat_ui = ai.chat_ui();
    let filter = chat_ui.conversation_filter;
    let searching = !chat_ui.conversation_search_query.trim().is_empty();
    let active_id = ai.conversation_state().active_conversation_id.as_deref();

    if searching {
        let search = ai.conversation_search_state();
        let fallback_hits;
        let hits = if search.active {
            search.hits.as_slice()
        } else {
            let archived = Some(filter == AiConversationFilter::Archived);
            let session_scope = (filter == AiConversationFilter::CurrentSession)
                .then(|| current_scope.cloned())
                .flatten()
                .filter(|scope| !scope.is_empty());
            fallback_hits = search_in_memory_conversations(
                &ai.conversation_state().conversations,
                &oxideterm_ai::ConversationSearchQuery {
                    text: chat_ui.conversation_search_query.clone(),
                    archived,
                    pinned_only: false,
                    session_scope,
                    limit: 80,
                },
            );
            fallback_hits.as_slice()
        };
        return hits
            .iter()
            .filter_map(|hit| {
                let c = &hit.head.conversation;
                let live = ai.conversation_live_status(&c.id);
                if filter == AiConversationFilter::ActiveOrPending && !live.is_active() {
                    return None;
                }
                let scope = ai_conversation_session_scope(c);
                Some(WorkbenchConversationRow {
                    id: Arc::from(c.id.as_str()),
                    title: c.title.clone(),
                    cli_origin: c.origin == "cli",
                    pinned: c.pinned,
                    archived: c.archived,
                    active: active_id == Some(c.id.as_str()),
                    turn_count: c.turn_count,
                    updated_at_ms: c.updated_at_ms,
                    host_label: scope.host_label,
                    live,
                    snippet: hit.snippet.clone(),
                })
            })
            .collect();
    }

    let conversations = &ai.conversation_state().conversations;
    let mut rows: Vec<_> = conversations
        .iter()
        .filter_map(|c| {
            let live = ai.conversation_live_status(&c.id);
            let include = match filter {
                AiConversationFilter::All => !c.archived,
                AiConversationFilter::CurrentSession => {
                    !c.archived
                        && current_scope
                            .is_some_and(|scope| !scope.is_empty() && scope.matches_conversation(c))
                }
                AiConversationFilter::ActiveOrPending => !c.archived && live.is_active(),
                AiConversationFilter::Archived => c.archived,
            };
            if !include {
                return None;
            }
            let scope = ai_conversation_session_scope(c);
            Some(WorkbenchConversationRow {
                id: Arc::from(c.id.as_str()),
                title: c.title.clone(),
                cli_origin: c.origin == "cli",
                pinned: c.pinned,
                archived: c.archived,
                active: active_id == Some(c.id.as_str()),
                turn_count: c.turn_count,
                updated_at_ms: c.updated_at_ms,
                host_label: scope.host_label,
                live,
                snippet: None,
            })
        })
        .collect();
    rows.sort_unstable_by(|a, b| {
        (b.pinned, b.updated_at_ms, b.id.as_ref()).cmp(&(a.pinned, a.updated_at_ms, a.id.as_ref()))
    });
    rows
}

fn time_section_for(
    pinned: bool,
    updated_at_ms: i64,
    now_date: chrono::NaiveDate,
) -> WorkbenchTimeSection {
    use chrono::{Local, TimeZone};
    if pinned {
        return WorkbenchTimeSection::Pinned;
    }
    let Some(date) = Local
        .timestamp_millis_opt(updated_at_ms)
        .single()
        .map(|dt| dt.naive_local().date())
    else {
        return WorkbenchTimeSection::Earlier;
    };
    match now_date.signed_duration_since(date).num_days() {
        ..=0 => WorkbenchTimeSection::Today,
        1 => WorkbenchTimeSection::Yesterday,
        2..=7 => WorkbenchTimeSection::Last7Days,
        _ => WorkbenchTimeSection::Earlier,
    }
}

fn compact_relative_time(
    timestamp_ms: i64,
    now_date: chrono::NaiveDate,
    yesterday_label: &str,
) -> String {
    use chrono::{Datelike, Local, TimeZone};
    let Some(dt) = Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|dt| dt.naive_local())
    else {
        return "--:--".to_string();
    };
    match now_date.signed_duration_since(dt.date()).num_days() {
        ..=0 => dt.format("%H:%M").to_string(),
        1 => yesterday_label.to_string(),
        _ if dt.year() == now_date.year() => dt.format("%m/%d").to_string(),
        _ => dt.format("%Y/%m/%d").to_string(),
    }
}

impl AiAssistantSidebarView {
    fn render_ai_conversation_workbench(&self, cx: &mut Context<Self>) -> AnyElement {
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let current_scope = self.frame().current_session_scope.clone();
        let has_session_scope = current_scope
            .as_ref()
            .is_some_and(|scope| !scope.is_empty());
        let session_host_label = current_scope
            .as_ref()
            .and_then(|scope| scope.host_label.clone());

        let (
            filter,
            search_query,
            search_focused,
            search_loading,
            search_failed,
            highlight_index,
            multi_select,
            batch_delete_armed,
            selected_ids,
            active_or_pending_count,
            any_awaiting_approval,
            page_loading,
            page_failed,
            page_has_more,
            rows,
        ) = {
            let ai = self.state.read(cx);
            let chat = ai.chat_ui();
            let show_archived = chat.conversation_filter == AiConversationFilter::Archived;
            let page = ai.conversation_list_page(show_archived);
            let search = ai.conversation_search_state();
            let mut active_count = 0usize;
            let mut any_approval = false;
            for c in &ai.conversation_state().conversations {
                if !c.archived {
                    let live = ai.conversation_live_status(&c.id);
                    if live.is_active() {
                        active_count += 1;
                    }
                    any_approval |= live.awaiting_approval;
                }
            }
            let rows = workbench_visible_rows(ai, current_scope.as_ref());
            (
                chat.conversation_filter,
                chat.conversation_search_query.clone(),
                chat.conversation_search_focused,
                search.loading,
                search.failed,
                chat.conversation_highlight_index,
                chat.conversation_multi_select,
                chat.conversation_batch_delete_armed,
                chat.selected_conversation_ids.clone(),
                active_count,
                any_approval,
                page.loading(),
                page.failed,
                page.has_more,
                rows,
            )
        };

        let searching = !search_query.trim().is_empty();
        let show_archived = filter == AiConversationFilter::Archived;
        let visible_ids: Vec<String> = rows.iter().map(|r| r.id.to_string()).collect();
        let selected_count = selected_ids.len();
        let hairline = oxideterm_gpui_ui::hairline_divider_color(&tokens, false);
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
        let search_frame = &self.frame().overlay.conversation_search;
        let search_input = if let Some(field) = &search_frame.field {
            div()
                .flex_1()
                .min_w_0()
                .h(px(22.0))
                .flex()
                .items_center()
                .child(field.clone())
                .into_any_element()
        } else {
            let set_anchor = self.bindings.text_anchor.clone();
            let input = text_input_with_viewport_and_content_align(
                &tokens,
                TextInputView {
                    value: &search_query,
                    placeholder: self.i18n.t("ai.chat.search_placeholder"),
                    focused: search_focused,
                    caret_visible: search_frame.caret_visible,
                    secret: false,
                    selected_all: false,
                    selected_range: search_frame.selected_range.clone(),
                    marked_text: search_frame.marked.as_deref(),
                },
                TextInputContentAlign::Start,
                &search_frame.viewport,
                search_frame.active_offset,
            )
            .flex_1()
            .min_w_0()
            .h(px(22.0))
            .px(px(2.0))
            .border_0()
            .bg(rgba(0x00000000))
            .text_size(px(tokens.metrics.ui_text_xs))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.state.update(cx, |ai, _| {
                        ai.focus_conversation_search();
                        ai.set_model_selector_search_focused(false);
                    });
                    (this.bindings.request)(
                        AiTranscriptRequest::ConversationSearchPointer(event.clone()),
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(
                |this, event: &gpui::MouseMoveEvent, window, cx| {
                    (this.bindings.request)(
                        AiTranscriptRequest::ConversationSearchDrag(event.clone()),
                        Some(window),
                        cx,
                    );
                },
            ));
            text_input_anchor_probe(search_frame.anchor, input, move |anchor, window, cx| {
                set_anchor(anchor, window, cx)
            })
            .into_any_element()
        };

        let search_box = div()
            .flex_1()
            .min_w_0()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.md
            }))
            .border_1()
            .border_color(if search_focused {
                rgba((tokens.ui.accent << 8) | 0x80)
            } else {
                oxideterm_gpui_ui::control_border_color(&tokens)
            })
            .bg(if modern {
                if tokens.ui.is_light() {
                    rgba((tokens.ui.bg_panel << 8) | 0x99)
                } else {
                    rgba((tokens.ui.bg_elevated << 8) | 0x80)
                }
            } else {
                rgb(tokens.ui.bg)
            })
            .flex()
            .items_center()
            .gap(px(6.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.state
                        .update(cx, |ai, _| ai.focus_conversation_search());
                    (this.bindings.request)(
                        AiTranscriptRequest::FocusConversationSearch,
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .child(if search_loading {
                self.render_loading_icon("ai-workbench-search-loading", 13.0, rgb(tokens.ui.accent))
            } else {
                Self::render_lucide_icon(LucideIcon::Search, 13.0, rgb(tokens.ui.text_muted))
            })
            .child(search_input)
            .when(!search_query.is_empty(), |box_el| {
                box_el.child(
                    div()
                        .id("ai-workbench-search-clear")
                        .flex_none()
                        .size(px(18.0))
                        .rounded(px(tokens.radii.sm))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover_bg))
                        .child(Self::render_lucide_icon(
                            LucideIcon::X,
                            11.0,
                            rgb(tokens.ui.text_muted),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                (this.bindings.request)(
                                    AiTranscriptRequest::ClearConversationSearch,
                                    Some(window),
                                    cx,
                                );
                                cx.stop_propagation();
                            }),
                        ),
                )
            });

        let select_toggle_tooltip = self.i18n.t(if multi_select {
            "ai.chat.exit_batch_select"
        } else {
            "ai.chat.batch_select"
        });
        let select_toggle = div()
            .id("ai-workbench-multi-select-toggle")
            .flex_none()
            .size(px(28.0))
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.md
            }))
            .border_1()
            .border_color(if multi_select {
                rgba((tokens.ui.accent << 8) | 0x66)
            } else {
                rgba(0x00000000)
            })
            .bg(if multi_select {
                rgba((tokens.ui.accent << 8) | 0x1a)
            } else {
                rgba(0x00000000)
            })
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| {
                style.bg(if multi_select {
                    rgba((tokens.ui.accent << 8) | 0x26)
                } else {
                    hover_bg
                })
            })
            .tooltip(move |_, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(
                    tokens,
                    select_toggle_tooltip.clone(),
                    None,
                    cx,
                )
            })
            .child(Self::render_lucide_icon(
                LucideIcon::CheckSquare,
                14.0,
                if multi_select {
                    rgb(tokens.ui.accent)
                } else {
                    rgb(tokens.ui.text_muted)
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.state
                        .update(cx, |ai, _| ai.toggle_conversation_multi_select());
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        let filter_pill = |id: &'static str,
                           target: AiConversationFilter,
                           label: String,
                           disabled: bool,
                           badge: Option<(String, u32)>,
                           tooltip: Option<String>,
                           cx: &mut Context<Self>| {
            let active = filter == target;
            let pill = div()
                .id(id)
                .h(px(22.0))
                .px(px(8.0))
                .rounded(px(if modern {
                    tokens.radii.modern_row()
                } else {
                    tokens.radii.sm
                }))
                .border_1()
                .border_color(if active {
                    rgba((tokens.ui.accent << 8) | 0x55)
                } else {
                    rgba(0x00000000)
                })
                .bg(if active {
                    rgba((tokens.ui.accent << 8) | if modern { 0x1a } else { 0x22 })
                } else {
                    rgba(0x00000000)
                })
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(tokens.metrics.ui_text_2xs))
                .font_weight(if active {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if disabled {
                    rgba((tokens.ui.text_muted << 8) | 0x66)
                } else if active {
                    rgb(tokens.ui.accent)
                } else {
                    rgb(tokens.ui.text_secondary)
                })
                .when(!disabled, |el| {
                    el.cursor_pointer()
                        .hover(move |style| {
                            if active {
                                style
                            } else {
                                style.bg(hover_bg).text_color(rgb(tokens.ui.text))
                            }
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.state
                                    .update(cx, |ai, _| ai.set_conversation_filter(target));
                                (this.bindings.request)(
                                    AiTranscriptRequest::ConversationSearchSync,
                                    Some(window),
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                })
                .child(label)
                .when_some(badge, |el, (count, color)| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .child(div().size(px(5.0)).rounded_full().bg(rgb(color)))
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .text_color(rgb(color))
                                    .child(count),
                            ),
                    )
                });
            if let Some(tip) = tooltip {
                pill.tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tip.clone(), None, cx)
                })
                .into_any_element()
            } else {
                pill.into_any_element()
            }
        };

        let active_badge = (active_or_pending_count > 0).then(|| {
            (
                active_or_pending_count.to_string(),
                if any_awaiting_approval {
                    tokens.ui.warning
                } else {
                    tokens.ui.accent
                },
            )
        });
        let session_tooltip = if has_session_scope {
            session_host_label.clone()
        } else {
            Some(self.i18n.t("ai.chat.filter_session_unavailable"))
        };

        let filter_row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .child(filter_pill(
                "ai-workbench-filter-all",
                AiConversationFilter::All,
                self.i18n.t("ai.chat.filter_all"),
                false,
                None,
                None,
                cx,
            ))
            .child(filter_pill(
                "ai-workbench-filter-session",
                AiConversationFilter::CurrentSession,
                self.i18n.t("ai.chat.filter_current_session"),
                !has_session_scope,
                None,
                session_tooltip,
                cx,
            ))
            .child(filter_pill(
                "ai-workbench-filter-active",
                AiConversationFilter::ActiveOrPending,
                self.i18n.t("ai.chat.filter_active"),
                false,
                active_badge,
                None,
                cx,
            ))
            .child(filter_pill(
                "ai-workbench-filter-archived",
                AiConversationFilter::Archived,
                self.i18n.t("ai.chat.filter_archived"),
                false,
                None,
                None,
                cx,
            ));

        let batch_bar = multi_select.then(|| {
            let selected_vec: Vec<String> = selected_ids.iter().cloned().collect();
            let archive_vec = selected_vec.clone();
            let delete_vec = selected_vec;
            let all_selected =
                !visible_ids.is_empty() && visible_ids.iter().all(|id| selected_ids.contains(id));
            let select_all_ids = visible_ids.clone();
            let has_selection = selected_count > 0;
            let selected_label = self
                .i18n
                .t_count("ai.chat.selected_count", selected_count as u64);

            div()
                .w_full()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(if modern {
                    tokens.radii.modern_row()
                } else {
                    tokens.radii.md
                }))
                .border_1()
                .border_color(hairline)
                .bg(if modern {
                    rgba((tokens.ui.bg_panel << 8) | 0x99)
                } else {
                    rgb(tokens.ui.bg_panel)
                })
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(tokens.ui.text_secondary))
                                .child(selected_label),
                        )
                        .when(!visible_ids.is_empty(), |row| {
                            row.child(
                                div()
                                    .id("ai-workbench-select-all")
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(tokens.ui.accent))
                                    .cursor_pointer()
                                    .child(self.i18n.t(if all_selected {
                                        "ai.chat.deselect_all"
                                    } else {
                                        "ai.chat.select_all"
                                    }))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.state.update(cx, |ai, _| {
                                                if all_selected {
                                                    ai.clear_selected_conversations();
                                                } else {
                                                    ai.select_all_conversations(&select_all_ids);
                                                }
                                            });
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    ),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .id("ai-workbench-batch-archive")
                                .h(px(22.0))
                                .px(px(7.0))
                                .rounded(px(tokens.radii.sm))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(if has_selection {
                                    rgb(tokens.ui.text_secondary)
                                } else {
                                    rgba((tokens.ui.text_muted << 8) | 0x66)
                                })
                                .when(has_selection, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |style| {
                                            style.bg(hover_bg).text_color(rgb(tokens.ui.text))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.state.update(cx, |ai, _| {
                                                    ai.set_conversations_archived(
                                                        &archive_vec,
                                                        !show_archived,
                                                    );
                                                    ai.set_conversation_batch_delete_armed(false);
                                                });
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        )
                                })
                                .child(Self::render_lucide_icon(
                                    if show_archived {
                                        LucideIcon::RotateCcw
                                    } else {
                                        LucideIcon::Archive
                                    },
                                    11.5,
                                    if has_selection {
                                        rgb(tokens.ui.text_muted)
                                    } else {
                                        rgba((tokens.ui.text_muted << 8) | 0x66)
                                    },
                                ))
                                .child(self.i18n.t(if show_archived {
                                    "ai.chat.batch_restore"
                                } else {
                                    "ai.chat.batch_archive"
                                })),
                        )
                        .when(!batch_delete_armed, |bar| {
                            bar.child(
                                div()
                                    .id("ai-workbench-batch-delete")
                                    .h(px(22.0))
                                    .px(px(7.0))
                                    .rounded(px(tokens.radii.sm))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(if has_selection {
                                        rgb(tokens.ui.error)
                                    } else {
                                        rgba((tokens.ui.text_muted << 8) | 0x66)
                                    })
                                    .when(has_selection, |btn| {
                                        btn.cursor_pointer()
                                            .hover(move |style| {
                                                style.bg(rgba((tokens.ui.error << 8) | 0x1a))
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.state.update(cx, |ai, _| {
                                                        ai.set_conversation_batch_delete_armed(true)
                                                    });
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }),
                                            )
                                    })
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::Trash2,
                                        11.5,
                                        if has_selection {
                                            rgb(tokens.ui.error)
                                        } else {
                                            rgba((tokens.ui.text_muted << 8) | 0x66)
                                        },
                                    ))
                                    .child(self.i18n.t("ai.chat.batch_delete")),
                            )
                        })
                        .when(batch_delete_armed && has_selection, |bar| {
                            bar.child(
                                div()
                                    .id("ai-workbench-batch-delete-confirm")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded(px(tokens.radii.sm))
                                    .bg(rgba((tokens.ui.error << 8) | 0x22))
                                    .border_1()
                                    .border_color(rgba((tokens.ui.error << 8) | 0x66))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(tokens.ui.error))
                                    .child(self.i18n.t("ai.chat.batch_delete_confirm"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            this.state.update(cx, |ai, _| {
                                                ai.set_conversation_batch_delete_armed(false);
                                            });
                                            (this.bindings.request)(
                                                AiTranscriptRequest::BatchDeleteConversations(
                                                    delete_vec.clone(),
                                                ),
                                                Some(window),
                                                cx,
                                            );
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("ai-workbench-batch-delete-cancel")
                                    .size(px(22.0))
                                    .rounded(px(tokens.radii.sm))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(hover_bg))
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::X,
                                        11.0,
                                        rgb(tokens.ui.text_muted),
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.state.update(cx, |ai, _| {
                                                ai.set_conversation_batch_delete_armed(false);
                                            });
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    ),
                            )
                        }),
                )
        });

        let now_date = chrono::Local::now().naive_local().date();
        let yesterday_label = self.i18n.t("ai.chat.yesterday");
        let mut list_content = div()
            .id("ai-conversation-workbench-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.workbench_scroll)
            .py(px(4.0))
            .flex()
            .flex_col();

        if rows.is_empty() && !search_loading && !page_loading {
            let empty_key = if search_failed {
                "ai.chat.list_retry"
            } else if searching {
                "ai.chat.no_search_results"
            } else {
                match filter {
                    AiConversationFilter::CurrentSession => "ai.chat.no_session_conversations",
                    AiConversationFilter::ActiveOrPending => "ai.chat.no_active_conversations",
                    AiConversationFilter::Archived => "ai.chat.no_archived_conversations",
                    AiConversationFilter::All => "ai.chat.no_conversations",
                }
            };
            list_content = list_content.child(
                div()
                    .w_full()
                    .px(px(16.0))
                    .py(px(32.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6.0))
                    .child(Self::render_lucide_icon(
                        if searching {
                            LucideIcon::Search
                        } else {
                            LucideIcon::MessageSquare
                        },
                        18.0,
                        rgba((tokens.ui.text_muted << 8) | 0x80),
                    ))
                    .child(
                        div()
                            .text_center()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(tokens.ui.text_muted))
                            .child(self.i18n.t(empty_key)),
                    ),
            );
        } else {
            let group_by_time = !searching && filter != AiConversationFilter::ActiveOrPending;
            let mut last_section: Option<WorkbenchTimeSection> = None;
            if searching {
                list_content = list_content.child(
                    div()
                        .px(px(12.0))
                        .pt(px(4.0))
                        .pb(px(4.0))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(tokens.ui.text_muted))
                        .child(
                            self.i18n
                                .t_count("ai.chat.search_results_count", rows.len() as u64),
                        ),
                );
            }
            for (index, row) in rows.into_iter().enumerate() {
                if group_by_time {
                    let section = time_section_for(row.pinned, row.updated_at_ms, now_date);
                    if last_section != Some(section) {
                        last_section = Some(section);
                        list_content = list_content.child(
                            div()
                                .px(px(12.0))
                                .pt(px(if index == 0 { 4.0 } else { 10.0 }))
                                .pb(px(3.0))
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgba((tokens.ui.text_muted << 8) | 0xb8))
                                .child(self.i18n.t(section.label_key())),
                        );
                    }
                }
                let selected = selected_ids.contains(row.id.as_ref());
                let highlighted = highlight_index == Some(index);
                list_content = list_content.child(self.render_workbench_conversation_row(
                    row,
                    index,
                    multi_select,
                    selected,
                    highlighted,
                    now_date,
                    &yesterday_label,
                    cx,
                ));
            }
        }

        if !searching && (page_loading || page_failed || page_has_more) {
            list_content = list_content.child(
                div()
                    .id("ai-workbench-load-more")
                    .mx(px(8.0))
                    .my(px(4.0))
                    .h(px(30.0))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.accent))
                    .child(self.i18n.t(if page_loading {
                        "ai.chat.context_loading"
                    } else if page_failed {
                        "ai.chat.list_retry"
                    } else {
                        "ai.chat.list_more"
                    }))
                    .when(!page_loading, |btn| {
                        btn.cursor_pointer()
                            .hover(move |style| style.bg(hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.update(cx, |ai, _| {
                                        ai.request_conversation_list_page(show_archived)
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            )
                    }),
            );
        }

        div()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(search_box)
                            .child(select_toggle),
                    )
                    .child(filter_row)
                    .children(batch_bar),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(list_content)
                    .child(oxideterm_gpui_ui::scroll::vertical_scrollbar_layer(
                        "ai-conversation-workbench-scrollbar",
                        &self.workbench_scroll,
                    )),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_workbench_conversation_row(
        &self,
        row: WorkbenchConversationRow,
        index: usize,
        multi_select: bool,
        selected: bool,
        highlighted: bool,
        now_date: chrono::NaiveDate,
        yesterday_label: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let rename = &self.frame().overlay.rename;
        let (is_renaming, rename_draft, rename_focused) = {
            let ai = self.state.read(cx);
            let chat = ai.chat_ui();
            let is_renaming = chat.renaming_conversation_id.as_deref() == Some(row.id.as_ref());
            (
                is_renaming,
                is_renaming
                    .then(|| chat.renaming_conversation_draft.clone())
                    .unwrap_or_default(),
                is_renaming && chat.renaming_conversation_focused,
            )
        };

        let id = row.id;
        let title = row.title;
        let pinned = row.pinned;
        let archived = row.archived;
        let is_active = row.active;
        let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
        let row_group = SharedString::from(format!("ai-wb-row-{index}"));
        let row_bg = if selected || is_active {
            rgba((tokens.ui.accent << 8) | if tokens.ui.is_light() { 0x16 } else { 0x22 })
        } else if highlighted {
            hover_bg
        } else {
            rgba(0x00000000)
        };

        let rename_input_radius = if modern {
            tokens.radii.modern_scaled(6.0, 8.0)
        } else {
            tokens.radii.sm
        };
        let title_control = if is_renaming && let Some(field) = &rename.field {
            div()
                .min_w_0()
                .flex_1()
                .h(px(26.0))
                .child(field.clone())
                .into_any_element()
        } else if is_renaming {
            let set_anchor = self.bindings.text_anchor.clone();
            let input = text_input_with_viewport_and_content_align(
                &tokens,
                TextInputView {
                    value: &rename_draft,
                    placeholder: String::new(),
                    focused: rename_focused,
                    caret_visible: rename.caret_visible,
                    secret: false,
                    selected_all: false,
                    selected_range: rename.selected_range.clone(),
                    marked_text: rename.marked.as_deref(),
                },
                TextInputContentAlign::Start,
                &rename.viewport,
                rename.active_offset,
            )
            .w_full()
            .min_w_0()
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(rename_input_radius))
            .clip_rounded()
            .border_color(if rename_focused {
                rgb(tokens.ui.accent)
            } else {
                rgba((tokens.ui.accent << 8) | 0x66)
            })
            .bg(oxideterm_gpui_ui::control_field_fill_color(&tokens))
            .text_size(px(tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.state.update(cx, |ai, _| {
                        ai.focus_conversation_rename();
                        ai.set_model_selector_search_focused(false);
                    });
                    (this.bindings.request)(
                        AiTranscriptRequest::RenamePointer(event.clone()),
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(
                |this, event: &gpui::MouseMoveEvent, window, cx| {
                    (this.bindings.request)(
                        AiTranscriptRequest::RenameDrag(event.clone()),
                        Some(window),
                        cx,
                    );
                },
            ));
            div()
                .flex_1()
                .min_w_0()
                .child(text_input_anchor_probe(
                    rename.anchor,
                    input,
                    move |anchor, window, cx| set_anchor(anchor, window, cx),
                ))
                .into_any_element()
        } else {
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(tokens.metrics.ui_text_xs))
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if is_active {
                    rgb(tokens.ui.text)
                } else {
                    rgb(tokens.ui.text_secondary)
                })
                .child(title.clone())
                .into_any_element()
        };

        let left_indicator = if multi_select {
            let toggle_id = id.clone();
            div()
                .flex_none()
                .pt(px(1.0))
                .child(checkbox(
                    &tokens,
                    SharedString::from(format!("ai-wb-check-{index}")),
                    String::new(),
                    selected,
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.state
                            .update(cx, |ai, _| ai.toggle_conversation_selection(&toggle_id));
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .into_any_element()
        } else if row.live.awaiting_approval {
            div()
                .flex_none()
                .w(px(14.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(6.5))
                        .rounded_full()
                        .bg(rgb(tokens.ui.warning)),
                )
                .into_any_element()
        } else if row.live.streaming {
            div()
                .flex_none()
                .w(px(14.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .child(div().size(px(6.5)).rounded_full().bg(rgb(tokens.ui.accent)))
                .into_any_element()
        } else if row.live.unread {
            div()
                .flex_none()
                .w(px(14.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(6.0))
                        .rounded_full()
                        .bg(rgb(tokens.ui.success)),
                )
                .into_any_element()
        } else if pinned {
            div()
                .flex_none()
                .w(px(14.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .child(Self::render_lucide_icon(
                    LucideIcon::Pin,
                    11.0,
                    rgb(tokens.ui.accent),
                ))
                .into_any_element()
        } else if row.cli_origin {
            div()
                .flex_none()
                .w(px(14.0))
                .h(px(16.0))
                .flex()
                .items_center()
                .justify_center()
                .child(Self::render_lucide_icon(
                    LucideIcon::Terminal,
                    11.0,
                    rgb(tokens.ui.text_muted),
                ))
                .into_any_element()
        } else {
            div().w(px(0.0)).flex_none().into_any_element()
        };

        let meta_time = compact_relative_time(row.updated_at_ms, now_date, yesterday_label);
        let meta_turns = self.ai_conversation_turns_label(row.turn_count);
        let status_tag = if row.live.awaiting_approval {
            Some((self.i18n.t("ai.agents.approval"), tokens.ui.warning))
        } else if row.live.streaming {
            Some((self.i18n.t("ai.agents.running"), tokens.ui.accent))
        } else {
            None
        };

        let action_btn =
            |btn_id: String,
             icon: LucideIcon,
             color: u32,
             hover_tint: u32,
             tooltip: String,
             on_press: Box<dyn Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>)>,
             cx: &mut Context<Self>| {
                div()
                    .id(SharedString::from(btn_id))
                    .flex_none()
                    .size(px(20.0))
                    .rounded(px(tokens.radii.sm))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgba((hover_tint << 8) | 0x20)))
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
                    })
                    .child(Self::render_lucide_icon(icon, 12.0, rgb(color)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event, window, cx| {
                            on_press(this, event, window, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
            };

        let pin_id = id.clone();
        let rename_id = id.clone();
        let rename_title = title;
        let export_id = id.clone();
        let archive_id = id.clone();
        let delete_id = id.clone();
        let click_id = id.clone();

        let rename_actions = is_renaming.then(|| {
            let save_tooltip = self.i18n.t("ai.chat.save_conversation_title");
            let cancel_tooltip = self.i18n.t("ai.message.cancel");
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .id(SharedString::from(format!("ai-wb-rename-save-{rename_id}")))
                        .flex_none()
                        .size(px(24.0))
                        .rounded(px(rename_input_radius))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .bg(rgba((tokens.ui.accent << 8) | 0x18))
                        .hover(move |style| style.bg(rgba((tokens.ui.accent << 8) | 0x2a)))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens,
                                save_tooltip.clone(),
                                None,
                                cx,
                            )
                        })
                        .child(Self::render_lucide_icon(
                            LucideIcon::Check,
                            13.0,
                            rgb(tokens.ui.accent),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                (this.bindings.request)(AiTranscriptRequest::SaveRename, None, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "ai-wb-rename-cancel-{rename_id}"
                        )))
                        .flex_none()
                        .size(px(24.0))
                        .rounded(px(rename_input_radius))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover_bg))
                        .tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens,
                                cancel_tooltip.clone(),
                                None,
                                cx,
                            )
                        })
                        .child(Self::render_lucide_icon(
                            LucideIcon::X,
                            13.0,
                            rgb(tokens.ui.text_muted),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                (this.bindings.request)(
                                    AiTranscriptRequest::CancelRename,
                                    None,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
        });

        let hover_actions = (!multi_select && !is_renaming).then(|| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(1.0))
                .opacity(0.0)
                .group_hover(row_group.clone(), |style| style.opacity(1.0))
                .child(action_btn(
                    format!("ai-wb-pin-{pin_id}"),
                    if pinned {
                        LucideIcon::PinOff
                    } else {
                        LucideIcon::Pin
                    },
                    if pinned {
                        tokens.ui.accent
                    } else {
                        tokens.ui.text_muted
                    },
                    tokens.ui.accent,
                    self.i18n.t(if pinned {
                        "ai.chat.unpin_conversation"
                    } else {
                        "ai.chat.pin_conversation"
                    }),
                    Box::new(move |this, _, _, cx| {
                        this.state
                            .update(cx, |ai, _| ai.set_conversation_pinned(&pin_id, !pinned));
                    }),
                    cx,
                ))
                .child(action_btn(
                    format!("ai-wb-rename-{rename_id}"),
                    LucideIcon::Pencil,
                    tokens.ui.text_muted,
                    tokens.ui.accent,
                    self.i18n.t("ai.chat.rename_conversation"),
                    Box::new(move |this, _, window, cx| {
                        (this.bindings.request)(
                            AiTranscriptRequest::BeginRename(
                                rename_id.to_string(),
                                rename_title.clone(),
                            ),
                            Some(window),
                            cx,
                        );
                    }),
                    cx,
                ))
                .child(action_btn(
                    format!("ai-wb-export-{export_id}"),
                    LucideIcon::Download,
                    tokens.ui.text_muted,
                    tokens.ui.accent,
                    self.i18n.t("ai.chat.export_markdown"),
                    Box::new(move |this, _, window, cx| {
                        (this.bindings.request)(
                            AiTranscriptRequest::ExportConversationMarkdown(export_id.to_string()),
                            Some(window),
                            cx,
                        );
                    }),
                    cx,
                ))
                .child(action_btn(
                    format!("ai-wb-archive-{archive_id}"),
                    if archived {
                        LucideIcon::RotateCcw
                    } else {
                        LucideIcon::Archive
                    },
                    tokens.ui.text_muted,
                    tokens.ui.accent,
                    self.i18n.t(if archived {
                        "ai.chat.restore_conversation"
                    } else {
                        "ai.chat.archive_conversation"
                    }),
                    Box::new(move |this, _, _, cx| {
                        this.state.update(cx, |ai, _| {
                            ai.set_conversation_archived(&archive_id, !archived)
                        });
                    }),
                    cx,
                ))
                .child(action_btn(
                    format!("ai-wb-delete-{delete_id}"),
                    LucideIcon::Trash2,
                    tokens.ui.text_muted,
                    tokens.ui.error,
                    self.i18n.t("ai.chat.delete_conversation"),
                    Box::new(move |this, _, _, cx| {
                        this.state.update(cx, |ai, cx| {
                            ai.open_chat_confirm(
                                crate::state::AiChatConfirmKind::DeleteConversation {
                                    conversation_id: Arc::from(delete_id.as_ref()),
                                },
                                cx,
                            );
                        });
                    }),
                    cx,
                ))
        });

        div()
            .id(SharedString::from(format!("ai-wb-item-{index}")))
            .group(row_group.clone())
            .relative()
            .mx(px(6.0))
            .my(px(1.0))
            .px(px(8.0))
            .py(px(7.0))
            .rounded(px(if modern {
                tokens.radii.modern_row()
            } else {
                tokens.radii.md
            }))
            .border_1()
            .border_color(if highlighted && !is_active {
                rgba((tokens.ui.accent << 8) | 0x45)
            } else {
                rgba(0x00000000)
            })
            .bg(row_bg)
            .when(!is_renaming, |el| el.cursor_pointer())
            .when(!is_active && !selected && !is_renaming, |el| {
                el.hover(move |style| style.bg(hover_bg))
            })
            .flex()
            .items_start()
            .gap(px(6.0))
            .child(left_indicator)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .child(title_control)
                            .children(rename_actions)
                            .when(!is_renaming, |line| {
                                line.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(10.5))
                                        .text_color(rgba((tokens.ui.text_muted << 8) | 0xa8))
                                        .child(meta_time),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .overflow_hidden()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .text_size(px(10.5))
                                    .text_color(rgba((tokens.ui.text_muted << 8) | 0x99))
                                    .when_some(status_tag, |meta, (label, color)| {
                                        meta.child(
                                            div()
                                                .flex_none()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(rgb(color))
                                                .child(label),
                                        )
                                    })
                                    .when_some(row.host_label, |meta, host| {
                                        meta.child(
                                            div()
                                                .min_w_0()
                                                .max_w(px(120.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .child(Self::render_lucide_icon(
                                                    LucideIcon::Server,
                                                    9.5,
                                                    rgba((tokens.ui.text_muted << 8) | 0x99),
                                                ))
                                                .child(div().min_w_0().truncate().child(host)),
                                        )
                                    })
                                    .child(div().flex_none().child(meta_turns)),
                            )
                            .children(hover_actions),
                    )
                    .when_some(row.snippet, |col, snippet| {
                        col.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .pt(px(2.0))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(10.5))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::MessageSquare,
                                    9.5,
                                    rgba((tokens.ui.text_muted << 8) | 0x99),
                                ))
                                .child(div().min_w_0().flex_1().truncate().child(snippet)),
                        )
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if is_renaming {
                        this.state.update(cx, |ai, _| {
                            ai.focus_conversation_rename();
                            ai.set_model_selector_search_focused(false);
                        });
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if multi_select {
                        this.state
                            .update(cx, |ai, _| ai.toggle_conversation_selection(&click_id));
                    } else {
                        this.state.update(cx, |ai, _| {
                            ai.select_conversation(click_id.to_string());
                            ai.reset_chat_for_conversation_selection();
                        });
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}
