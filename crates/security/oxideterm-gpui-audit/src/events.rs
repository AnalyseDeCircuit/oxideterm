use oxideterm_gpui_ui::virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list};

use super::*;

impl AuditView {
    pub(super) fn render_audit_content(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.audit.view == AuditPage::Recordings {
            return self.render_audit_recordings(cx);
        }
        if self.audit.view == AuditPage::Sessions {
            return self.render_audit_sessions(cx);
        }
        let theme = self.tokens.ui;
        let health = self
            .audit
            .client
            .as_ref()
            .map(AuditClient::health)
            .unwrap_or_default();
        let error = self.audit.error.or(health.error);
        let body = if self.audit.records.is_empty() {
            if self.audit.loading {
                oxideterm_gpui_ui::loading_state(
                    &self.tokens,
                    Self::render_lucide_icon(LucideIcon::LoaderCircle, 20.0, rgb(theme.accent)),
                    self.i18n.t("event_log.audit.loading"),
                    None,
                )
                .into_any_element()
            } else if error.is_some() {
                oxideterm_gpui_ui::error_state(
                    &self.tokens,
                    Self::render_lucide_icon(LucideIcon::AlertTriangle, 20.0, rgb(theme.error)),
                    self.i18n.t("event_log.audit.unavailable"),
                    None,
                    None,
                )
                .into_any_element()
            } else {
                oxideterm_gpui_ui::empty_state(
                    &self.tokens,
                    Self::render_lucide_icon(LucideIcon::History, 20.0, rgb(theme.accent)),
                    self.i18n.t("event_log.audit.empty"),
                    None,
                    None,
                )
                .into_any_element()
            }
        } else {
            self.render_audit_list(cx)
        };
        let modern = self.tokens.is_modern_shell();
        let seam = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border)
        };
        div()
            .flex_1()
            .min_h(px(0.0))
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(theme.text))
            .child(
                div()
                    .flex_none()
                    .min_h(px(42.0))
                    .px_3()
                    .py(px(6.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(seam)
                    .child(self.render_audit_view_switcher(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.0))
                            .h(px(28.0))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Self::render_lucide_icon(
                                LucideIcon::Search,
                                14.0,
                                rgb(theme.text_muted),
                            ))
                            .child(self.render_audit_search(cx)),
                    )
                    .child(self.render_audit_toggle(cx))
                    .child(self.render_audit_export_button(cx))
                    .child(self.audit_icon_button(
                        LucideIcon::Settings,
                        "event_log.audit.settings",
                        false,
                        |this, _, _, cx| {
                            this.toggle_settings(cx);
                        },
                        cx,
                    ))
                    .child(self.audit_icon_button(
                        LucideIcon::RefreshCw,
                        "event_log.audit.refresh",
                        self.audit.loading,
                        |this, _, _, cx| this.refresh_audit(true, cx),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py(px(6.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(seam)
                    .child(self.render_audit_filter(AuditFilter::Time, cx))
                    .child(self.render_audit_filter(AuditFilter::Category, cx))
                    .child(self.render_audit_filter(AuditFilter::Severity, cx))
                    .child(self.render_audit_filter(AuditFilter::Source, cx))
                    .child(self.render_audit_filter(AuditFilter::Outcome, cx))
                    .child(self.render_audit_filter(AuditFilter::SearchField, cx))
                    .when(self.audit_has_active_filters(), |bar| {
                        bar.child(self.workspace_toolbar_action_button(
                            self.i18n.t("event_log.audit.reset_filters"),
                            Some(Self::render_lucide_icon(
                                LucideIcon::X,
                                12.0,
                                rgb(theme.text_muted),
                            )),
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Sm,
                                    disabled: false,
                                },
                                text_color: Some(rgb(theme.text_muted)),
                                hover_background: Some(if modern {
                                    oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                                } else {
                                    rgb(theme.bg_hover)
                                }),
                                hover_text_color: Some(rgb(theme.text)),
                                ..Default::default()
                            },
                            cx.listener(|this, _, _, cx| {
                                this.audit.query = AuditQuery {
                                    latest_only: true,
                                    limit: 100,
                                    ..Default::default()
                                };
                                this.audit.search.zeroize();
                                this.audit.time_filter = 0;
                                this.refresh_audit(true, cx);
                                cx.stop_propagation();
                            }),
                        ))
                    }),
            )
            .children(self.render_audit_disabled_hint())
            .when(self.audit.settings_open, |view| {
                view.child(
                    div()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .border_b_1()
                        .border_color(seam)
                        .child(self.render_audit_policy_inputs(cx))
                        .child(self.audit_icon_button(
                            LucideIcon::Trash2,
                            "event_log.clear",
                            self.audit.settings_task.is_some(),
                            |this, _, window, cx| this.clear_audit(window, cx),
                            cx,
                        )),
                )
            })
            .when(
                (error.is_some() && !self.audit.records.is_empty()) || health.unrecorded > 0,
                |view| {
                    view.child(
                        div()
                            .flex_none()
                            .px_3()
                            .py_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.error))
                            .child(Self::render_lucide_icon(
                                LucideIcon::AlertTriangle,
                                14.0,
                                rgb(theme.error),
                            ))
                            .child(self.i18n.t("event_log.audit.unavailable")),
                    )
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .child(body),
                    )
                    .when_some(self.audit.selected.as_ref(), |split, record| {
                        split.child(self.render_audit_detail(record, cx))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .min_h(px(36.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(seam)
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(if self.audit.loading {
                        self.i18n.t("event_log.audit.loading")
                    } else {
                        let page = self.audit.cursors.len().to_string();
                        self.i18n.t_count_with(
                            "event_log.audit.page_summary",
                            self.audit.records.len() as u64,
                            &[("page", page.as_str())],
                        )
                    })
                    .child(div().flex_1())
                    .child(self.audit_icon_button(
                        LucideIcon::ChevronLeft,
                        "event_log.audit.newer",
                        self.audit.loading || self.audit.cursors.len() <= 1,
                        |this, _, _, cx| {
                            this.audit.cursors.pop();
                            this.audit.selected = None;
                            this.audit.scroll = UniformListScrollHandle::new();
                            this.refresh_audit(false, cx);
                        },
                        cx,
                    ))
                    .child(self.audit_icon_button(
                        LucideIcon::ChevronRight,
                        "event_log.audit.older",
                        self.audit.loading || self.audit.next_cursor.is_none(),
                        |this, _, _, cx| {
                            this.audit.cursors.push(this.audit.next_cursor);
                            this.audit.selected = None;
                            this.audit.scroll = UniformListScrollHandle::new();
                            this.refresh_audit(false, cx);
                        },
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_audit_list(&self, cx: &Context<Self>) -> AnyElement {
        let records = self.audit.records.clone();
        let owner = cx.entity();
        let selected_id = self.audit.selected.as_ref().map(|r| r.id.clone());
        tauri_virtual_uniform_list(
            "audit-list",
            records.len(),
            self.audit.scroll.clone(),
            TauriVirtualListSpec::new(px(AUDIT_ROW_HEIGHT), 4),
            move |range, _window, app| {
                owner.update(app, |this, cx| {
                    let theme = this.tokens.ui;
                    range
                        .filter_map(|index| {
                            let record = records.get(index)?.clone();
                            let (icon, color) = match record.severity {
                                AuditSeverity::Info => (LucideIcon::Info, theme.text_muted),
                                AuditSeverity::Warning => {
                                    (LucideIcon::AlertTriangle, theme.warning)
                                }
                                AuditSeverity::Error => (LucideIcon::AlertCircle, theme.error),
                            };
                            let selected = selected_id.as_deref() == Some(record.id.as_str());
                            let modern = this.tokens.is_modern_shell();
                            let seam = if modern {
                                oxideterm_gpui_ui::hairline_divider_color(&this.tokens, false)
                            } else {
                                rgb(theme.border)
                            };
                            let row_hover = if modern {
                                oxideterm_gpui_ui::control_soft_hover_color(&this.tokens)
                            } else {
                                rgb(theme.bg_hover)
                            };
                            Some(
                                div()
                                    .id((gpui::ElementId::from("audit-record"), record.id.clone()))
                                    .w_full()
                                    .h(px(AUDIT_ROW_HEIGHT))
                                    .px_3()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(seam)
                                    .cursor_pointer()
                                    .when(selected, |row| row.bg(rgba((theme.accent << 8) | 0x14)))
                                    .hover(move |row| row.bg(row_hover))
                                    .child(div().flex_none().child(Self::render_lucide_icon(
                                        icon,
                                        16.0,
                                        rgb(color),
                                    )))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .truncate()
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(rgb(theme.text_heading))
                                                            .child(oxideterm_gpui_ui::mask_if_privacy_text(
                                                                &audit_text(
                                                                    &this.i18n,
                                                                    &record.details.title,
                                                                ),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_none()
                                                            .font_family(
                                                                this.tokens
                                                                    .metrics
                                                                    .markdown_code_font_family,
                                                            )
                                                            .text_size(px(this
                                                                .tokens
                                                                .metrics
                                                                .ui_text_xs))
                                                            .text_color(rgb(theme.text_muted))
                                                            .child(audit_time(
                                                                record.occurred_at_ms,
                                                            )),
                                                    ),
                                            )
                                            .child({
                                                let operation = record.details.operation.as_ref();
                                                let status_label = operation
                                                    .map(|op| {
                                                        audit_operation_status(&this.i18n, op)
                                                    })
                                                    .unwrap_or_else(|| {
                                                        this.i18n.t("event_log.outcome.unknown")
                                                    });
                                                let status_tone =
                                                    operation.map(audit_operation_tone).unwrap_or(
                                                        oxideterm_gpui_ui::StatusTone::Neutral,
                                                    );
                                                let mut fields = vec![
                                                    operation
                                                        .map(|op| {
                                                            this.i18n.t(&format!(
                                                                "event_log.source.{}",
                                                                op.source.key()
                                                            ))
                                                        })
                                                        .unwrap_or_else(|| {
                                                            record.details.source.to_string()
                                                        }),
                                                    record.details.actor.to_string(),
                                                    record
                                                        .details
                                                        .target
                                                        .as_ref()
                                                        .map(|v| {
                                                            oxideterm_gpui_ui::mask_if_privacy_endpoint(
                                                                v,
                                                            )
                                                        })
                                                        .unwrap_or_else(|| {
                                                            this.i18n
                                                                .t("event_log.audit.unknown_target")
                                                        }),
                                                ];
                                                if let Some(duration) =
                                                    operation.and_then(|op| op.duration_ms)
                                                {
                                                    fields.push(format!("{duration} ms"));
                                                }
                                                div()
                                                    .w_full()
                                                    .min_w(px(0.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(oxideterm_gpui_ui::status_pill(
                                                        &this.tokens,
                                                        status_label,
                                                        oxideterm_gpui_ui::StatusPillOptions::new(
                                                            status_tone,
                                                        )
                                                        .compact(),
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w(px(0.0))
                                                            .truncate()
                                                            .text_size(px(this
                                                                .tokens
                                                                .metrics
                                                                .ui_text_xs))
                                                            .text_color(rgb(theme.text_muted))
                                                            .child(fields.join(" · ")),
                                                    )
                                            }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.audit.selected = Some(record.clone());
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element(),
                            )
                        })
                        .collect()
                })
            },
        )
        .into_any_element()
    }

    fn render_audit_detail(&self, record: &AuditRecord, cx: &Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let session_id = record
            .details
            .operation
            .as_ref()
            .and_then(|op| op.session_id.clone());
        let operation_id = record.details.operation.as_ref().map(|op| op.id.clone());
        let modern = self.tokens.is_modern_shell();
        let seam = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border)
        };
        let detail_action = |icon: LucideIcon,
                             label_key: &'static str,
                             action: Box<
            dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        >|
         -> AnyElement {
            self.workspace_toolbar_action_button(
                self.i18n.t(label_key),
                Some(Self::render_lucide_icon(icon, 13.0, rgb(theme.text_muted))),
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Sm,
                        disabled: false,
                    },
                    padding_x: Some(8.0),
                    font_size: Some(self.tokens.metrics.ui_text_xs),
                    background: modern
                        .then(|| oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)),
                    border: modern.then(|| oxideterm_gpui_ui::control_border_color(&self.tokens)),
                    ..Default::default()
                },
                move |event, window, cx| action(event, window, cx),
            )
            .into_any_element()
        };
        let mut quick_actions = Vec::new();
        if let Some(session) = session_id.clone() {
            quick_actions.push(detail_action(
                LucideIcon::Terminal,
                "event_log.sessions.related",
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.show_audit_session(session.clone(), cx);
                    cx.stop_propagation();
                })),
            ));
        }
        if let Some(session) = session_id {
            quick_actions.push(detail_action(
                LucideIcon::Play,
                "event_log.recordings.title",
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.open_session_recordings(session.clone(), cx);
                    cx.stop_propagation();
                })),
            ));
        }
        if let Some(operation) = operation_id.clone() {
            quick_actions.push(detail_action(
                LucideIcon::History,
                "event_log.audit.operation_history",
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.audit.query = AuditQuery {
                        operation_id: Some(operation.clone()),
                        limit: 100,
                        ..Default::default()
                    };
                    this.audit.search.zeroize();
                    this.refresh_audit(true, cx);
                    cx.stop_propagation();
                })),
            ));
        }
        if let Some(operation) = operation_id {
            quick_actions.push(detail_action(
                LucideIcon::ListTree,
                "event_log.audit.related_operations",
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.audit.query = AuditQuery {
                        latest_only: true,
                        parent_id: Some(operation.clone()),
                        limit: 100,
                        ..Default::default()
                    };
                    this.audit.search.zeroize();
                    this.refresh_audit(true, cx);
                    cx.stop_propagation();
                })),
            ));
        }
        div()
            .flex_none()
            .w(px(360.0))
            .min_w(px(280.0))
            .max_w(gpui::relative(0.45))
            .h_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
            } else {
                rgb(theme.bg_sunken)
            })
            .border_l_1()
            .border_color(seam)
            .child(
                div()
                    .flex_none()
                    .px(px(14.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(seam)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .font_weight(if modern {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(rgb(theme.text_heading))
                                            .child(audit_text(&self.i18n, &record.details.title)),
                                    )
                                    .child(
                                        div()
                                            .font_family(
                                                self.tokens.metrics.markdown_code_font_family,
                                            )
                                            .text_size(px(self.tokens.metrics.ui_text_xs))
                                            .text_color(rgb(theme.text_muted))
                                            .child(audit_time(record.occurred_at_ms)),
                                    ),
                            )
                            .child(self.audit_icon_button(
                                LucideIcon::X,
                                "event_log.close",
                                false,
                                |this, _, _, cx| {
                                    this.audit.selected = None;
                                    cx.notify();
                                },
                                cx,
                            )),
                    )
                    .when(!quick_actions.is_empty(), |header| {
                        header.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .children(quick_actions),
                        )
                    }),
            )
            .child({
                use oxideterm_gpui_ui::scroll::ScrollableElement;
                let mut fields: Vec<(&'static str, String)> = Vec::new();
                if let Some(operation) = record.details.operation.as_ref() {
                    fields.push((
                        "event_log.audit.outcome",
                        self.i18n
                            .t(&format!("event_log.outcome.{}", operation.outcome.key())),
                    ));
                    fields.push((
                        "event_log.audit.evidence",
                        self.i18n
                            .t(&format!("event_log.evidence.{}", operation.evidence.key())),
                    ));
                    fields.push((
                        "event_log.audit.authorization",
                        self.i18n.t(&format!(
                            "event_log.authorization.{}",
                            operation.authorization.key()
                        )),
                    ));
                    if let Some(reference) = operation.authorization_ref.as_ref() {
                        fields.push(("event_log.audit.authorization_ref", reference.to_string()));
                    }
                    if let Some(phase) = operation.phase {
                        let key = match phase {
                            oxideterm_audit::AuditPhase::Observation => "observation",
                            oxideterm_audit::AuditPhase::Start => "start",
                            oxideterm_audit::AuditPhase::Result => "result",
                            oxideterm_audit::AuditPhase::Authorization => "authorization",
                            oxideterm_audit::AuditPhase::Progress => "progress",
                        };
                        fields.push((
                            "event_log.audit.phase",
                            self.i18n.t(&format!("event_log.phase.{key}")),
                        ));
                    }
                    if let Some(code) = operation.exit_code {
                        fields.push(("event_log.audit.exit_code", code.to_string()));
                    }
                    if let Some(duration) = operation.duration_ms {
                        fields.push(("event_log.audit.duration", format!("{duration} ms")));
                    }
                    if let Some(bytes) = operation.bytes {
                        fields.push(("event_log.audit.bytes", bytes.to_string()));
                    }
                    if let Some(session) = operation.session_id.as_ref() {
                        fields.push(("event_log.audit.session", session.to_string()));
                    }
                    if let Some(capture) = operation.capture {
                        fields.push((
                            "event_log.audit.capture",
                            self.i18n.t(&format!("event_log.capture.{}", capture.key())),
                        ));
                    }
                    if let Some(instance) = operation.recovered_by.as_ref() {
                        fields.push(("event_log.audit.recovered_by", instance.to_string()));
                    }
                    if let Some(transport) = operation.transport_id.as_ref() {
                        fields.push(("event_log.audit.transport", transport.to_string()));
                    }
                    if let Some(consumer) = operation.consumer_id.as_ref() {
                        fields.push(("event_log.audit.consumer", consumer.to_string()));
                    }
                    if let Some(protocol) = operation.protocol.as_ref() {
                        fields.push((
                            "event_log.audit.protocol",
                            self.i18n.t(&format!("event_log.protocol.{protocol}")),
                        ));
                    }
                    if let Some(agent) = operation.agent_id.as_ref() {
                        fields.push(("event_log.audit.agent", agent.to_string()));
                    }
                    if let Some(parent) = operation.parent_id.as_ref() {
                        fields.push(("event_log.audit.parent_operation", parent.to_string()));
                    }
                    fields.push(("event_log.audit.operation", operation.id.to_string()));
                }
                fields.push(("event_log.audit.actor", record.details.actor.to_string()));
                fields.push(("event_log.audit.device", record.details.device.to_string()));
                if let Some(account) = record.details.remote_account.as_ref() {
                    fields.push((
                        "event_log.audit.remote_account",
                        if oxideterm_gpui_ui::privacy_mode_enabled() {
                            oxideterm_gpui_ui::MASKED_PLACEHOLDER.to_string()
                        } else {
                            account.to_string()
                        },
                    ));
                }
                fields.push((
                    "event_log.audit.source",
                    record
                        .details
                        .operation
                        .as_ref()
                        .map(|operation| {
                            self.i18n
                                .t(&format!("event_log.source.{}", operation.source.key()))
                        })
                        .unwrap_or_else(|| record.details.source.to_string()),
                ));

                // Arrange structured metadata in 2 columns to halve vertical scrolling while
                // keeping full-width target/detail rows readable.
                let mut grid = div().w_full().flex().flex_col().gap(px(8.0));
                for pair in fields.chunks(2) {
                    let mut row = div().w_full().flex().items_start().gap(px(16.0));
                    for (key, value) in pair {
                        row = row.child(self.audit_detail_cell(key, value));
                    }
                    if pair.len() == 1 {
                        row = row.child(div().flex_1().min_w(px(0.0)));
                    }
                    grid = grid.child(row);
                }

                div()
                    .min_h(px(0.0))
                    .flex_1()
                    .px(px(14.0))
                    .py(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .overflow_y_scrollbar()
                    .id("audit-detail")
                    .stop_scroll_propagation()
                    .child(grid)
                    .when_some(record.details.target.as_ref(), |view, target| {
                        let masked = oxideterm_gpui_ui::mask_if_privacy_endpoint(target);
                        view.child(self.audit_detail_cell("event_log.audit.target", &masked))
                    })
                    .when_some(record.details.detail.as_ref(), |view, detail| {
                        let detail_text = audit_detail(&self.i18n, record, detail);
                        let detail_text = if oxideterm_gpui_ui::privacy_mode_enabled() {
                            oxideterm_gpui_ui::redact_sensitive_text(&detail_text, true, true)
                        } else {
                            detail_text
                        };
                        view.child(
                            div()
                                .w_full()
                                .rounded(px(if modern {
                                    self.tokens.radii.modern_scaled(6.0, 10.0)
                                } else {
                                    self.tokens.radii.md
                                }))
                                .border_1()
                                .border_color(if modern {
                                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                                } else {
                                    rgb(theme.border)
                                })
                                .bg(rgb(theme.bg_card))
                                .px(px(10.0))
                                .py(px(8.0))
                                .font_family(self.tokens.metrics.markdown_code_font_family)
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.text))
                                .child(detail_text),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("event_log.audit.identity_note")),
                    )
            })
            .into_any_element()
    }

    fn audit_detail_cell(&self, key: &str, value: &str) -> gpui::Div {
        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(key)),
            )
            .child(
                div()
                    .min_w(px(0.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(value.to_string()),
            )
    }
}

