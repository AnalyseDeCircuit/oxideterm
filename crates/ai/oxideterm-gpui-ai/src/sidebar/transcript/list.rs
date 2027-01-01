#[derive(Clone, Copy, Debug)]
struct AiMessageViewport {
    origin: f32,
    width: f32,
    top: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug)]
struct AiChatListViewportSnapshot {
    origin: f32,
    width: f32,
    item_ix: usize,
    offset_in_item: f32,
    height: f32,
}

fn ai_chat_trim_notice_signature(sequence: u64, count: usize) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&"trim", &mut hasher);
    std::hash::Hash::hash(&sequence, &mut hasher);
    std::hash::Hash::hash(&count, &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

fn ai_chat_bottom_spacer_signature() -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&"spacer", &mut hasher);
    std::hash::Hasher::finish(&hasher)
}

struct ChatRows {
    conversation: String,
    structure: (u64, u64, usize, Option<usize>, u64, bool, bool),
    items: Vec<AiChatListItem>,
    positions: HashMap<String, usize>,
    prompts: Rc<[AiStickyPrompt]>,
    message_end: usize,
}

impl AiAssistantSidebarView {
    pub fn render_ai_sidebar_chat_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.markdown.borrow_mut().begin(
            self.state
                .read(cx)
                .conversation_state()
                .active_conversation_id
                .as_deref(),
        );
        if let Some(detail) = self.render_ai_agent_detail(cx) {
            return detail;
        }
        if let Some(error) = self.state.read(cx).chat_initialization_error().copied() {
            return self.render_ai_sidebar_initialization_error(error, cx);
        }
        let ai = self.state.read(cx);
        let Some(chat) = ai
            .active_sidebar_conversation()
            .filter(|c| !c.messages.is_empty())
        else {
            self.rows = None;
            self.outline_open = false;
            self.outline_rail_hovered = false;
            self.outline_popover_hovered = false;
            self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
            self.tool_scrolls.get_mut().clear();
            return self.render_ai_sidebar_empty_chat(cx);
        };
        let ui = ai.chat_ui();
        let page = ai.history.pages.get(&chat.id);
        let before = page.is_some_and(|p| p.before.is_some());
        let after = page.is_some_and(|p| p.after.is_some());
        let mut changes = ui.message_signature_cache.borrow_mut();
        let shape = (
            changes.structure,
            changes.layout,
            chat.messages.len(),
            ui.context_trim_notice_count,
            ui.context_trim_notice_sequence,
            before,
            after,
        );
        let virtual_spec = ai_chat_virtual_list_spec();
        if let Some(rows) = self.rows.as_ref().filter(|rows| {
            rows.conversation == chat.id
                && rows.structure == shape
                && ui.message_list_state.item_count() == rows.items.len()
        }) {
            for id in changes.dirty.drain() {
                if let Some(&i) = rows.positions.get(&id) {
                    ui.message_list_state.remeasure_items(i..i + 1);
                }
            }
            drop(changes);
        } else {
            let mut items = Vec::with_capacity(chat.messages.len() + 4);
            let mut signatures = Vec::with_capacity(items.capacity());
            let mut positions = HashMap::with_capacity(chat.messages.len());
            let mut prompts = Vec::new();
            if before {
                items.push(AiChatListItem::HistoryPage { older: true });
                signatures.push(0x686973746f727901);
            }
            if let Some(count) = ui.context_trim_notice_count {
                items.push(AiChatListItem::TrimNotice { count });
                signatures.push(ai_chat_trim_notice_signature(
                    ui.context_trim_notice_sequence,
                    count,
                ));
            }
            let last = chat
                .messages
                .iter()
                .rposition(|m| m.role == AiChatRole::Assistant);
            for (index, m) in chat.messages.iter().enumerate() {
                if m.role == AiChatRole::User {
                    prompts.push(AiStickyPrompt {
                        list_index: items.len(),
                        message_index: index,
                    });
                }
                positions.insert(m.id.clone(), items.len());
                items.push(AiChatListItem::Message {
                    index,
                    last_assistant: last == Some(index),
                });
                let mut hash = std::collections::hash_map::DefaultHasher::new();
                (
                    &m.id,
                    changes.version(&m.id, true),
                    changes.layout,
                    last == Some(index),
                )
                    .hash(&mut hash);
                signatures.push(hash.finish());
            }
            let message_end = items.len();
            if after {
                items.push(AiChatListItem::HistoryPage { older: false });
                signatures.push(0x686973746f727902);
            }
            items.push(AiChatListItem::BottomSpacer);
            signatures.push(ai_chat_bottom_spacer_signature());
            changes.dirty.clear();
            drop(changes);
            self.tool_scrolls.get_mut().retain(|id, _| {
                positions.contains_key(id)
                    || ai.agents.message_runs.contains_key(id)
                    || ai
                        .history
                        .auxiliary_pages
                        .values()
                        .any(|page| page.descriptions.contains_key(id))
            });
            let id = chat.id.clone();
            if self
                .rows
                .as_ref()
                .is_some_and(|prev| prev.conversation != id)
            {
                self.outline_open = false;
                self.outline_rail_hovered = false;
                self.outline_popover_hovered = false;
                self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
            }
            self.rows = Some(Rc::new(ChatRows {
                conversation: id.clone(),
                structure: shape,
                items,
                positions,
                prompts: prompts.into(),
                message_end,
            }));
            self.sync_ai_chat_list_state(&id, &signatures, virtual_spec, cx);
        }
        let rows = self.rows.as_ref().unwrap().clone();
        let prompts = rows.prompts.clone();
        let message_end = rows.message_end;
        let conversation_id = rows.conversation.clone();
        let entity = cx.entity();
        let state = self.state.read(cx).chat_ui().message_list_state.clone();
        let viewport = self.ai_chat_list_viewport_snapshot(cx);
        let scrollbar = oxideterm_gpui_ui::scroll::Scrollbar::for_list(&state)
            .id("ai-chat-scrollbar")
            .right_inset(self.frame().scrollbar_right_inset);
        let list = tauri_virtual_list(state.clone(), virtual_spec, move |index, _window, cx| {
            let Some(item) = rows.items.get(index).cloned() else {
                return div().into_any_element();
            };
            let message_viewport = Self::ai_message_viewport_for_list_item(index, viewport);
            entity.update(cx, |this, cx| {
                this.render_ai_chat_list_item(item, message_viewport, cx)
            })
        })
        .w_full()
        .h_full();
        let entity = cx.entity();
        let outline_prompts = prompts.clone();
        let outline_state = state.clone();
        let outline_conversation_id = conversation_id.clone();
        let show_outline = self.frame().show_conversation_outline
            && outline_prompts.len() >= AI_CHAT_OUTLINE_MIN_TURNS;
        if !show_outline && self.outline_open {
            self.outline_open = false;
            self.outline_rail_hovered = false;
            self.outline_popover_hovered = false;
            self.outline_hover_generation = self.outline_hover_generation.wrapping_add(1);
        }
        let sticky = ai_sticky_prompt_overlay(
            list.into_any_element(),
            state,
            prompts,
            message_end,
            move |prompt, _, cx| {
                entity.update(cx, |this, cx| {
                    this.render_ai_sticky_prompt(&conversation_id, prompt, cx)
                })
            },
        );
        let outline = show_outline.then(|| {
            let outline_entity = cx.entity();
            let right_inset = self.frame().scrollbar_right_inset;
            ai_chat_outline_overlay(
                outline_state,
                outline_prompts,
                right_inset,
                move |active_index, viewport_size, _, cx| {
                    outline_entity.update(cx, |this, cx| {
                        this.render_ai_chat_outline_overlay(
                            &outline_conversation_id,
                            active_index,
                            viewport_size,
                            cx,
                        )
                    })
                },
            )
        });
        div()
            .relative()
            .size_full()
            .min_h_0()
            .child(sticky)
            .child(scrollbar)
            .children(outline)
            .into_any_element()
    }

    fn render_ai_chat_list_item(
        &self,
        item: AiChatListItem,
        viewport: Option<AiMessageViewport>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match item {
            AiChatListItem::HistoryPage { older } => {
                let ai = self.state.read(cx);
                let Some(id) = ai.conversation_state().active_conversation_id.clone() else {
                    return div().into_any_element();
                };
                let loading = ai.history.pages.get(&id).is_some_and(|page| page.loading);
                let label = self.i18n.t(if loading {
                    "ai.history.loading"
                } else if older {
                    "ai.history.older"
                } else {
                    "ai.history.newer"
                });
                if !loading && ai.history.pages.get(&id).is_some_and(|page| !page.failed) {
                    self.state.update(cx, |ai, cx| {
                        ai.request_visible_history_page(id.clone(), older, cx)
                    });
                }
                ai_message_action(
                    &self.tokens,
                    label,
                    Self::render_lucide_icon(
                        if older {
                            LucideIcon::ChevronLeft
                        } else {
                            LucideIcon::ChevronDown
                        },
                        14.0,
                        rgb(self.tokens.ui.text_muted),
                    ),
                    false,
                )
                .id(if older {
                    "ai-history-older"
                } else {
                    "ai-history-newer"
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state
                        .update(cx, |ai, _| ai.request_history_page(id.clone(), older));
                    cx.notify();
                }))
                .into_any_element()
            }
            AiChatListItem::TrimNotice { count, .. } => self.render_ai_trim_notice(count, cx),
            AiChatListItem::Message {
                index,
                last_assistant,
            } => {
                let ai = self.state.read(cx);
                let Some(chat) = ai.active_sidebar_conversation() else {
                    return div().into_any_element();
                };
                let Some(message) = chat.messages.get(index) else {
                    return div().into_any_element();
                };
                let Some(page) = ai.history.pages.get(&chat.id).filter(|p| {
                    p.descriptions.contains_key(&message.id)
                        && !message.is_streaming
                        && !ai.history_message_is_pending(&chat.id, &message.id)
                }) else {
                    return self.render_ai_message(message, last_assistant, viewport, cx);
                };
                let conversation = chat.id.clone();
                let failed = page.body_errors.contains(&message.id);
                let expanded = ai.chat_ui().tool_call_expansion_state.iter().any(|key| {
                    key.strip_prefix(&message.id).is_some_and(|suffix| {
                        suffix.starts_with(':') || suffix.starts_with("-tools-")
                    })
                });
                let needs_details = expanded && page.collapsed.contains(&message.id);
                let view = page
                    .bodies
                    .get(&message.id)
                    .and_then(std::sync::Weak::upgrade)
                    .filter(|_| !needs_details);
                {
                    if let Some(view) = view {
                        return self.render_ai_stored_message(
                            &conversation,
                            view,
                            last_assistant,
                            viewport,
                            cx,
                        );
                    }
                    let id = message.id.clone();
                    let placeholder =
                        self.render_ai_history_message(message, false, viewport, true, cx);
                    if !failed && !page.body_tasks.contains_key(&id) {
                        self.state.update(cx, |ai, _| {
                            ai.request_history_body(
                                conversation.clone(),
                                id.clone(),
                                None,
                                expanded,
                            )
                        });
                    }
                    return div()
                        .flex()
                        .flex_col()
                        .child(placeholder)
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
                            .id(gpui::SharedString::from(format!("ai-history-retry-{}", id)))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.state.update(cx, |ai, _| {
                                        ai.request_history_body(
                                            conversation.clone(),
                                            id.clone(),
                                            None,
                                            true,
                                        )
                                    });
                                    cx.notify();
                                },
                            )),
                        )
                        .into_any_element();
                }
            }
            AiChatListItem::BottomSpacer => div().h(px(16.0)).into_any_element(),
        }
    }

    fn ai_chat_list_viewport_snapshot(&self, cx: &App) -> Option<AiChatListViewportSnapshot> {
        let bounds = self
            .state
            .read(cx)
            .chat_ui()
            .message_list_state
            .viewport_bounds();
        let height = f32::from(bounds.size.height);
        if height <= 0.0 {
            return None;
        }
        let scroll_top = self
            .state
            .read(cx)
            .chat_ui()
            .message_list_state
            .logical_scroll_top();
        Some(AiChatListViewportSnapshot {
            origin: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            item_ix: scroll_top.item_ix,
            offset_in_item: f32::from(scroll_top.offset_in_item),
            height,
        })
    }

    fn ai_message_viewport_for_list_item(
        index: usize,
        viewport: Option<AiChatListViewportSnapshot>,
    ) -> Option<AiMessageViewport> {
        let viewport = viewport?;
        let top = if index < viewport.item_ix {
            f32::MAX / 4.0
        } else if index == viewport.item_ix {
            (viewport.offset_in_item - AI_MARKDOWN_CONTENT_OFFSET_PX).max(0.0)
        } else {
            0.0
        };
        Some(AiMessageViewport {
            origin: viewport.origin,
            width: viewport.width,
            top,
            height: viewport.height,
        })
    }

    pub fn sync_ai_chat_list_state(
        &mut self,
        conversation_id: &str,
        signatures: &[u64],
        spec: TauriVirtualListSpec,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |ai, _cx| {
            // Opening a conversation starts at its newest message. GPUI's tail
            // mode then pauses automatically while the user reads older content.
            ai.sync_chat_message_list(conversation_id, signatures, spec);
            ai.restore_history_scroll_anchor(conversation_id);
        });
    }

    pub fn render_ai_sidebar_initialization_error(
        &self,
        error: AiChatInitializationError,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let message = self.i18n.t(error.message_key);
        div()
            .w_full()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .text_align(gpui::TextAlign::Center)
            .gap(px(12.0))
            .bg(self.context_sidebar_content_background(self.tokens.ui.shell_bg()))
            .child(
                div()
                    .size(px(48.0))
                    .flex()
                    .rounded(px(self.tokens.radii.md))
                    .items_center()
                    .justify_center()
                    .bg(rgba((self.tokens.ui.error << 8) | 0x1a))
                    .child(Self::render_lucide_icon(
                        LucideIcon::AlertTriangle,
                        20.0,
                        rgb(self.tokens.ui.error),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .max_w(px(260.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-chat-load-failed",
                                "title",
                                self.i18n.t("ai.chat.load_failed_title"),
                                self.tokens.ui.text,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-chat-load-failed",
                                "message",
                                message,
                                self.tokens.ui.text_muted,
                                cx,
                            )),
                    ),
            )
            .when(error.can_retry, |container| {
                container.child(
                    div()
                        .px(px(16.0))
                        .py(px(6.0))
                        .rounded(px(self.tokens.radii.md))
                        .bg(rgb(self.tokens.ui.accent))
                        .text_color(rgb(self.tokens.ui.bg))
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .cursor_pointer()
                        .child(self.render_display_text_with_role(
                            SelectableTextRole::NonSelectable,
                            "ai-chat-load-failed",
                            "retry",
                            self.i18n.t("common.actions.retry"),
                            self.tokens.ui.bg,
                            cx,
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.retry_ai_chat_initialization(cx);
                                cx.stop_propagation();
                            }),
                        ),
                )
            })
            .into_any_element()
    }

    pub fn render_ai_sidebar_empty_chat(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let border = oxideterm_gpui_ui::surface::control_border_color(&self.tokens);
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false);
        let card_alpha: u32 = if self.frame().panel_background.a < 0.99 {
            0xcc
        } else {
            0xff
        };
        let card_bg = rgba((theme.bg_card << 8) | card_alpha);
        let card_radius = if modern {
            self.tokens.radii.lg
        } else {
            self.tokens.radii.md
        };
        let prompts = [
            (
                LucideIcon::HelpCircle,
                self.i18n.t("ai.quick_prompts.explain_command"),
                self.i18n.t("ai.quick_prompts.explain_command_prompt"),
            ),
            (
                LucideIcon::Terminal,
                self.i18n.t("ai.quick_prompts.find_files"),
                self.i18n.t("ai.quick_prompts.find_files_prompt"),
            ),
            (
                LucideIcon::FileCode,
                self.i18n.t("ai.quick_prompts.write_script"),
                self.i18n.t("ai.quick_prompts.write_script_prompt"),
            ),
            (
                LucideIcon::Zap,
                self.i18n.t("ai.quick_prompts.optimize_command"),
                self.i18n.t("ai.quick_prompts.optimize_command_prompt"),
            ),
        ];

        let mut prompt_card = div()
            .w_full()
            .min_w_0()
            .rounded(px(card_radius))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .overflow_hidden()
            // Clip row hover fills and hairline seams to the card's rounded corners;
            // GPUI's overflow_hidden alone applies a rectangular clip mask.
            .when(card_radius > 0.0, |card| card.clip_rounded())
            .flex()
            .flex_col();
        for (index, (icon, label, prompt)) in prompts.into_iter().enumerate() {
            if index > 0 {
                prompt_card = prompt_card.child(div().w_full().h(px(1.0)).bg(seam));
            }
            prompt_card = prompt_card.child(self.render_ai_quick_prompt(icon, label, prompt, cx));
        }

        let content = div()
            .w_full()
            .max_w(px(300.0))
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(18.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .size(px(36.0))
                            .rounded(px(if modern {
                                self.tokens.radii.lg
                            } else {
                                self.tokens.radii.md
                            }))
                            .border_1()
                            .border_color(border)
                            .bg(card_bg)
                            .when(modern, |badge| {
                                badge.shadow(oxideterm_gpui_ui::modern_pill_shadow(&self.tokens))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Self::render_lucide_icon(
                                LucideIcon::Sparkles,
                                17.0,
                                rgb(theme.accent),
                            )),
                    )
                    .child(
                        div()
                            .pt(px(2.0))
                            .text_size(px(14.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-chat-empty",
                                "get-started",
                                self.i18n.t("ai.chat.get_started"),
                                theme.text_heading,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .max_w(px(252.0))
                            .text_center()
                            .text_size(px(12.0))
                            .line_height(gpui::relative(1.45))
                            .text_color(rgb(theme.text_muted))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-chat-empty",
                                "hint",
                                self.i18n.t("ai.chat.start_conversation_hint"),
                                theme.text_muted,
                                cx,
                            )),
                    ),
            )
            .child(prompt_card);

        div()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(16.0))
            .pt(px(16.0))
            .pb(px(24.0))
            .child(oxideterm_gpui_ui::motion::slide_fade_in_y(
                &self.tokens,
                "ai-empty-chat-enter",
                content,
                8.0,
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            ))
            .into_any_element()
    }

    pub fn render_ai_quick_prompt(
        &self,
        icon: LucideIcon,
        label: String,
        prompt: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hover_bg = oxideterm_gpui_ui::surface::control_soft_hover_color(&self.tokens);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .px(px(11.0))
            .py(px(9.0))
            .text_size(px(12.5))
            .text_color(rgb(theme.text))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .child(
                div()
                    .size(px(24.0))
                    .flex_none()
                    .rounded(px(self.tokens.radii.sm))
                    .bg(rgba((theme.bg_hover << 8) | 0xb3))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Self::render_lucide_icon(icon, 13.0, rgb(theme.text_muted))),
            )
            .child(div().flex_1().min_w_0().truncate().child(
                // Quick prompts are clickable commands; label text must not steal the row click.
                self.render_display_text_with_role(
                    SelectableTextRole::NonSelectable,
                    "ai-quick-prompt",
                    label.clone(),
                    label,
                    theme.text,
                    cx,
                ),
            ))
            .child(
                div()
                    .flex_none()
                    .opacity(0.4)
                    .child(Self::render_lucide_icon(
                        LucideIcon::CornerDownLeft,
                        11.5,
                        rgb(theme.text_muted),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.state.update(cx, |ai, _cx| {
                        ai.set_chat_draft(prompt.clone());
                        ai.focus_chat_input();
                    });
                    (this.bindings.request)(AiTranscriptRequest::FocusComposer, Some(window), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn render_ai_trim_notice(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let warning_color = self.tokens.ui.warning;
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(6.0))
            .border_b_1()
            .border_color(rgba((warning_color << 8) | 0x33))
            .bg(rgba((warning_color << 8) | 0x1a))
            .child(Self::render_lucide_icon(
                LucideIcon::Scissors,
                12.0,
                rgb(warning_color),
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(warning_color))
                    .child(
                        self.render_display_text_with_role(
                            SelectableTextRole::PlainDocument,
                            "ai-trim-notice",
                            count,
                            self.i18n
                                .t_count("ai.context.messages_trimmed", count as u64),
                            warning_color,
                            cx,
                        ),
                    ),
            )
            .into_any_element()
    }
}
