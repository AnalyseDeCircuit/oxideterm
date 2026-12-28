use super::*;

impl CloudSyncPageRenderer {
    pub(super) fn render_cloud_sync_recent_history(&self, cx: &mut App) -> AnyElement {
        let recent = self
            .cloud_sync
            .read(cx)
            .controller
            .store
            .state()
            .sync_history
            .iter()
            .rev()
            .take(3)
            .cloned()
            .collect::<Vec<_>>();
        let view_all = self.render.inline_button(
            "plugin.cloud_sync.overview.view_all_history",
            self.intent_listener(CloudSyncUiIntent::SelectTab {
                tab: CloudSyncTab::History,
            }),
        );
        let body = (!recent.is_empty()).then(|| {
            recent
                .iter()
                .enumerate()
                .fold(div().flex().flex_col(), |list, (index, entry)| {
                    list.child(self.render_cloud_sync_history_entry(entry, index > 0, cx))
                })
                .into_any_element()
        });
        self.page()
            .history_card(true, body, (!recent.is_empty()).then_some(view_all), cx)
    }

    pub(super) fn render_cloud_sync_history_entry(
        &self,
        entry: &CloudSyncHistoryEntry,
        show_top_divider: bool,
        cx: &mut App,
    ) -> AnyElement {
        render_history_entry_row(&self.render, entry, show_top_divider, cx)
    }

    pub(super) fn render_cloud_sync_notes(&self, cx: &mut App) -> AnyElement {
        let theme = self.tokens.ui;
        let sections = self
            .diff
            .local_snapshot
            .as_ref()
            .ok()
            .map(Arc::as_ref)
            .map(|snapshot| {
                snapshot
                    .scope
                    .app_settings_sections
                    .iter()
                    .map(|section| {
                        cloud_sync_app_settings_section_label_key(section)
                            .map(|key| self.i18n.t(key))
                            .unwrap_or_else(|| section.to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .filter(|sections| !sections.trim().is_empty())
            .unwrap_or_else(|| "—".to_string());
        cloud_sync_titled_card(
            &self.tokens,
            self.render_cloud_sync_section_title("plugin.cloud_sync.sections.notes", cx),
            None,
            None,
            self.cloud_sync_plugin_card(self.cloud_sync_has_background())
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .line_height(px(20.0))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n_replace(
                            "plugin.cloud_sync.native_scope_summary",
                            &[("sections", sections)],
                        )),
                ),
        )
    }

    pub(super) fn render_cloud_sync_config_preflight_card(&self, cx: &mut App) -> AnyElement {
        if self.diff.upload_diff_items.is_empty() {
            return div().into_any_element();
        }
        cloud_sync_titled_card(
            &self.tokens,
            self.render_cloud_sync_section_title("plugin.cloud_sync.sections.sync_preflight", cx),
            None,
            None,
            self.cloud_sync_plugin_card(self.cloud_sync_has_background())
                .child(self.render_cloud_sync_section_diff_flat(
                    "cloud-sync-upload-diff",
                    "plugin.cloud_sync.preflight.upload_diff_title",
                    &self.diff.upload_diff_items,
                    cx,
                )),
        )
    }

    pub(super) fn render_cloud_sync_health_card(&self, cx: &mut App) -> AnyElement {
        let (health_items, expanded) = {
            let cloud_sync = self.cloud_sync.read(cx);
            (
                cloud_sync_health_items(&cloud_sync.view.form, cloud_sync.controller.store.state()),
                cloud_sync.view.diagnostics_expanded,
            )
        };
        let fail_count = health_items
            .iter()
            .filter(|item| item.status == CloudSyncHealthStatus::Fail)
            .count();
        let warn_count = health_items
            .iter()
            .filter(|item| item.status == CloudSyncHealthStatus::Warning)
            .count();
        let summary_tone = if fail_count > 0 {
            CloudSyncTone::Error
        } else if warn_count > 0 {
            CloudSyncTone::Warning
        } else {
            CloudSyncTone::Success
        };
        let summary_label = if fail_count > 0 {
            self.i18n.t("plugin.cloud_sync.health.status_fail")
        } else if warn_count > 0 {
            self.i18n.t("plugin.cloud_sync.health.status_warning")
        } else {
            self.i18n.t("plugin.cloud_sync.health.status_pass")
        };

        let theme = self.tokens.ui;
        let toggle = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(
                MouseButton::Left,
                self.intent_listener(CloudSyncUiIntent::ToggleDiagnostics),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(oxideterm_gpui_ui::motion::animated_chevron(
                        &self.tokens,
                        "cloud-sync-diagnostics-chevron",
                        svg()
                            .path("lucide/chevron-right.svg")
                            .size(px(14.0))
                            .text_color(rgb(theme.text_muted)),
                        expanded,
                    ))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .child(self.i18n.t("plugin.cloud_sync.sections.diagnostics")),
                    ),
            )
            .child(self.render_cloud_sync_status_chip(summary_label, summary_tone));

        if !expanded {
            return self
                .cloud_sync_plugin_card(self.cloud_sync_has_background())
                .py(px(10.0))
                .child(toggle)
                .into_any_element();
        }

        let rows = health_items
            .into_iter()
            .map(|item| {
                self.render_cloud_sync_health_row(item.label_key, item.detail_key, item.status, cx)
            })
            .collect::<Vec<_>>();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                self.cloud_sync_plugin_card(self.cloud_sync_has_background())
                    .child(toggle)
                    .child(
                        div()
                            .w_full()
                            .h(px(1.0))
                            .bg(cloud_sync_hairline_color(&self.tokens)),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(16.0))
                            .gap_y(px(0.0))
                            .children(rows),
                    ),
            )
            .child(self.render_cloud_sync_coverage_card(cx))
            .child(self.render_cloud_sync_notes(cx))
            .into_any_element()
    }

