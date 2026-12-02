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
        let theme = self.tokens.ui;
        let title =
            self.render_cloud_sync_section_title("plugin.cloud_sync.overview.recent_history", cx);
        let view_all = self.render.inline_button(
            "plugin.cloud_sync.overview.view_all_history",
            self.intent_listener(CloudSyncUiIntent::SelectTab {
                tab: CloudSyncTab::History,
            }),
        );
        let body = if recent.is_empty() {
            cloud_sync_history_empty(
                &self.tokens,
                self.render_display_text_with_role(
                    SelectableTextRole::NonSelectable,
                    "cloud-sync-recent-history",
                    "empty",
                    self.i18n.t("plugin.cloud_sync.history_empty"),
                    theme.text_muted,
                    cx,
                ),
            )
        } else {
            recent
                .iter()
                .fold(div().flex().flex_col().gap(px(8.0)), |list, entry| {
                    list.child(self.render_cloud_sync_history_entry(entry, cx))
                })
                .into_any_element()
        };
        cloud_sync_titled_card(
            &self.tokens,
            title,
            None,
            (!recent.is_empty()).then_some(view_all),
            self.cloud_sync_plugin_card(self.cloud_sync_has_background())
                .child(body),
        )
    }

    pub(super) fn render_cloud_sync_history_entry(
        &self,
        entry: &CloudSyncHistoryEntry,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let summary = self.i18n_replace(
            "plugin.cloud_sync.history.summary_line",
            &[
                ("connections", entry.summary.connections.to_string()),
                ("forwards", entry.summary.forwards.to_string()),
                ("quickCommands", entry.summary.quick_commands.to_string()),
                ("serialProfiles", entry.summary.serial_profiles.to_string()),
                ("bleProfiles", entry.summary.ble_profiles.to_string()),
                ("telnetProfiles", entry.summary.telnet_profiles.to_string()),
                (
                    "sensitiveCredentials",
                    entry.summary.sensitive_credentials.to_string(),
                ),
                (
                    "pluginSettingsCount",
                    entry.summary.plugin_settings_count.to_string(),
                ),
            ],
        );
        cloud_sync_history_entry(
            &self.tokens,
            self.render_selectable_text(
                selectable_text_id("cloud-sync-history-action", (&entry.id, &entry.action)),
                self.cloud_sync_history_action_label(&entry.action),
                theme.text,
                cx,
            ),
            self.render_selectable_text(
                selectable_text_id("cloud-sync-history-summary", (&entry.id, &entry.timestamp)),
                format!(
                    "{} · {}",
                    cloud_sync_format_timestamp(&entry.timestamp),
                    summary
                ),
                theme.text_muted,
                cx,
            ),
            entry.error.as_ref().map(|error| {
                self.render_selectable_text(
                    selectable_text_id("cloud-sync-history-error", (&entry.id, error)),
                    self.format_cloud_sync_error(error),
                    theme.error,
                    cx,
                )
            }),
        )
    }

    pub(super) fn cloud_sync_history_action_label(&self, action: &str) -> String {
        cloud_sync_history_action_label_key(action)
            .map(|key| self.i18n.t(key))
            .unwrap_or_else(|| action.to_string())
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
                    .child(div().w_full().h(px(1.0)).bg(rgb(theme.border)))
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
            .border_color(rgba((theme.border << 8) | 0x40))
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

    pub(super) fn section_title(&self, key: &str, cx: &mut App) -> AnyElement {
        cloud_sync_section_title(
            &self.tokens,
            self.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-section-title",
                key,
                self.i18n.t(key),
                self.tokens.ui.text_heading,
                cx,
            ),
        )
    }

    pub(super) fn plugin_card(&self) -> Div {
        semantic_surface(
            &self.tokens,
            SurfaceOptions::new(SurfaceKind::Inspector)
                .padding(SurfacePadding::Spacious)
                .has_background_image(self.has_background),
        )
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
    }

    pub(super) fn inline_button(
        &self,
        label_key: &str,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let options = cloud_sync_inline_button_options(&self.tokens);
        let actionable = !(options.button.disabled || options.loading);
        // Keep disabled activation semantics identical to the shared workspace wrapper.
        oxideterm_gpui_ui::button::toolbar_button(
            &self.tokens,
            self.i18n.t(label_key),
            None,
            options,
        )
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
            // Container profiles postdate the backup summary line's published
            // placeholder set; their count is intentionally not rendered there.
            container_profiles: _,
            ble_profiles,
            telnet_profiles,
            sensitive_credentials,
            plugin_settings_count,
            size,
        } => render.replace(
            "plugin.cloud_sync.backup.summary_line",
            &[
                ("connections", connections.to_string()),
                ("forwards", forwards.to_string()),
                ("quickCommands", quick_commands.to_string()),
                ("serialProfiles", serial_profiles.to_string()),
                ("bleProfiles", ble_profiles.to_string()),
                ("telnetProfiles", telnet_profiles.to_string()),
                ("sensitiveCredentials", sensitive_credentials.to_string()),
                ("pluginSettingsCount", plugin_settings_count.to_string()),
                ("size", size),
            ],
        ),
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
        render.selectable_text(
            SelectableTextRole::PlainDocument,
            "cloud-sync-rollback-backup",
            (id.as_str(), "created-at"),
            created_at,
            render.tokens.ui.text,
            cx,
        ),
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
    // History payloads stay in the Entity store; only this visible row is formatted.
    let action = cloud_sync_history_action_label_key(&entry.action)
        .map(|key| render.i18n.t(key))
        .unwrap_or_else(|| entry.action.clone());
    let timestamp = cloud_sync_format_timestamp(&entry.timestamp);
    let summary = render.replace(
        "plugin.cloud_sync.history.summary_line",
        &[
            ("connections", entry.summary.connections.to_string()),
            ("forwards", entry.summary.forwards.to_string()),
            ("quickCommands", entry.summary.quick_commands.to_string()),
            ("serialProfiles", entry.summary.serial_profiles.to_string()),
            ("bleProfiles", entry.summary.ble_profiles.to_string()),
            ("telnetProfiles", entry.summary.telnet_profiles.to_string()),
            (
                "sensitiveCredentials",
                entry.summary.sensitive_credentials.to_string(),
            ),
            (
                "pluginSettingsCount",
                entry.summary.plugin_settings_count.to_string(),
            ),
        ],
    );
    let error = entry
        .error
        .as_deref()
        .map(|error| render.format_error(error));
    div()
        .pb(px(8.0))
        .child(cloud_sync_history_entry(
            &render.tokens,
            render.selectable_text(
                SelectableTextRole::PlainDocument,
                "cloud-sync-history-action",
                (entry.id.as_str(), entry.action.as_str()),
                action,
                render.tokens.ui.text,
                cx,
            ),
            render.selectable_text(
                SelectableTextRole::PlainDocument,
                "cloud-sync-history-summary",
                (entry.id.as_str(), timestamp.as_str()),
                format!("{timestamp} · {summary}"),
                render.tokens.ui.text_muted,
                cx,
            ),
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
        ))
        .into_any_element()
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
    let mut card = render.plugin_card();
    for index in 0..row_count.min(3) {
        card = card.child(render_rollback_backup_row(
            entity, index, busy, false, &render, cx,
        ));
    }
    cloud_sync_titled_card(
        &render.tokens,
        render.section_title("plugin.cloud_sync.sections.rollback_backups", cx),
        None,
        None,
        card,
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
    let body = if row_count == 0 {
        cloud_sync_history_empty(
            &render.tokens,
            render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-history",
                "empty",
                render.i18n.t("plugin.cloud_sync.history_empty"),
                render.tokens.ui.text_muted,
                cx,
            ),
        )
    } else {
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
    };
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
    cloud_sync_titled_card(
        &render.tokens,
        render.section_title("plugin.cloud_sync.sections.sync_history", cx),
        None,
        clear_action,
        render.plugin_card().child(body),
    )
}
