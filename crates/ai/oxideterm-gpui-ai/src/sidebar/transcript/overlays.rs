use oxideterm_gpui_ui::context_menu::{
    ContextMenuActionableStyle, context_menu_action, context_menu_actionable_row,
};
pub const AI_TOP_FLOATING_INSET_X: f32 = 8.0; // Tauri left-2/right-2 and right-0 within the chat panel.
pub const AI_FLOATING_GAP: f32 = 4.0; // Tauri mt-0.5/mb-1 style popup gap.
pub const AI_CHAT_MENU_WIDTH: f32 = 160.0; // Tauri w-40.
pub const AI_MODEL_SELECTOR_DROPDOWN_WIDTH: f32 = 256.0; // Tauri w-64.
pub const AI_REASONING_MENU_WIDTH: f32 = 220.0; // Compact VS Code-style effort menu.
pub const AI_CONTEXT_POPOVER_WIDTH: f32 = 280.0; // Tauri-sized compact context popover.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiHeaderAction {
    ToggleConversationOutline,
    ArchivedConversations,
    NewChat,
    Settings,
}

impl AiAssistantSidebarView {
    fn render_ai_menu_action(
        &self,
        item: Div,
        disabled: bool,
        loading: bool,
        hover_bg: Option<Rgba>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        // AI safety/chat menus are Radix dropdown-style command rows in Tauri.
        // Keep this as a single WorkspaceApp listener. Passing a cx.listener
        // through another cx.listener re-enters the same entity and trips GPUI's
        // update guard on menu clicks.
        let item = context_menu_actionable_row(
            item,
            disabled,
            loading,
            ContextMenuActionableStyle {
                hover_background: hover_bg,
                hover_text_color: None,
            },
        );
        context_menu_action(
            item,
            disabled,
            loading,
            cx.listener(move |this, event, window, cx| {
                this.state.update(cx, |ai, _cx| {
                    ai.set_chat_popover_open(AiChatPopover::Menu, false);
                    ai.set_chat_popover_open(AiChatPopover::ConversationList, false);
                    ai.set_chat_popover_open(AiChatPopover::Safety, false);
                });
                listener(this, event, window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }
}

impl AiAssistantSidebarView {
    pub fn ai_chat_menu_width(&self) -> f32 {
        let outline = self.i18n.t("ai.chat.conversation_outline");
        let archived = self.i18n.t("ai.chat.archived_conversations");
        let settings = self.i18n.t("ai.chat.settings");
        let clear_all = self.i18n.t("ai.chat.clear_all");
        oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            AI_CHAT_MENU_WIDTH,
            280.0,
            true,
            [
                outline.as_str(),
                archived.as_str(),
                settings.as_str(),
                clear_all.as_str(),
            ],
        )
    }

    pub fn render_ai_chat_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let menu_width = self.ai_chat_menu_width();
        let modern = self.tokens.is_modern_shell();
        let menu_radius = if modern {
            self.tokens.radii.modern_menu()
        } else {
            self.tokens.radii.md
        };
        let menu_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.border)
        };
        let outline_enabled = self.frame().show_conversation_outline;
        material_surface(&self.tokens, div(), MaterialRole::Popover)
            .w(px(menu_width))
            .py(px(if modern { 4.0 } else { 2.0 }))
            .rounded(px(menu_radius))
            .when(modern, |menu| menu.clip_rounded())
            .border_1()
            .border_color(menu_border)
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            .child(self.render_ai_chat_menu_item(
                LucideIcon::ListTree,
                self.i18n.t("ai.chat.conversation_outline"),
                false,
                Some(outline_enabled),
                AiHeaderAction::ToggleConversationOutline,
                cx,
            ))
            .child(self.render_ai_chat_menu_item(
                LucideIcon::Archive,
                self.i18n.t("ai.chat.archived_conversations"),
                false,
                None,
                AiHeaderAction::ArchivedConversations,
                cx,
            ))
            .child(self.render_ai_chat_menu_item(
                LucideIcon::Settings,
                self.i18n.t("ai.chat.settings"),
                false,
                None,
                AiHeaderAction::Settings,
                cx,
            ))
            .child(self.render_ai_chat_menu_item(
                LucideIcon::Trash2,
                self.i18n.t("ai.chat.clear_all"),
                true,
                None,
                AiHeaderAction::NewChat,
                cx,
            ))
            .into_any_element()
    }

