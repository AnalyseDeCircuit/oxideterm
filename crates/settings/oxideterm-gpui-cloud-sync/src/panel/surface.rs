use super::*;

use oxideterm_gpui_settings_view::cloud_sync;

impl CloudSyncPageRenderer {
    pub fn render_panel(
        self,
        anchor: Option<OverlayAnchor>,
        dismiss_overlays: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        self.cloud_sync.update(cx, |sync, _| {
            if anchor.is_none() && sync.view.open_select.is_some() {
                sync.view.open_select = None;
            }
            sync.sync_section_rows();
        });
        let state = self.cloud_sync.read(cx).view.section_list_state.clone();
        let entity = self.cloud_sync.clone();
        let overlay = self.render_cloud_sync_select_overlay(anchor, dismiss_overlays, cx);
        let tokens = self.tokens;
        cloud_sync::render_panel(
            &tokens,
            self.has_background,
            state,
            CloudSyncWorkspaceEntity::section_list_spec(),
            overlay,
            move |_, _, cx| {
                entity.update(cx, |sync, cx| sync.close_select_for_scroll(cx));
            },
            move |index, cx| {
                let (section, count) = self.cloud_sync.read(cx).section_at(index)?;
                Some((section, count, self.render_section(section, cx)))
            },
        )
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

    pub(super) fn intent_listener(
        &self,
        intent: CloudSyncUiIntent,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let cloud_sync = self.cloud_sync.clone();
        move |_event, _window, cx| {
            cloud_sync.update(cx, |_cloud_sync, cx| {
                cx.emit(CloudSyncWorkspaceEvent::UiIntent(intent.clone()));
                cx.stop_propagation();
            });
        }
    }

    pub(super) fn render_display_text_with_role(
        &self,
        role: SelectableTextRole,
        scope: &str,
        key: impl std::hash::Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.render
            .selectable_text(role, scope, key, text, color, cx)
    }

    pub(super) fn render_selectable_text_scoped(
        &self,
        scope: &str,
        key: impl std::hash::Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.render_display_text_with_role(
            SelectableTextRole::PlainDocument,
            scope,
            key,
            text,
            color,
            cx,
        )
    }

    pub(super) fn render_selectable_text(
        &self,
        id: u64,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.render_display_text_with_role(
            SelectableTextRole::PlainDocument,
            "cloud-sync-text",
            id,
            text,
            color,
            cx,
        )
    }

    pub(super) fn render_lucide_icon(icon: &'static str, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon)
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub(super) fn cloud_sync_has_background(&self) -> bool {
        self.has_background
    }

    pub(super) fn i18n_replace(&self, key: &str, replacements: &[(&str, String)]) -> String {
        self.render.replace(key, replacements)
    }

    pub(super) fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: oxideterm_gpui_ui::button::ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let actionable = !(options.button.disabled || options.loading);
        let button_height = options
            .height
            .unwrap_or(self.tokens.metrics.ui_button_sm_height);
        oxideterm_gpui_ui::button::toolbar_button(&self.tokens, label, icon, options)
            .when(self.tokens.is_modern_shell(), |button| {
                button.rounded(px(cloud_sync_button_radius(&self.tokens, button_height)))
            })
            .when(actionable, |button| {
                button.on_mouse_down(MouseButton::Left, listener)
            })
            .when(!actionable, |button| {
                button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                    cx.stop_propagation();
                })
            })
    }

    fn render_section(&self, section: CloudSyncSection, cx: &mut App) -> AnyElement {
        let (busy, active_tab, backend_type) = {
            let cloud_sync = self.cloud_sync.read(cx);
            (
                cloud_sync.operation_in_flight(),
                cloud_sync.view.active_tab,
                cloud_sync.view.form.backend_type.clone(),
            )
        };
        match section {
            CloudSyncSection::Header => self.render_cloud_sync_header(cx),
            CloudSyncSection::Guide if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_guide(&backend_type, cx)
            }
            CloudSyncSection::Status if active_tab == CloudSyncTab::Overview => {
                self.render_cloud_sync_overview_card(busy, cx)
            }
            CloudSyncSection::Preview => self.render_pending_preview(busy, cx),
            CloudSyncSection::RecentHistory if active_tab == CloudSyncTab::Overview => {
                self.render_cloud_sync_recent_history(cx)
            }
            CloudSyncSection::Rollback => {
                let render = std::rc::Rc::clone(&self.render);
                self.cloud_sync
                    .update(cx, |cloud_sync, cx| match active_tab {
                        CloudSyncTab::Overview => super::history::render_recent_rollback_backups(
                            cloud_sync, render, busy, cx,
                        ),
                        CloudSyncTab::History => super::history::render_rollback_backup_list(
                            cloud_sync, render, busy, cx,
                        ),
                        CloudSyncTab::Configure => div().into_any_element(),
                    })
            }
            CloudSyncSection::History if active_tab == CloudSyncTab::History => {
                let render = std::rc::Rc::clone(&self.render);
                self.cloud_sync.update(cx, |cloud_sync, cx| {
                    super::history::render_history_list(cloud_sync, render, cx)
                })
            }
            CloudSyncSection::ConfigConnection if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_config_connection_card(cx)
            }
            CloudSyncSection::ConfigScope if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_scope_card(cx)
            }
            CloudSyncSection::ConfigCoverage if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_coverage_card(cx)
            }
            CloudSyncSection::ConfigPreflight if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_config_preflight_card(cx)
            }
            CloudSyncSection::ConfigHealth if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_health_card(cx)
            }
            CloudSyncSection::ConfigNotes if active_tab == CloudSyncTab::Configure => {
                self.render_cloud_sync_notes(cx)
            }
            CloudSyncSection::Actions
            | CloudSyncSection::Guide
            | CloudSyncSection::Status
            | CloudSyncSection::RecentHistory
            | CloudSyncSection::History
            | CloudSyncSection::ConfigConnection
            | CloudSyncSection::ConfigScope
            | CloudSyncSection::ConfigCoverage
            | CloudSyncSection::ConfigPreflight
            | CloudSyncSection::ConfigHealth
            | CloudSyncSection::ConfigNotes => div().into_any_element(),
        }
    }
}
impl CloudSyncPageRenderer {
    pub(super) fn render_cloud_sync_header(&self, cx: &mut App) -> AnyElement {
        let entity = self.cloud_sync.clone();
        let view = &self.cloud_sync.read(cx).view;
        self.page().header(
            view.active_tab,
            view.previous_tab,
            self.tab_transition_active,
            "plugin.cloud_sync.native_description",
            move |tab, _, cx| {
                entity.update(cx, |_, cx| {
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::SelectTab { tab },
                    ));
                    cx.stop_propagation();
                });
            },
        )
    }

    pub(super) fn render_cloud_sync_overview_card(&self, busy: bool, cx: &mut App) -> AnyElement {
        let cloud_sync_entity = self.cloud_sync.clone();
        cloud_sync_entity.update(cx, |cloud_sync, cx| {
            self.render_cloud_sync_overview_card_from_entity(cloud_sync, busy, cx)
        })
    }

    fn render_cloud_sync_overview_card_from_entity(
        &self,
        cloud_sync: &CloudSyncWorkspaceEntity,
        busy: bool,
        cx: &mut App,
    ) -> AnyElement {
        let state = cloud_sync.controller.store.state();
        let settings = &state.settings;
        let local_snapshot = self.diff.local_snapshot.as_ref().ok().map(Arc::as_ref);
        let local_file = cloud_sync.view.local_file_mode;
        let backend_label = self.i18n.t(if local_file {
            "plugin.cloud_sync.backend.local_file"
        } else {
            cloud_sync_backend_label_key(&settings.backend_type)
        });
        let local_dirty_flag = local_snapshot.is_some_and(|snapshot| snapshot.dirty.has_dirty);
        let local_dirty = local_snapshot
            .map(|snapshot| {
                if snapshot.dirty.has_dirty {
                    self.i18n.t("plugin.cloud_sync.common.yes")
                } else {
                    self.i18n.t("plugin.cloud_sync.common.no")
                }
            })
            .unwrap_or_else(|| self.i18n.t("plugin.cloud_sync.common.error"));
        let last_sync = state
            .last_sync_at
            .as_deref()
            .map(cloud_sync_format_timestamp)
            .unwrap_or_else(|| "—".to_string());
        let has_rollback_backup = !state.rollback_backups.is_empty();
        let configured = cloud_sync_is_configured(&cloud_sync.view.form, state, local_file);
        let version_meta_expanded = cloud_sync.view.version_meta_expanded;

        let mut card = if !configured {
            let theme = self.tokens.ui;
            self.cloud_sync_plugin_card(self.has_background)
                .py(px(28.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_center()
                        .gap(px(12.0))
                        .child(
                            div()
                                .size(px(40.0))
                                .rounded(px(cloud_sync_nested_radius(&self.tokens)))
                                .bg(rgba((theme.accent << 8) | CLOUD_SYNC_ACCENT_TINT_ALPHA))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Self::render_lucide_icon(
                                    "lucide/cloud.svg",
                                    20.0,
                                    rgb(theme.accent),
                                )),
                        )
                        .child(
                            div()
                                .max_w(px(420.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.text_heading))
                                        .child(
                                            self.i18n.t("plugin.cloud_sync.overview.setup_title"),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .line_height(px(18.0))
                                        .text_color(rgb(theme.text_muted))
                                        .child(
                                            self.i18n
                                                .t("plugin.cloud_sync.overview.setup_description"),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .pt(px(2.0))
                                .child(self.render_cloud_sync_toolbar_button(
                                    "lucide/settings.svg",
                                    "plugin.cloud_sync.actions.open_configure",
                                    CloudSyncActionTone::Accent,
                                    busy,
                                    self.intent_listener(CloudSyncUiIntent::SelectTab {
                                        tab: CloudSyncTab::Configure,
                                    }),
                                )),
                        ),
                )
        } else {
            let toolbar = div()
                .flex_shrink_0()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(self.render_cloud_sync_toolbar_button(
                    if local_file {
                        "lucide/upload.svg"
                    } else {
                        "lucide/refresh-cw.svg"
                    },
                    if local_file {
                        "plugin.cloud_sync.actions.export_local"
                    } else {
                        "plugin.cloud_sync.causal.sync"
                    },
                    CloudSyncActionTone::Accent,
                    busy,
                    self.intent_listener(CloudSyncUiIntent::StartUploadPreview),
                ))
                .when(!local_file, |toolbar| {
                    toolbar.child(self.render_cloud_sync_toolbar_button(
                        "lucide/download.svg",
                        "plugin.cloud_sync.causal.view_remote",
                        CloudSyncActionTone::Muted,
                        busy,
                        self.intent_listener(CloudSyncUiIntent::ViewRemote),
                    ))
                })
                .when(local_file, |toolbar| {
                    toolbar.child(self.render_cloud_sync_toolbar_button(
                        "lucide/download.svg",
                        "plugin.cloud_sync.actions.import_local",
                        CloudSyncActionTone::Muted,
                        busy,
                        self.intent_listener(CloudSyncUiIntent::PullPreview),
                    ))
                })
                .child(self.render_cloud_sync_toolbar_button(
                    "lucide/rotate-ccw.svg",
                    "plugin.cloud_sync.actions.restore_backup",
                    CloudSyncActionTone::Muted,
                    busy || !has_rollback_backup,
                    self.intent_listener(CloudSyncUiIntent::RestoreLatestBackup),
                ))
                .into_any_element();
            self.page().overview(
                backend_label,
                (!local_file).then(|| settings.namespace.clone()),
                (!local_file).then_some(local_dirty),
                (!local_file).then_some(last_sync),
                Some(toolbar),
                cx,
            )
        };

        if let Some(progress) = cloud_sync.controller.progress.as_ref() {
            card = card.child(self.render_cloud_sync_progress(progress, cx));
        }
        if let Some(error) = state.last_error.as_ref() {
            card = card.child(self.render_cloud_sync_error(error));
        }
        let card = card.when(!local_file && configured, |card| {
            card.child(self.render_cloud_sync_meta(
                state,
                local_snapshot,
                version_meta_expanded,
                cx,
            ))
        });
        let status_label = self
            .i18n
            .t(cloud_sync_status_label_key(state.status.clone()));
        let status_tone = if !configured {
            CloudSyncTone::Warning
        } else {
            match state.status {
                CloudSyncStatus::Idle => {
                    if local_dirty_flag {
                        CloudSyncTone::Muted
                    } else {
                        CloudSyncTone::Success
                    }
                }
                CloudSyncStatus::Uploading
                | CloudSyncStatus::Checking
                | CloudSyncStatus::RemoteUpdate => CloudSyncTone::Accent,
                CloudSyncStatus::Conflict => CloudSyncTone::Warning,
                CloudSyncStatus::Error => CloudSyncTone::Error,
            }
        };
        self.page().status_card(
            card,
            Some(
                oxideterm_gpui_ui::motion::status_crossfade(
                    &self.tokens,
                    "cloud-sync-overview-status-pill",
                    status_label,
                    {
                        let tokens = self.tokens;
                        move |label| {
                            status_pill(
                                &tokens,
                                label.to_string(),
                                StatusPillOptions::new(cloud_sync_status_tone(status_tone))
                                    .strong(),
                            )
                            .into_any_element()
                        }
                    },
                )
                .into_any_element(),
            ),
            cx,
        )
    }

    pub(super) fn render_cloud_sync_guide(
        &self,
        backend_type: &BackendType,
        cx: &mut App,
    ) -> AnyElement {
        let expanded = self.cloud_sync.read(cx).view.guide_expanded;
        self.page().guide(
            cloud_sync_guide_spec(backend_type),
            format!("{backend_type:?}"),
            expanded,
            true,
            self.intent_listener(CloudSyncUiIntent::ToggleGuide),
            cx,
        )
    }

    pub(super) fn render_cloud_sync_section_title(&self, key: &str, cx: &mut App) -> AnyElement {
        self.page().section_title(key, cx)
    }

    pub(super) fn render_cloud_sync_action_button(
        &self,
        label_key: &str,
        variant: ButtonVariant,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.workspace_toolbar_action_button(
            self.i18n.t(label_key),
            None,
            cloud_sync_button_options(variant, disabled),
            listener,
        )
        .into_any_element()
    }

    pub(super) fn cloud_sync_plugin_card(&self, has_background: bool) -> Div {
        self.page().card(has_background)
    }

    pub(super) fn render_cloud_sync_toolbar_button(
        &self,
        icon: &'static str,
        label_key: &'static str,
        tone: CloudSyncActionTone,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let variant = match tone {
            CloudSyncActionTone::Accent => ButtonVariant::Default,
            CloudSyncActionTone::Muted => ButtonVariant::Outline,
        };
        let icon_color = if disabled {
            rgba((theme.text_muted << 8) | CLOUD_SYNC_TW_ALPHA_50)
        } else if variant == ButtonVariant::Default {
            rgb(theme.bg)
        } else {
            rgb(theme.text)
        };
        self.workspace_toolbar_action_button(
            self.i18n.t(label_key),
            Some(Self::render_lucide_icon(icon, 14.0, icon_color)),
            cloud_sync_button_options(variant, disabled),
            listener,
        )
        .into_any_element()
    }

    pub(super) fn render_cloud_sync_status_chip(
        &self,
        label: String,
        tone: CloudSyncTone,
    ) -> AnyElement {
        status_pill(
            &self.tokens,
            label,
            StatusPillOptions::new(cloud_sync_status_tone(tone)).strong(),
        )
        .into_any_element()
    }

    pub(super) fn render_cloud_sync_progress(
        &self,
        progress: &CloudSyncProgress,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let ratio = if progress.total <= 0.0 {
            0.0
        } else {
            (progress.current as f32 / progress.total as f32).clamp(0.0, 1.0)
        };
        cloud_sync_progress_view(
            &self.tokens,
            self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-progress",
                "stage",
                self.i18n
                    .t(cloud_sync_progress_stage_label_key(progress.stage)),
                theme.text,
                cx,
            ),
            self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-progress",
                "count",
                format!(
                    "{}/{}",
                    cloud_sync_progress_unit(progress.current),
                    cloud_sync_progress_unit(progress.total)
                ),
                theme.text,
                cx,
            ),
            ratio,
        )
    }

    pub(super) fn render_cloud_sync_error(&self, error: &str) -> AnyElement {
        cloud_sync_error_view(&self.tokens, self.format_cloud_sync_error(error))
    }

    pub(super) fn format_cloud_sync_error(&self, error: &str) -> String {
        crate::runtime::format_cloud_sync_error(&self.i18n, error)
    }

    pub(super) fn render_cloud_sync_meta(
        &self,
        state: &CloudSyncPersistedState,
        local_snapshot: Option<&CloudSyncLocalSnapshot>,
        expanded: bool,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let toggle = div()
            .w_full()
            .pt(px(10.0))
            .border_t_1()
            .border_color(cloud_sync_hairline_color(&self.tokens))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(
                MouseButton::Left,
                self.intent_listener(CloudSyncUiIntent::ToggleVersionMeta),
            )
            .child(oxideterm_gpui_ui::motion::animated_chevron(
                &self.tokens,
                "cloud-sync-version-meta-chevron",
                svg()
                    .path("lucide/chevron-right.svg")
                    .size(px(14.0))
                    .text_color(rgb(theme.text_muted)),
                expanded,
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("plugin.cloud_sync.sections.version_info")),
            );
        let mut block = div().flex().flex_col().gap(px(8.0));
        if let Some(conflict) = cloud_sync_conflict_info(state) {
            let conflict_title = self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-conflict-info",
                "title",
                self.i18n.t("plugin.cloud_sync.conflict.details_title"),
                self.tokens.ui.text_heading,
                cx,
            );
            let mut rows = conflict
                .rows
                .into_iter()
                .map(|row| self.render_cloud_sync_meta_line(row.label_key, row.value, cx))
                .collect::<Vec<_>>();
            rows.insert(
                0,
                cloud_sync_meta_line(self.render_selectable_text_scoped(
                    "cloud-sync-conflict-info",
                    "plain-summary",
                    self.cloud_sync_conflict_plain_summary(state),
                    self.tokens.ui.text,
                    cx,
                )),
            );
            rows.push(cloud_sync_meta_line(self.render_selectable_text_scoped(
                "cloud-sync-conflict-info",
                "recommendation",
                self.i18n.t(conflict.recommendation_key),
                self.tokens.ui.accent,
                cx,
            )));
            block = block.child(self.render_cloud_sync_meta_group(conflict_title, rows));
        }
        block = block.child(toggle);
        if expanded {
            let counts = local_snapshot.map(|snapshot| {
                format!(
                    "{} / {}",
                    snapshot.connections_record_count, snapshot.forwards_record_count
                )
            });
            let version_rows = cloud_sync_version_info_rows(state, counts);
            block = block.child(
                div().flex().flex_col().gap(px(4.0)).pl(px(20.0)).children(
                    version_rows
                        .into_iter()
                        .map(|row| self.render_cloud_sync_meta_line(row.label_key, row.value, cx)),
                ),
            );
        }
        block.into_any_element()
    }

    pub(super) fn render_cloud_sync_meta_group(
        &self,
        title: AnyElement,
        rows: impl IntoIterator<Item = AnyElement>,
    ) -> AnyElement {
        // Metadata already lives inside the overview card, so this group must not
        // introduce another bordered surface around its rows.
        rows.into_iter()
            .fold(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text_heading))
                            .child(title),
                    ),
                |group, row| group.child(row),
            )
            .into_any_element()
    }

    pub(super) fn cloud_sync_conflict_plain_summary(
        &self,
        state: &CloudSyncPersistedState,
    ) -> String {
        let remote_device = state
            .conflict_details
            .as_ref()
            .and_then(|details| details.device_id.clone())
            .or_else(|| state.remote_device_id.clone())
            .unwrap_or_else(|| "—".to_string());
        let remote_time = state
            .conflict_details
            .as_ref()
            .and_then(|details| details.updated_at.clone())
            .or_else(|| state.remote_updated_at.clone())
            .map(|value| cloud_sync_format_timestamp(&value))
            .unwrap_or_else(|| "—".to_string());
        let local_time = state
            .last_upload_at
            .as_ref()
            .map(|value| cloud_sync_format_timestamp(value))
            .unwrap_or_else(|| "—".to_string());
        self.i18n_replace(
            "plugin.cloud_sync.conflict.plain_summary",
            &[
                ("remoteDevice", remote_device),
                ("remoteTime", remote_time),
                ("localTime", local_time),
            ],
        )
    }

    pub(super) fn render_cloud_sync_meta_line(
        &self,
        label_key: &str,
        value: String,
        cx: &mut App,
    ) -> AnyElement {
        let label = self.i18n.t(label_key);
        let text = format!("{label}: {value}");
        cloud_sync_meta_line(self.render_selectable_text(
            selectable_text_id("cloud-sync-meta", (&label, &value)),
            text,
            self.tokens.ui.text_muted,
            cx,
        ))
    }
}