    pub(super) fn render_cloud_sync_health_row(
        &self,
        label_key: &'static str,
        detail_key: &'static str,
        status: CloudSyncHealthStatus,
        cx: &mut App,
    ) -> AnyElement {
        let status_key = self.cloud_sync_health_status_key(status);
        let theme = self.tokens.ui;
        div()
            .min_w(px(260.0))
            .flex_1()
            // Health checks are rows inside the outer inspector surface, not
            // independent cards. A divider preserves scanability responsively.
            .border_b_1()
            .border_color(cloud_sync_hairline_color(&self.tokens))
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::NonSelectable,
                                "cloud-sync-health-row",
                                (label_key, "label"),
                                self.i18n.t(label_key),
                                theme.text,
                                cx,
                            )),
                    )
                    .child(self.render_cloud_sync_health_chip(status, self.i18n.t(status_key), cx)),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(theme.text_muted))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::PlainDocument,
                        "cloud-sync-health-row",
                        (label_key, "detail"),
                        self.i18n.t(detail_key),
                        theme.text_muted,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn cloud_sync_health_status_key(
        &self,
        status: CloudSyncHealthStatus,
    ) -> &'static str {
        match status {
            CloudSyncHealthStatus::Pass => "plugin.cloud_sync.health.status_pass",
            CloudSyncHealthStatus::Warning => "plugin.cloud_sync.health.status_warning",
            CloudSyncHealthStatus::Fail => "plugin.cloud_sync.health.status_fail",
        }
    }

    pub(super) fn render_cloud_sync_coverage_card(&self, cx: &mut App) -> AnyElement {
        let coverage_items = {
            let cloud_sync = self.cloud_sync.read(cx);
            cloud_sync_coverage_model(&cloud_sync.controller.store.state().sync_scope)
        };
        let rows = coverage_items
            .into_iter()
            .map(|item| {
                self.render_cloud_sync_status_row(
                    item.label_key,
                    Some(self.cloud_sync_coverage_detail(item.detail)),
                    item.status,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        // The outer inspector surface owns the section chrome; this list only
        // provides hierarchy and spacing for its status rows.
        let coverage_list = rows.into_iter().fold(
            div().w_full().min_w(px(0.0)).flex().flex_col().gap(px(6.0)),
            |list, row| list.child(row),
        );
        cloud_sync_titled_card(
            &self.tokens,
            self.render_cloud_sync_section_title("plugin.cloud_sync.sections.sync_coverage", cx),
            None,
            None,
            self.cloud_sync_plugin_card(self.cloud_sync_has_background())
                .child(coverage_list),
        )
    }

    pub(super) fn render_cloud_sync_status_row(
        &self,
        label_key: &'static str,
        detail: Option<String>,
        status: CloudSyncCoverageStatus,
        cx: &mut App,
    ) -> AnyElement {
        let label = self.i18n.t(label_key);
        let status_key = self.cloud_sync_coverage_status_key(status);
        cloud_sync_status_row(
            &self.tokens,
            self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-status-row",
                (label_key, "label"),
                label,
                self.tokens.ui.text,
                cx,
            ),
            detail.map(|detail| {
                self.render_display_text_with_role(
                    SelectableTextRole::PlainDocument,
                    "cloud-sync-status-row",
                    (label_key, "detail"),
                    detail,
                    self.tokens.ui.text_muted,
                    cx,
                )
            }),
            self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-status-row",
                (label_key, "status"),
                self.i18n.t(status_key),
                self.tokens.ui.accent,
                cx,
            ),
            status != CloudSyncCoverageStatus::Excluded,
        )
    }

    pub(super) fn cloud_sync_coverage_status_key(
        &self,
        status: CloudSyncCoverageStatus,
    ) -> &'static str {
        match status {
            CloudSyncCoverageStatus::Included => "plugin.cloud_sync.coverage.status_included",
            CloudSyncCoverageStatus::Excluded => "plugin.cloud_sync.coverage.status_excluded",
            CloudSyncCoverageStatus::Partial => "plugin.cloud_sync.coverage.status_partial",
        }
    }

    pub(super) fn cloud_sync_coverage_detail(&self, detail: CloudSyncCoverageDetail) -> String {
        match detail {
            CloudSyncCoverageDetail::Static(key) => self.i18n.t(key),
            CloudSyncCoverageDetail::AppSettingsSections(section_ids) => {
                if section_ids.is_empty() {
                    return self
                        .i18n
                        .t("plugin.cloud_sync.coverage.app_settings_disabled_detail");
                }
                let sections = section_ids
                    .into_iter()
                    .map(|section_id| {
                        cloud_sync_app_settings_section_label_key(&section_id)
                            .map(|key| self.i18n.t(key))
                            .unwrap_or(section_id)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                self.i18n_replace(
                    "plugin.cloud_sync.coverage.app_settings_sections_detail",
                    &[("sections", sections)],
                )
            }
            CloudSyncCoverageDetail::PluginSettings(plugin_ids) => match plugin_ids {
                None => self
                    .i18n
                    .t("plugin.cloud_sync.coverage.plugin_settings_all_detail"),
                Some(ids) if ids.is_empty() => self
                    .i18n
                    .t("plugin.cloud_sync.coverage.plugin_settings_disabled_detail"),
                Some(ids) => self.i18n_replace(
                    "plugin.cloud_sync.coverage.plugin_settings_selected_detail",
                    &[("plugins", ids.join(", "))],
                ),
            },
        }
    }
}

impl CloudSyncListRenderProjection {
    pub(super) fn replace(&self, key: &str, replacements: &[(&str, String)]) -> String {
        let mut text = self.i18n.t(key);
        for (name, value) in replacements {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text
    }

    pub(super) fn format_error(&self, error: &str) -> String {
        crate::runtime::format_cloud_sync_error(&self.i18n, error)
    }

    pub(super) fn selectable_text(
        &self,
        role: SelectableTextRole,
        scope: &str,
        key: impl std::hash::Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        let text = text.into();
        let id = selectable_text_id(scope, (key, text.as_str()));
        (self.selectable_text)(role, id, text, color, cx)
    }

    pub(super) fn page(&self) -> CloudPage<'_> {
        CloudPage {
            tokens: self.tokens,
            i18n: &self.i18n,
            has_background: self.has_background,
            mono_font_family: self.mono_font_family.clone(),
            selectable_text: &self.selectable_text,
        }
    }
    pub(super) fn section_title(&self, key: &str, cx: &mut App) -> AnyElement {
        self.page().section_title(key, cx)
    }
    pub(super) fn plugin_card(&self) -> Div {
        self.page().card(self.has_background)
    }

    pub(super) fn inline_button(
        &self,
        label_key: &str,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.inline_button_with_options(
            label_key,
            cloud_sync_inline_button_options(&self.tokens),
            listener,
        )
    }

    pub(super) fn inline_secret_button(
        &self,
        label_key: &str,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.inline_button_with_options(
            label_key,
            cloud_sync_secret_clear_button_options(&self.tokens),
            listener,
        )
    }

    fn inline_button_with_options(
        &self,
        label_key: &str,
        options: oxideterm_gpui_ui::button::ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let actionable = !(options.button.disabled || options.loading);
        let height = options
            .height
            .unwrap_or(self.tokens.metrics.ui_button_sm_height);
        // Keep disabled activation semantics identical to the shared workspace wrapper.
        oxideterm_gpui_ui::button::toolbar_button(
            &self.tokens,
            self.i18n.t(label_key),
            None,
            options,
        )
        .when(self.tokens.is_modern_shell(), |button| {
            button.rounded(px(cloud_sync_button_radius(&self.tokens, height)))
        })
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, listener)
        })
        .when(!actionable, |button| {
            button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
        })
        .into_any_element()
    }
}

