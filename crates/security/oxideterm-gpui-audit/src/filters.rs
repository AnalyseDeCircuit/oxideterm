use gpui::{AnchoredPositionMode, Corner, anchored, deferred};
use oxideterm_gpui_ui::{
    button::ToolbarButtonIconPosition,
    modal::popover_backdrop,
    select::{
        select_anchor_probe, select_option_action, select_option_highlighted, select_overlay_popup,
    },
};

use super::*;

impl AuditView {
    pub fn dismiss_filter(&mut self, cx: &mut Context<Self>) -> bool {
        if self.audit.open_filter.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn audit_filter_options(&self, filter: AuditFilter) -> Vec<(String, bool)> {
        match filter {
            AuditFilter::SearchField => [
                "event_log.audit.content",
                "event_log.audit.protocol",
                "event_log.audit.connection",
                "event_log.audit.remote_account",
                "event_log.audit.actor",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, key)| (self.i18n.t(key), self.audit.search_field == index))
            .collect(),
            AuditFilter::Source => std::iter::once(None)
                .chain(AuditSource::ALL.into_iter().map(Some))
                .map(|value| {
                    (
                        value
                            .map(|v| self.i18n.t(&format!("event_log.source.{}", v.key())))
                            .unwrap_or_else(|| self.i18n.t("event_log.all")),
                        self.audit.query.source == value,
                    )
                })
                .collect(),
            AuditFilter::Outcome => std::iter::once(None)
                .chain(AuditOutcome::ALL.into_iter().map(Some))
                .map(|value| {
                    (
                        value
                            .map(|v| self.i18n.t(&format!("event_log.outcome.{}", v.key())))
                            .unwrap_or_else(|| self.i18n.t("event_log.all")),
                        self.audit.query.outcome == value,
                    )
                })
                .collect(),
            AuditFilter::Time => [
                "event_log.all",
                "event_log.audit.today",
                "event_log.audit.week",
                "event_log.audit.month",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, key)| (self.i18n.t(key), self.audit.time_filter == index))
            .collect(),
            AuditFilter::Category => AUDIT_CATEGORIES
                .into_iter()
                .map(|value| {
                    (
                        value
                            .map(|v| self.i18n.t(&format!("event_log.category.{}", v.key())))
                            .unwrap_or_else(|| self.i18n.t("event_log.all")),
                        self.audit.query.category == value,
                    )
                })
                .collect(),
            AuditFilter::Severity => AUDIT_SEVERITIES
                .into_iter()
                .map(|value| {
                    (
                        value
                            .map(|v| self.i18n.t(&format!("event_log.severity.{}", v.key())))
                            .unwrap_or_else(|| self.i18n.t("event_log.all")),
                        self.audit.query.severity == value,
                    )
                })
                .collect(),
            AuditFilter::Export => [
                "event_log.audit.export_json",
                "event_log.audit.export_csv",
                "event_log.audit.export_details",
            ]
            .into_iter()
            .map(|key| (self.i18n.t(key), false))
            .collect(),
        }
    }

    fn apply_audit_filter(
        &mut self,
        filter: AuditFilter,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match filter {
            AuditFilter::Export => {
                self.audit.open_filter = None;
                match index {
                    0 => self.export_audit(
                        oxideterm_audit::AuditExportFormat::Json,
                        false,
                        window,
                        cx,
                    ),
                    1 => self.export_audit(
                        oxideterm_audit::AuditExportFormat::Csv,
                        false,
                        window,
                        cx,
                    ),
                    2 => self.export_audit(
                        oxideterm_audit::AuditExportFormat::Json,
                        true,
                        window,
                        cx,
                    ),
                    _ => {}
                }
                cx.notify();
                return;
            }
            AuditFilter::SearchField => {
                self.audit.search_field = index;
                self.audit.search = Zeroizing::new(match index {
                    1 => self.audit.query.protocol.clone().unwrap_or_default(),
                    2 => self
                        .audit
                        .query
                        .connection_id
                        .as_deref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    3 => self
                        .audit
                        .query
                        .remote_account
                        .as_deref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    4 => self
                        .audit
                        .query
                        .local_account
                        .as_deref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    _ => self
                        .audit
                        .query
                        .search
                        .as_deref()
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                });
                self.audit.open_filter = None;
                cx.notify();
                return;
            }
            AuditFilter::Source => {
                self.audit.query.source = index.checked_sub(1).map(|i| AuditSource::ALL[i])
            }
            AuditFilter::Outcome => {
                self.audit.query.outcome = index.checked_sub(1).map(|i| AuditOutcome::ALL[i])
            }
            AuditFilter::Time => {
                self.audit.time_filter = index;
                self.audit.query.after_ms = match index {
                    1 => Some(chrono::Utc::now().timestamp_millis() - 86_400_000),
                    2 => Some(chrono::Utc::now().timestamp_millis() - 7 * 86_400_000),
                    3 => Some(chrono::Utc::now().timestamp_millis() - 30 * 86_400_000),
                    _ => None,
                };
            }
            AuditFilter::Category => self.audit.query.category = AUDIT_CATEGORIES[index],
            AuditFilter::Severity => self.audit.query.severity = AUDIT_SEVERITIES[index],
        }
        self.audit.open_filter = None;
        self.refresh_audit(true, cx);
    }

    pub(super) fn handle_audit_filter_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(filter) = self.audit.open_filter else {
            return false;
        };
        let count = self.audit_filter_options(filter).len();
        match key {
            "escape" => self.audit.open_filter = None,
            "down" | "arrowdown" => {
                self.audit.highlighted_filter = (self.audit.highlighted_filter + 1) % count
            }
            "up" | "arrowup" => {
                self.audit.highlighted_filter = (self.audit.highlighted_filter + count - 1) % count
            }
            "enter" | "space" => {
                self.apply_audit_filter(filter, self.audit.highlighted_filter, window, cx)
            }
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn render_audit_export_button(&self, cx: &Context<Self>) -> AnyElement {
        let open = self.audit.open_filter == Some(AuditFilter::Export);
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        let disabled = self.audit.loading || self.audit.client.is_none();
        let trigger = self
            .workspace_toolbar_action_button(
                self.i18n.t("export.export"),
                Some(Self::render_lucide_icon(
                    LucideIcon::Download,
                    14.0,
                    rgb(if open { theme.accent } else { theme.text_muted }),
                )),
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Sm,
                        disabled,
                    },
                    background: if open {
                        Some(rgba((theme.accent << 8) | 0x1A))
                    } else if modern {
                        Some(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                    } else {
                        None
                    },
                    border: if open {
                        Some(rgba((theme.accent << 8) | 0x52))
                    } else if modern {
                        Some(oxideterm_gpui_ui::control_border_color(&self.tokens))
                    } else {
                        None
                    },
                    text_color: Some(rgb(if open { theme.accent } else { theme.text })),
                    hover_background: Some(if modern {
                        oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                    } else {
                        rgb(theme.bg_hover)
                    }),
                    ..Default::default()
                },
                cx.listener(move |this, _, window, cx| {
                    let next = this.audit.open_filter != Some(AuditFilter::Export);
                    this.blur_input(cx);
                    this.dispatch(AuditWindowRequest::PrepareFilter, cx);
                    this.audit.open_filter = next.then_some(AuditFilter::Export);
                    this.audit.highlighted_filter = 0;
                    window.focus(&this.inputs.focus, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronDown,
                13.0,
                rgb(if open { theme.accent } else { theme.text_muted }),
            ));
        let owner = cx.weak_entity();
        let anchors = self.select_anchors.clone();
        select_anchor_probe(
            AuditFilter::Export.anchor(),
            trigger,
            move |anchor, window, cx| {
                if anchors.borrow_mut().insert(anchor.id, anchor) != Some(anchor) {
                    window.defer(cx, move |_, cx| {
                        let _ = owner.update(cx, |view, cx| {
                            if view.audit.open_filter == Some(AuditFilter::Export) {
                                cx.notify();
                            }
                        });
                    });
                }
            },
        )
        .into_any_element()
    }

    pub(super) fn render_audit_filter(
        &self,
        filter: AuditFilter,
        cx: &Context<Self>,
    ) -> AnyElement {
        let options = self.audit_filter_options(filter);
        let selected = options
            .iter()
            .position(|(_, selected)| *selected)
            .unwrap_or(0);
        let label_key = match filter {
            AuditFilter::Category => "event_log.audit.category",
            AuditFilter::Severity => "event_log.audit.severity",
            AuditFilter::Source => "event_log.audit.source",
            AuditFilter::Outcome => "event_log.audit.outcome",
            AuditFilter::Time => "event_log.audit.time",
            AuditFilter::SearchField => "event_log.audit.search_field",
            AuditFilter::Export => "export.export",
        };
        let active = selected != 0;
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        let trigger = self.workspace_toolbar_action_button(
            format!("{} · {}", self.i18n.t(label_key), options[selected].0),
            Some(Self::render_lucide_icon(
                LucideIcon::ChevronDown,
                14.0,
                rgb(if active {
                    theme.accent
                } else {
                    theme.text_muted
                }),
            )),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: if active || modern {
                        ButtonVariant::Outline
                    } else {
                        ButtonVariant::Ghost
                    },
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Sm,
                    disabled: false,
                },
                icon_position: ToolbarButtonIconPosition::Trailing,
                background: if active {
                    Some(rgba((theme.accent << 8) | 0x1A))
                } else if modern {
                    Some(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                } else {
                    None
                },
                border: if active {
                    Some(rgba((theme.accent << 8) | 0x52))
                } else if modern {
                    Some(oxideterm_gpui_ui::control_border_color(&self.tokens))
                } else {
                    None
                },
                text_color: Some(rgb(if active { theme.accent } else { theme.text })),
                hover_background: Some(if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                } else {
                    rgb(theme.bg_hover)
                }),
                ..Default::default()
            },
            cx.listener(move |this, _, window, cx| {
                let open = this.audit.open_filter != Some(filter);
                this.blur_input(cx);
                this.dispatch(AuditWindowRequest::PrepareFilter, cx);
                this.audit.open_filter = open.then_some(filter);
                this.audit.highlighted_filter = selected;
                window.focus(&this.inputs.focus, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        );
        let owner = cx.weak_entity();
        let anchors = self.select_anchors.clone();
        select_anchor_probe(filter.anchor(), trigger, move |anchor, window, cx| {
            if anchors.borrow_mut().insert(anchor.id, anchor) != Some(anchor) {
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        if view.audit.open_filter == Some(filter) {
                            cx.notify();
                        }
                    });
                });
            }
        })
        .into_any_element()
    }

    // Mount outside the scrolling inspector so the popup is not clipped by its list.
    pub(super) fn render_audit_filter_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let filter = self.audit.open_filter?;
        let anchor = self
            .select_anchors
            .borrow()
            .get(&filter.anchor())
            .copied()?;
        let popup_width = if filter == AuditFilter::Export {
            220.0
        } else {
            200.0
        };
        let mut popup = select_overlay_popup(&self.tokens, popup_width);
        for (index, (label, selected)) in self.audit_filter_options(filter).into_iter().enumerate()
        {
            popup = popup.child(select_option_action(
                select_option_highlighted(
                    &self.tokens,
                    label,
                    selected,
                    index == self.audit.highlighted_filter,
                ),
                false,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.apply_audit_filter(filter, index, window, cx);
                    cx.stop_propagation();
                }),
            ));
        }
        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.audit.open_filter = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.audit.open_filter = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    deferred(
                        anchored()
                            .anchor(Corner::TopLeft)
                            .position(anchor.bounds.bottom_left())
                            .offset(gpui::point(px(0.0), px(4.0)))
                            .position_mode(AnchoredPositionMode::Window)
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &self.tokens,
                                "audit-filter-popup",
                                div().child(popup),
                                -4.0,
                                gpui::point(0.5, 0.0),
                            )),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }
}
