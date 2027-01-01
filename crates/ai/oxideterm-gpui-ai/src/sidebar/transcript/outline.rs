const AI_CHAT_OUTLINE_MIN_TURNS: usize = 3;
const AI_CHAT_OUTLINE_MAX_TICKS: usize = 24;
const AI_CHAT_OUTLINE_ENTER_DELAY_MS: u64 = 100;
const AI_CHAT_OUTLINE_LEAVE_DELAY_MS: u64 = 240;
const AI_CHAT_OUTLINE_MIN_VIEWPORT_WIDTH: f32 = 220.0;
const AI_CHAT_OUTLINE_EDGE_INSET: f32 = 4.0;
const AI_CHAT_OUTLINE_TOP_OFFSET: f32 = 56.0;
const AI_CHAT_OUTLINE_PREVIEW_MAX_CHARS: usize = 96;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AiChatOutlineTurnStatus {
    Idle,
    Streaming,
    AwaitingApproval,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct AiChatOutlineEntry {
    turn_number: usize,
    list_index: usize,
    preview: String,
    tool_count: usize,
    status: AiChatOutlineTurnStatus,
    active: bool,
}

fn format_ai_chat_outline_preview(raw: &str, fallback: &str) -> String {
    let mut normalized = String::new();
    let mut count = 0usize;
    let mut prev_space = true;
    let mut truncated = false;

    for ch in raw.chars() {
        let mapped = if ch.is_whitespace() || ch.is_control() {
            ' '
        } else {
            ch
        };
        if mapped == ' ' {
            if prev_space {
                continue;
            }
            prev_space = true;
        } else {
            prev_space = false;
        }
        if count >= AI_CHAT_OUTLINE_PREVIEW_MAX_CHARS {
            truncated = true;
            break;
        }
        normalized.push(mapped);
        count += 1;
    }

    let trimmed = normalized.trim_end();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    if truncated {
        let mut out = trimmed.to_owned();
        out.push('…');
        out
    } else {
        trimmed.to_owned()
    }
}

fn resolve_ai_chat_outline_active_prompt(
    prompts: &[AiStickyPrompt],
    top_item_ix: usize,
) -> Option<usize> {
    if prompts.is_empty() {
        return None;
    }
    let next = prompts.partition_point(|prompt| prompt.list_index <= top_item_ix);
    Some(next.saturating_sub(1))
}

fn build_ai_chat_outline_entries(
    messages: &[AiChatMessage],
    prompts: &[AiStickyPrompt],
    active_prompt_index: Option<usize>,
    fallback_preview: &str,
) -> Vec<AiChatOutlineEntry> {
    let mut entries = Vec::with_capacity(prompts.len());
    for (idx, prompt) in prompts.iter().enumerate() {
        let Some(user_message) = messages.get(prompt.message_index) else {
            continue;
        };
        if user_message.role != AiChatRole::User {
            continue;
        }
        let next_message_index = prompts.get(idx + 1).map_or(messages.len(), |next| {
            next.message_index.min(messages.len())
        });
        let mut tool_count = 0usize;
        let mut streaming = false;
        let mut awaiting_approval = false;

        if prompt.message_index + 1 < next_message_index {
            for reply in &messages[prompt.message_index + 1..next_message_index] {
                if reply.role != AiChatRole::Assistant {
                    continue;
                }
                if reply.is_streaming {
                    streaming = true;
                }
                tool_count = tool_count.saturating_add(reply.tool_calls.len());
                for call in &reply.tool_calls {
                    if matches!(
                        ai_tool_status_from_value(call.get("status")),
                        AiToolStatus::PendingApproval | AiToolStatus::PendingSelection
                    ) {
                        awaiting_approval = true;
                    }
                }
            }
        }

        let status = if awaiting_approval {
            AiChatOutlineTurnStatus::AwaitingApproval
        } else if streaming {
            AiChatOutlineTurnStatus::Streaming
        } else {
            AiChatOutlineTurnStatus::Idle
        };

        entries.push(AiChatOutlineEntry {
            turn_number: idx + 1,
            list_index: prompt.list_index,
            preview: format_ai_chat_outline_preview(&user_message.content, fallback_preview),
            tool_count,
            status,
            active: active_prompt_index == Some(idx),
        });
    }
    entries
}

/// Keeps the idle right-edge dash rail compact on long threads while always preserving
/// the endpoints, the active viewport turn, and any turn currently streaming or awaiting approval.
fn sample_ai_chat_outline_ticks(entries: &[AiChatOutlineEntry], max_ticks: usize) -> Vec<usize> {
    let total = entries.len();
    if total == 0 || max_ticks == 0 {
        return Vec::new();
    }
    if total <= max_ticks {
        return (0..total).collect();
    }

    let mut selected = std::collections::BTreeSet::new();
    for (idx, entry) in entries.iter().enumerate() {
        if entry.active || entry.status != AiChatOutlineTurnStatus::Idle {
            selected.insert(idx);
        }
    }
    if selected.len() < max_ticks {
        selected.insert(0);
    }
    if selected.len() < max_ticks {
        selected.insert(total - 1);
    }

    if selected.len() < max_ticks {
        let step_slots = max_ticks - 1;
        for slot in 0..max_ticks {
            if selected.len() >= max_ticks {
                break;
            }
            let idx = (slot * (total - 1)) / step_slots;
            selected.insert(idx);
        }
    }

    if selected.len() > max_ticks {
        // If too many turns are simultaneously marked important, keep priority around the active turn.
        let mut prioritized: Vec<usize> = selected.into_iter().collect();
        prioritized.sort_by_key(|&idx| {
            let entry = &entries[idx];
            let rank = if entry.active {
                0u8
            } else if entry.status == AiChatOutlineTurnStatus::AwaitingApproval {
                1u8
            } else if entry.status == AiChatOutlineTurnStatus::Streaming {
                2u8
            } else {
                3u8
            };
            (rank, idx)
        });
        prioritized.truncate(max_ticks);
        prioritized.sort_unstable();
        return prioritized;
    }

    selected.into_iter().collect()
}

fn ai_chat_outline_overlay(
    state: gpui::ListState,
    prompts: Rc<[AiStickyPrompt]>,
    scrollbar_right_inset: f32,
    mut render: impl FnMut(
        Option<usize>,
        gpui::Size<gpui::Pixels>,
        &mut Window,
        &mut App,
    ) -> Option<AnyElement>
    + 'static,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, cx| {
            if f32::from(bounds.size.width) < AI_CHAT_OUTLINE_MIN_VIEWPORT_WIDTH
                || f32::from(bounds.size.height) < 120.0
            {
                return None;
            }
            let top = state.logical_scroll_top().item_ix;
            let active_index = resolve_ai_chat_outline_active_prompt(&prompts, top);
            let mut content = render(active_index, bounds.size, window, cx)?;
            let size = content.layout_as_root(
                gpui::size(
                    gpui::AvailableSpace::MinContent,
                    gpui::AvailableSpace::MinContent,
                ),
                window,
                cx,
            );
            let right_offset = px(scrollbar_right_inset + AI_CHAT_OUTLINE_EDGE_INSET);
            let origin_x =
                (bounds.right() - size.width - right_offset).max(bounds.left() + px(8.0));
            let max_top = (bounds.bottom() - size.height - px(10.0)).max(bounds.top() + px(8.0));
            let origin_y = (bounds.top() + px(AI_CHAT_OUTLINE_TOP_OFFSET)).min(max_top);
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                content.prepaint_at(gpui::point(origin_x, origin_y), window, cx);
            });
            Some(content)
        },
        move |bounds, content, window, cx| {
            if let Some(mut content) = content {
                window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                    content.paint(window, cx);
                });
            }
        },
    )
    .absolute()
    .inset_0()
}