fn non_zero_summary_parts(
    i18n: &I18n,
    connections: usize,
    forwards: usize,
    quick_commands: usize,
    serial_profiles: usize,
    ble_profiles: usize,
    telnet_profiles: usize,
    sensitive_credentials: usize,
    plugin_settings_count: usize,
) -> Vec<String> {
    let counts = [
        ("plugin.cloud_sync.preview.connection_count", connections),
        ("plugin.cloud_sync.preview.total_forwards", forwards),
        (
            "plugin.cloud_sync.preview.quick_commands_label",
            quick_commands,
        ),
        (
            "plugin.cloud_sync.preview.serial_profiles_label",
            serial_profiles,
        ),
        ("plugin.cloud_sync.preview.ble_profiles_label", ble_profiles),
        (
            "plugin.cloud_sync.preview.telnet_profiles_label",
            telnet_profiles,
        ),
        (
            "plugin.cloud_sync.preview.plugin_settings_label",
            plugin_settings_count,
        ),
        (
            "plugin.cloud_sync.preview.sensitive_credentials_label",
            sensitive_credentials,
        ),
    ];
    counts
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(label_key, count)| format!("{} {count}", i18n.t(label_key)))
        .collect()
}

fn render_history_entry_row(
    render: &CloudSyncListRenderProjection,
    entry: &CloudSyncHistoryEntry,
    show_top_divider: bool,
    cx: &mut App,
) -> AnyElement {
    let action = cloud_sync_history_action_label_key(&entry.action)
        .map(|key| render.i18n.t(key))
        .unwrap_or_else(|| entry.action.clone());
    let timestamp = cloud_sync_format_timestamp(&entry.timestamp);
    let chips = non_zero_summary_parts(
        &render.i18n,
        entry.summary.connections,
        entry.summary.forwards,
        entry.summary.quick_commands,
        entry.summary.serial_profiles,
        entry.summary.ble_profiles,
        entry.summary.telnet_profiles,
        entry.summary.sensitive_credentials,
        entry.summary.plugin_settings_count,
    )
    .into_iter()
    .enumerate()
    .map(|(chip_idx, label)| {
        render.selectable_text(
            SelectableTextRole::PlainDocument,
            "cloud-sync-history-chip",
            (entry.id.as_str(), chip_idx),
            label,
            render.tokens.ui.text_muted,
            cx,
        )
    })
    .collect::<Vec<_>>();
    let error = entry
        .error
        .as_deref()
        .map(|error| render.format_error(error));
    cloud_sync_history_entry(
        &render.tokens,
        error.is_some(),
        show_top_divider,
        render.selectable_text(
            SelectableTextRole::PlainDocument,
            "cloud-sync-history-action",
            (entry.id.as_str(), entry.action.as_str()),
            action,
            render.tokens.ui.text_heading,
            cx,
        ),
        div()
            .font_family(render.mono_font_family.clone())
            .child(render.selectable_text(
                SelectableTextRole::PlainDocument,
                "cloud-sync-history-timestamp",
                (entry.id.as_str(), entry.timestamp.as_str()),
                timestamp,
                render.tokens.ui.text_muted,
                cx,
            ))
            .into_any_element(),
        chips,
        error.as_ref().map(|error| {
            render.selectable_text(
                SelectableTextRole::PlainDocument,
                "cloud-sync-history-error",
                (entry.id.as_str(), error.as_str()),
                error.clone(),
                render.tokens.ui.error,
                cx,
            )
        }),
    )
}

