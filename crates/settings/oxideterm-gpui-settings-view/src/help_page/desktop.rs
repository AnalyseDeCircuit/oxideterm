use super::*;
use crate::{
    components::SettingsCalloutTone,
    entity::SettingsWorkspaceEntity,
    native_update::{
        NativeUpdateDownloadMetrics, NativeUpdateRenderState, localized_native_install_detail,
        native_update_format_eta, native_update_format_speed, native_update_progress_parts,
        native_update_progress_ratio,
    },
};
use gpui::{Entity, relative};

pub struct HelpPage<'a> {
    pub controls: SettingsControls<'a>,
    pub state: &'a Entity<SettingsWorkspaceEntity>,
    pub year: &'a str,
    pub dispatch: Rc<dyn Fn(HelpRequest, &mut App)>,
}

impl<'a> Deref for HelpPage<'a> {
    type Target = SettingsControls<'a>;

    fn deref(&self) -> &Self::Target {
        &self.controls
    }
}

impl HelpPage<'_> {
    pub fn render(&self, section: SettingsSectionId, cx: &App) -> AnyElement {
        let state = self.state.downgrade();
        let page = HelpPresentation {
            controls: self.controls.clone(),
            year: self.year,
            community_expanded: self.state.read(cx).help_community_expanded,
            toggle_community: Rc::new(move |cx| {
                let _ = state.update(cx, |state, cx| {
                    state.help_community_expanded = !state.help_community_expanded;
                    cx.notify();
                });
            }),
            dispatch: self.dispatch.clone(),
        };
        match section {
            SettingsSectionId::HelpVersion => {
                let portable_install = self.resolved_help_portable_mode(cx);
                let footer = self.help_update_footer(&page, portable_install, cx);
                page.help_version_card(portable_install, Some(footer), cx)
            }
            SettingsSectionId::HelpDiagnostics => page.help_diagnostics_card(true, cx),
            _ => page.section(section, cx),
        }
    }

    fn help_update_footer(
        &self,
        page: &HelpPresentation<'_>,
        is_portable: bool,
        cx: &App,
    ) -> AnyElement {
        div()
            .pt(px(16.0))
            .border_t_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(if is_portable {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(self.help_portable_update_notice())
                    .child(self.help_update_status_area(page, cx))
                    .into_any_element()
            } else {
                self.help_update_status_area(page, cx)
            })
            .into_any_element()
    }

    fn help_portable_update_notice(&self) -> AnyElement {
        self.settings_callout(
            SettingsCalloutTone::Warning,
            Some("lucide/shield.svg"),
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t("settings_view.help.portable_updates")),
                )
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("settings_view.help.portable_updates_hint")),
                )
                .into_any_element(),
        )
    }

    fn help_update_status_area(&self, page: &HelpPresentation<'_>, cx: &App) -> AnyElement {
        let update_state = self.state.read(cx).native_update_render_state();
        let offline_mode = self.settings.general.effective_offline_mode();
        let button_icon = if matches!(update_state, NativeUpdateRenderState::Checking) {
            "lucide/loader-circle.svg"
        } else {
            "lucide/refresh-cw.svg"
        };
        let disabled = offline_mode
            || matches!(
                update_state,
                NativeUpdateRenderState::Checking
                    | NativeUpdateRenderState::Downloading(_, _)
                    | NativeUpdateRenderState::Verifying(_)
                    | NativeUpdateRenderState::Installing(_)
            );

        let inline_status = if offline_mode {
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(render_icon(
                        "lucide/wifi-off.svg",
                        14.0,
                        rgb(self.tokens.ui.text_muted),
                    ))
                    .child(self.i18n.t("settings_view.help.offline_mode_status"))
                    .into_any_element(),
            )
        } else {
            self.help_update_status_inline(&update_state)
        };

        let mut area = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(page.help_outline_button_with_disabled(
                        self.i18n.t("settings_view.help.check_update"),
                        button_icon,
                        disabled,
                        HelpRequest::Check,
                        cx,
                    ))
                    .child(page.help_outline_button_with_disabled(
                        self.i18n.t("settings_view.help.version_history"),
                        "lucide/history.svg",
                        offline_mode,
                        HelpRequest::ReleaseHistory,
                        cx,
                    ))
                    .children(inline_status),
            );

        if let Some(detail) = self.help_update_detail(page, &update_state, cx) {
            area = area.child(detail);
        }

        area.into_any_element()
    }

    fn help_update_status_inline(
        &self,
        update_state: &NativeUpdateRenderState,
    ) -> Option<AnyElement> {
        let (label, icon, color) = match update_state {
            NativeUpdateRenderState::Checking => (
                self.i18n.t("settings_view.help.checking"),
                None,
                self.tokens.ui.text_muted,
            ),
            NativeUpdateRenderState::UpToDate => (
                self.i18n.t("settings_view.help.up_to_date"),
                Some("lucide/check-circle.svg"),
                self.tokens.ui.success,
            ),
            NativeUpdateRenderState::ManagedByNix => (
                self.i18n.t("settings_view.help.managed_by_nix"),
                None,
                self.tokens.ui.text_muted,
            ),
            NativeUpdateRenderState::Verifying(_) => (
                self.i18n.t("settings_view.help.verifying"),
                None,
                self.tokens.ui.text_muted,
            ),
            NativeUpdateRenderState::Installing(detail) => (
                detail
                    .as_ref()
                    .map(|detail| localized_native_install_detail(detail, &self.i18n))
                    .unwrap_or_else(|| self.i18n.t("settings_view.help.installing")),
                None,
                self.tokens.ui.text_muted,
            ),
            NativeUpdateRenderState::Downloaded => (
                self.i18n.t("settings_view.help.update_downloaded"),
                Some("lucide/check-circle.svg"),
                self.tokens.ui.success,
            ),
            NativeUpdateRenderState::InstallFinished { status, .. } => {
                let label_key = match status {
                    oxideterm_update::NativeInstallStatus::ManualActionRequired => {
                        "settings_view.help.update_downloaded"
                    }
                    oxideterm_update::NativeInstallStatus::InstallerLaunched => {
                        "settings_view.help.installer_launched"
                    }
                    oxideterm_update::NativeInstallStatus::ReplacementScheduled => {
                        "settings_view.help.replacement_scheduled"
                    }
                };
                (
                    self.i18n.t(label_key),
                    Some("lucide/check-circle.svg"),
                    self.tokens.ui.success,
                )
            }
            NativeUpdateRenderState::Error(_) => (
                self.i18n.t("settings_view.help.update_error"),
                Some("lucide/alert-circle.svg"),
                self.tokens.ui.error,
            ),
            NativeUpdateRenderState::Idle
            | NativeUpdateRenderState::Available { .. }
            | NativeUpdateRenderState::Downloading(_, _) => return None,
        };

        let mut row = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(color));
        if let Some(icon) = icon {
            row = row.child(render_icon(icon, 14.0, rgb(color)));
        }
        Some(row.child(label).into_any_element())
    }

    fn help_update_detail(
        &self,
        page: &HelpPresentation<'_>,
        update_state: &NativeUpdateRenderState,
        cx: &App,
    ) -> Option<AnyElement> {
        match update_state {
            NativeUpdateRenderState::Available {
                version,
                has_release_notes,
            } => {
                let mut actions = div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(self.tokens.spacing.two));
                if *has_release_notes {
                    actions = actions.child(page.help_outline_button(
                        self.i18n.t("settings_view.help.release_notes"),
                        "lucide/book-open.svg",
                        HelpRequest::ReleaseNotes,
                        cx,
                    ));
                }
                actions = actions.child(page.help_outline_button(
                    self.i18n.t("settings_view.help.skip_version"),
                    "lucide/x.svg",
                    HelpRequest::SkipVersion,
                    cx,
                ));
                actions = actions.child(page.help_primary_button(
                    self.i18n.t("settings_view.help.download_update"),
                    "lucide/download.svg",
                    HelpRequest::Download,
                    cx,
                ));

                Some(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.accent << 8) | 0x38))
                        .bg(rgba((self.tokens.ui.accent << 8) | 0x10))
                        .px(px(12.0))
                        .py(px(10.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(render_icon(
                                    "lucide/sparkles.svg",
                                    14.0,
                                    rgb(self.tokens.ui.accent),
                                ))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(self.i18n.t("settings_view.help.update_available")),
                                )
                                .child(
                                    div()
                                        .rounded(px(self.tokens.radii.sm))
                                        .border_1()
                                        .border_color(rgba((self.tokens.ui.accent << 8) | 0x45))
                                        .bg(rgba((self.tokens.ui.accent << 8) | 0x1a))
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .font_family(settings_mono_font_family(self.settings))
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.tokens.ui.accent))
                                        .child(format!("v{version}")),
                                ),
                        )
                        .child(actions)
                        .into_any_element(),
                )
            }
            NativeUpdateRenderState::Downloading(status, metrics) => {
                Some(self.help_transfer_progress(page, status.as_ref(), Some(*metrics), false, cx))
            }
            NativeUpdateRenderState::Verifying(status) => {
                Some(self.help_transfer_progress(page, status.as_ref(), None, true, cx))
            }
            NativeUpdateRenderState::Downloaded => Some(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.success << 8) | 0x40))
                    .bg(rgba((self.tokens.ui.success << 8) | 0x10))
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.success))
                            .child(render_icon(
                                "lucide/check-circle.svg",
                                15.0,
                                rgb(self.tokens.ui.success),
                            ))
                            .child(self.i18n.t("settings_view.help.update_downloaded")),
                    )
                    .child(page.help_primary_button(
                        self.i18n.t("settings_view.help.install_update"),
                        "lucide/download.svg",
                        HelpRequest::Install,
                        cx,
                    ))
                    .into_any_element(),
            ),
            NativeUpdateRenderState::Error(error) if !error.is_empty() => {
                Some(self.help_update_error_callout(error, cx))
            }
            _ => None,
        }
    }

    fn help_update_error_callout(&self, error: &str, cx: &App) -> AnyElement {
        let raw_error = error.to_string();
        let display_error = wrappable_url_text(error);
        let copied = self.state.read(cx).help_update_error_copied.as_deref() == Some(error);
        let copy_label = self.i18n.t(if copied {
            "settings_view.help.error_copied"
        } else {
            "settings_view.help.copy_error"
        });
        let copy_icon = if copied {
            "lucide/check.svg"
        } else {
            "lucide/copy.svg"
        };
        let state = self.state.downgrade();
        let copy_button = toolbar_button(
            &self.tokens,
            copy_label,
            Some(render_icon(copy_icon, 13.0, rgb(self.tokens.ui.text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_gap: Some(5.0),
                ..ToolbarButtonOptions::default()
            },
        )
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(raw_error.clone()));
            let _ = state.update(cx, |state, cx| {
                state.help_update_error_copied = Some(raw_error.clone());
                cx.notify();
            });
            cx.stop_propagation();
        });

        let body = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .overflow_hidden()
                    .font_family(settings_mono_font_family(self.settings))
                    .child(display_error),
            )
            .child(div().flex_none().child(copy_button));

        self.settings_callout(
            SettingsCalloutTone::Error,
            Some("lucide/alert-circle.svg"),
            body.into_any_element(),
        )
    }

    fn resolved_help_portable_mode(&self, cx: &App) -> bool {
        self.state
            .read(cx)
            .portable_mode()
            .unwrap_or_else(|| oxideterm_portable_runtime::is_portable_mode().unwrap_or(false))
    }

    fn help_transfer_progress(
        &self,
        page: &HelpPresentation<'_>,
        status: Option<&oxideterm_update::ResumableUpdateStatus>,
        metrics: Option<NativeUpdateDownloadMetrics>,
        verifying: bool,
        cx: &App,
    ) -> AnyElement {
        let progress_ratio = if verifying {
            1.0
        } else {
            status.and_then(native_update_progress_ratio).unwrap_or(0.0)
        };
        let fallback_key = if verifying {
            "settings_view.help.verifying"
        } else {
            "settings_view.help.downloading"
        };
        let (bytes_label, percent_label) = match status.map(native_update_progress_parts) {
            Some((bytes, Some(percent))) => (bytes, Some(format!("{percent}%"))),
            Some((bytes, None)) => (bytes, verifying.then(|| "100%".to_string())),
            None => (
                self.i18n.t(fallback_key),
                verifying.then(|| "100%".to_string()),
            ),
        };
        let speed_label = metrics
            .and_then(|metrics| metrics.speed_bytes_per_sec)
            .map(native_update_format_speed);
        let eta_label = metrics
            .and_then(|metrics| metrics.eta_seconds)
            .map(|seconds| native_update_format_eta(seconds, &self.i18n));
        let fill_color = if verifying {
            self.tokens.ui.success
        } else {
            self.tokens.ui.accent
        };

        div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x80))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x99))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w(px(0.0))
                            .child(render_icon(
                                if verifying {
                                    "lucide/shield-check.svg"
                                } else {
                                    "lucide/download.svg"
                                },
                                14.0,
                                rgb(fill_color),
                            ))
                            .child(
                                div()
                                    .font_family(settings_mono_font_family(self.settings))
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(bytes_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .when_some(percent_label, |row, percent| {
                                row.child(
                                    div()
                                        .font_family(settings_mono_font_family(self.settings))
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(percent),
                                )
                            })
                            .child(page.help_outline_button(
                                self.i18n.t("settings_view.help.cancel"),
                                "lucide/x.svg",
                                HelpRequest::Cancel,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .h(px(6.0))
                    .w_full()
                    .overflow_hidden()
                    .rounded_full()
                    .bg(rgba((self.tokens.ui.border << 8) | 0x73))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(rgb(fill_color))
                            .w(relative(progress_ratio)),
                    ),
            )
            .when(speed_label.is_some() || eta_label.is_some(), |col| {
                col.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(settings_mono_font_family(self.settings))
                                .children(speed_label),
                        )
                        .when_some(eta_label, |row, eta| {
                            row.child(div().flex_none().child(eta))
                        }),
                )
            })
            .into_any_element()
    }
}