impl AiAssistantSidebarView {
    fn set_outline_rail_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.outline_rail_hovered = hovered;
        self.reconcile_outline_hover(cx);
    }

    fn set_outline_popover_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.outline_popover_hovered = hovered;
        self.reconcile_outline_hover(cx);
    }

    fn reconcile_outline_hover(&mut self, cx: &mut Context<Self>) {
        let should_open = self.outline_rail_hovered || self.outline_popover_hovered;
        self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
        let generation = self.outline_hover_generation;
        if self.outline_open == should_open {
            return;
        }
        let delay = std::time::Duration::from_millis(if should_open {
            AI_CHAT_OUTLINE_ENTER_DELAY_MS
        } else {
            AI_CHAT_OUTLINE_LEAVE_DELAY_MS
        });
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |this, cx| {
                let desired = this.outline_rail_hovered || this.outline_popover_hovered;
                if this.outline_hover_generation == generation && this.outline_open != desired {
                    this.outline_open = desired;
                    this.body.update(cx, |_, cx| cx.notify());
                }
            });
        })
        .detach();
    }

    fn toggle_outline_open(&mut self, cx: &mut Context<Self>) {
        self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
        self.outline_open = !self.outline_open;
        if !self.outline_open {
            self.outline_popover_hovered = false;
        }
        self.body.update(cx, |_, cx| cx.notify());
    }

    fn close_outline(&mut self, cx: &mut Context<Self>) {
        self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
        self.outline_rail_hovered = false;
        self.outline_popover_hovered = false;
        if self.outline_open {
            self.outline_open = false;
            self.body.update(cx, |_, cx| cx.notify());
        }
    }

    fn render_ai_chat_outline_overlay(
        &self,
        conversation_id: &str,
        active_prompt_index: Option<usize>,
        viewport_size: gpui::Size<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.frame().show_conversation_outline {
            return None;
        }
        let rows = self.rows.as_ref()?;
        if rows.conversation != conversation_id || rows.prompts.len() < AI_CHAT_OUTLINE_MIN_TURNS {
            return None;
        }
        let ai = self.state.read(cx);
        let conversation = ai.active_sidebar_conversation()?;
        if conversation.id != conversation_id {
            return None;
        }
        let fallback_preview = self.i18n.t("ai.chat.outline_attachment_fallback");
        let entries = build_ai_chat_outline_entries(
            &conversation.messages,
            &rows.prompts,
            active_prompt_index,
            &fallback_preview,
        );
        if entries.len() < AI_CHAT_OUTLINE_MIN_TURNS {
            return None;
        }

        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let open = self.outline_open;
        let ticks = sample_ai_chat_outline_ticks(&entries, AI_CHAT_OUTLINE_MAX_TICKS);

        let rail_pill = div()
            .id("ai-chat-outline-rail")
            .w(px(14.0))
            .py(px(6.0))
            .px(px(2.0))
            .rounded_full()
            .cursor_pointer()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.0))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.set_outline_rail_hovered(*hovered, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_outline_open(cx);
                cx.stop_propagation();
            }))
            .children(ticks.into_iter().map(|entry_idx| {
                let entry = &entries[entry_idx];
                let (width, height, color) = if entry.active {
                    (10.0, 1.5, rgb(tokens.ui.accent))
                } else {
                    match entry.status {
                        AiChatOutlineTurnStatus::AwaitingApproval => {
                            (8.0, 1.5, rgb(tokens.ui.warning))
                        }
                        AiChatOutlineTurnStatus::Streaming => {
                            (8.0, 1.5, rgba((tokens.ui.accent << 8) | 0xbf))
                        }
                        AiChatOutlineTurnStatus::Idle => (
                            5.0,
                            1.5,
                            rgba((tokens.ui.text_muted << 8) | if open { 0x85 } else { 0x45 }),
                        ),
                    }
                };
                div().w(px(width)).h(px(height)).rounded_full().bg(color)
            }));

        if !open {
            return Some(rail_pill.into_any_element());
        }

        let viewport_w = f32::from(viewport_size.width);
        let viewport_h = f32::from(viewport_size.height);
        let right_clear = self.frame().scrollbar_right_inset + AI_CHAT_OUTLINE_EDGE_INSET;
        let popover_width = (viewport_w - right_clear - 26.0).clamp(188.0, 260.0);
        let list_max_height = (viewport_h - AI_CHAT_OUTLINE_TOP_OFFSET - 58.0).clamp(112.0, 312.0);
        let radius = if modern {
            tokens.radii.modern_menu()
        } else {
            tokens.radii.lg
        };
        let row_radius = if modern {
            tokens.radii.modern_row()
        } else {
            tokens.radii.md
        };
        let border_color = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
        } else {
            rgb(tokens.ui.border)
        };
        let divider_color = rgba((tokens.ui.border << 8) | 0x24);
        let page = ai.history.pages.get(conversation_id);
        let has_older = page.is_some_and(|page| page.before.is_some());
        let loading_older = page.is_some_and(|page| page.loading);
        let list_state = ai.chat_ui().message_list_state.clone();
        let active_conv_id = conversation_id.to_owned();
        let mono_font = self.frame().mono_font.clone();
        let title_text = self.i18n.t("ai.chat.conversation_outline");
        let turns_badge = self.ai_conversation_turns_label(entries.len());

        let header = div()
            .flex_none()
            .px(px(10.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(divider_color)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(Self::render_lucide_icon(
                        LucideIcon::ListTree,
                        12.0,
                        rgb(tokens.ui.text_muted),
                    ))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(tokens.ui.text_heading))
                            .child(title_text),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(10.0))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(turns_badge),
            );

        let older_button = has_older.then(|| {
            let load_conv_id = active_conv_id.clone();
            let label = self.i18n.t(if loading_older {
                "ai.history.loading"
            } else {
                "ai.history.older"
            });
            div()
                .id("ai-chat-outline-load-older")
                .mx(px(4.0))
                .mt(px(4.0))
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(row_radius))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .text_size(px(11.0))
                .text_color(rgb(tokens.ui.accent))
                .hover(move |style| style.bg(rgba((tokens.ui.accent << 8) | 0x16)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !loading_older {
                        this.state.update(cx, |ai, cx| {
                            ai.request_visible_history_page(load_conv_id.clone(), true, cx);
                        });
                    }
                    cx.stop_propagation();
                }))
                .child(Self::render_lucide_icon(
                    LucideIcon::ChevronUp,
                    12.0,
                    rgb(tokens.ui.accent),
                ))
                .child(label)
        });

        let rows_list = div()
            .id("ai-chat-outline-list")
            .w_full()
            .max_h(px(list_max_height))
            .overflow_y_scroll()
            .track_scroll(&self.outline_scroll)
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(entries.into_iter().map(|entry| {
                let jump_state = list_state.clone();
                let jump_conv = active_conv_id.clone();
                let item_ix = entry.list_index;
                let active = entry.active;
                let status_dot = match entry.status {
                    AiChatOutlineTurnStatus::AwaitingApproval => Some(rgb(tokens.ui.warning)),
                    AiChatOutlineTurnStatus::Streaming => Some(rgb(tokens.ui.accent)),
                    AiChatOutlineTurnStatus::Idle => None,
                };
                div()
                    .id(gpui::SharedString::from(format!(
                        "ai-chat-outline-turn-{}",
                        entry.turn_number
                    )))
                    .w_full()
                    .px(px(8.0))
                    .py(px(5.5))
                    .rounded(px(row_radius))
                    .cursor_pointer()
                    .when(active, |row| row.bg(rgba((tokens.ui.accent << 8) | 0x1a)))
                    .hover(move |style| {
                        style.bg(rgba(
                            (if active {
                                tokens.ui.accent
                            } else {
                                tokens.ui.border
                            } << 8)
                                | if active { 0x26 } else { 0x22 },
                        ))
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this
                            .state
                            .read(cx)
                            .conversation_state()
                            .active_conversation_id
                            .as_deref()
                            == Some(jump_conv.as_str())
                        {
                            jump_state.scroll_to(gpui::ListOffset {
                                item_ix,
                                offset_in_item: px(0.0),
                            });
                        }
                        this.close_outline(cx);
                        cx.stop_propagation();
                    }))
                    .child(
                        div()
                            .flex_none()
                            .min_w(px(16.0))
                            .font_family(mono_font.clone())
                            .text_size(px(10.0))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                rgb(tokens.ui.accent)
                            } else {
                                rgb(tokens.ui.text_muted)
                            })
                            .child(format!("{:02}", entry.turn_number)),
                    )
                    .when_some(status_dot, |row, color| {
                        row.child(
                            div()
                                .flex_none()
                                .w(px(5.0))
                                .h(px(5.0))
                                .rounded_full()
                                .bg(color),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .font_weight(if active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                rgb(tokens.ui.text)
                            } else {
                                rgb(tokens.ui.text_muted)
                            })
                            .child(entry.preview),
                    )
                    .when(entry.tool_count > 0, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .text_size(px(10.0))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Wrench,
                                    10.0,
                                    rgb(tokens.ui.text_muted),
                                ))
                                .child(entry.tool_count.to_string()),
                        )
                    })
            }));

        let list_scrollbar = oxideterm_gpui_ui::scroll::Scrollbar::new(&self.outline_scroll)
            .id("ai-chat-outline-scrollbar");

        let popover = oxideterm_gpui_ui::opaque_control_surface(
            material_surface(&tokens, div(), MaterialRole::Popover)
                .w(px(popover_width))
                .overflow_hidden()
                .rounded(px(radius))
                .when(modern, |card| card.clip_rounded())
                .border_1()
                .border_color(border_color)
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
                .flex()
                .flex_col()
                .child(header)
                .children(older_button)
                .child(
                    div()
                        .relative()
                        .w_full()
                        .child(rows_list)
                        .child(list_scrollbar),
                ),
        );

        // Attach `.occlude()` and `.on_hover(...)` to the same popover zone (including the
        // 6px bridge flush against the rail) so child hitboxes never block hover tracking.
        let popover_zone = div()
            .id("ai-chat-outline-popover-zone")
            .pr(px(6.0))
            .occlude()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.set_outline_popover_hovered(*hovered, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.outline_rail_hovered {
                    this.close_outline(cx);
                }
            }))
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(popover);

        Some(
            div()
                .id("ai-chat-outline-shell")
                .flex()
                .items_start()
                .child(popover_zone)
                .child(rail_pill)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod ai_chat_outline_tests {
    use super::*;

    fn test_message(
        id: &str,
        role: AiChatRole,
        content: &str,
        is_streaming: bool,
        tool_calls: Vec<serde_json::Value>,
    ) -> AiChatMessage {
        AiChatMessage {
            id: id.into(),
            role,
            content: content.into(),
            timestamp_ms: 0,
            model: None,
            context: None,
            thinking_content: None,
            is_streaming,
            metadata: None,
            tool_call_id: None,
            tool_calls,
            turn: None,
            transcript_ref: None,
            summary_ref: None,
            branches: None,
            suggestions: Vec::new(),
        }
    }

    #[test]
    fn outline_builds_turn_entries_and_preserves_important_sampled_ticks() {
        let messages = vec![
            test_message(
                "u1",
                AiChatRole::User,
                "  Check\n\tnginx   logs  ",
                false,
                vec![],
            ),
            test_message(
                "a1",
                AiChatRole::Assistant,
                "Inspecting",
                false,
                vec![
                    serde_json::json!({"id": "t1", "status": "completed"}),
                    serde_json::json!({"id": "t2", "status": "completed"}),
                ],
            ),
            test_message("u2", AiChatRole::User, "   \n  ", false, vec![]),
            test_message(
                "a2",
                AiChatRole::Assistant,
                "Running",
                true,
                vec![serde_json::json!({"id": "t3", "status": "pending_approval"})],
            ),
            test_message("u3", AiChatRole::User, "Summarize fix", false, vec![]),
            test_message("a3", AiChatRole::Assistant, "Streaming...", true, vec![]),
        ];
        let prompts = vec![
            AiStickyPrompt {
                list_index: 1,
                message_index: 0,
            },
            AiStickyPrompt {
                list_index: 3,
                message_index: 2,
            },
            AiStickyPrompt {
                list_index: 5,
                message_index: 4,
            },
        ];

        assert_eq!(resolve_ai_chat_outline_active_prompt(&prompts, 0), Some(0));
        assert_eq!(resolve_ai_chat_outline_active_prompt(&prompts, 4), Some(1));
        assert_eq!(resolve_ai_chat_outline_active_prompt(&prompts, 9), Some(2));

        let entries = build_ai_chat_outline_entries(&messages, &prompts, Some(1), "(Attachment)");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].preview, "Check nginx logs");
        assert_eq!(entries[0].tool_count, 2);
        assert_eq!(entries[0].status, AiChatOutlineTurnStatus::Idle);
        assert!(!entries[0].active);

        assert_eq!(entries[1].preview, "(Attachment)");
        assert_eq!(entries[1].tool_count, 1);
        assert_eq!(entries[1].status, AiChatOutlineTurnStatus::AwaitingApproval);
        assert!(entries[1].active);

        assert_eq!(entries[2].preview, "Summarize fix");
        assert_eq!(entries[2].tool_count, 0);
        assert_eq!(entries[2].status, AiChatOutlineTurnStatus::Streaming);
        assert!(!entries[2].active);

        let long_entries: Vec<AiChatOutlineEntry> = (0..40)
            .map(|idx| AiChatOutlineEntry {
                turn_number: idx + 1,
                list_index: idx * 2,
                preview: format!("Turn {}", idx + 1),
                tool_count: 0,
                status: match idx {
                    17 => AiChatOutlineTurnStatus::AwaitingApproval,
                    29 => AiChatOutlineTurnStatus::Streaming,
                    _ => AiChatOutlineTurnStatus::Idle,
                },
                active: idx == 23,
            })
            .collect();
        let sampled = sample_ai_chat_outline_ticks(&long_entries, AI_CHAT_OUTLINE_MAX_TICKS);
        assert_eq!(sampled.len(), AI_CHAT_OUTLINE_MAX_TICKS);
        assert_eq!(sampled.first(), Some(&0));
        assert_eq!(sampled.last(), Some(&39));
        assert!(sampled.contains(&17));
        assert!(sampled.contains(&23));
        assert!(sampled.contains(&29));
        assert!(sampled.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
