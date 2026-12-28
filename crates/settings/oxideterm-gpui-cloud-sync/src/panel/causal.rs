use super::*;
use oxideterm_cloud_sync::sync_v3::HostToolField;

impl CloudSyncPageRenderer {
    pub(super) fn render_causal_preview(
        &self,
        summary: &oxideterm_cloud_sync::operation::SyncPlanSummary,
        previews: &[oxideterm_cloud_sync::operation::SyncConflictPreview],
        choices: &std::collections::BTreeMap<usize, usize>,
        changing_password: bool,
        busy: bool,
        cx: &mut App,
    ) -> AnyElement {
        let mut body = Vec::new();
        if !changing_password {
            let direction_specs = [
                (SyncDirection::Download, "plugin.cloud_sync.causal.download"),
                (SyncDirection::Merge, "plugin.cloud_sync.causal.merge"),
                (SyncDirection::Upload, "plugin.cloud_sync.causal.upload"),
            ];
            let labels = direction_specs
                .iter()
                .map(|(_, key)| self.i18n.t(key))
                .collect::<Vec<_>>();
            let active_index = direction_specs
                .iter()
                .position(|(direction, _)| *direction == summary.direction)
                .unwrap_or(1);
            let bar_width = oxideterm_gpui_ui::estimate_segmented_control_width(
                &self.tokens,
                360.0,
                560.0,
                false,
                labels.iter().map(|label| (label.as_str(), None)),
            );
            let items = direction_specs
                .into_iter()
                .zip(labels)
                .map(|((direction, _), label)| {
                    let active = summary.direction == direction;
                    let disabled =
                        busy || (direction != SyncDirection::Upload && !summary.has_remote);
                    let item =
                        oxideterm_gpui_ui::segmented_control_item(&self.tokens, label, active)
                            .when(disabled, |el| {
                                el.opacity(0.45).cursor(CursorStyle::OperationNotAllowed)
                            })
                            .when(!disabled, |el| {
                                el.on_mouse_down(
                                    MouseButton::Left,
                                    self.intent_listener(CloudSyncUiIntent::ChooseDirection(
                                        direction,
                                    )),
                                )
                            });
                    item.into_any_element()
                })
                .collect::<Vec<_>>();
            body.push(
                div()
                    .flex()
                    .items_center()
                    .child(oxideterm_gpui_ui::segmented_control(
                        &self.tokens,
                        "cloud-sync-causal-direction",
                        oxideterm_gpui_ui::SegmentedControlOptions::new(
                            active_index,
                            active_index,
                            3,
                        )
                        .has_background_image(self.has_background)
                        .compact(bar_width),
                        items,
                    ))
                    .into_any_element(),
            );
        }
        let hint_key = match summary.direction {
            SyncDirection::Download => "plugin.cloud_sync.causal.download_hint",
            SyncDirection::Merge => "plugin.cloud_sync.causal.merge_hint",
            SyncDirection::Upload => "plugin.cloud_sync.causal.upload_hint",
        };
        body.push(
            div()
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t(if changing_password {
                    "plugin.cloud_sync.causal.change_password_description"
                } else {
                    hint_key
                }))
                .into_any_element(),
        );
        let theme = self.tokens.ui;
        if summary.conflicts.len() >= 2 {
            body.push(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.render_cloud_sync_action_button(
                        "plugin.cloud_sync.causal.keep_all_current",
                        ButtonVariant::Outline,
                        busy,
                        self.intent_listener(CloudSyncUiIntent::ChooseAllCausal {
                            prefer_current: true,
                        }),
                    ))
                    .child(self.render_cloud_sync_action_button(
                        "plugin.cloud_sync.causal.use_all_remote",
                        ButtonVariant::Outline,
                        busy,
                        self.intent_listener(CloudSyncUiIntent::ChooseAllCausal {
                            prefer_current: false,
                        }),
                    ))
                    .into_any_element(),
            );
        }
        for (index, conflict) in summary.conflicts.iter().enumerate() {
            let preview = previews.get(index);
            let preference = conflict.field.host_tool_field().ok().flatten();
            let resource_name = preview
                .and_then(|preview| preview.name.clone())
                .or_else(|| preference.map(|_| conflict.field.resource.id.clone()))
                .unwrap_or_else(|| self.i18n.t("plugin.cloud_sync.causal.configuration"));
            let field_label = if let Some(field) = preference {
                let (tool, label) = match field {
                    HostToolField::Enabled(tool) => {
                        (tool, "sidebar.host_tools_polling.enabled_field")
                    }
                    HostToolField::IntervalSecs(tool) => {
                        (tool, "sidebar.host_tools_polling.interval_field")
                    }
                };
                format!(
                    "{} · {}",
                    self.i18n.t(tool.panel_label_key()),
                    self.i18n.t(label)
                )
            } else if conflict.field.is_presence() {
                self.i18n.t("plugin.cloud_sync.causal.field_presence")
            } else {
                conflict.field.group.clone()
            };
            let title = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_heading))
                        .child(resource_name),
                )
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("· {field_label}")),
                )
                .into_any_element();
            let mut candidates_row = div().flex().flex_wrap().gap(px(8.0));
            for (candidate, _) in conflict.candidates.iter().enumerate() {
                let selected = choices.get(&index) == Some(&candidate);
                let is_current = preview.is_some_and(|preview| preview.current == Some(candidate));
                let mut label = format!(
                    "{} {}",
                    self.i18n.t("plugin.cloud_sync.causal.candidate"),
                    candidate + 1,
                );
                if is_current {
                    label = format!(
                        "{label} · {}",
                        self.i18n.t("plugin.cloud_sync.causal.current")
                    );
                }
                let value = preview
                    .and_then(|preview| preview.candidates.get(candidate))
                    .and_then(|value| value.as_ref())
                    .map(|value| {
                        if preference.is_some() {
                            match value.as_str() {
                                "" => self.i18n.t("sidebar.host_tools_polling.inherit"),
                                "true" => self.i18n.t("common.enabled"),
                                "false" => self.i18n.t("common.disabled"),
                                "0" => self.i18n.t("sidebar.host_tools_polling.manual"),
                                seconds => self.i18n_replace(
                                    "sidebar.host_tools_polling.interval",
                                    &[("seconds", seconds.to_owned())],
                                ),
                            }
                        } else if conflict.field.is_presence() {
                            self.i18n.t(if value.as_str() == "true" {
                                "plugin.cloud_sync.causal.keep"
                            } else {
                                "common.delete"
                            })
                        } else {
                            value.to_string()
                        }
                    })
                    .unwrap_or_else(|| self.i18n.t("plugin.cloud_sync.causal.protected"));
                let choose_listener = self.intent_listener(CloudSyncUiIntent::ChooseCausal {
                    conflict: index,
                    candidate,
                });
                let card_radius = cloud_sync_nested_radius(&self.tokens);
                let card_border = if selected {
                    rgb(theme.accent)
                } else {
                    cloud_sync_nested_border(&self.tokens)
                };
                let card_bg = if selected {
                    rgba((theme.accent << 8) | CLOUD_SYNC_ACCENT_TINT_ALPHA)
                } else {
                    cloud_sync_nested_fill(&self.tokens)
                };
                candidates_row = candidates_row.child(
                    div()
                        .min_w(px(220.0))
                        .flex_1()
                        .rounded(px(card_radius))
                        .border_1()
                        .border_color(card_border)
                        .bg(card_bg)
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .when(!busy, |card| {
                            card.cursor(CursorStyle::PointingHand)
                                .on_mouse_down(MouseButton::Left, choose_listener)
                        })
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(if selected {
                                            theme.accent
                                        } else {
                                            theme.text_heading
                                        }))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .size(px(16.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(if selected {
                                            rgb(theme.accent)
                                        } else {
                                            cloud_sync_nested_border(&self.tokens)
                                        })
                                        .when(selected, |dot| dot.bg(rgb(theme.accent)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(selected, |dot| {
                                            dot.child(
                                                svg()
                                                    .path(
                                                        oxideterm_gpui_ui::icons::LucideIcon::Check
                                                            .path(),
                                                    )
                                                    .size(px(10.0))
                                                    .text_color(rgb(theme.accent_text)),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .max_w(px(360.0))
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .line_height(px(18.0))
                                .text_color(rgb(theme.text))
                                .child(value),
                        ),
                );
            }
            body.push(cloud_sync_list_item(
                &self.tokens,
                title,
                Some(candidates_row.into_any_element()),
                false,
                None,
            ));
        }
        let unresolved_count = summary
            .conflicts
            .iter()
            .enumerate()
            .filter(|(index, _)| !choices.contains_key(index))
            .count();
        let apply_disabled =
            busy || (summary.direction == SyncDirection::Download && unresolved_count > 0);
        let actions = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(div().when(
                summary.direction == SyncDirection::Download && unresolved_count > 0,
                |slot| {
                    slot.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.warning))
                            .child(self.i18n.t_count(
                                "plugin.cloud_sync.causal.unresolved_remaining",
                                unresolved_count as u64,
                            )),
                    )
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.render_cloud_sync_action_button(
                        "plugin.cloud_sync.actions.cancel_preview",
                        ButtonVariant::Outline,
                        busy,
                        self.intent_listener(CloudSyncUiIntent::CancelCausal),
                    ))
                    .child(self.render_cloud_sync_action_button(
                        match summary.direction {
                            SyncDirection::Download => "plugin.cloud_sync.causal.apply_download",
                            SyncDirection::Merge => "plugin.cloud_sync.causal.apply",
                            SyncDirection::Upload => "plugin.cloud_sync.causal.apply_upload",
                        },
                        ButtonVariant::Default,
                        apply_disabled,
                        self.intent_listener(CloudSyncUiIntent::ApplyCausal),
                    )),
            )
            .into_any_element();
        cloud_sync_preview_card(
            &self.tokens,
            self.has_background,
            div()
                .child(self.i18n.t("plugin.cloud_sync.causal.preview"))
                .into_any_element(),
            [self.render_cloud_sync_fact(
                "plugin.cloud_sync.causal.changes",
                summary.changed_fields.to_string(),
                cx,
            )],
            if !summary.has_remote {
                Some(self.i18n.t("plugin.cloud_sync.causal.remote_empty"))
            } else if summary.first_sync && !changing_password {
                Some(self.i18n.t("plugin.cloud_sync.causal.first_hint"))
            } else if summary.upgrading {
                Some(self.i18n.t("plugin.cloud_sync.causal.upgrade"))
            } else if !summary.conflicts.is_empty() {
                Some(self.i18n.t("plugin.cloud_sync.causal.conflict_hint"))
            } else {
                None
            },
            body,
            actions,
        )
    }
}