fn audit_operation_status(i18n: &I18n, operation: &oxideterm_audit::OperationDetails) -> String {
    if operation.phase == Some(oxideterm_audit::AuditPhase::Authorization) {
        i18n.t(&format!(
            "event_log.authorization.{}",
            operation.authorization.key()
        ))
    } else {
        i18n.t(&format!("event_log.outcome.{}", operation.outcome.key()))
    }
}

fn audit_operation_tone(
    operation: &oxideterm_audit::OperationDetails,
) -> oxideterm_gpui_ui::StatusTone {
    use oxideterm_audit::{AuditAuthorization, AuditOutcome, AuditPhase};
    use oxideterm_gpui_ui::StatusTone;
    if operation.phase == Some(AuditPhase::Authorization) {
        return match operation.authorization {
            AuditAuthorization::Approved => StatusTone::Success,
            AuditAuthorization::Denied => StatusTone::Error,
            AuditAuthorization::Pending
            | AuditAuthorization::Cancelled
            | AuditAuthorization::TimedOut => StatusTone::Warning,
            AuditAuthorization::NotRequired | AuditAuthorization::Unknown => StatusTone::Neutral,
        };
    }
    match operation.outcome {
        AuditOutcome::Succeeded => StatusTone::Success,
        AuditOutcome::Failed | AuditOutcome::Denied | AuditOutcome::Interrupted => {
            StatusTone::Error
        }
        AuditOutcome::Partial
        | AuditOutcome::CancelRequested
        | AuditOutcome::Cancelled
        | AuditOutcome::Started
        | AuditOutcome::Sent => StatusTone::Warning,
        AuditOutcome::Unknown | AuditOutcome::Unchanged => StatusTone::Neutral,
    }
}

fn audit_detail(i18n: &I18n, record: &AuditRecord, detail: &str) -> String {
    if matches!(
        detail,
        "ssh_connection"
            | "connection_bundle"
            | "privilege_credential"
            | "remote_desktop_credential"
            | "global_proxy_credential"
    ) {
        return i18n.t(&format!("event_log.objects.{detail}"));
    }
    if record.details.source.as_str() == "reconnect_orchestrator"
        && !detail.starts_with("event_log.")
    {
        let key = format!("event_log.reconnect_phase.{detail}");
        let translated = i18n.t(&key);
        if translated != key {
            return translated;
        }
    }
    audit_text(i18n, detail)
}
