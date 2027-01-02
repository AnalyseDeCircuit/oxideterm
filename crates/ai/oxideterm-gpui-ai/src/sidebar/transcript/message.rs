const AI_USER_MESSAGE_COLLAPSED_MAX_LINES: usize = 6;
const AI_USER_MESSAGE_LINE_HEIGHT: f32 = 20.0;
const AI_USER_MESSAGE_COLLAPSED_MAX_HEIGHT: f32 =
    AI_USER_MESSAGE_COLLAPSED_MAX_LINES as f32 * AI_USER_MESSAGE_LINE_HEIGHT;
// Conservative narrow-sidebar column budget (ASCII=1, wide/CJK=2) used to
// detect wrapped user messages that exceed the 6-line preview height.
const AI_USER_MESSAGE_ESTIMATED_COLUMNS_PER_LINE: usize = 42;

fn ai_user_message_needs_collapse(content: &str) -> bool {
    let mut visual_lines = 0usize;
    for line in content.split('\n') {
        let mut columns = 0usize;
        for c in line.chars() {
            columns += if c.is_ascii() { 1 } else { 2 };
            if columns
                > (AI_USER_MESSAGE_COLLAPSED_MAX_LINES - visual_lines)
                    * AI_USER_MESSAGE_ESTIMATED_COLUMNS_PER_LINE
            {
                return true;
            }
        }
        visual_lines += columns
            .max(1)
            .div_ceil(AI_USER_MESSAGE_ESTIMATED_COLUMNS_PER_LINE);
        if visual_lines > AI_USER_MESSAGE_COLLAPSED_MAX_LINES {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct ToolDetails {
    args: Option<serde_json::Value>,
    formatted: std::cell::OnceCell<(Option<Arc<zeroize::Zeroizing<String>>>, SharedString)>,
    output: std::cell::OnceCell<SharedString>,
}

impl AiAssistantSidebarView {
    fn render_ai_stored_message(
        &self,
        conversation: &str,
        view: Arc<oxideterm_ai::HistoryMessageView>,
        last_assistant: bool,
        viewport: Option<AiMessageViewport>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_ai_owned_message(
            crate::state::history::HistoryViewOwner::Main(conversation.into()),
            view,
            last_assistant,
            viewport,
            cx,
        )
    }
    fn render_ai_owned_message(
        &self,
        owner: crate::state::history::HistoryViewOwner,
        view: Arc<oxideterm_ai::HistoryMessageView>,
        last_assistant: bool,
        viewport: Option<AiMessageViewport>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.state.update(cx, |ai, cx| {
            ai.retain_visible_history_body(owner.clone(), view.message.id.clone(), cx);
        });
        self.render_ai_history_message(
            &view.message,
            last_assistant,
            viewport,
            !matches!(owner, crate::state::history::HistoryViewOwner::Main(_)),
            cx,
        )
    }

    fn render_ai_message(
        &self,
        message: &AiChatMessage,
        last_assistant: bool,
        viewport: Option<AiMessageViewport>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.render_ai_history_message(message, last_assistant, viewport, false, cx)
    }

    fn render_ai_archive_page(
        &self,
        conversation: &str,
        message: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let view = self
            .state
            .read(cx)
            .history
            .archives
            .get(&(conversation.into(), message.into()))?;
        if !view.expanded {
            return None;
        }
        let loading = view.loading;
        let failed = view.failed;
        let older = view.before.is_some();
        let newer = view.cursors.len() > 1;
        let messages = view.messages.clone();
        let state = view.list.clone();
        let owner =
            crate::state::history::HistoryViewOwner::Archive(conversation.into(), message.into());
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .text_size(px(12.0))
            .text_color(rgb(self.tokens.ui.accent));
        for (enabled, direction, key) in [
            (older, true, "ai.history.older"),
            (newer, false, "ai.history.newer"),
        ] {
            if enabled && !loading {
                let conversation = conversation.to_owned();
                let message = message.to_owned();
                header = header.child(
                    div()
                        .id(key)
                        .cursor_pointer()
                        .child(self.i18n.t(key))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |ai, _| {
                                ai.page_history_archive(
                                    conversation.clone(),
                                    message.clone(),
                                    direction,
                                )
                            });
                            cx.notify();
                        })),
                );
            }
        }
        let mut body = div().flex().flex_col().gap(px(8.0)).child(header);
        if loading {
            body = body.child(self.i18n.t("ai.history.loading"));
        }
        if failed {
            body = body.child(self.i18n.t("ai.chat.load_failed_generic"));
        }
        let entity = cx.entity();
        body = body.child(
            tauri_virtual_list(state, ai_chat_virtual_list_spec(), move |index, _, cx| {
                let Some(message) = messages.get(index) else {
                    return div().into_any_element();
                };
                entity.update(cx, |this, cx| {
                    this.render_ai_history_description(owner.clone(), message, cx)
                })
            })
            .w_full()
            .h(px(400.0)),
        );
        Some(body.into_any_element())
    }

    fn render_ai_history_description(
        &self,
        owner: crate::state::history::HistoryViewOwner,
        description: &oxideterm_ai::MessageDescriptor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (view, failed) = self
            .state
            .read(cx)
            .history_view(&owner)
            .map(|page| {
                (
                    page.bodies
                        .get(&description.id)
                        .and_then(std::sync::Weak::upgrade),
                    page.body_errors.contains(&description.id),
                )
            })
            .unwrap_or_default();
        if let Some(view) = view {
            return self.render_ai_owned_message(owner, view, false, None, cx);
        }
        let id = description.id.clone();
        if !failed {
            self.state.update(cx, |ai, _| {
                ai.request_history_owned_body(owner.clone(), id.clone(), None, false)
            });
        }
        div()
            .flex()
            .flex_col()
            .child(description.preview.clone())
            .child(
                ai_message_action(
                    &self.tokens,
                    self.i18n.t(if failed {
                        "common.actions.retry"
                    } else {
                        "ai.history.loading"
                    }),
                    Self::render_lucide_icon(
                        LucideIcon::RefreshCw,
                        12.0,
                        rgb(self.tokens.ui.text_muted),
                    ),
                    false,
                )
                .id(gpui::SharedString::from(format!(
                    "history-body-{}",
                    description.storage_id
                )))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.update(cx, |ai, _| {
                        ai.request_history_owned_body(owner.clone(), id.clone(), None, true)
                    });
                    cx.notify();
                })),
            )
            .into_any_element()
    }

    fn render_ai_history_message(
        &self,
        message: &AiChatMessage,
        last_assistant: bool,
        viewport: Option<AiMessageViewport>,
        read_only: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if message
            .metadata
            .as_ref()
            .is_some_and(|metadata| metadata.kind == "compaction-anchor")
        {
            let original_count = message
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.original_count)
                .unwrap_or(0);
            let label = self
                .i18n
                .t_count("ai.context.compacted_messages", original_count as u64);
            let token_delta = message.summary_ref.as_ref().and_then(|summary_ref| {
                let before = summary_ref
                    .get("beforeTokens")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|v| usize::try_from(v).ok())?;
                let after = summary_ref
                    .get("afterTokens")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|v| usize::try_from(v).ok())?;
                (before > after)
                    .then(|| format!("{} → {}", ai_format_tokens(before), ai_format_tokens(after)))
            });
            let conversation = self
                .state
                .read(cx)
                .conversation_state()
                .active_conversation_id
                .clone()
                .unwrap_or_default();
            let range = message
                .metadata
                .as_ref()
                .and_then(|metadata| metadata.original_ref.clone());
            let has_range = range.is_some();
            let expanded = self
                .state
                .read(cx)
                .history
                .archives
                .get(&(conversation.clone(), message.id.clone()))
                .is_some_and(|view| view.expanded);
            let archive_id = message.id.clone();
            let archive_conversation = conversation.clone();
            return div()
                .px(px(self.tokens.spacing.three))
                .py(px(self.tokens.spacing.two))
                .child(
                    div()
                        .overflow_hidden()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.accent << 8) | 0x44))
                        .bg(rgb(self.tokens.ui.bg_sunken))
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "ai-archive-toggle-{}",
                                    message.id
                                )))
                                .when_some(range, |row, range| {
                                    row.cursor_pointer().on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.state.update(cx, |ai, _| {
                                                ai.toggle_history_archive(
                                                    archive_conversation.clone(),
                                                    archive_id.clone(),
                                                    range.clone(),
                                                )
                                            });
                                            cx.notify();
                                        },
                                    ))
                                })
                                .flex()
                                .items_center()
                                .gap(px(self.tokens.spacing.two))
                                .px(px(self.tokens.spacing.three))
                                .py(px(self.tokens.spacing.two))
                                .bg(rgba((self.tokens.ui.accent << 8) | 0x12))
                                .border_b_1()
                                .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
                                .hover(|style| style.bg(rgba((self.tokens.ui.accent << 8) | 0x1f)))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Archive,
                                    13.0,
                                    rgb(self.tokens.ui.accent),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(self.render_display_text_with_role(
                                            SelectableTextRole::NonSelectable,
                                            "ai-condensed-context-label",
                                            label.clone(),
                                            label,
                                            self.tokens.ui.text,
                                            cx,
                                        )),
                                )
                                .when_some(token_delta, |row, delta| {
                                    row.child(
                                        div()
                                            .flex_none()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(self.tokens.radii.sm))
                                            .bg(rgba((self.tokens.ui.success << 8) | 0x1a))
                                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                                            .text_color(rgb(self.tokens.ui.success))
                                            .child(delta),
                                    )
                                })
                                .when(has_range, |row| {
                                    row.child(Self::render_lucide_icon(
                                        if expanded {
                                            LucideIcon::ChevronDown
                                        } else {
                                            LucideIcon::ChevronRight
                                        },
                                        12.0,
                                        rgb(self.tokens.ui.text_muted),
                                    ))
                                }),
                        )
                        .child(
                            div()
                                .px(px(self.tokens.spacing.three))
                                .py(px(self.tokens.spacing.two))
                                .text_size(px(12.0))
                                .line_height(px(19.0))
                                .text_color(rgb(self.tokens.ui.text))
                                .child(self.render_ai_message_content(message, viewport, cx)),
                        ),
                )
                .children(self.render_ai_archive_page(&conversation, &message.id, cx))
                .into_any_element();
        }
        let role = match message.role {
            AiChatRole::User => oxideterm_gpui_ui::ai::AiMessageRole::User,
            AiChatRole::Assistant => oxideterm_gpui_ui::ai::AiMessageRole::Assistant,
            AiChatRole::System => oxideterm_gpui_ui::ai::AiMessageRole::Assistant,
            AiChatRole::Tool => oxideterm_gpui_ui::ai::AiMessageRole::Assistant,
        };
        let user = message.role == AiChatRole::User;
        let editing = !read_only
            && user
            && self.state.read(cx).chat_ui().editing_message_id.as_deref()
                == Some(message.id.as_str());
        let label = match message.role {
            AiChatRole::User => self.i18n.t("ai.message.you"),
            AiChatRole::Assistant => self.i18n.t("ai.chat.title"),
            AiChatRole::System => "System".to_string(),
            AiChatRole::Tool => "Tool".to_string(),
        };
        let mut header = div()
            .mb(px(self.tokens.spacing.one / 2.0))
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one + self.tokens.spacing.one / 2.0))
            .when(user, |row| row.flex_row_reverse())
            .child(ai_message_author(&self.tokens, label));
        if let Some(model) = (!user)
            .then_some(message.model.as_ref())
            .flatten()
            .filter(|model| !model.is_empty())
        {
            let model_label = model
                .split('/')
                .rfind(|part| !part.is_empty())
                .unwrap_or(model)
                .to_string();
            header = header.child(ai_message_model_label(&self.tokens, model_label));
        }
        if user {
            if let Some(meta) =
                oxideterm_ai::tool_resources::message_cross_conversation_meta(message)
            {
                let mut source_text = self
                    .i18n
                    .t("ai.message.from_conversation")
                    .replace("{{title}}", &meta.source_title);
                if meta.mode == "note" {
                    source_text.push_str(&format!(
                        " · {}",
                        self.i18n.t("ai.message.cross_conversation_note")
                    ));
                }
                header = header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.accent << 8) | 0x33))
                        .bg(rgba((self.tokens.ui.accent << 8) | 0x12))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.accent))
                        .child(Self::render_lucide_icon(
                            LucideIcon::MessageSquare,
                            10.0,
                            rgb(self.tokens.ui.accent),
                        ))
                        .child(source_text),
                );
            }
            header = header.child(ai_message_time(
                &self.tokens,
                time_label(
                    message.timestamp_ms,
                    &self.i18n.t("ai.chat.today"),
                    &self.i18n.t("ai.chat.yesterday"),
                ),
                user,
            ));
        }
        let structured_parts = ai_turn_parts(message);
        let has_structured_parts = structured_parts.is_some_and(|parts| !parts.is_empty());
        let thinking_content = (!has_structured_parts)
            .then(|| {
                message
                    .thinking_content
                    .as_ref()
                    .map(|content| content.trim())
                    .filter(|content| !content.is_empty())
            })
            .flatten();
        let thinking_expanded = self
            .state
            .read(cx)
            .chat_ui()
            .thinking_expansion_state
            .get(&message.id)
            .copied()
            .unwrap_or_else(|| self.frame().thinking_default_expanded);
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(rgb(self.tokens.ui.text));
        if let Some(thinking_content) = thinking_content {
            let compact = self.frame().thinking_style == AiThinkingStyle::Compact
                && !self
                    .disclosure_motions
                    .retained(&format!("ai:{}:thinking", message.id), thinking_expanded);
            if compact {
                let thinking_message_id = message.id.clone();
                body = body.child(
                    ai_thinking_compact(
                        &self.tokens,
                        self.i18n.t("ai.thinking.thought"),
                        Self::render_lucide_icon(
                            LucideIcon::Brain,
                            12.0,
                            rgb(self.tokens.ui.text_muted),
                        ),
                        self.render_animated_chevron(
                            (
                                gpui::SharedString::from(format!(
                                    "thinking-chevron-{}",
                                    message.id
                                )),
                                thinking_expanded as usize,
                            ),
                            thinking_expanded,
                            12.0,
                            rgb(self.tokens.ui.text_muted),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            let default_expanded = this.frame().thinking_default_expanded;
                            this.toggle_ai_thinking_with_motion(
                                thinking_message_id.clone(),
                                default_expanded,
                                cx,
                            );
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
                );
            } else {
                let thinking_message_id = message.id.clone();
                let thinking_header = ai_thinking_header(
                    &self.tokens,
                    self.i18n.t("ai.thinking.thought"),
                    message.is_streaming,
                    self.render_animated_chevron(
                        (
                            gpui::SharedString::from(format!("thinking-chevron-{}", message.id)),
                            thinking_expanded as usize,
                        ),
                        thinking_expanded,
                        12.0,
                        rgb(self.tokens.ui.text_muted),
                    ),
                    Self::render_lucide_icon(
                        LucideIcon::Brain,
                        12.0,
                        rgb(self.tokens.ui.text_muted),
                    ),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        let default_expanded = this.frame().thinking_default_expanded;
                        this.toggle_ai_thinking_with_motion(
                            thinking_message_id.clone(),
                            default_expanded,
                            cx,
                        );
                        cx.stop_propagation();
                        cx.notify();
                    }),
                );
                body = body.child(
                    ai_thinking_block(&self.tokens, thinking_expanded)
                        .child(thinking_header)
                        .when(
                            self.disclosure_motions.retained(
                                &format!("ai:{}:thinking", message.id),
                                thinking_expanded,
                            ),
                            |block| {
                                block.child(self.disclosure_motions.render(
                                    &format!("ai:{}:thinking", message.id),
                                    &self.tokens,
                                    div().child(ai_thinking_content(
                                        &self.tokens,
                                        ("ai-thinking", ai_message_element_seed(&message.id)),
                                        thinking_content.to_string(),
                                    )),
                                    None,
                                ))
                            },
                        ),
                );
            }
        }
        let has_tool_images = message
            .tool_calls
            .iter()
            .any(|call| call.pointer("/result/imageIds").is_some());
        let images = oxideterm_ai::message_images(message);
        let has_message_images = !has_tool_images && !images.is_empty();
        if has_message_images {
            let has_following_body = editing
                || has_structured_parts
                || !message.content.is_empty()
                || !message.tool_calls.is_empty();
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(has_following_body, |block| block.mb(px(8.0)))
                    .child(self.render_ai_images(images, false, cx)),
            );
        }
        if editing {
            body = body.child(self.render_ai_message_edit_body(cx));
        } else if has_structured_parts {
            body = self.render_ai_turn_parts(body, message, viewport, cx);
        } else {
            if !message.content.is_empty() {
                body = body.child(self.render_ai_message_content(message, viewport, cx));
            }
            if !message.tool_calls.is_empty() {
                body = body.child(self.render_ai_tool_calls(
                    message,
                    &message.id,
                    &message.tool_calls,
                    cx,
                ));
            }
        }
        if ai_message_is_awaiting_tool_summary(message) {
            // Structured turns may render several tool segments. Keep the
            // round-level transition at the message footer so it appears once.
            body = body.child(self.render_ai_tool_summary_indicator(message, cx));
        }
        if !user
            && let Some(checkpoint) = oxideterm_ai::agent::message_checkpoint(message)
            && (checkpoint.compaction_count > 0 || checkpoint.pruned_tool_outputs > 0)
        {
            let mut pills = div()
                .mt(px(self.tokens.spacing.one))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(self.tokens.spacing.one));
            if checkpoint.compaction_count > 0 {
                let mut text = self.i18n.t("ai.context.in_turn_compacted");
                if let (Some(before), Some(after)) = (
                    checkpoint.last_compacted_before_tokens,
                    checkpoint.last_compacted_after_tokens,
                ) {
                    text.push_str(&format!(
                        " ({} → {})",
                        ai_format_tokens(before),
                        ai_format_tokens(after)
                    ));
                }
                pills = pills.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.accent << 8) | 0x33))
                        .bg(rgba((self.tokens.ui.accent << 8) | 0x12))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.accent))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Archive,
                            10.0,
                            rgb(self.tokens.ui.accent),
                        ))
                        .child(text),
                );
            }
            if checkpoint.pruned_tool_outputs > 0 {
                let text = self.i18n.t_count(
                    "ai.context.pruned_tool_outputs",
                    checkpoint.pruned_tool_outputs as u64,
                );
                pills = pills.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
                        .bg(rgb(self.tokens.ui.bg_sunken))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Scissors,
                            10.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(text),
                );
            }
            body = body.child(pills);
        }
        if !read_only {
            if let Some(group) = self.render_ai_agent_group(&message.id, cx) {
                body = body.child(group);
            }
        }
        if !read_only && !user && !message.is_streaming && !editing {
            let copy_id = message.id.clone();
            let delete_id = message.id.clone();
            body = body.child(
                div()
                    .mt(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        ai_message_action(
                            &self.tokens,
                            self.i18n.t("ai.message.copy"),
                            Self::render_lucide_icon(
                                LucideIcon::Copy,
                                12.0,
                                rgba((self.tokens.ui.text_muted << 8) | 0x66),
                            ),
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.copy_ai_message(copy_id.clone(), cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .when(last_assistant, |row| {
                        row.child(
                            ai_message_action(
                                &self.tokens,
                                self.i18n.t(
                                    if oxideterm_ai::agent::recoverable_checkpoint(message)
                                        .is_some()
                                    {
                                        "settings_view.ai.resume_task"
                                    } else {
                                        "ai.message.regenerate"
                                    },
                                ),
                                Self::render_lucide_icon(
                                    LucideIcon::RotateCcw,
                                    12.0,
                                    rgba((self.tokens.ui.text_muted << 8) | 0x66),
                                ),
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.regenerate_ai_last_response(cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                    })
                    .child(
                        ai_message_action(
                            &self.tokens,
                            "",
                            Self::render_lucide_icon(
                                LucideIcon::Trash2,
                                12.0,
                                rgba((self.tokens.ui.error << 8) | 0xb3),
                            ),
                            true,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.request_delete_ai_message(delete_id.clone(), cx);
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        } else if user && !editing {
            let show_edit_delete = !read_only && !message.is_streaming;
            let collapsible =
                !message.content.is_empty() && ai_user_message_needs_collapse(&message.content);
            let branch_controls = (!read_only)
                .then(|| {
                    message
                        .branches
                        .as_ref()
                        .filter(|branches| branches.total > 1)
                })
                .flatten()
                .map(|branches| {
                    let prev_disabled = branches.active_index == 0;
                    let next_disabled = branches.active_index >= branches.total.saturating_sub(1);
                    let prev_index = branches.active_index.saturating_sub(1);
                    let next_index =
                        (branches.active_index + 1).min(branches.total.saturating_sub(1));
                    let prev_id = message.id.clone();
                    let next_id = message.id.clone();
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(self.tokens.spacing.one))
                        .child(
                            div()
                                .p(px(self.tokens.spacing.one / 2.0))
                                .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x66))
                                .opacity(if prev_disabled { 0.2 } else { 1.0 })
                                .cursor_pointer()
                                .hover(|style| style.text_color(rgb(self.tokens.ui.text_muted)))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::ChevronLeft,
                                    12.0,
                                    rgba((self.tokens.ui.text_muted << 8) | 0x66),
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        if !prev_disabled {
                                            this.switch_ai_message_branch(
                                                prev_id.clone(),
                                                prev_index,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .min_w(px(28.0))
                                .text_align(gpui::TextAlign::Center)
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x80))
                                .child(self.render_display_text_with_role_and_alpha(
                                    SelectableTextRole::PlainDocument,
                                    "ai-message-branches",
                                    message.id.as_str(),
                                    format!("{}/{}", branches.active_index + 1, branches.total),
                                    self.tokens.ui.text_muted,
                                    0x80 as f32 / 255.0,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .p(px(self.tokens.spacing.one / 2.0))
                                .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x66))
                                .opacity(if next_disabled { 0.2 } else { 1.0 })
                                .cursor_pointer()
                                .hover(|style| style.text_color(rgb(self.tokens.ui.text_muted)))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::ChevronRight,
                                    12.0,
                                    rgba((self.tokens.ui.text_muted << 8) | 0x66),
                                ))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        if !next_disabled {
                                            this.switch_ai_message_branch(
                                                next_id.clone(),
                                                next_index,
                                                cx,
                                            );
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                });
            if show_edit_delete || collapsible || branch_controls.is_some() {
                let expanded = !collapsible
                    || self
                        .state
                        .read(cx)
                        .chat_ui()
                        .user_message_expansion_state
                        .contains(&message.id);
                let mut actions = div()
                    .w_full()
                    .mt(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(2.0));
                if show_edit_delete {
                    let delete_id = message.id.clone();
                    let edit_id = message.id.clone();
                    actions = actions
                        .child(
                            ai_message_action(
                                &self.tokens,
                                self.i18n.t("ai.message.edit"),
                                Self::render_lucide_icon(
                                    LucideIcon::Pencil,
                                    12.0,
                                    rgba((self.tokens.ui.text_muted << 8) | 0x66),
                                ),
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, window, cx| {
                                    (this.bindings.request)(
                                        AiTranscriptRequest::EditMessage(edit_id.clone()),
                                        Some(window),
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            ai_message_action(
                                &self.tokens,
                                self.i18n.t("ai.message.delete"),
                                Self::render_lucide_icon(
                                    LucideIcon::Trash2,
                                    12.0,
                                    rgba((self.tokens.ui.error << 8) | 0xb3),
                                ),
                                true,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.request_delete_ai_message(delete_id.clone(), cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        );
                }
                if collapsible || branch_controls.is_some() {
                    let mut trailing = div()
                        .ml_auto()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.0));
                    if collapsible {
                        let toggle_id = message.id.clone();
                        trailing = trailing.child(
                            ai_message_action(
                                &self.tokens,
                                self.i18n.t(if expanded {
                                    "ai.message.collapse_message"
                                } else {
                                    "ai.message.expand_message"
                                }),
                                Self::render_lucide_icon(
                                    if expanded {
                                        LucideIcon::ChevronDown
                                    } else {
                                        LucideIcon::ChevronRight
                                    },
                                    12.0,
                                    rgba((self.tokens.ui.text_muted << 8) | 0x66),
                                ),
                                false,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.state.update(cx, |ai, _| {
                                        ai.toggle_user_message_expansion(toggle_id.clone());
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                        );
                    }
                    if let Some(branch_controls) = branch_controls {
                        trailing = trailing.child(branch_controls);
                    }
                    actions = actions.child(trailing);
                }
                body = body.child(actions);
            }
        }
        if !user
            && last_assistant
            && !message.is_streaming
            && !message.suggestions.is_empty()
            && !editing
        {
            body = body.child(self.render_ai_follow_up_suggestions(message, cx));
        }
        // Give each new user turn more top breathing room while keeping the
        // assistant reply tightly coupled to the prompt above it.
        let (pt, pb) = if user { (18.0, 6.0) } else { (4.0, 14.0) };
        div()
            .w_full()
            .flex_none()
            .px(px(self.tokens.spacing.three))
            .pt(px(pt))
            .pb(px(pb))
            .child(header)
            .child(ai_message_body(&self.tokens, role, body))
            .into_any_element()
    }

    fn render_ai_message_content(
        &self,
        message: &AiChatMessage,
        viewport: Option<AiMessageViewport>,
        cx: &Context<Self>,
    ) -> AnyElement {
        if message.role == AiChatRole::User {
            return self.render_ai_user_content(&message.id, &message.content, cx);
        }
        self.render_ai_markdown_content(
            &message.id,
            &message.id,
            &message.content,
            message.is_streaming,
            viewport,
            cx,
        )
    }

    fn render_ai_user_content(
        &self,
        message_id: &str,
        content: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let group_id = selectable_text_id("ai-user-message", message_id);
        let collapsed = ai_user_message_needs_collapse(content)
            && !self
                .state
                .read(cx)
                .chat_ui()
                .user_message_expansion_state
                .contains(message_id);
        div()
            .w_full()
            .min_w_0()
            .when(collapsed, |block| {
                block
                    .max_h(px(AI_USER_MESSAGE_COLLAPSED_MAX_HEIGHT))
                    .overflow_hidden()
            })
            .text_size(px((self.tokens.metrics.ui_text_sm - 1.0).max(11.0)))
            .line_height(px(AI_USER_MESSAGE_LINE_HEIGHT))
            .text_color(rgb(self.tokens.ui.text))
            .children(
                content
                    .split('\n')
                    .take(if collapsed {
                        AI_USER_MESSAGE_COLLAPSED_MAX_LINES
                    } else {
                        usize::MAX
                    })
                    .enumerate()
                    .map(|(line_index, line)| {
                        div()
                            .w_full()
                            .min_w_0()
                            .child(self.render_selectable_text_in_group(
                                group_id,
                                selectable_text_id(
                                    "ai-user-message-fragment",
                                    (group_id, line_index),
                                ),
                                line_index,
                                if collapsed {
                                    line.chars()
                                        .take(AI_USER_MESSAGE_COLLAPSED_MAX_LINES * 256)
                                        .collect::<String>()
                                } else {
                                    line.to_owned()
                                },
                                self.tokens.ui.text,
                                cx,
                            ))
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn render_ai_markdown_content(
        &self,
        message_id: &str,
        owner: &str,
        content: &str,
        streaming: bool,
        viewport: Option<AiMessageViewport>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut options = self.localized_markdown_options();
        options.code_action_label = self.i18n.t("terminal.ai.insert");
        options.base_font_size = (self.tokens.metrics.ui_text_sm - 1.0).max(11.0);
        options.block_gap = 10.0;
        // Compact heading scale and borderless hairline tables keep rich
        // inspection outputs readable inside the narrow chat sidebar.
        options.heading_font_scales = [1.45, 1.25, 1.12, 1.0, 0.92, 0.88];
        options.compact_tables = true;
        // AI markdown lives directly above the window image in the companion
        // sidebar, so its code surfaces must use the same translucent contract.
        options.background_surface_active = self.frame().window_background;
        let (document, measurements, top) = self.cached_ai_markdown_document(
            message_id,
            owner,
            content,
            streaming,
            viewport.is_some(),
            &mut options,
            cx,
        );
        let group_id = selectable_text_id("ai-markdown-message", message_id);
        if let Some(code) = options.code_windows.as_mut() {
            code.owner = group_id;
            code.viewport = viewport.map(|v| (v.origin, v.height));
        }
        let workspace = cx.entity();
        let mut code_actions = self.markdown_mermaid_actions(cx);
        // Child output cannot infer authority over the currently selected terminal.
        if self.frame().can_insert_command && self.state.read(cx).agents.detail.is_none() {
            code_actions.on_run = Some(Arc::new(move |mut command, window, cx| {
                // A fenced block's closing newline is Markdown syntax, not an Enter keystroke.
                if command.ends_with('\n') {
                    command.pop();
                    if command.ends_with('\r') {
                        command.pop();
                    }
                }
                let workspace = workspace.clone();
                // Markdown action callbacks are plain event callbacks, not
                // AiAssistantSidebarView listeners. Defer the entity write so code block
                // buttons cannot nest a AiAssistantSidebarView update inside another one.
                window.defer(cx, move |window, cx| {
                    let _ = workspace.update(cx, |this, cx| {
                        this.insert_ai_code_block_command(command, window, cx);
                    });
                });
            }));
        }
        let selectable = self.selectable_text_render_state(cx);
        let mut text_order = 0usize;
        let mut render_text = |key: markdown_render::MarkdownTextFragmentId,
                               text: gpui::SharedString,
                               runs: Vec<gpui::TextRun>,
                               links|
         -> AnyElement {
            let order = text_order;
            text_order = text_order.saturating_add(1);
            selectable.render_styled_text_in_group(
                SelectableTextRole::PlainDocument,
                group_id,
                selectable_text_id("ai-markdown-fragment", (group_id, order, &key)),
                order,
                text,
                runs,
                links,
                key.join_previous,
            )
        };
        let rendered = viewport
            .map(|viewport| {
                markdown_render::render_document_windowed_selectable_with_code_actions(
                    &document,
                    &measurements.prepare(&document, viewport.width, &options),
                    &self.tokens,
                    &options,
                    top.get().unwrap_or(viewport.top),
                    viewport.height,
                    AI_MARKDOWN_WINDOW_OVERDRAW_PX,
                    Some(&code_actions),
                    &mut render_text,
                )
            })
            .unwrap_or_else(|| {
                markdown_render::render_document_selectable_with_code_actions(
                    &document,
                    &self.tokens,
                    &options,
                    Some(&code_actions),
                    &mut render_text,
                )
            });
        div()
            .w_full()
            .min_w_0()
            .text_color(rgb(self.tokens.ui.text))
            .relative()
            .child(rendered)
            .when_some(viewport, |block, viewport| {
                // A turn may have several independent Markdown windows separated by
                // variable-height activity cards. Measure each segment in screen space.
                block.child(
                    gpui::canvas(
                        move |bounds, window, _| {
                            let local = (viewport.origin - f32::from(bounds.origin.y)).max(0.);
                            let prior = top.replace(Some(local)).unwrap_or(viewport.top);
                            if (prior - local).abs() > AI_MARKDOWN_WINDOW_OVERDRAW_PX * 0.25 {
                                window.refresh();
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .into_any_element()
    }

    pub fn render_ai_follow_up_suggestions(
        &self,
        message: &AiChatMessage,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .mt(px(self.tokens.spacing.two))
            .flex()
            .flex_wrap()
            .gap(px(self.tokens.spacing.one + self.tokens.spacing.one / 2.0))
            .children(message.suggestions.iter().map(|suggestion| {
                let text = suggestion.text.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.one))
                    .px(px(self.tokens.spacing.two))
                    .py(px(self.tokens.spacing.one))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
                    .text_size(px(11.0))
                    .text_color(rgba((self.tokens.ui.text_muted << 8) | 0xb3))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .border_color(rgba((self.tokens.ui.accent << 8) | 0x66))
                            .text_color(rgb(self.tokens.ui.accent))
                            .bg(rgba((self.tokens.ui.accent << 8) | 0x0d))
                    })
                    .child(Self::render_lucide_icon(
                        LucideIcon::MessageSquare,
                        12.0,
                        rgba((self.tokens.ui.text_muted << 8) | 0xb3),
                    ))
                    .child(div().min_w_0().child(text.clone()))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.send_ai_follow_up_suggestion(text.clone(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
            }))
            .into_any_element()
    }

    fn render_ai_turn_parts(
        &self,
        mut body: Div,
        message: &AiChatMessage,
        viewport: Option<AiMessageViewport>,
        cx: &Context<Self>,
    ) -> Div {
        let Some(parts) = ai_turn_parts(message) else {
            return body;
        };
        let index = ai_tool_index(message);
        for range in ai_activity_ranges(parts) {
            let segment_index = range.start;
            let segment_parts = &parts[range.clone()];
            if segment_parts.iter().any(ai_part_is_activity) {
                body = body.child(self.render_ai_activity_segment(
                    message,
                    &index,
                    segment_index,
                    segment_parts,
                    message.is_streaming && range.end == parts.len(),
                    cx,
                ));
                continue;
            }
            let part = &segment_parts[0];
            let part_type = part
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            match part_type {
                "text" => {
                    if let Some(text) = part.get("text").and_then(serde_json::Value::as_str) {
                        if text.trim().is_empty() {
                            continue;
                        }
                        let key = format!("{}-text-{segment_index}", message.id);
                        body = body.child(if message.role == AiChatRole::User {
                            self.render_ai_user_content(&key, text, cx)
                        } else {
                            self.render_ai_markdown_content(
                                &key,
                                &message.id,
                                text,
                                message.is_streaming && range.end == parts.len(),
                                viewport,
                                cx,
                            )
                        });
                    }
                }
                "warning" | "error" => {
                    if let Some(text) = part
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .filter(|text| !text.trim().is_empty())
                    {
                        body = body.child(
                            div()
                                .rounded(px(self.tokens.radii.md))
                                .border_1()
                                .border_color(rgba((self.tokens.ui.error << 8) | 0x66))
                                .bg(rgba((self.tokens.ui.error << 8) | 0x12))
                                .px(px(self.tokens.spacing.three))
                                .py(px(self.tokens.spacing.two))
                                .text_color(rgb(self.tokens.ui.error))
                                .child(self.render_selectable_text(
                                    selectable_text_id(
                                        "ai-turn-warning",
                                        (&message.id, segment_index),
                                    ),
                                    text.to_owned(),
                                    self.tokens.ui.error,
                                    cx,
                                )),
                        );
                    }
                }
                "guardrail" => {
                    if let Some(text) = part
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .filter(|text| !text.trim().is_empty())
                    {
                        body = body.child(self.render_ai_guardrail_part(
                            message,
                            segment_index,
                            part,
                            text,
                            cx,
                        ));
                    }
                }
                _ => {}
            }
        }
        body
    }

    fn render_ai_activity_segment(
        &self,
        message: &AiChatMessage,
        index: &HashMap<&str, &serde_json::Value>,
        start: usize,
        parts: &[serde_json::Value],
        active: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let calls = ai_activity_tool_calls(index, parts);
        let show_thinking = self.state.read(cx).agents.detail.is_none();
        let thinking_count = if show_thinking {
            parts
                .iter()
                .filter(|part| {
                    part.get("type").and_then(serde_json::Value::as_str) == Some("thinking")
                        && part
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|text| !text.trim().is_empty())
                })
                .count()
        } else {
            0
        };
        let interim_text_count = parts
            .iter()
            .filter(|part| {
                part.get("type").and_then(serde_json::Value::as_str) == Some("text")
                    && part
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|text| !text.trim().is_empty())
            })
            .count();
        // A solitary thinking block or solitary tool call already renders as one
        // compact collapsible row; only wrap multi-step worklogs in a shared tray.
        if calls.len() + thinking_count + interim_text_count <= 1 {
            return self
                .render_ai_activity_steps(message, start, parts, &calls, cx)
                .into_any_element();
        }
        let status = if calls.is_empty() {
            if active {
                AiToolStatus::Running
            } else {
                AiToolStatus::Completed
            }
        } else {
            ai_tool_group_status(&calls)
        };
        let waiting_for_input = matches!(
            status,
            AiToolStatus::PendingApproval | AiToolStatus::PendingSelection
        );
        let needs_attention = calls.iter().any(|(_, call)| {
            matches!(
                ai_tool_status_from_value(call.get("status")),
                AiToolStatus::PendingApproval
                    | AiToolStatus::PendingSelection
                    | AiToolStatus::Error
                    | AiToolStatus::Rejected
            )
        });
        // The transcript height cache tracks disclosures under this owner prefix.
        let key = format!("{}-thinking-activity-{start}", message.id);
        // Keep the worklog collapsed while streaming routine steps so multi-round
        // execution stays calm in the narrow sidebar; auto-open only for approvals,
        // questions, errors, or explicit user preference.
        let default_expanded = needs_attention || self.frame().thinking_default_expanded;
        let expanded = waiting_for_input
            || self
                .state
                .read(cx)
                .chat_ui()
                .thinking_expansion_state
                .get(&key)
                .copied()
                .unwrap_or(default_expanded);
        let active_call_name = calls
            .iter()
            .rev()
            .find(|(_, call)| {
                matches!(
                    ai_tool_status_from_value(call.get("status")),
                    AiToolStatus::Running | AiToolStatus::Approved | AiToolStatus::Pending
                )
            })
            .and_then(|(_, call)| call.get("name").and_then(serde_json::Value::as_str))
            .map(|name| self.ai_tool_display_name(name));
        let single_call_name = (calls.len() == 1)
            .then(|| {
                calls[0]
                    .1
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(|name| self.ai_tool_display_name(name))
            })
            .flatten();
        let is_running = active || matches!(status, AiToolStatus::Running | AiToolStatus::Approved);
        let label = if needs_attention {
            self.ai_tool_status_label(status)
        } else if is_running {
            if let Some(name) = active_call_name {
                if calls.len() > 1 {
                    format!("{name} · {}", calls.len())
                } else {
                    name
                }
            } else {
                self.i18n.t("ai.thinking.thinking")
            }
        } else if calls.is_empty() {
            self.i18n.t("ai.thinking.thought")
        } else if let Some(name) = single_call_name {
            name
        } else {
            self.i18n
                .t("ai.tool_use.group_heading")
                .replace("{{count}}", &calls.len().to_string())
        };
        let toggle_key = key.clone();
        let mut header = ai_thinking_header(
            &self.tokens,
            label,
            false,
            self.render_animated_chevron(
                (
                    SharedString::from(format!("ai-activity-chevron-{key}")),
                    expanded as usize,
                ),
                expanded,
                12.0,
                rgb(self.tokens.ui.text_muted),
            ),
            if is_running && !needs_attention {
                self.render_loading_icon(
                    (
                        SharedString::from(format!("ai-activity-status-{key}")),
                        0usize,
                    ),
                    12.0,
                    rgb(self.tokens.ui.text_muted),
                )
            } else {
                Self::render_lucide_icon(
                    if calls.is_empty() {
                        LucideIcon::Brain
                    } else if status == AiToolStatus::Completed {
                        LucideIcon::ListChecks
                    } else {
                        ai_tool_status_icon(status)
                    },
                    12.0,
                    rgb(if needs_attention {
                        ai_tool_status_color(&self.tokens, status)
                    } else {
                        self.tokens.ui.text_muted
                    }),
                )
            },
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                if !waiting_for_input {
                    this.toggle_ai_thinking_with_motion(toggle_key.clone(), default_expanded, cx);
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .id(SharedString::from(format!("ai-activity-header-{key}")));
        if !is_running
            && let Some(duration_ms) = ai_tool_group_duration(&calls)
            && duration_ms > 0
        {
            let duration_label = if duration_ms >= 1000 {
                format!("{:.1}s", duration_ms as f64 / 1000.0)
            } else {
                format!("{duration_ms}ms")
            };
            header = header.child(
                div()
                    .flex_none()
                    .ml(px(6.0))
                    .font_family(self.tokens.metrics.markdown_code_font_family)
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .text_size(px(10.0))
                    .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x99))
                    .child(duration_label),
            );
        }
        let motion_key = format!("ai:{key}:thinking");
        let mut group = div()
            .w_full()
            .min_w_0()
            .my(px(self.tokens.spacing.one / 2.0))
            .child(header);
        if self.disclosure_motions.retained(&motion_key, expanded) {
            let steps = self
                .render_ai_activity_steps(message, start, parts, &calls, cx)
                .ml(px(6.0))
                .pl(px(10.0))
                .pt(px(2.0))
                .gap(px(2.0))
                .border_l_1()
                .border_color(oxideterm_gpui_ui::hairline_divider_color(
                    &self.tokens,
                    false,
                ));
            group =
                group.child(
                    self.disclosure_motions
                        .render(&motion_key, &self.tokens, steps, None),
                );
        }
        group.into_any_element()
    }

    fn render_ai_activity_steps(
        &self,
        message: &AiChatMessage,
        start: usize,
        parts: &[serde_json::Value],
        calls: &[ActivityCall<'_>],
        cx: &Context<Self>,
    ) -> Div {
        let mut steps = div().flex().flex_col().w_full().min_w_0();
        let mut calls = calls.iter().peekable();
        for (offset, part) in parts.iter().enumerate() {
            match part.get("type").and_then(serde_json::Value::as_str) {
                Some("thinking") if self.state.read(cx).agents.detail.is_none() => {
                    if let Some(text) = part
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .filter(|text| !text.trim().is_empty())
                    {
                        steps = steps.child(
                            self.render_ai_thinking_part(
                                message,
                                start + offset,
                                text,
                                part.get("streaming")
                                    .and_then(serde_json::Value::as_bool)
                                    .unwrap_or(message.is_streaming),
                                cx,
                            ),
                        );
                    }
                }
                Some("text") => {
                    // Render intermediate agent narration as a quiet timeline note so it
                    // stays chronological inside the worklog without competing with the final reply.
                    if let Some(text) = part
                        .get("text")
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|text| !text.is_empty())
                    {
                        steps = steps.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .py(px(2.0))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .line_height(px(self.tokens.metrics.ui_text_xs * 1.45))
                                .child(self.render_selectable_text(
                                    selectable_text_id(
                                        "ai-turn-interim-note",
                                        (&message.id, start + offset),
                                    ),
                                    text.to_owned(),
                                    self.tokens.ui.text_muted,
                                    cx,
                                )),
                        );
                    }
                }
                Some("tool_call" | "tool_result") => {
                    if let Some((_, call)) = calls.next_if(|(index, _)| *index == offset) {
                        let key = format!("{}-tools-{}", message.id, start + offset);
                        steps = steps.child(self.render_ai_tool_calls(
                            message,
                            &key,
                            std::slice::from_ref(call.as_ref()),
                            cx,
                        ));
                    }
                }
                _ => {}
            }
        }
        steps
    }

    pub fn render_ai_guardrail_part(
        &self,
        message: &AiChatMessage,
        segment_index: usize,
        part: &serde_json::Value,
        text: &str,
        cx: &Context<Self>,
    ) -> Div {
        let code = part
            .get("code")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let strong = matches!(code, "tool-disabled-hard-deny" | "pseudo-tool-transcript");
        let raw_text = part
            .get("rawText")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty());
        let expanded_key = format!("{}-guardrail-{segment_index}", message.id);
        let expanded = self
            .state
            .read(cx)
            .chat_ui()
            .tool_call_expansion_state
            .contains(&expanded_key);
        let mut block = ai_guardrail_block(
            &self.tokens,
            text.to_string(),
            strong,
            Self::render_lucide_icon(
                LucideIcon::AlertTriangle,
                14.0,
                rgba((self.tokens.ui.warning << 8) | 0xe6),
            ),
        );
        if let Some(raw_text) = raw_text {
            let toggle_key = expanded_key.clone();
            block = block.child(
                div()
                    .mt(px(self.tokens.spacing.two))
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.one))
                    .text_size(px(11.0))
                    .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x99))
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(self.tokens.ui.text_muted)))
                    .child(self.render_animated_chevron(
                        (
                            gpui::SharedString::from(format!("raw-tool-chevron-{expanded_key}")),
                            expanded as usize,
                        ),
                        expanded,
                        12.0,
                        rgba((self.tokens.ui.text_muted << 8) | 0x99),
                    ))
                    .child(self.render_display_text_with_role_and_alpha(
                        SelectableTextRole::NonSelectable,
                        "ai-tool-context-action",
                        "view-original",
                        self.i18n.t("ai.context.view_original"),
                        self.tokens.ui.text_muted,
                        0x99 as f32 / 255.0,
                        cx,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.state.update(cx, |ai, _cx| {
                                ai.toggle_tool_call_expansion(toggle_key.clone());
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
            if expanded {
                block = block.child(ai_raw_block(
                    &self.tokens,
                    ("ai-guardrail-raw", ai_message_element_seed(&expanded_key)),
                    Some(220.0),
                    raw_text.to_string(),
                ));
            }
        }
        div().w_full().child(block)
    }

    pub fn render_ai_thinking_part(
        &self,
        message: &AiChatMessage,
        segment_index: usize,
        text: &str,
        streaming: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let thinking_key = format!("{}-thinking-{segment_index}", message.id);
        let thinking_expanded = self
            .state
            .read(cx)
            .chat_ui()
            .thinking_expansion_state
            .get(&thinking_key)
            .copied()
            .unwrap_or_else(|| self.frame().thinking_default_expanded);
        let compact = self.frame().thinking_style == AiThinkingStyle::Compact
            && !self
                .disclosure_motions
                .retained(&format!("ai:{thinking_key}:thinking"), thinking_expanded);
        if compact {
            let toggle_key = thinking_key.clone();
            return ai_thinking_compact(
                &self.tokens,
                self.i18n.t("ai.thinking.thought"),
                Self::render_lucide_icon(LucideIcon::Brain, 12.0, rgb(self.tokens.ui.text_muted)),
                self.render_animated_chevron(
                    (
                        gpui::SharedString::from(format!("thinking-stream-chevron-{thinking_key}")),
                        thinking_expanded as usize,
                    ),
                    thinking_expanded,
                    12.0,
                    rgb(self.tokens.ui.text_muted),
                ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    let default_expanded = this.frame().thinking_default_expanded;
                    this.toggle_ai_thinking_with_motion(toggle_key.clone(), default_expanded, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element();
        }

        let toggle_key = thinking_key.clone();
        let header = ai_thinking_header(
            &self.tokens,
            self.i18n.t("ai.thinking.thought"),
            streaming,
            self.render_animated_chevron(
                (
                    gpui::SharedString::from(format!("thinking-stream-chevron-{thinking_key}")),
                    thinking_expanded as usize,
                ),
                thinking_expanded,
                12.0,
                rgb(self.tokens.ui.text_muted),
            ),
            Self::render_lucide_icon(LucideIcon::Brain, 12.0, rgb(self.tokens.ui.text_muted)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event, _window, cx| {
                let default_expanded = this.frame().thinking_default_expanded;
                this.toggle_ai_thinking_with_motion(toggle_key.clone(), default_expanded, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        );
        ai_thinking_block(&self.tokens, thinking_expanded)
            .child(header)
            .when(
                self.disclosure_motions
                    .retained(&format!("ai:{thinking_key}:thinking"), thinking_expanded),
                |block| {
                    block.child(self.disclosure_motions.render(
                        &format!("ai:{thinking_key}:thinking"),
                        &self.tokens,
                        div().child(ai_thinking_content(
                            &self.tokens,
                            ("ai-thinking", ai_message_element_seed(&thinking_key)),
                            text.to_string(),
                        )),
                        None,
                    ))
                },
            )
            .into_any_element()
    }

    fn render_ai_tool_calls(
        &self,
        message: &AiChatMessage,
        segment_id: &str,
        calls: &[serde_json::Value],
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut block = ai_tool_block(&self.tokens);
        for call in calls {
            let approval_generation = call
                .get("approvalGeneration")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default();
            let id = call
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("tool-call")
                .to_string();
            let name = call
                .get("name")
                .and_then(serde_json::Value::as_str)
                .or_else(|| {
                    call.get("function")
                        .and_then(|function| function.get("name"))
                        .and_then(serde_json::Value::as_str)
                })
                .unwrap_or("tool")
                .to_string();
            let expansion_key = format!("{segment_id}:{id}");
            let expanded = self
                .state
                .read(cx)
                .chat_ui()
                .tool_call_expansion_state
                .contains(&expansion_key);
            let motion_key = format!("ai:{expansion_key}:tool");
            let show_details = self.disclosure_motions.retained(&motion_key, expanded);
            let status = ai_tool_status_from_value(call.get("status"));
            let risk = ai_tool_risk_from_value(call.get("risk"), &name);
            let approving = status == AiToolStatus::PendingApproval;
            let preview = approving
                .then(|| {
                    self.state
                        .read(cx)
                        .tool_approval_previews
                        .get(&(approval_generation, id.clone()))
                        .cloned()
                })
                .flatten();
            let arguments = preview
                .as_ref()
                .map(|text| text.as_str())
                .or_else(|| {
                    call.get("arguments")
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| {
                            call.pointer("/function/arguments")
                                .and_then(serde_json::Value::as_str)
                        })
                })
                .unwrap_or_default();
            let uncached;
            let cached;
            let details_data = {
                let parse = || ToolDetails {
                    args: (show_details || approving || name == "ask_user")
                        .then(|| serde_json::from_str(arguments).ok())
                        .flatten(),
                    ..Default::default()
                };
                let ai = self.state.read(cx);
                if show_details
                    && !approving
                    && preview.is_none()
                    && risk != AiToolRisk::CredentialSensitive
                    && ai.agents.detail.is_none()
                    && self
                        .rows
                        .as_ref()
                        .is_some_and(|r| r.positions.contains_key(&message.id))
                {
                    let revision = ai
                        .chat_ui()
                        .message_signature_cache
                        .borrow()
                        .version(&message.id, false);
                    let mut cache = self.markdown.borrow_mut();
                    let frame = cache.frame;
                    let slot = cache
                        .cards
                        .entry(expansion_key.clone())
                        .or_insert_with(|| (frame, revision, Rc::new(parse())));
                    if slot.1 != revision {
                        *slot = (frame, revision, Rc::new(parse()));
                    }
                    slot.0 = frame;
                    cached = slot.2.clone();
                    cached.as_ref()
                } else {
                    uncached = parse();
                    &uncached
                }
            };
            let arguments_value = &details_data.args;
            let result = call.get("result").filter(|value| !value.is_null());
            if name == "ask_user"
                && let Some(card) = self.render_ask_user_question_card(
                    approval_generation,
                    &id,
                    status,
                    arguments_value.as_ref(),
                    result,
                    cx,
                )
            {
                block = block.child(card);
                continue;
            }
            let recovery_code = result
                .and_then(|value| value.pointer("/error/code"))
                .and_then(serde_json::Value::as_str);
            let mut summary = recovery_code
                .and_then(ai_runtime_recovery_message_key)
                .map(|key| self.i18n.t(key))
                .or_else(|| {
                    (status == AiToolStatus::Completed && oxideterm_ai::web::is_web_tool(&name))
                        .then(|| {
                            self.i18n.t(if name == "search_web" {
                                "ai.web.search_done"
                            } else {
                                "ai.web.read_done"
                            })
                        })
                })
                .or_else(|| {
                    call.get("summary")
                        .and_then(serde_json::Value::as_str)
                        .map(|raw| self.localized_ai_tool_value("policy_reasons", raw))
                })
                .unwrap_or_else(
                    || match call.get("status").and_then(serde_json::Value::as_str) {
                        Some("waiting_condition") => {
                            self.i18n.t("settings_view.ai.waiting_condition")
                        }
                        Some("waiting_user") => self.i18n.t("settings_view.ai.waiting_user"),
                        Some("waiting_connection") => {
                            self.i18n.t("settings_view.ai.waiting_connection")
                        }
                        _ => self.ai_tool_status_label(status),
                    },
                );
            if let Some(deadline) = result
                .and_then(|value| value.get("waitDeadline"))
                .and_then(serde_json::Value::as_i64)
                .and_then(chrono::DateTime::from_timestamp_millis)
            {
                summary.push_str(" · ");
                summary.push_str(
                    &self.i18n.t("settings_view.ai.wait_until").replace(
                        "{{time}}",
                        &deadline
                            .with_timezone(&chrono::Local)
                            .format("%H:%M:%S")
                            .to_string(),
                    ),
                );
            }
            let bypass_approval = result
                .and_then(|value| value.pointer("/meta/approvalMode"))
                .and_then(serde_json::Value::as_str)
                == Some("bypass");
            let view = AiToolCallView {
                name: self.ai_tool_display_name(&name),
                summary,
                status,
                risk,
                risk_label: self.ai_tool_risk_label(risk),
                capability: result
                    .and_then(|value| value.pointer("/meta/capability"))
                    .and_then(serde_json::Value::as_str)
                    .map(|capability| self.ai_tool_capability_label(capability)),
                duration: result
                    .and_then(|value| value.pointer("/meta/durationMs"))
                    .and_then(serde_json::Value::as_u64)
                    .map(|duration| format!("{duration} ms")),
                pending_denied_command: risk == AiToolRisk::Destructive,
                bypass_approval,
                bypass_label: self.i18n.t("ai.tool_use.bypass_badge"),
            };
            let tool_mono_font = self.frame().mono_font.clone();
            let header_key = expansion_key.clone();
            let mut item = ai_tool_item(&self.tokens, &view).child(
                ai_tool_item_header(
                    &self.tokens,
                    &view,
                    expanded,
                    if matches!(status, AiToolStatus::Running | AiToolStatus::Approved) {
                        self.render_loading_icon(
                            (
                                gpui::SharedString::from(format!("ai-tool-status-{expansion_key}")),
                                0usize,
                            ),
                            12.0,
                            rgb(ai_tool_status_color(&self.tokens, status)),
                        )
                    } else {
                        Self::render_lucide_icon(
                            ai_tool_status_icon(status),
                            12.0,
                            rgb(ai_tool_status_color(&self.tokens, status)),
                        )
                    },
                    self.render_animated_chevron(
                        (
                            gpui::SharedString::from(format!("tool-call-chevron-{expansion_key}")),
                            expanded as usize,
                        ),
                        expanded,
                        12.0,
                        rgba((self.tokens.ui.text_muted << 8) | 0x80),
                    ),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.toggle_ai_tool_with_motion(header_key.clone(), cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
            );

            let modern = self.tokens.is_modern_shell();
            if status != AiToolStatus::Completed && status != AiToolStatus::PendingApproval {
                item = item.child(
                    div()
                        .pl(px(self.tokens.spacing.two + 18.0))
                        .pr(px(self.tokens.spacing.two))
                        .pb(px(self.tokens.spacing.one))
                        .text_size(px(11.0))
                        .text_color(rgb(if status == AiToolStatus::Error {
                            self.tokens.ui.error
                        } else {
                            self.tokens.ui.text_muted
                        }))
                        .child(view.summary.clone()),
                );
            }
            let terminal_input = (status == AiToolStatus::PendingApproval
                && risk != AiToolRisk::CredentialSensitive)
                .then(|| {
                    arguments_value.as_ref().and_then(|args| {
                        crate::floating_approval::terminal_input_preview(&name, args)
                    })
                })
                .flatten();
            let command = (risk != AiToolRisk::CredentialSensitive)
                .then(|| arguments_value.as_ref()?.get("command")?.as_str())
                .flatten()
                .filter(|text| !text.is_empty());
            // Keep the operation visible next to its decision, even with parameters collapsed.
            let collapsed_command = command
                .filter(|_| approving && !expanded)
                .map(|text| (text, None));
            if let Some((text, enter)) = terminal_input
                .as_ref()
                .map(|(text, enter)| (text.as_str(), *enter))
                .or(collapsed_command)
            {
                let mut preview = div()
                    .w_full()
                    .min_w_0()
                    .px(px(if modern {
                        10.0
                    } else {
                        self.tokens.spacing.two
                    }))
                    .pb(px(if modern {
                        8.0
                    } else {
                        self.tokens.spacing.one + self.tokens.spacing.one / 2.0
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        ai_tool_args_pre(
                            &self.tokens,
                            ("ai-pending-input", ai_message_element_seed(&id)),
                            div().child(text.to_owned()),
                            tool_mono_font.clone(),
                            &self.tool_scroll_handle(
                                &message.id,
                                format!("ai-tool-args:{expansion_key}"),
                            ),
                        )
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(self.tokens.ui.text)),
                    );
                if let Some(enter) = enter {
                    preview = preview.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t(crate::floating_approval::enter_label(enter))),
                    );
                }
                item = item.child(preview);
            }
            if show_details {
                let (command, argument_text) = details_data
                    .formatted
                    .get_or_init(|| {
                        match command.and_then(|_| {
                            arguments_value.as_ref().and_then(ai_tool_command_preview)
                        }) {
                            Some((command, params)) => (Some(Arc::new(command)), params.into()),
                            None => (
                                None,
                                arguments_value
                                    .as_ref()
                                    .and_then(|value| serde_json::to_string_pretty(value).ok())
                                    .unwrap_or_else(|| arguments.to_owned())
                                    .into(),
                            ),
                        }
                    })
                    .clone();
                let mut details = ai_tool_details(&self.tokens);
                details = details.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.one))
                        .text_size(px(11.0))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(view.summary.clone())
                        .child(view.risk_label.clone())
                        .children(
                            view.capability
                                .clone()
                                .filter(|capability| capability != &view.risk_label),
                        ),
                );
                if let Some(command) = command {
                    let label = self.i18n.t("terminal.command_bar.command");
                    let content = self.render_selectable_styled_text_in_group(
                        selectable_document_group_id(),
                        selectable_text_id("ai-tool-command", &expansion_key),
                        0,
                        command.as_str().to_owned().into(),
                        vec![gpui::TextRun {
                            len: command.len(),
                            font: gpui::font(tool_mono_font.clone()),
                            color: rgb(self.tokens.ui.text).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                            letter_spacing: None,
                        }],
                        cx,
                    );
                    let tokens = self.tokens;
                    let font = tool_mono_font.clone();
                    details = details.child(
                        div()
                            .child(ai_tool_section_label(&self.tokens, label.clone(), None))
                            .child(
                                ai_tool_args_pre(
                                    &self.tokens,
                                    ("ai-tool-command", ai_message_element_seed(&id)),
                                    content,
                                    tool_mono_font.clone(),
                                    &self.tool_scroll_handle(
                                        &message.id,
                                        format!("ai-tool-args:{expansion_key}"),
                                    ),
                                )
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .text_color(rgb(self.tokens.ui.text))
                                .hoverable_tooltip(move |_, cx| {
                                    cx.new(|_| AiCommandPreview {
                                        tokens,
                                        label: label.clone(),
                                        command: command.clone(),
                                        font: font.clone(),
                                        scroll: gpui::ScrollHandle::new(),
                                    })
                                    .into()
                                }),
                            ),
                    );
                }
                if !argument_text.is_empty() {
                    let argument_content = if status == AiToolStatus::PendingApproval {
                        self.render_selectable_text(
                            selectable_text_id("ai-tool-approval", &expansion_key),
                            argument_text,
                            self.tokens.ui.text_muted,
                            cx,
                        )
                        .into_any_element()
                    } else {
                        div().child(argument_text).into_any_element()
                    };
                    let parameters_scroll = self.tool_scroll_handle(
                        &message.id,
                        format!("ai-tool-parameters:{expansion_key}"),
                    );
                    details = details.child(
                        div()
                            .child(ai_tool_section_label(
                                &self.tokens,
                                self.i18n.t("ai.tool_use.arguments"),
                                None,
                            ))
                            .child(ai_tool_args_pre(
                                &self.tokens,
                                ("ai-tool-args", ai_message_element_seed(&id)),
                                argument_content,
                                tool_mono_font.clone(),
                                &parameters_scroll,
                            )),
                    );
                }
                if let Some(result) = result {
                    if let Some(sources) = result
                        .get("sources")
                        .and_then(serde_json::Value::as_array)
                        .filter(|sources| !sources.is_empty())
                    {
                        details = details.child(ai_tool_section_label(
                            &self.tokens,
                            self.i18n.t("ai.web.sources"),
                            None,
                        ));
                        for source in sources {
                            let Some(url) = source
                                .get("url")
                                .and_then(serde_json::Value::as_str)
                                .filter(|url| oxideterm_ai::web::public_web_url(url))
                            else {
                                continue;
                            };
                            let title = source
                                .get("title")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or(url);
                            let url = url.to_owned();
                            let target = url.clone();
                            details = details.child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        self.workspace_toolbar_action_button(
                                            String::new(),
                                            Some(Self::render_lucide_icon(
                                                LucideIcon::ExternalLink,
                                                14.0,
                                                rgb(self.tokens.ui.accent),
                                            )),
                                            ToolbarButtonOptions {
                                                button: ButtonOptions {
                                                    variant: ButtonVariant::Ghost,
                                                    size: ButtonSize::Sm,
                                                    ..Default::default()
                                                },
                                                show_label: false,
                                                text_color: Some(rgb(self.tokens.ui.accent)),
                                                ..Default::default()
                                            },
                                            cx.listener(move |_this, _event, _window, cx| {
                                                cx.open_url(&target);
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .w_full()
                                        .min_w_0()
                                        .justify_start()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .truncate()
                                                .child(title.to_owned()),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(self.tokens.metrics.ui_text_xs))
                                            .text_color(rgb(self.tokens.ui.text_muted))
                                            .child(url),
                                    ),
                            );
                        }
                    }
                    if let Some(ids) = result.get("imageIds").and_then(serde_json::Value::as_array)
                    {
                        let ids: HashSet<_> =
                            ids.iter().filter_map(serde_json::Value::as_str).collect();
                        let images = oxideterm_ai::message_images(message)
                            .iter()
                            .filter(|image| ids.contains(image.id.as_str()))
                            .cloned()
                            .collect::<Vec<_>>();
                        if !images.is_empty() {
                            details = details.child(self.render_ai_images(&images, false, cx));
                        }
                    }
                    if let Some(policy_decision) = result.pointer("/meta/policyDecision") {
                        details = details.child(
                            div()
                                .child(ai_tool_section_label(
                                    &self.tokens,
                                    self.i18n.t("ai.tool_use.policy"),
                                    None,
                                ))
                                .child(ai_tool_output_pre(
                                    &self.tokens,
                                    ("ai-tool-policy", ai_message_element_seed(&id)),
                                    self.ai_tool_policy_decision_summary(
                                        policy_decision,
                                        arguments_value,
                                    ),
                                    tool_mono_font.clone(),
                                    &self.tool_scroll_handle(
                                        &message.id,
                                        format!("ai-tool-policy:{expansion_key}"),
                                    ),
                                )),
                        );
                    }
                    let file_write_preview = result
                        .get("acpFileWriteReview")
                        .and_then(serde_json::Value::as_bool)
                        .filter(|enabled| *enabled)
                        .and_then(|_| (self.bindings.file_preview)(&id, cx));
                    let output = file_write_preview
                        .map(SharedString::from)
                        .unwrap_or_else(|| {
                            details_data
                                .output
                                .get_or_init(|| {
                                    result
                                        .get("output")
                                        .and_then(serde_json::Value::as_str)
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| {
                                            serde_json::to_string_pretty(result).unwrap_or_default()
                                        })
                                        .into()
                                })
                                .clone()
                        });
                    details = details.child(
                        div()
                            .child(ai_tool_section_label(
                                &self.tokens,
                                self.i18n.t("ai.tool_use.output"),
                                if status == AiToolStatus::Error {
                                    Some(AiTone::Red)
                                } else {
                                    None
                                },
                            ))
                            .child(ai_tool_output_pre(
                                &self.tokens,
                                ("ai-tool-output", ai_message_element_seed(&id)),
                                output,
                                tool_mono_font,
                                &self.tool_scroll_handle(
                                    &message.id,
                                    format!("ai-tool-output:{expansion_key}"),
                                ),
                            )),
                    );
                }

                item = item.child(self.disclosure_motions.render(
                    &motion_key,
                    &self.tokens,
                    details,
                    None,
                ));
            }

            if matches!(status, AiToolStatus::Error | AiToolStatus::Rejected)
                && let Some((action_label_key, action_prompt)) =
                    recovery_code.and_then(ai_runtime_recovery_action)
            {
                let prompt = self.i18n.t(action_prompt);
                item = item.child(ai_tool_approval_bar(
                    &self.tokens,
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgba((self.tokens.ui.text_muted << 8) | 0xcc))
                        .child(self.i18n.t("ai.tool_use.recoverable_error")),
                    ai_tool_approval_button(
                        &self.tokens,
                        self.i18n.t(action_label_key),
                        true,
                        Self::render_lucide_icon(
                            LucideIcon::RefreshCw,
                            11.0,
                            rgb(if modern {
                                self.tokens.ui.bg
                            } else {
                                self.tokens.ui.accent
                            }),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.send_ai_follow_up_suggestion(prompt.clone(), cx);
                            cx.stop_propagation();
                        }),
                    ),
                    div(),
                ));
            }

            if let Some(prompt) = self.render_cursor_request(approval_generation, &id, cx) {
                item = item.child(prompt);
            }

            if status == AiToolStatus::PendingApproval {
                let wait_expired = result
                    .and_then(|value| value.get("waitTimedOut"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true);
                let acp_options = result
                    .and_then(|value| value.get("acpPermissionOptions"))
                    .and_then(serde_json::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if acp_options.is_empty() {
                    let approve_id = id.clone();
                    let reject_id = id;
                    let approval_note = if wait_expired {
                        self.i18n.t("settings_view.ai.wait_expired")
                    } else if !view.summary.is_empty() {
                        view.summary
                    } else {
                        self.i18n.t("ai.tool_use.approval_required")
                    };
                    let approve_btn = ai_tool_approval_button(
                        &self.tokens,
                        self.i18n.t(if wait_expired {
                            "settings_view.ai.continue_waiting"
                        } else {
                            "ai.tool_use.approve"
                        }),
                        true,
                        Self::render_lucide_icon(
                            LucideIcon::Check,
                            11.0,
                            rgb(if modern {
                                self.tokens.ui.bg
                            } else {
                                self.tokens.ui.success
                            }),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.resolve_ai_tool_approval(
                                approval_generation,
                                approve_id.clone(),
                                true,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    );
                    let reject_btn = ai_tool_approval_button(
                        &self.tokens,
                        self.i18n.t(if wait_expired {
                            "settings_view.ai.stop_waiting"
                        } else {
                            "ai.tool_use.reject"
                        }),
                        false,
                        Self::render_lucide_icon(
                            LucideIcon::X,
                            11.0,
                            rgb(if modern {
                                self.tokens.ui.text_muted
                            } else {
                                self.tokens.ui.error
                            }),
                        ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.resolve_ai_tool_approval(
                                approval_generation,
                                reject_id.clone(),
                                false,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    );
                    let (first_btn, second_btn) = if modern {
                        (reject_btn, approve_btn)
                    } else {
                        (approve_btn, reject_btn)
                    };
                    item = item.child(ai_tool_approval_bar(
                        &self.tokens,
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgba((self.tokens.ui.text_muted << 8) | 0xcc))
                            .child(approval_note),
                        first_btn,
                        second_btn,
                    ));
                } else {
                    let mut option_buttons = div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(px(self.tokens.spacing.one));
                    for option in acp_options {
                        let option_id = option
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let option_name = option
                            .get("name")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        if option_id.is_empty() || option_name.is_empty() {
                            continue;
                        }
                        let allow = option
                            .get("kind")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|kind| kind.starts_with("allow_"));
                        let tool_call_id = id.clone();
                        let icon = if allow {
                            Self::render_lucide_icon(
                                LucideIcon::Check,
                                11.0,
                                rgb(if modern {
                                    self.tokens.ui.bg
                                } else {
                                    self.tokens.ui.success
                                }),
                            )
                        } else {
                            Self::render_lucide_icon(
                                LucideIcon::X,
                                11.0,
                                rgb(if modern {
                                    self.tokens.ui.text_muted
                                } else {
                                    self.tokens.ui.error
                                }),
                            )
                        };
                        option_buttons = option_buttons.child(
                            ai_tool_approval_button(&self.tokens, option_name, allow, icon)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.resolve_ai_acp_permission(
                                            approval_generation,
                                            tool_call_id.clone(),
                                            Some(option_id.clone()),
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                ),
                        );
                    }
                    item = item.child(ai_tool_approval_bar(
                        &self.tokens,
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgba((self.tokens.ui.text_muted << 8) | 0xcc))
                            .child(self.i18n.t("ai.tool_use.approval_required")),
                        option_buttons,
                        div(),
                    ));
                }
            } else if status == AiToolStatus::PendingSelection {
                let candidates = result
                    .and_then(|value| value.pointer("/disambiguation/candidates"))
                    .and_then(serde_json::Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let selection = self
                    .state
                    .read(cx)
                    .chat_ui()
                    .tool_candidate_selection
                    .clone()
                    .filter(|selection| selection.tool_call_id == id);
                let selected_index = selection
                    .as_ref()
                    .map(|selection| selection.selected_index)
                    .unwrap_or(0);
                let cancel_id = id.clone();
                item = item.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.one))
                        .border_t_1()
                        .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
                        .px(px(self.tokens.spacing.two))
                        .py(px(self.tokens.spacing.two))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgba((self.tokens.ui.text_muted << 8) | 0xcc))
                                .child(self.i18n.t("ai.tool_use.choose_target")),
                        )
                        .children(candidates.into_iter().enumerate().map(
                            |(candidate_index, candidate)| {
                                let candidate_id = id.clone();
                                let label = candidate
                                    .get("label")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("Target")
                                    .to_string();
                                let kind = candidate
                                    .get("kind")
                                    .and_then(serde_json::Value::as_str)
                                    .map(|kind| self.localized_ai_tool_value("surfaces", kind))
                                    .unwrap_or_default();
                                let selected = candidate_index == selected_index;
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(self.tokens.spacing.two))
                                    .rounded(px(self.tokens.radii.md))
                                    .border_1()
                                    .border_color(if selected {
                                        rgba((self.tokens.ui.accent << 8) | 0x99)
                                    } else {
                                        rgba((self.tokens.ui.border << 8) | 0x4d)
                                    })
                                    .bg(if selected {
                                        rgba((self.tokens.ui.accent << 8) | 0x12)
                                    } else {
                                        rgba((self.tokens.ui.bg_hover << 8) | 0x24)
                                    })
                                    .px(px(self.tokens.spacing.two))
                                    .py(px(self.tokens.spacing.one))
                                    .cursor_pointer()
                                    .hover(|style| {
                                        style.bg(rgba((self.tokens.ui.accent << 8) | 0x1f))
                                    })
                                    .child(Self::render_lucide_icon(
                                        if selected {
                                            LucideIcon::CheckCircle
                                        } else {
                                            LucideIcon::Circle
                                        },
                                        12.0,
                                        if selected {
                                            rgb(self.tokens.ui.accent)
                                        } else {
                                            rgba((self.tokens.ui.text_muted << 8) | 0x99)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(11.0))
                                            .text_color(rgb(self.tokens.ui.text))
                                            .child(label),
                                    )
                                    .when(!kind.is_empty(), |row| {
                                        row.child(
                                            div()
                                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                                .text_color(rgba(
                                                    (self.tokens.ui.text_muted << 8) | 0x99,
                                                ))
                                                .child(kind),
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _event, _window, cx| {
                                            this.resolve_ai_tool_candidate_selection(
                                                approval_generation,
                                                candidate_id.clone(),
                                                Some(candidate_index),
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }),
                                    )
                            },
                        ))
                        .child(
                            div().flex().justify_end().child(
                                ai_tool_approval_button(
                                    &self.tokens,
                                    self.i18n.t("ai.tool_use.cancel_selection"),
                                    false,
                                    Self::render_lucide_icon(
                                        LucideIcon::X,
                                        11.0,
                                        rgb(self.tokens.ui.text_muted),
                                    ),
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.resolve_ai_tool_candidate_selection(
                                            approval_generation,
                                            cancel_id.clone(),
                                            None,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                        ),
                );
            }
            block = block.child(item);
        }
        block.into_any_element()
    }

    pub fn render_ai_tool_summary_indicator(
        &self,
        message: &AiChatMessage,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x33))
            .bg(rgba((self.tokens.ui.bg_hover << 8) | 0x33))
            .px(px(self.tokens.spacing.two))
            .py(px(self.tokens.spacing.two))
            .text_size(px(11.0))
            .text_color(rgba((self.tokens.ui.text_muted << 8) | 0x99))
            .child(self.render_loading_icon(
                (
                    "ai-awaiting-tool-summary",
                    ai_message_element_seed(&message.id),
                ),
                14.0,
                rgba((self.tokens.ui.accent << 8) | 0xb3),
            ))
            .child(self.render_display_text_with_role_and_alpha(
                SelectableTextRole::PlainDocument,
                "ai-tool-use",
                (&message.id, "awaiting-summary"),
                self.i18n.t("ai.tool_use.awaiting_summary"),
                self.tokens.ui.text_muted,
                0x99 as f32 / 255.0,
                cx,
            ))
            .into_any_element()
    }

    pub fn render_ai_message_edit_body(&self, cx: &Context<Self>) -> AnyElement {
        let save_disabled = self
            .state
            .read(cx)
            .chat_ui()
            .editing_message_draft
            .trim()
            .is_empty();
        let input = self.message_editor.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one + self.tokens.spacing.one / 2.0))
            .child(
                div()
                    .min_h(px(60.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.accent << 8) | 0x66))
                    .bg(rgba((self.tokens.ui.bg << 8) | 0x80))
                    .px(px(self.tokens.spacing.two))
                    .py(px(self.tokens.spacing.one + self.tokens.spacing.one / 2.0))
                    .child(input),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(self.tokens.spacing.one))
                    .child(
                        ai_message_action(
                            &self.tokens,
                            self.i18n.t("ai.message.cancel"),
                            Self::render_lucide_icon(
                                LucideIcon::X,
                                12.0,
                                rgb(self.tokens.ui.text_muted),
                            ),
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.cancel_edit_ai_message(cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        ai_message_action(
                            &self.tokens,
                            self.i18n.t("ai.message.save_and_resend"),
                            Self::render_lucide_icon(
                                LucideIcon::Check,
                                12.0,
                                rgb(self.tokens.ui.accent),
                            ),
                            false,
                        )
                        .opacity(if save_disabled { 0.3 } else { 1.0 })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                if !save_disabled {
                                    this.save_ai_message_edit(cx);
                                }
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }

    pub fn ai_tool_status_label(&self, status: AiToolStatus) -> String {
        // Status fallback text must follow the active UI locale when the
        // streamed tool call has not provided a model-facing summary yet.
        let key = match status {
            AiToolStatus::Pending => "ai.tool_use.status.pending",
            AiToolStatus::PendingApproval => "ai.tool_use.status.pending_approval",
            AiToolStatus::PendingSelection => "ai.tool_use.status.pending_selection",
            AiToolStatus::Approved => "ai.tool_use.status.approved",
            AiToolStatus::Running => "ai.tool_use.status.running",
            AiToolStatus::Completed => "ai.tool_use.status.completed",
            AiToolStatus::Error => "ai.tool_use.status.error",
            AiToolStatus::Rejected => "ai.tool_use.status.rejected",
        };
        self.i18n.t(key)
    }

    fn ai_tool_display_name(&self, name: &str) -> String {
        tool_display_name(&self.i18n, name)
    }

    fn render_ask_user_question_card(
        &self,
        approval_generation: u64,
        id: &str,
        status: AiToolStatus,
        arguments_value: Option<&serde_json::Value>,
        result: Option<&serde_json::Value>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let question = result
            .and_then(|value| value.get("question"))
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                arguments_value
                    .and_then(|value| value.get("question"))
                    .and_then(serde_json::Value::as_str)
            })?
            .trim();
        if question.is_empty() {
            return None;
        }
        let active = self.state.read(cx).active_user_question()
            == Some((approval_generation, id.to_owned()));
        let answer = result
            .and_then(|value| value.get("answer"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let options: Vec<&str> = result
            .and_then(|value| value.get("options"))
            .and_then(serde_json::Value::as_array)
            .or_else(|| {
                arguments_value
                    .and_then(|value| value.get("options"))
                    .and_then(serde_json::Value::as_array)
            })
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|option| !option.is_empty())
            .collect();

        let ui = self.tokens.ui;
        let active_alpha = if oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
            ((oxideterm_gpui_ui::in_app_frosted_glass_opacity() + 0.08).clamp(0.10, 1.0) * 255.0)
                .round() as u32
        } else {
            0xd9
        };
        let settled_alpha = if oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
            (oxideterm_gpui_ui::in_app_frosted_glass_opacity().clamp(0.0, 1.0) * 255.0).round()
                as u32
        } else {
            0x99
        };
        let (border_color, card_bg, header_icon, header_color, header_label) = if active {
            (
                rgba((ui.accent << 8) | 0x66),
                rgba((ui.bg_card << 8) | active_alpha),
                LucideIcon::HelpCircle,
                ui.accent,
                self.i18n.t("ai.questions.waiting"),
            )
        } else if answer.is_some() || status == AiToolStatus::Completed {
            (
                rgba((ui.border << 8) | 0x66),
                rgba((ui.bg_card << 8) | settled_alpha),
                LucideIcon::CheckCircle,
                ui.success,
                self.ai_tool_display_name("ask_user"),
            )
        } else {
            (
                rgba((ui.border << 8) | 0x66),
                rgba((ui.bg_card << 8) | settled_alpha),
                LucideIcon::AlertCircle,
                if status == AiToolStatus::Error {
                    ui.error
                } else {
                    ui.text_muted
                },
                self.ai_tool_status_label(status),
            )
        };

        let mut card = div()
            .w_full()
            .min_w_0()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(border_color)
            .bg(card_bg)
            .p(px(self.tokens.spacing.three))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(Self::render_lucide_icon(
                        header_icon,
                        13.0,
                        rgb(header_color),
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(if active { ui.accent } else { ui.text_muted }))
                            .child(header_label),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(13.0))
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .line_height(px(19.0))
                    .text_color(rgb(if active { ui.text } else { ui.text_muted }))
                    .child(question.to_owned()),
            );

        if active && !options.is_empty() {
            let mut list = div().w_full().min_w_0().flex().flex_col().gap(px(6.0));
            for (index, option) in options.into_iter().enumerate() {
                let answer_value = option.to_owned();
                let call_id = id.to_owned();
                let option_row = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((ui.border << 8) | 0x80))
                    .bg(rgba((ui.bg_panel << 8) | 0xa6))
                    .px(px(10.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(rgba((ui.accent << 8) | 0x1f))
                            .border_color(rgba((ui.accent << 8) | 0x88))
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(18.0))
                            .h(px(18.0))
                            .mt(px(0.5))
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgba((ui.accent << 8) | 0x22))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(ui.accent))
                            .child((index + 1).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(rgb(ui.text))
                            .child(option.to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .mt(px(3.0))
                            .child(Self::render_lucide_icon(
                                LucideIcon::ArrowRight,
                                12.0,
                                rgba((ui.text_muted << 8) | 0x99),
                            )),
                    );
                list = list.child(self.agent_control(
                    format!("ai-question-{approval_generation}-{id}-{index}"),
                    option.to_owned(),
                    option_row,
                    move |this, _, cx| {
                        this.state.update(cx, |ai, _| {
                            ai.resolve_user_question(
                                approval_generation,
                                &call_id,
                                zeroize::Zeroizing::new(answer_value.clone()),
                            );
                        });
                        cx.notify();
                    },
                    cx,
                ));
            }
            card = card.child(list);
        } else if let Some(answer) = answer {
            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(6.0))
                    .rounded(px(self.tokens.radii.sm))
                    .bg(rgba((ui.accent << 8) | 0x16))
                    .px(px(9.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .flex_none()
                            .mt(px(2.0))
                            .child(Self::render_lucide_icon(
                                LucideIcon::CheckCircle,
                                12.0,
                                rgb(ui.success),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(rgb(ui.text))
                            .child(answer.to_owned()),
                    ),
            );
        }

        Some(card.into_any_element())
    }

    fn render_cursor_request(
        &self,
        generation: u64,
        id: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (request, selections) = {
            let ai = self.state.read(cx);
            let (_, _, request, selections, active) =
                ai.cursor_request(&(generation, id.into()))?.view();
            if !active {
                return None;
            }
            (request.clone(), selections.to_vec())
        };
        let ui = self.tokens.ui;
        let card_alpha = if oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
            ((oxideterm_gpui_ui::in_app_frosted_glass_opacity() + 0.08).clamp(0.10, 1.0) * 255.0)
                .round() as u32
        } else {
            0xd9
        };
        let mut body = div()
            .w_full()
            .min_w_0()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((ui.accent << 8) | 0x66))
            .bg(rgba((ui.bg_card << 8) | card_alpha))
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .p(px(self.tokens.spacing.three))
            .text_size(px(12.0));
        match &request {
            oxideterm_ai::CursorRequest::Questions(request) => {
                if let Some(title) = &request.title {
                    body = body.child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(ui.accent))
                            .child(title.clone()),
                    );
                }
                for (question_index, question) in request.questions.iter().enumerate() {
                    body = body.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .line_height(px(19.0))
                            .text_color(rgb(ui.text))
                            .child(question.prompt.clone()),
                    );
                    for (option_index, option) in question.options.iter().enumerate() {
                        let selected = selections[question_index].contains(&option.id);
                        let call_id = id.to_owned();
                        let toggle_view = cx.entity();
                        let toggle_action = std::rc::Rc::new(
                            move |this: &mut AiAssistantSidebarView, cx: &mut Context<AiAssistantSidebarView>| {
                                this.state.update(cx, |ai, _| {
                                    ai.select_cursor_option(
                                        generation,
                                        &call_id,
                                        question_index,
                                        option_index,
                                    )
                                });
                                cx.notify();
                            },
                        );
                        let on_click = toggle_action.clone();
                        let on_key = toggle_action.clone();
                        let focus_ring = oxideterm_gpui_ui::tauri_focus_visible_ring(&self.tokens);
                        body = body.child(
                            checkbox(
                                &self.tokens,
                                format!(
                                    "cursor-choice-{generation}-{id}-{question_index}-{}",
                                    option.id
                                ),
                                option.label.clone(),
                                selected,
                            )
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(move |style| style.shadow(focus_ring))
                            .on_click(cx.listener(move |this, _event, _window, cx| {
                                on_click(this, cx);
                                cx.stop_propagation();
                            }))
                            .on_key_down(cx.listener(
                                move |this, event: &gpui::KeyDownEvent, _window, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                        on_key(this, cx);
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                            .on_a11y_action(
                                gpui::AccessibleAction::Click,
                                move |_, _, cx| {
                                    toggle_view.update(cx, |this, cx| {
                                        toggle_action(this, cx);
                                    });
                                },
                            ),
                        );
                    }
                }
            }
            oxideterm_ai::CursorRequest::Plan(request) => {
                if let Some(name) = &request.name {
                    body = body.child(name.clone());
                }
                if let Some(overview) = &request.overview {
                    body = body.child(overview.clone());
                }
                body = body.child(self.render_selectable_text(
                    selectable_text_id("cursor-plan", &format!("{generation}:{id}")),
                    request.plan.clone(),
                    self.tokens.ui.text,
                    cx,
                ));
            }
        }
        let ready = request.response(true, &selections).is_some();
        let is_plan = matches!(&request, oxideterm_ai::CursorRequest::Plan(_));
        let accept_id = id.to_owned();
        let reject_id = id.to_owned();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.workspace_toolbar_action_button(
                self.i18n.t(if is_plan {
                    "ai.tool_use.approve"
                } else {
                    "ai.questions.answer"
                }),
                None,
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        disabled: !ready,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                cx.listener(move |this, _, _, cx| {
                    this.resolve_ai_cursor_request(generation, &accept_id, true, cx);
                }),
            ))
            .child(self.agent_button(
                format!("cursor-reject-{generation}-{id}"),
                self.i18n.t(if is_plan {
                    "ai.tool_use.reject"
                } else {
                    "ai.message.cancel"
                }),
                move |this, _, cx| {
                    this.resolve_ai_cursor_request(generation, &reject_id, false, cx);
                },
                cx,
            ));
        Some(body.child(actions).into_any_element())
    }

    pub fn ai_tool_risk_label(&self, risk: AiToolRisk) -> String {
        let key = match risk {
            AiToolRisk::Read => "read",
            AiToolRisk::WriteFile => "write-file",
            AiToolRisk::ExecuteCommand => "execute-command",
            AiToolRisk::InteractiveInput => "interactive-input",
            AiToolRisk::Destructive => "destructive",
            AiToolRisk::NetworkExpose => "network-expose",
            AiToolRisk::SettingsChange => "settings-change",
            AiToolRisk::CredentialSensitive => "credential-sensitive",
        };
        self.localized_ai_tool_value("risk_labels", key)
    }

    pub fn ai_tool_capability_label(&self, capability: &str) -> String {
        self.localized_ai_tool_value("capability_labels", capability)
    }

    pub fn ai_tool_policy_decision_summary(
        &self,
        policy_decision: &serde_json::Value,
        arguments: &Option<serde_json::Value>,
    ) -> String {
        let decision = policy_decision
            .get("decision")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        let reason = policy_decision
            .get("reasonCode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        let matched_key = policy_decision
            .get("matchedPolicyKey")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("-");
        let decision_label = self.localized_ai_tool_value("policy_decisions", decision);
        let reason_label = self.localized_ai_tool_value("policy_reasons", reason);
        let matched_label = self.ai_tool_policy_key_label(matched_key, arguments.as_ref());
        format!("{decision_label} · {reason_label} · {matched_label}")
    }

    pub fn ai_tool_policy_key_label(
        &self,
        matched_key: &str,
        arguments: Option<&serde_json::Value>,
    ) -> String {
        if let Some((tool_name, scope)) = matched_key.split_once(':') {
            let tool_label = self.ai_tool_display_name(tool_name);
            let scope_label = self.localized_ai_tool_value("policy_scopes", scope);
            return format!("{tool_label} / {scope_label}");
        }

        if matched_key == "open_app_surface"
            && let Some(surface) = arguments
                .and_then(|args| args.get("surface"))
                .and_then(serde_json::Value::as_str)
        {
            return self.localized_ai_tool_value("surfaces", surface);
        }

        self.ai_tool_display_name(matched_key)
    }

    pub fn localized_ai_tool_value(&self, category: &str, value: &str) -> String {
        let key = format!("ai.tool_use.{category}.{value}");
        let localized = self.i18n.t(&key);
        if localized == key {
            value.to_string()
        } else {
            localized
        }
    }
}

pub fn ai_message_element_seed(value: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&value, &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

pub fn ai_tool_status_from_value(value: Option<&serde_json::Value>) -> AiToolStatus {
    match value
        .and_then(serde_json::Value::as_str)
        .unwrap_or("pending")
    {
        "pending_user_approval" | "pending_approval" => AiToolStatus::PendingApproval,
        "pending_user_selection" => AiToolStatus::PendingSelection,
        "approved" => AiToolStatus::Approved,
        "running" | "waiting_user" | "waiting_condition" | "waiting_connection" => {
            AiToolStatus::Running
        }
        "completed" => AiToolStatus::Completed,
        "error" | "failed" => AiToolStatus::Error,
        "rejected" => AiToolStatus::Rejected,
        _ => AiToolStatus::Pending,
    }
}

fn ai_part_is_activity(part: &serde_json::Value) -> bool {
    matches!(
        part.get("type").and_then(serde_json::Value::as_str),
        Some("thinking" | "tool_call" | "tool_result")
    )
}

fn ai_part_is_text(part: &serde_json::Value) -> bool {
    part.get("type").and_then(serde_json::Value::as_str) == Some("text")
}

fn ai_activity_ranges(parts: &[serde_json::Value]) -> Vec<std::ops::Range<usize>> {
    // Coalesce multi-round thinking, tool calls, and any interim agent narration
    // into one collapsible worklog while keeping alerts (warning/error/guardrail)
    // and trailing final answer text at the top level.
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < parts.len() {
        let mut boundary = start;
        while boundary < parts.len()
            && (ai_part_is_activity(&parts[boundary]) || ai_part_is_text(&parts[boundary]))
        {
            boundary += 1;
        }
        if boundary == start {
            ranges.push(start..start + 1);
            start += 1;
            continue;
        }
        let last_activity = (start..boundary)
            .rev()
            .find(|&index| ai_part_is_activity(&parts[index]));
        if let Some(last_activity) = last_activity {
            let worklog_end = last_activity + 1;
            ranges.push(start..worklog_end);
            for index in worklog_end..boundary {
                ranges.push(index..index + 1);
            }
        } else {
            for index in start..boundary {
                ranges.push(index..index + 1);
            }
        }
        start = boundary;
    }
    ranges
}

fn ai_tool_part_id(part: &serde_json::Value) -> Option<&str> {
    if !matches!(
        part.get("type").and_then(serde_json::Value::as_str),
        Some("tool_call" | "tool_result")
    ) {
        return None;
    }
    part.get(if part["type"] == "tool_result" {
        "toolCallId"
    } else {
        "id"
    })
    .and_then(serde_json::Value::as_str)
    .filter(|id| !id.is_empty())
}

type ActivityCall<'a> = (usize, std::borrow::Cow<'a, serde_json::Value>);

fn ai_tool_index(message: &AiChatMessage) -> HashMap<&str, &serde_json::Value> {
    let mut index = HashMap::with_capacity(message.tool_calls.len());
    for call in &message.tool_calls {
        if let Some(id) = call.get("id").and_then(serde_json::Value::as_str) {
            index.entry(id).or_insert(call);
        }
    }
    index
}

fn ai_activity_tool_calls<'a>(
    live: &HashMap<&str, &'a serde_json::Value>,
    parts: &[serde_json::Value],
) -> Vec<ActivityCall<'a>> {
    use std::borrow::Cow;
    // Replay entries can be result-first. Resolve within this segment only;
    // text and warning boundaries must not join unrelated calls.
    let mut replay = HashMap::new();
    let mut order = Vec::new();
    let mut seen = HashSet::new();
    for (offset, part) in parts.iter().enumerate() {
        let Some(id) = ai_tool_part_id(part) else {
            continue;
        };
        if seen.insert(id) {
            order.push((offset, id));
        }
        // Results may also have a distinct event ID; only toolCallId pairs them.
        let pair_id = if part["type"] == "tool_result" {
            part.get("toolCallId").and_then(serde_json::Value::as_str)
        } else {
            part.get("id").and_then(serde_json::Value::as_str)
        };
        if let Some(pair_id) = pair_id.filter(|id| !live.contains_key(id)) {
            let fields = replay.entry(pair_id).or_insert((None, None));
            match part["type"].as_str() {
                Some("tool_call") if fields.0.is_none() => fields.0 = Some(part),
                Some("tool_result") if fields.1.is_none() => fields.1 = Some(part),
                _ => {}
            }
        }
    }
    order
        .into_iter()
        .filter_map(|(offset, id)| {
            let value = if let Some(&call) = live.get(id) {
                Cow::Borrowed(call)
            } else {
                let (call, result) = replay.remove(id)?;
                Cow::Owned(ai_tool_call_value_from_turn_parts(id, call?, result))
            };
            Some((offset, value))
        })
        .collect()
}

fn ai_tool_group_status(calls: &[ActivityCall<'_>]) -> AiToolStatus {
    [
        AiToolStatus::PendingApproval,
        AiToolStatus::PendingSelection,
        AiToolStatus::Error,
        AiToolStatus::Running,
        AiToolStatus::Approved,
        AiToolStatus::Pending,
        AiToolStatus::Rejected,
        AiToolStatus::Completed,
    ]
    .into_iter()
    .find(|status| {
        calls
            .iter()
            .any(|(_, call)| ai_tool_status_from_value(call.get("status")) == *status)
    })
    .unwrap_or(AiToolStatus::Pending)
}

fn ai_tool_group_duration(calls: &[ActivityCall<'_>]) -> Option<u64> {
    // Tool durations can overlap; this is cumulative tool time, not wall-clock latency.
    calls.iter().try_fold(0u64, |total, (_, call)| {
        total.checked_add(call.pointer("/result/meta/durationMs")?.as_u64()?)
    })
}

fn ai_runtime_recovery_message_key(code: &str) -> Option<&'static str> {
    match code {
        "web_disabled" => Some("ai.web.disabled"),
        "web_configuration" => Some("ai.web.configuration"),
        "web_authentication" => Some("ai.web.authentication"),
        "web_balance" => Some("ai.web.balance"),
        "web_rate_limit" => Some("ai.web.rate_limit"),
        "web_unavailable" => Some("ai.web.unavailable"),
        "web_invalid_arguments" => Some("ai.web.invalid_arguments"),
        "web_request" => Some("ai.web.request"),
        "web_response" => Some("ai.web.response"),
        "ai_image_tool_invalid" => Some("ai.images.tool_invalid"),
        "agent_direction_changed" => Some("settings_view.ai.replanning"),
        "dependency_failed" => Some("settings_view.ai.dependency_failed"),
        "agent_wait_paused" => Some("settings_view.ai.stop_waiting"),
        "command_outcome_unknown" | "terminal_command_not_found" => {
            Some("ai.tool_use.recovery.unknown")
        }
        "terminal_command_pending" => Some("ai.tool_use.recovery.pending"),
        "terminal_wait_timeout" | "terminal_command_wait_timeout" => {
            Some("ai.tool_use.recovery.timeout")
        }
        "terminal_taken_over" => Some("ai.tool_use.recovery.taken_over"),
        "terminal_not_ready" => Some("ai.tool_use.recovery.not_ready"),
        "agent_no_progress" => Some("ai.tool_use.recovery.stalled"),
        "tool_budget_limit" => Some("settings_view.ai.tool_round_limit"),
        "runtime_handle_missing" | "runtime_handle_expired" => Some("ai.tool_use.recovery.handle"),
        "runtime_capability_unavailable" => Some("ai.tool_use.recovery.capability"),
        "runtime_owner_closed" | "runtime_owner_replaced" => {
            Some("ai.tool_use.recovery.stale_target")
        }
        "runtime_state_changed_after_approval" => {
            Some("ai.tool_use.recovery.state_changed_after_approval")
        }
        "resource_removed" => Some("ai.tool_use.recovery.resource_removed"),
        "resource_disconnected" => Some("ai.tool_use.recovery.resource_disconnected"),
        "credential_interaction_required" => {
            Some("ai.tool_use.recovery.credential_interaction_required")
        }
        "operation_cancelled" => Some("ai.tool_use.recovery.operation_cancelled"),
        _ => None,
    }
}

fn ai_runtime_recovery_action(code: &str) -> Option<(&'static str, &'static str)> {
    match code {
        "terminal_command_pending"
        | "terminal_wait_timeout"
        | "terminal_command_wait_timeout"
        | "command_outcome_unknown"
        | "terminal_command_not_found" => Some((
            "ai.tool_use.recovery.check",
            "ai.tool_use.recovery.check_prompt",
        )),
        "runtime_handle_missing"
        | "runtime_handle_expired"
        | "runtime_owner_closed"
        | "runtime_owner_replaced"
        | "runtime_capability_unavailable"
        | "runtime_state_changed_after_approval"
        | "resource_removed" => Some((
            "ai.tool_use.recovery.rediscover",
            "ai.tool_use.recovery.rediscover_prompt",
        )),
        "resource_disconnected" | "credential_interaction_required" => Some((
            "ai.tool_use.recovery.connect",
            "ai.tool_use.recovery.connect_prompt",
        )),
        _ => None,
    }
}

pub fn ai_latest_tool_round_marker(message: &AiChatMessage) -> Option<String> {
    message
        .turn
        .as_ref()
        .and_then(|turn| turn.get("toolRounds"))
        .and_then(serde_json::Value::as_array)
        .and_then(|rounds| rounds.last())
        .and_then(|round| round.get("statefulMarker"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}

pub fn ai_message_is_awaiting_tool_summary(message: &AiChatMessage) -> bool {
    // Round markers are persisted for transcript fidelity, but only the live
    // streaming assistant turn may present one as an active loading state.
    message.is_streaming
        && ai_latest_tool_round_marker(message).as_deref() == Some("awaiting-summary")
}

pub fn ai_turn_parts(message: &AiChatMessage) -> Option<&Vec<serde_json::Value>> {
    message
        .turn
        .as_ref()
        .and_then(|turn| turn.get("parts"))
        .and_then(serde_json::Value::as_array)
}

fn ai_tool_call_value_from_turn_parts(
    id: &str,
    call: &serde_json::Value,
    result: Option<&serde_json::Value>,
) -> serde_json::Value {
    let name = call
        .get("name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("tool");
    let arguments = call
        .get("argumentsText")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let mut value = serde_json::json!({
        "id": id,
        "name": name,
        "arguments": arguments,
        "status": call
            .get("status")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("pending"),
        "result": serde_json::Value::Null,
    });
    if let Some(result) = result
        && let Some(object) = value.as_object_mut()
    {
        let success = result
            .get("success")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        object.insert(
            "status".to_string(),
            serde_json::json!(if success { "completed" } else { "error" }),
        );
        object.insert(
            "result".to_string(),
            result.get("envelope").cloned().unwrap_or_else(|| {
                serde_json::json!({
                    "ok": success,
                    "output": result
                        .get("output")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default(),
                })
            }),
        );
    }
    value
}

pub fn ai_tool_risk_from_value(value: Option<&serde_json::Value>, tool_name: &str) -> AiToolRisk {
    match value.and_then(serde_json::Value::as_str).unwrap_or("") {
        "read" => AiToolRisk::Read,
        "write" => AiToolRisk::WriteFile,
        "execute" => AiToolRisk::ExecuteCommand,
        "interactive" => AiToolRisk::InteractiveInput,
        "destructive" => AiToolRisk::Destructive,
        "credential" => AiToolRisk::CredentialSensitive,
        _ => match tool_name {
            "run_command" => AiToolRisk::ExecuteCommand,
            "send_terminal_input" => AiToolRisk::InteractiveInput,
            "write_resource" | "transfer_resource" => AiToolRisk::WriteFile,
            "connect_target" | "open_app_surface" | "remember_preference" => {
                AiToolRisk::SettingsChange
            }
            _ => AiToolRisk::Read,
        },
    }
}

pub fn ai_tool_status_icon(status: AiToolStatus) -> LucideIcon {
    match status {
        AiToolStatus::Completed => LucideIcon::Check,
        AiToolStatus::Error => LucideIcon::AlertCircle,
        AiToolStatus::Rejected => LucideIcon::X,
        AiToolStatus::PendingApproval | AiToolStatus::PendingSelection => LucideIcon::ListChecks,
        AiToolStatus::Running | AiToolStatus::Approved => LucideIcon::LoaderCircle,
        AiToolStatus::Pending => LucideIcon::Clock,
    }
}

pub fn ai_tool_status_color(tokens: &oxideterm_theme::ThemeTokens, status: AiToolStatus) -> u32 {
    match status {
        AiToolStatus::Completed => tokens.ui.success,
        AiToolStatus::Error => tokens.ui.error,
        AiToolStatus::Rejected => tokens.ui.text_muted,
        AiToolStatus::PendingApproval | AiToolStatus::PendingSelection => tokens.ui.warning,
        AiToolStatus::Running | AiToolStatus::Approved => tokens.ui.accent,
        AiToolStatus::Pending => tokens.ui.warning,
    }
}

// Decode only the JSON string boundary. Shell escapes inside the command are executable text.
fn ai_tool_command_preview(
    value: &serde_json::Value,
) -> Option<(zeroize::Zeroizing<String>, String)> {
    let object = value.as_object()?;
    let command = object.get("command")?.as_str()?;
    if command.is_empty() {
        return None;
    }
    let parameters = object
        .iter()
        .filter(|(key, _)| key.as_str() != "command")
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<serde_json::Map<_, _>>();
    let parameters = if parameters.is_empty() {
        String::new()
    } else {
        serde_json::to_string_pretty(&parameters).unwrap_or_default()
    };
    Some((zeroize::Zeroizing::new(command.to_owned()), parameters))
}

struct AiCommandPreview {
    tokens: oxideterm_theme::ThemeTokens,
    label: String,
    command: Arc<zeroize::Zeroizing<String>>,
    font: gpui::SharedString,
    scroll: gpui::ScrollHandle,
}

impl gpui::Render for AiCommandPreview {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let margin = px(self.tokens.spacing.three);
        let width = (window.viewport_size().width - margin * 2.0)
            .max(px(1.0))
            .min(px(720.0));
        let height = (window.viewport_size().height - margin * 2.0)
            .max(px(1.0))
            .min(px(420.0));
        let header_height = self.tokens.metrics.ui_tooltip_padding_y * 2.0
            + self.tokens.metrics.ui_text_xs * 1.5
            + self.tokens.spacing.two;
        // Native hoverable tooltips mount at the window layer, outside transcript scroll masks.
        oxideterm_gpui_ui::tooltip::tooltip_surface(&self.tokens, self.label.clone(), None)
            .id("ai-command-preview")
            .debug_selector(|| "ai-command-preview".into())
            .w(width)
            .max_h(height)
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                oxideterm_gpui_ui::ai::ai_tool_pre(
                    &self.tokens,
                    "ai-command-preview-code",
                    self.command.as_str().to_owned(),
                    f32::from((height - px(header_height)).max(px(1.0))),
                    self.font.clone(),
                    &self.scroll,
                )
                .debug_selector(|| "ai-command-preview-code".into())
                .w_full()
                .min_w_0()
                .bg(gpui::transparent_black())
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text)),
            )
    }
}

#[cfg(test)]
mod command_preview_tests {
    use super::*;

    #[test]
    fn activity_sections_coalesce_interim_narration_without_crossing_final_text_or_alerts() {
        let parts = serde_json::json!([
            {"type":"text", "text":"Checking the host..."},
            {"type":"thinking", "id":"reasoning", "text":"inspect"},
            {"type":"tool_call", "id":"a", "name":"list_targets", "argumentsText":"{}"},
            {"type":"tool_result","id":"result-a", "toolCallId":"a", "success":true, "output":"targets"},
            {"type":"thinking", "text":"execute"},
            {"type":"tool_call", "id":"b", "name":"run_command", "argumentsText":"{\"command\":\"pwd\"}"},
            {"type":"tool_result", "toolCallId":"b", "success":false, "output":"failed"},
            {"type":"thinking", "text":"review"},
            {"type":"text", "text":"The command failed, retrying."},
            {"type":"thinking", "text":"retry"},
            {"type":"tool_call", "id":"c", "name":"run_command"},
            {"type":"warning", "message":"Check the target"},
            {"type":"tool_result", "toolCallId":"c", "success":true},
            {"type":"text", "text":"Final summary."},
            {"type":"guardrail", "message":"Approval required"}
        ]);
        let parts = parts.as_array().unwrap();
        assert_eq!(
            ai_activity_ranges(parts),
            vec![0..11, 11..12, 12..13, 13..14, 14..15]
        );
        let message: AiChatMessage = serde_json::from_value(serde_json::json!({
            "id":"assistant", "role":"assistant", "content":"", "timestamp_ms":0,
            "tool_calls":[{"id":"b", "name":"run_command", "status":"pending_approval", "approvalGeneration":7}]
        })).unwrap();
        assert_eq!(
            ai_activity_tool_calls(&ai_tool_index(&message), &parts[..8])
                .into_iter()
                .map(|(_, value)| value.into_owned())
                .collect::<Vec<_>>(),
            vec![
                serde_json::json!({"id":"a", "name":"list_targets", "arguments":"{}", "status":"completed", "result":{"ok":true,"output":"targets"}}),
                serde_json::json!({"id":"b", "name":"run_command", "status":"pending_approval", "approvalGeneration":7})
            ]
        );
        let replay: AiChatMessage = serde_json::from_value(serde_json::json!({
            "id":"history", "role":"assistant", "content":"", "timestamp_ms":0
        }))
        .unwrap();
        let mut history = parts[..8].to_vec();
        history[6]["id"] = serde_json::json!("event-b");
        let calls = ai_activity_tool_calls(&ai_tool_index(&replay), &history);
        assert_eq!(
            calls.iter().map(|(offset, _)| *offset).collect::<Vec<_>>(),
            [2, 5]
        );
        assert_eq!(
            *calls[1].1,
            serde_json::json!({"id":"b", "name":"run_command", "arguments":"{\"command\":\"pwd\"}", "status":"error", "result":{"ok":false,"output":"failed"}})
        );
    }

    #[test]
    fn command_preview_decodes_json_once_and_preserves_other_arguments() {
        let value: serde_json::Value = serde_json::from_str(r#"{"command":"cat <<'EOF'\n  printf '%s\\n' \"hello\"\nEOF","cwd":"/tmp/project","timeout_secs":60}"#).unwrap();
        let (command, parameters) = ai_tool_command_preview(&value).unwrap();
        assert_eq!(
            command.as_str(),
            "cat <<'EOF'\n  printf '%s\\n' \"hello\"\nEOF"
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&parameters).unwrap(),
            serde_json::json!({"cwd":"/tmp/project","timeout_secs":60})
        );
        assert_eq!(
            value["command"],
            command.as_str(),
            "preview must not rewrite the command to execute"
        );
        for value in [
            serde_json::json!({"query":"test"}),
            serde_json::json!({"command":["ls"]}),
            serde_json::json!({"command":""}),
        ] {
            assert!(ai_tool_command_preview(&value).is_none());
        }
    }
}

pub fn tool_display_name(i18n: &I18n, name: &str) -> String {
    if name == "cursor/ask_question" {
        return i18n.t("ai.questions.waiting");
    }
    if name == "cursor/create_plan" {
        return i18n.t("ai.tool_use.approval_required");
    }
    localized_ai_tool_value(i18n, "tool_names", name)
}