    pub fn render_ai_chat_menu_item(
        &self,
        icon: LucideIcon,
        label: String,
        destructive: bool,
        checked: Option<bool>,
        action: AiHeaderAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let modern = self.tokens.is_modern_shell();
        let item = div()
            .mx(px(if modern { 4.0 } else { 2.0 }))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            }))
            .px(px(10.0))
            .py(px(7.0))
            .text_size(px(12.0))
            .text_color(if destructive {
                rgb(self.tokens.ui.error)
            } else {
                rgb(self.tokens.ui.text_muted)
            })
            .child(Self::render_lucide_icon(
                icon,
                14.0,
                if destructive {
                    rgb(self.tokens.ui.error)
                } else {
                    rgb(self.tokens.ui.text_muted)
                },
            ))
            .child(div().flex_1().min_w_0().truncate().child(
                // Conversation menu rows are commands; text should not intercept row click.
                self.render_display_text_with_role(
                    SelectableTextRole::NonSelectable,
                    "ai-conversation-menu-action",
                    label.clone(),
                    label,
                    if destructive {
                        self.tokens.ui.error
                    } else {
                        self.tokens.ui.text_muted
                    },
                    cx,
                ),
            ))
            .when_some(checked, |row, is_checked| {
                row.child(if is_checked {
                    Self::render_lucide_icon(LucideIcon::Check, 13.0, rgb(self.tokens.ui.accent))
                } else {
                    div().w(px(13.0)).h(px(13.0)).into_any_element()
                })
            });
        // Chat menu actions share the same disabled/loading action guard as
        // file and session context menus.
        self.render_ai_menu_action(
            item,
            false,
            false,
            Some(if destructive {
                rgba((self.tokens.ui.error << 8) | 0x1a)
            } else {
                rgba((self.tokens.ui.border << 8) | 0x1a)
            }),
            move |this, _event, window, cx| match action {
                AiHeaderAction::ToggleConversationOutline => {
                    (this.bindings.request)(
                        AiTranscriptRequest::ToggleConversationOutline,
                        Some(window),
                        cx,
                    );
                }
                AiHeaderAction::ArchivedConversations => {
                    this.state.update(cx, |ai, _| {
                        ai.show_archived_conversations(true);
                    });
                    cx.notify();
                }
                AiHeaderAction::Settings => {
                    (this.bindings.request)(AiTranscriptRequest::OpenSettings, Some(window), cx)
                }
                AiHeaderAction::NewChat => {
                    this.state.update(cx, |ai, cx| {
                        ai.open_chat_confirm(crate::state::AiChatConfirmKind::ClearAll, cx);
                    });
                }
            },
            cx,
        )
        .into_any_element()
    }
    pub fn render_ai_safety_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        // Tauri DropdownMenuContent uses w-64 and opens upward from the compact status bar.
        let modern = self.tokens.is_modern_shell();
        let menu_radius = if modern {
            self.tokens.radii.modern_menu()
        } else {
            self.tokens.radii.lg
        };
        let menu_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.border)
        };
        let menu = material_surface(&self.tokens, div(), MaterialRole::Popover)
            .w(px(256.0))
            .overflow_hidden()
            .rounded(px(menu_radius))
            .when(modern, |menu| menu.clip_rounded())
            .border_1()
            .border_color(menu_border)
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            // Safety mode dropdown follows the same menu wheel boundary as
            // Tauri DropdownMenuContent.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .py(px(self.tokens.spacing.one))
            .child(
                div()
                    .px(px(self.tokens.spacing.three))
                    .py(px(self.tokens.spacing.one))
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "ai-safety-menu",
                        "title",
                        self.i18n.t("ai.safety_mode.menu_title"),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .child(self.render_ai_safety_menu_item(
                AiSafetyMode::ReadOnly,
                self.i18n.t("ai.safety_mode.read_only_mode"),
                self.i18n.t("ai.safety_mode.read_only_desc"),
                cx,
            ))
            .child(self.render_ai_safety_menu_item(
                AiSafetyMode::Default,
                self.i18n.t("ai.safety_mode.default_mode"),
                self.i18n.t("ai.safety_mode.default_desc"),
                cx,
            ))
            .child(self.render_ai_safety_menu_item(
                AiSafetyMode::Auto,
                self.i18n.t("ai.safety_mode.auto_mode"),
                self.i18n.t("ai.safety_mode.auto_desc"),
                cx,
            ))
            .child(self.render_ai_safety_menu_item(
                AiSafetyMode::Bypass,
                self.i18n.t("ai.safety_mode.bypass_mode"),
                self.i18n.t("ai.safety_mode.bypass_desc"),
                cx,
            ))
            .child(
                div()
                    .my(px(self.tokens.spacing.one))
                    .border_t_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x66)),
            )
            .child(
                self.render_ai_menu_action(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(self.tokens.spacing.two))
                        .px(px(self.tokens.spacing.three))
                        .py(px(self.tokens.spacing.two))
                        .text_size(px(12.0))
                        .text_color(rgb(self.tokens.ui.text))
                        .child(
                            div()
                                .flex_none()
                                .w(px(16.0))
                                .h(px(16.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Settings,
                                    14.0,
                                    rgb(self.tokens.ui.text_muted),
                                )),
                        )
                        .child(self.render_display_text_with_role(
                            SelectableTextRole::NonSelectable,
                            "ai-safety-menu",
                            "open-settings",
                            self.i18n.t("ai.safety_mode.open_settings"),
                            self.tokens.ui.text,
                            cx,
                        )),
                    false,
                    false,
                    Some(rgba((self.tokens.ui.bg_hover << 8) | 0x99)),
                    |this, _event, window, cx| {
                        (this.bindings.request)(
                            AiTranscriptRequest::OpenSettings,
                            Some(window),
                            cx,
                        );
                    },
                    cx,
                ),
            );
        menu.into_any_element()
    }

    pub fn render_ai_safety_menu_item(
        &self,
        mode: AiSafetyMode,
        title: String,
        description: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon = match mode {
            AiSafetyMode::Default => LucideIcon::ShieldCheck,
            AiSafetyMode::ReadOnly => LucideIcon::Shield,
            AiSafetyMode::Auto => LucideIcon::Sparkles,
            AiSafetyMode::Bypass => LucideIcon::ShieldAlert,
        };
        let bypass = mode == AiSafetyMode::Bypass;
        let title_color = if bypass {
            self.tokens.ui.warning
        } else {
            self.tokens.ui.text
        };
        let mode_key = match mode {
            AiSafetyMode::Default => "default",
            AiSafetyMode::ReadOnly => "read-only",
            AiSafetyMode::Auto => "auto",
            AiSafetyMode::Bypass => "bypass",
        };
        let item = div()
            .flex()
            .items_start()
            .gap(px(self.tokens.spacing.two))
            .px(px(self.tokens.spacing.three))
            .py(px(self.tokens.spacing.two))
            .child(
                div()
                    .flex_none()
                    .w(px(16.0))
                    .h(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    // A fixed icon slot keeps every label aligned even when
                    // individual SVG paths have different optical bounds.
                    .child(Self::render_lucide_icon(
                        icon,
                        14.0,
                        rgb(if bypass {
                            self.tokens.ui.warning
                        } else {
                            self.tokens.ui.accent
                        }),
                    )),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(self.tokens.spacing.one / 2.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(title_color))
                            // Safety mode rows are menu items; text must bubble mouse-down like Tauri select-none labels.
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-safety-menu-item-title",
                                mode_key,
                                title,
                                title_color,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .line_height(px(15.0))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "ai-safety-menu-item-description",
                                mode_key,
                                description,
                                self.tokens.ui.text_muted,
                                cx,
                            )),
                    ),
            );
        // Safety rows behave as menu actions; disabled/loading semantics stay
        // centralized even though these two actions are currently always enabled.
        self.render_ai_menu_action(
            item,
            false,
            false,
            Some(rgba((self.tokens.ui.bg_hover << 8) | 0x99)),
            move |this, _event, window, cx| {
                match mode {
                    AiSafetyMode::Default => {
                        (this.bindings.request)(AiTranscriptRequest::SafetyDefault, None, cx)
                    }
                    AiSafetyMode::ReadOnly => {
                        (this.bindings.request)(AiTranscriptRequest::SafetyReadOnly, None, cx)
                    }
                    AiSafetyMode::Auto => {
                        (this.bindings.request)(AiTranscriptRequest::SafetyAuto, None, cx)
                    }
                    AiSafetyMode::Bypass => {
                        if this.active_ai_safety_mode(cx) != AiSafetyMode::Bypass {
                            // The safety menu is itself a floating overlay.
                            // Open the confirm dialog after this click/update
                            // cycle so GPUI does not re-enter WorkspaceApp while
                            // the old menu frame is still being processed.
                            cx.defer_in(window, |this, _window, cx| {
                                (this.bindings.request)(
                                    AiTranscriptRequest::SafetyConfirm,
                                    None,
                                    cx,
                                );
                            });
                        }
                    }
                }
            },
            cx,
        )
        .into_any_element()
    }

    pub fn render_ai_safety_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "ai-safety-confirm-motion",
            self.state
                .read(cx)
                .chat_ui()
                .safety_confirm_presence
                .phase(),
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div()
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "ai-safety-confirm",
                        "title",
                        self.i18n.t("ai.safety_mode.confirm_title"),
                        self.tokens.ui.text_heading,
                        cx,
                    ))
                    .into_any_element(),
                description: Some(
                    div()
                        .child(self.render_display_text_with_role(
                            SelectableTextRole::NonSelectable,
                            "ai-safety-confirm",
                            "description",
                            self.i18n.t("ai.safety_mode.confirm_description"),
                            self.tokens.ui.text_muted,
                            cx,
                        ))
                        .into_any_element(),
                ),
                cancel_label: div()
                    .child(self.i18n.t("ai.safety_mode.confirm_cancel"))
                    .into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("ai.safety_mode.confirm_enable"))
                    .into_any_element(),
            },
            self.frame().overlay.confirm_focus,
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmSafety(false), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmSafety(true), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }

    pub fn render_ai_context_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(breakdown) = self.frame().overlay.breakdown.as_ref() else {
            return div().into_any_element();
        };
        let total_tokens = breakdown.total;
        let max_tokens = breakdown.max_tokens;
        let percentage = if max_tokens == 0 {
            0.0
        } else {
            ((total_tokens as f32 / max_tokens as f32) * 100.0).min(100.0)
        };
        let usage = AiContextUsage {
            percentage,
            warning: percentage > 70.0,
            danger: percentage > 85.0,
        };
        let prompt_cache_stats = {
            let ai = self.state.read(cx);
            ai.conversation_state()
                .active_conversation_id
                .as_deref()
                .and_then(|id| ai.chat_ui().prompt_cache_stats.get(id))
                .filter(|stats| stats.requests > 0)
                .cloned()
        };
        let popover = ai_context_popover(&self.tokens)
            .child(ai_context_popover_header(
                &self.tokens,
                self.i18n.t("ai.context.breakdown"),
                usage,
                format!(
                    "{} / {} tokens",
                    ai_format_tokens(total_tokens),
                    ai_format_tokens(max_tokens)
                ),
            ))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x1a)),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(
                        div()
                            .mb(px(6.0))
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::PlainDocument,
                                "ai-context-popover-section",
                                "system",
                                self.i18n.t("ai.context.system"),
                                self.tokens.ui.text_muted,
                                cx,
                            )),
                    )
                    .child(self.render_ai_context_breakdown_row(
                        self.i18n.t("ai.context.system_instructions"),
                        ai_context_percent(breakdown.system_instructions, max_tokens),
                        cx,
                    ))
                    .child(self.render_ai_context_breakdown_row(
                        self.i18n.t("ai.context.tool_definitions"),
                        ai_context_percent(breakdown.tool_definitions, max_tokens),
                        cx,
                    ))
                    .child(self.render_ai_context_breakdown_row(
                        self.i18n.t("ai.context.reserved_output"),
                        ai_format_tokens(breakdown.reserved_output),
                        cx,
                    )),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x1a)),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(
                        div()
                            .mb(px(6.0))
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::PlainDocument,
                                "ai-context-popover-section",
                                "user",
                                self.i18n.t("ai.context.user_context"),
                                self.tokens.ui.text_muted,
                                cx,
                            )),
                    )
                    .child(self.render_ai_context_breakdown_row(
                        self.i18n.t("ai.context.messages_label"),
                        ai_context_percent(breakdown.messages, max_tokens),
                        cx,
                    ))
                    .child(self.render_ai_context_breakdown_row(
                        self.i18n.t("ai.context.tool_results"),
                        ai_context_percent(breakdown.tool_results, max_tokens),
                        cx,
                    )),
            )
            .when_some(prompt_cache_stats, |popover, stats| {
                let last_value = format!(
                    "{:.1}% ({} / {})",
                    stats.last_hit_rate(),
                    ai_format_tokens(stats.last_cache_read_tokens.min(usize::MAX as u64) as usize),
                    ai_format_tokens(stats.last_input_tokens.min(usize::MAX as u64) as usize),
                );
                let total_value = format!(
                    "{:.1}% ({} / {})",
                    stats.total_hit_rate(),
                    ai_format_tokens(stats.total_cache_read_tokens.min(usize::MAX as u64) as usize),
                    ai_format_tokens(stats.total_input_tokens.min(usize::MAX as u64) as usize),
                );
                let cache_write_value = (stats.total_cache_write_tokens > 0).then(|| {
                    ai_format_tokens(stats.total_cache_write_tokens.min(usize::MAX as u64) as usize)
                });
                popover
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgba((self.tokens.ui.border << 8) | 0x1a)),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .child(
                                div()
                                    .mb(px(6.0))
                                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(self.render_display_text_with_role(
                                        SelectableTextRole::PlainDocument,
                                        "ai-context-popover-section",
                                        "cache",
                                        self.i18n.t("ai.context.prompt_cache"),
                                        self.tokens.ui.text_muted,
                                        cx,
                                    )),
                            )
                            .child(self.render_ai_context_breakdown_row(
                                self.i18n.t("ai.context.cache_last_request"),
                                last_value,
                                cx,
                            ))
                            .child(self.render_ai_context_breakdown_row(
                                self.i18n.t("ai.context.cache_session_total"),
                                total_value,
                                cx,
                            ))
                            .when_some(cache_write_value, |section, write_tokens| {
                                section.child(self.render_ai_context_breakdown_row(
                                    self.i18n.t("ai.context.cache_write"),
                                    write_tokens,
                                    cx,
                                ))
                            }),
                    )
            })
            .when_some(
                {
                    let ai = self.state.read(cx);
                    ai.conversation_state()
                        .active_conversation()
                        .and_then(|conversation| {
                            conversation.messages.iter().find_map(|message| {
                                let metadata = message.metadata.as_ref()?;
                                (metadata.kind == "compaction-anchor").then(|| {
                                    let count = metadata.original_count.unwrap_or(0);
                                    let delta = message.summary_ref.as_ref().and_then(|r| {
                                        let before = r
                                            .get("beforeTokens")
                                            .and_then(serde_json::Value::as_u64)
                                            .and_then(|v| usize::try_from(v).ok())?;
                                        let after = r
                                            .get("afterTokens")
                                            .and_then(serde_json::Value::as_u64)
                                            .and_then(|v| usize::try_from(v).ok())?;
                                        (before > after).then(|| {
                                            format!(
                                                "{} → {}",
                                                ai_format_tokens(before),
                                                ai_format_tokens(after)
                                            )
                                        })
                                    });
                                    (count, delta)
                                })
                            })
                        })
                },
                |popover, (compacted_count, delta)| {
                    let jump_list_state = self.state.read(cx).chat_ui().message_list_state.clone();
                    let status_text = self
                        .i18n
                        .t_count("ai.context.compacted_messages", compacted_count as u64);
                    popover
                        .child(
                            div()
                                .border_t_1()
                                .border_color(rgba((self.tokens.ui.border << 8) | 0x1a)),
                        )
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(8.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(Self::render_lucide_icon(
                                            LucideIcon::Archive,
                                            11.0,
                                            rgb(self.tokens.ui.accent),
                                        ))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .text_color(rgb(self.tokens.ui.text_muted))
                                                .child(match delta {
                                                    Some(delta) => {
                                                        format!("{status_text} · {delta}")
                                                    }
                                                    None => status_text,
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("ai-context-popover-jump-summary")
                                        .flex_none()
                                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(self.tokens.ui.accent))
                                        .cursor_pointer()
                                        .hover(|el| el.underline())
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _event, _window, cx| {
                                                this.state.update(cx, |ai, _cx| {
                                                    ai.set_chat_popover_open(
                                                        AiChatPopover::Context,
                                                        false,
                                                    );
                                                });
                                                jump_list_state.scroll_to(gpui::ListOffset {
                                                    item_ix: 0,
                                                    offset_in_item: px(0.0),
                                                });
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        )
                                        .child(self.i18n.t("ai.context.view_compaction_summary")),
                                ),
                        )
                },
            )
            .when(
                self.state
                    .read(cx)
                    .conversation_state()
                    .active_conversation()
                    .is_some_and(|conversation| conversation.messages.len() >= 4),
                |popover| {
                    let compacting = {
                        let ai = self.state.read(cx);
                        ai.conversation_state()
                            .active_conversation_id
                            .as_deref()
                            .is_some_and(|id| ai.compaction_in_progress(id))
                    };
                    let button_label = self.i18n.t(if compacting {
                        "ai.context.compaction_running"
                    } else {
                        "ai.context.compress_dialog"
                    });
                    popover
                        .child(
                            div()
                                .border_t_1()
                                .border_color(rgba((self.tokens.ui.border << 8) | 0x1a)),
                        )
                        .child(
                            div()
                                .border_t_1()
                                .border_color(self.workspace_chrome_divider())
                                .px(px(12.0))
                                .py(px(8.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(6.0))
                                        .rounded(px(self.tokens.radii.sm))
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .text_size(px(11.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(self.tokens.ui.text))
                                        .opacity(if compacting { 0.55 } else { 1.0 })
                                        .when(!compacting, |btn| {
                                            btn.cursor_pointer()
                                                .hover(|style| {
                                                    style.bg(rgba(
                                                        (self.tokens.ui.border << 8) | 0x33,
                                                    ))
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.state.update(cx, |ai, _cx| {
                                                            ai.set_chat_popover_open(
                                                                AiChatPopover::Context,
                                                                false,
                                                            );
                                                        });
                                                        (this.bindings.request)(
                                                            AiTranscriptRequest::Compact,
                                                            None,
                                                            cx,
                                                        );
                                                        cx.stop_propagation();
                                                        cx.notify();
                                                    }),
                                                )
                                        })
                                        .child(if compacting {
                                            self.render_loading_icon(
                                                "ai-context-popover-compacting",
                                                12.0,
                                                rgb(self.tokens.ui.text),
                                            )
                                        } else {
                                            Self::render_lucide_icon(
                                                LucideIcon::Archive,
                                                12.0,
                                                rgb(self.tokens.ui.text),
                                            )
                                        })
                                        // Popover command label mirrors Tauri select-none button text.
                                        .child(self.render_display_text_with_role(
                                            SelectableTextRole::NonSelectable,
                                            "ai-context-popover-action",
                                            "compress",
                                            button_label,
                                            self.tokens.ui.text,
                                            cx,
                                        )),
                                ),
                        )
                },
            );
        popover.into_any_element()
    }

    pub fn render_ai_context_breakdown_row(
        &self,
        label: String,
        value: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .py(px(2.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.render_selectable_text_scoped(
                        "ai-context-breakdown-label",
                        (&label, &value),
                        label.clone(),
                        self.tokens.ui.text_muted,
                        cx,
                    )),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.render_selectable_text_scoped(
                        "ai-context-breakdown-value",
                        (&label, &value),
                        value.clone(),
                        self.tokens.ui.text,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub fn render_ai_autocomplete_popup(
        &self,
        items: &[AiAutocompleteCandidate],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat = self.state.read(cx).chat_ui();
        let active_index = chat.autocomplete_index.min(items.len().saturating_sub(1));
        let mut popup = ai_autocomplete_popup(&self.tokens, "ai-chat-autocomplete")
            .track_scroll(&chat.autocomplete_scroll);
        for (index, item) in items.iter().enumerate() {
            let prefix = match item.kind {
                AiAutocompleteKind::Slash => "/",
                AiAutocompleteKind::Participant => "@",
                AiAutocompleteKind::Reference => "#",
            };
            let candidate = item.clone();
            popup = popup.child(
                ai_autocomplete_item(
                    &self.tokens,
                    prefix,
                    item.name.clone(),
                    if item.description_is_i18n_key {
                        self.i18n.t(&item.description)
                    } else {
                        item.description.clone()
                    },
                    index == active_index,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        (this.bindings.request)(
                            AiTranscriptRequest::Autocomplete(candidate.clone()),
                            None,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        popup.into_any_element()
    }

    pub fn render_ai_summarize_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "ai-summarize-confirm-motion",
            self.state
                .read(cx)
                .chat_ui()
                .summarize_confirm_presence
                .phase(),
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Default,
                title: div()
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "ai-summarize-confirm",
                        "title",
                        self.i18n.t("ai.context.summarize_confirm"),
                        self.tokens.ui.text_heading,
                        cx,
                    ))
                    .into_any_element(),
                description: None,
                cancel_label: div().child(self.i18n.t("common.cancel")).into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("ai.context.summarize"))
                    .into_any_element(),
            },
            self.frame().overlay.confirm_focus,
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmSummary(false), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmSummary(true), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }

    pub fn render_ai_clear_all_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = self.state.read(cx).chat_confirm_snapshot() else {
            return div().into_any_element();
        };
        if !matches!(snapshot.kind, crate::state::AiChatConfirmKind::ClearAll) {
            return div().into_any_element();
        }
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "ai-clear-all-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div()
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "ai-clear-all-confirm",
                        "title",
                        self.i18n.t("ai.chat.clear_all_confirm"),
                        self.tokens.ui.text_heading,
                        cx,
                    ))
                    .into_any_element(),
                description: None,
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("common.actions.confirm"))
                    .into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmClearAll(false), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmClearAll(true), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }

    pub fn render_ai_delete_conversation_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.state.read(cx).chat_confirm_snapshot() else {
            return div().into_any_element();
        };
        if !matches!(
            snapshot.kind,
            crate::state::AiChatConfirmKind::DeleteConversation { .. }
        ) {
            return div().into_any_element();
        }
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "ai-delete-conversation-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div()
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "ai-delete-conversation-confirm",
                        "title",
                        self.i18n.t("ai.chat.delete_conversation_confirm"),
                        self.tokens.ui.text_heading,
                        cx,
                    ))
                    .into_any_element(),
                description: None,
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("common.actions.delete"))
                    .into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(
                    AiTranscriptRequest::ConfirmDeleteConversation(false),
                    None,
                    cx,
                );
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(
                    AiTranscriptRequest::ConfirmDeleteConversation(true),
                    None,
                    cx,
                );
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }

    pub fn render_ai_delete_message_confirm_dialog(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(snapshot) = self.state.read(cx).chat_confirm_snapshot() else {
            return div().into_any_element();
        };
        if !matches!(
            snapshot.kind,
            crate::state::AiChatConfirmKind::DeleteMessage { .. }
        ) {
            return div().into_any_element();
        }
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "ai-delete-message-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div()
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "ai-delete-message-confirm",
                        "title",
                        self.i18n.t("ai.message.delete_confirm"),
                        self.tokens.ui.text_heading,
                        cx,
                    ))
                    .into_any_element(),
                description: None,
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("common.actions.confirm"))
                    .into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmDeleteMessage(false), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.listener(|this, _event, _window, cx| {
                (this.bindings.request)(AiTranscriptRequest::ConfirmDeleteMessage(true), None, cx);
                cx.stop_propagation();
            }),
        )
    }
    pub fn render_ai_reasoning_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (provider, model, selected) = self.frame().overlay.reasoning.as_ref()?;
        let selected = *selected;
        let capability = oxideterm_ai::model_reasoning_capability(&provider.provider_type, model);
        let mut levels = vec![AiReasoningLevel::Auto];
        levels.extend(capability.levels);
        let modern = self.tokens.is_modern_shell();
        let menu_radius = if modern {
            self.tokens.radii.modern_menu()
        } else {
            self.tokens.radii.lg
        };
        let menu_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.border)
        };
        let mut menu = material_surface(&self.tokens, div(), MaterialRole::Popover)
            .w(px(AI_REASONING_MENU_WIDTH))
            .overflow_hidden()
            .rounded(px(menu_radius))
            .when(modern, |menu| menu.clip_rounded())
            .border_1()
            .border_color(menu_border)
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .py(px(self.tokens.spacing.one))
            .child(
                div()
                    .px(px(self.tokens.spacing.three))
                    .py(px(self.tokens.spacing.one))
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("ai.reasoning.title")),
            );
        for level in levels {
            let provider_id = provider.id.clone();
            let provider_type = provider.provider_type.clone();
            let model_for_click = model.clone();
            let label = self.ai_reasoning_level_display(level);
            let is_selected = selected == level;
            menu = menu.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.two))
                    .mx(px(self.tokens.spacing.one))
                    .rounded(px(self.tokens.radii.md))
                    .px(px(self.tokens.spacing.two))
                    .py(px(self.tokens.spacing.one + self.tokens.spacing.one / 2.0))
                    .text_size(px(12.0))
                    .text_color(rgb(self.tokens.ui.text))
                    .bg(if is_selected {
                        rgba((self.tokens.ui.accent << 8) | 0x1a)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(self.tokens.ui.bg_hover)))
                    .child(div().w(px(14.0)).flex_none().when(is_selected, |check| {
                        check.child(Self::render_lucide_icon(
                            LucideIcon::Check,
                            14.0,
                            rgb(self.tokens.ui.accent),
                        ))
                    }))
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            (this.bindings.request)(
                                AiTranscriptRequest::SelectReasoning(
                                    provider_id.clone(),
                                    provider_type.clone(),
                                    model_for_click.clone(),
                                    level,
                                ),
                                None,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        if !capability.known_model {
            menu = menu.child(
                div()
                    .mt(px(self.tokens.spacing.one))
                    .border_t_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x4d))
                    .px(px(self.tokens.spacing.three))
                    .pt(px(self.tokens.spacing.two))
                    .pb(px(self.tokens.spacing.one))
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("ai.reasoning.custom_model_hint")),
            )
        }
        Some(menu.into_any_element())
    }

    fn ai_reasoning_level_display(&self, level: AiReasoningLevel) -> String {
        self.i18n
            .t(&format!("ai.reasoning.level_{}", level.as_str()))
    }
}