fn render_rollback_backup_row(
    entity: &CloudSyncWorkspaceEntity,
    index: usize,
    busy: bool,
    show_management: bool,
    render: &CloudSyncListRenderProjection,
    cx: &mut Context<CloudSyncWorkspaceEntity>,
) -> AnyElement {
    let Some(backup) = entity.controller.store.state().rollback_backups.get(index) else {
        return div().into_any_element();
    };
    // The virtual callback only derives strings for this visible row.
    let signature = cloud_sync_rollback_backup_signature(backup);
    let id = backup.id.clone();
    let created_at = backup.created_at.clone();
    let summary = match cloud_sync_rollback_backup_summary_spec(backup) {
        CloudSyncRollbackBackupSummarySpec::Metadata {
            connections,
            forwards,
            quick_commands,
            serial_profiles,
            container_profiles: _,
            ble_profiles,
            telnet_profiles,
            sensitive_credentials,
            plugin_settings_count,
            size,
        } => {
            let mut parts = non_zero_summary_parts(
                &render.i18n,
                connections,
                forwards,
                quick_commands,
                serial_profiles,
                ble_profiles,
                telnet_profiles,
                sensitive_credentials,
                plugin_settings_count,
            );
            parts.push(size);
            parts.join(" · ")
        }
        CloudSyncRollbackBackupSummarySpec::SizeOnly(size) => size,
    };
    let mut actions = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(render.inline_button(
            "plugin.cloud_sync.actions.restore_backup",
            cx.listener(move |_cloud_sync, _event, _window, cx| {
                if !busy {
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::RestoreRollbackBackup { signature },
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        ));
    if show_management {
        actions = actions.child(render.inline_button(
            "plugin.cloud_sync.actions.delete_backup",
            cx.listener(move |_cloud_sync, _event, _window, cx| {
                if !busy {
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::DeleteRollbackBackup { signature },
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        ));
    }
    cloud_sync_rollback_backup_row(
        &render.tokens,
        index > 0,
        div()
            .font_family(render.mono_font_family.clone())
            .child(render.selectable_text(
                SelectableTextRole::PlainDocument,
                "cloud-sync-rollback-backup",
                (id.as_str(), "created-at"),
                created_at,
                render.tokens.ui.text_heading,
                cx,
            ))
            .into_any_element(),
        render.selectable_text(
            SelectableTextRole::PlainDocument,
            "cloud-sync-rollback-backup",
            (id.as_str(), "summary"),
            summary,
            render.tokens.ui.text_muted,
            cx,
        ),
        actions.into_any_element(),
    )
}

fn render_history_row(
    entity: &CloudSyncWorkspaceEntity,
    index: usize,
    render: &CloudSyncListRenderProjection,
    cx: &mut Context<CloudSyncWorkspaceEntity>,
) -> AnyElement {
    let Some(entry) = entity.controller.store.state().sync_history.get(index) else {
        return div().into_any_element();
    };
    render_history_entry_row(render, entry, index > 0, cx)
}

pub(in crate::panel) fn render_rollback_backup_list(
    entity: &mut CloudSyncWorkspaceEntity,
    render: std::rc::Rc<CloudSyncListRenderProjection>,
    busy: bool,
    cx: &mut Context<CloudSyncWorkspaceEntity>,
) -> AnyElement {
    entity.sync_rollback_rows();
    let row_count = entity.controller.store.state().rollback_backups.len();
    let state = entity.view.rollback_backup_list_state.clone();
    let cloud_sync = cx.entity();
    let list_render = std::rc::Rc::clone(&render);
    let clear_action = (row_count != 0).then(|| {
        render.inline_button(
            "plugin.cloud_sync.actions.clear_backups",
            cx.listener(move |_cloud_sync, _event, _window, cx| {
                if !busy {
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::ClearRollbackBackups,
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
    });
    cloud_sync_titled_card(
        &render.tokens,
        render.section_title("plugin.cloud_sync.sections.rollback_backups", cx),
        None,
        clear_action,
        render.plugin_card().child(
            div()
                .h(px(
                    row_count as f32 * CLOUD_SYNC_ROLLBACK_BACKUP_LIST_ESTIMATED_HEIGHT
                ))
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(tauri_virtual_list(
                    state,
                    CloudSyncWorkspaceEntity::rollback_backup_list_spec(),
                    move |index, _window, cx| {
                        cloud_sync.update(cx, |cloud_sync, cx| {
                            render_rollback_backup_row(
                                cloud_sync,
                                index,
                                busy,
                                true,
                                &list_render,
                                cx,
                            )
                        })
                    },
                )),
        ),
    )
}

pub(in crate::panel) fn render_recent_rollback_backups(
    entity: &mut CloudSyncWorkspaceEntity,
    render: std::rc::Rc<CloudSyncListRenderProjection>,
    busy: bool,
    cx: &mut Context<CloudSyncWorkspaceEntity>,
) -> AnyElement {
    entity.sync_rollback_rows();
    let row_count = entity.controller.store.state().rollback_backups.len();
    if row_count == 0 {
        return div().into_any_element();
    }
    let mut list = div().w_full().min_w(px(0.0)).flex().flex_col();
    for index in 0..row_count.min(3) {
        list = list.child(render_rollback_backup_row(
            entity, index, busy, false, &render, cx,
        ));
    }
    cloud_sync_titled_card(
        &render.tokens,
        render.section_title("plugin.cloud_sync.sections.rollback_backups", cx),
        None,
        None,
        render.plugin_card().gap(px(0.0)).child(list),
    )
}

pub(in crate::panel) fn render_history_list(
    entity: &mut CloudSyncWorkspaceEntity,
    render: std::rc::Rc<CloudSyncListRenderProjection>,
    cx: &mut Context<CloudSyncWorkspaceEntity>,
) -> AnyElement {
    entity.sync_history_rows();
    let busy = entity.controller.delivery_rx.is_some();
    let row_count = entity.controller.store.state().sync_history.len();
    let body = (row_count != 0).then(|| {
        let state = entity.view.history_list_state.clone();
        let cloud_sync = cx.entity();
        let list_render = std::rc::Rc::clone(&render);
        div()
            .h(px(
                row_count as f32 * CLOUD_SYNC_HISTORY_LIST_ESTIMATED_HEIGHT
            ))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(tauri_virtual_list(
                state,
                CloudSyncWorkspaceEntity::history_list_spec(),
                move |index, _window, cx| {
                    cloud_sync.update(cx, |cloud_sync, cx| {
                        render_history_row(cloud_sync, index, &list_render, cx)
                    })
                },
            ))
            .into_any_element()
    });
    let clear_action = (row_count != 0).then(|| {
        render.inline_button(
            "plugin.cloud_sync.actions.clear_history",
            cx.listener(move |_cloud_sync, _event, _window, cx| {
                if !busy {
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::ClearHistory,
                    ));
                }
                cx.stop_propagation();
                cx.notify();
            }),
        )
    });
    render.page().history_card(false, body, clear_action, cx)
}
