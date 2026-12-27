use std::rc::Rc;

use gpui::{
    AnimationExt, AnyElement, App, Context, Div, Entity, FontWeight, MouseButton, MouseDownEvent,
    Render, Subscription, Task, Window, div, prelude::*, px, relative, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    ConfirmDialogAction,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonIconPosition, ToolbarButtonOptions, icon_button, toolbar_button,
    },
    modal::{
        backdrop_blur_allowed, dialog_content, dialog_footer, dialog_header, dialog_title,
        dismissible_dialog_backdrop, in_app_frosted_glass_blur, in_app_frosted_glass_enabled,
        in_app_frosted_glass_opacity, overlay_content_boundary,
    },
    motion::{self, ExitPhase, ExitPresence, MotionDuration},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

use crate::{
    dialog::settings_dialog_transition,
    entity::{SettingsWorkspaceEntity, SettingsWorkspaceEvent},
    native_update::{
        NativeUpdateRenderState, localized_native_install_detail, native_update_format_eta,
        native_update_format_speed, native_update_progress_parts, native_update_progress_ratio,
    },
};

const NATIVE_UPDATE_RELEASE_NOTES_WIDTH: f32 = 760.0;
const NATIVE_UPDATE_RELEASE_NOTES_HEIGHT: f32 = 720.0;
const UPDATE_CARD_MIN_SURFACE_ALPHA: f32 = 0.90;
const UPDATE_CARD_BACKDROP_BLUR_PX: f32 = 14.0;
const UPDATE_CARD_SEMANTIC_TINT_MIX: f32 = 0.08;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeUpdateNotificationAction {
    Dismiss,
    SkipVersion,
    ReleaseNotes,
    Download,
    Cancel,
    Install,
    Retry,
}

pub struct NativeUpdateNoticeFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub portable: bool,
}

pub struct NativeUpdateNoticeBindings {
    pub frame: Rc<dyn Fn(&App) -> Option<NativeUpdateNoticeFrame>>,
    pub dispatch: Rc<dyn Fn(NativeUpdateNotificationAction, &mut App)>,
}

pub struct NativeUpdateNoticeView {
    settings: Entity<SettingsWorkspaceEntity>,
    bindings: NativeUpdateNoticeBindings,
    open: bool,
    presence: ExitPresence,
    exit_task: Option<Task<()>>,
    _settings_changed: Subscription,
    _settings_events: Subscription,
}

impl NativeUpdateNoticeView {
    pub(crate) fn new(
        settings: &Entity<SettingsWorkspaceEntity>,
        bindings: NativeUpdateNoticeBindings,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings_changed = cx.observe(settings, |view, _, cx| {
            if view.open {
                cx.notify();
            }
        });
        let settings_events = cx.subscribe(settings, |view, _, event, cx| {
            match event {
                SettingsWorkspaceEvent::ResetNativeUpdateOverlay => view.open = false,
                SettingsWorkspaceEvent::ShowNativeUpdateNotification => view.open = true,
                _ => return,
            }
            view.exit_task = None;
            view.presence.reopen();
            cx.notify();
        });
        Self {
            settings: settings.clone(),
            bindings,
            open: false,
            presence: ExitPresence::visible(),
            exit_task: None,
            _settings_changed: settings_changed,
            _settings_events: settings_events,
        }
    }

    fn dismiss(&mut self, tokens: ThemeTokens, cx: &mut Context<Self>) {
        let Some(generation) = self.presence.begin_exit() else {
            return;
        };
        let delay = motion::duration(&tokens, MotionDuration::Control);
        if delay.is_zero() {
            self.open = false;
            self.presence.reopen();
        } else {
            self.exit_task = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(delay).await;
                let _ = view.update(cx, |view, cx| {
                    if view.presence.finish_exit(generation) {
                        view.open = false;
                        view.presence.reopen();
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }
}

impl Render for NativeUpdateNoticeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = self.open.then(|| (self.bindings.frame)(cx)).flatten() else {
            return div().hidden().into_any_element();
        };
        let tokens = frame.tokens;
        let owner = cx.entity().downgrade();
        let host = self.bindings.dispatch.clone();
        let dispatch = Rc::new(move |action, cx: &mut App| {
            if action == NativeUpdateNotificationAction::Dismiss {
                let _ = owner.update(cx, |view, cx| view.dismiss(tokens, cx));
            } else {
                host(action, cx);
            }
        });
        let settings = self.settings.read(cx);
        NativeUpdateNotice {
            i18n: &frame.i18n,
            tokens: &tokens,
            state: settings.native_update_render_state(),
            phase: self.presence.phase(),
            description: settings.native_update_package_description(),
            has_release_notes: settings.native_update_has_release_notes(),
            portable: frame.portable,
            dispatch,
        }
        .render()
        .unwrap_or_else(|| div().hidden().into_any_element())
    }
}

pub struct NativeUpdateNotice<'a> {
    pub i18n: &'a I18n,
    pub tokens: &'a ThemeTokens,
    pub state: NativeUpdateRenderState,
    pub phase: ExitPhase,
    pub description: Option<String>,
    pub has_release_notes: bool,
    pub portable: bool,
    pub dispatch: Rc<dyn Fn(NativeUpdateNotificationAction, &mut App)>,
}

#[derive(Clone, Copy)]
enum UpdateTone {
    Accent,
    Success,
    Warning,
    Error,
}

impl UpdateTone {
    fn color(self, tokens: &ThemeTokens) -> u32 {
        match self {
            Self::Accent => tokens.ui.accent,
            Self::Success => tokens.ui.success,
            Self::Warning => tokens.ui.warning,
            Self::Error => tokens.ui.error,
        }
    }
}

struct UpdateProgressView {
    ratio: f32,
    bytes_label: String,
    percent_label: Option<String>,
    speed_label: Option<String>,
    eta_label: Option<String>,
    verifying: bool,
}

fn mix_rgb(base: u32, toward: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let base = ((base >> shift) & 0xff) as f32;
        let toward = ((toward >> shift) & 0xff) as f32;
        (base * (1.0 - amount) + toward * amount)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn update_card_surface(tokens: &ThemeTokens, tone: UpdateTone) -> Div {
    let blur_allowed = backdrop_blur_allowed();
    let surface_rgb = match tone {
        UpdateTone::Accent => tokens.ui.bg_elevated,
        UpdateTone::Success | UpdateTone::Warning | UpdateTone::Error => mix_rgb(
            tokens.ui.bg_elevated,
            tone.color(tokens),
            UPDATE_CARD_SEMANTIC_TINT_MIX,
        ),
    };
    if in_app_frosted_glass_enabled() {
        let alpha =
            ((in_app_frosted_glass_opacity() + 0.14).clamp(0.14, 1.0) * 255.0).round() as u32;
        if let Some(radius) = in_app_frosted_glass_blur(UPDATE_CARD_BACKDROP_BLUR_PX) {
            div()
                .backdrop_blur(radius)
                .bg(rgba((surface_rgb << 8) | alpha))
        } else if blur_allowed {
            div().bg(rgba((surface_rgb << 8) | alpha))
        } else {
            div().bg(rgb(surface_rgb))
        }
    } else if blur_allowed {
        let alpha = (tokens
            .metrics
            .panel_vibrancy_alpha
            .clamp(0.0, 1.0)
            .max(UPDATE_CARD_MIN_SURFACE_ALPHA)
            * 255.0)
            .round() as u32;
        div()
            .backdrop_blur(px(UPDATE_CARD_BACKDROP_BLUR_PX))
            .bg(rgba((surface_rgb << 8) | alpha))
    } else {
        div().bg(rgb(surface_rgb))
    }
}

impl NativeUpdateNotice<'_> {
    fn action(
        &self,
        action: NativeUpdateNotificationAction,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, _, cx| {
            dispatch(action, cx);
            cx.stop_propagation();
        }
    }

    pub fn render(&self) -> Option<AnyElement> {
        let (title, icon_path, tone, detail_text, progress) = match &self.state {
            NativeUpdateRenderState::Available { .. } => (
                self.i18n.t("settings_view.help.update_available"),
                "lucide/sparkles.svg",
                UpdateTone::Accent,
                None,
                None,
            ),
            NativeUpdateRenderState::Downloading(status, metrics) => {
                let ratio = status
                    .as_ref()
                    .and_then(native_update_progress_ratio)
                    .unwrap_or(0.0);
                let (bytes_label, percent_label) =
                    match status.as_ref().map(native_update_progress_parts) {
                        Some((bytes, Some(percent))) => (bytes, Some(format!("{percent}%"))),
                        Some((bytes, None)) => (bytes, None),
                        None => ("0 B".to_string(), None),
                    };
                let speed_label = metrics.speed_bytes_per_sec.map(native_update_format_speed);
                let eta_label = metrics
                    .eta_seconds
                    .map(|seconds| native_update_format_eta(seconds, self.i18n));
                (
                    self.i18n.t("settings_view.help.downloading"),
                    "lucide/download.svg",
                    UpdateTone::Accent,
                    None,
                    Some(UpdateProgressView {
                        ratio,
                        bytes_label,
                        percent_label,
                        speed_label,
                        eta_label,
                        verifying: false,
                    }),
                )
            }
            NativeUpdateRenderState::Verifying(status) => {
                let bytes_label = status
                    .as_ref()
                    .map(native_update_progress_parts)
                    .map(|(bytes, _)| bytes)
                    .unwrap_or_else(|| self.i18n.t("settings_view.help.verifying"));
                (
                    self.i18n.t("settings_view.help.verifying"),
                    "lucide/shield-check.svg",
                    UpdateTone::Success,
                    None,
                    Some(UpdateProgressView {
                        ratio: 1.0,
                        bytes_label,
                        percent_label: Some("100%".to_string()),
                        speed_label: None,
                        eta_label: None,
                        verifying: true,
                    }),
                )
            }
            NativeUpdateRenderState::Downloaded => (
                self.i18n.t("settings_view.help.update_downloaded"),
                "lucide/check-circle.svg",
                UpdateTone::Success,
                None,
                None,
            ),
            NativeUpdateRenderState::Installing(detail) => (
                self.i18n.t("settings_view.help.installing"),
                "lucide/package.svg",
                UpdateTone::Accent,
                detail
                    .as_ref()
                    .map(|detail| localized_native_install_detail(detail, self.i18n)),
                None,
            ),
            NativeUpdateRenderState::InstallFinished { status, detail } => {
                let (title_key, icon, tone) = match status {
                    oxideterm_update::NativeInstallStatus::ManualActionRequired => (
                        "settings_view.help.update_downloaded",
                        "lucide/alert-circle.svg",
                        UpdateTone::Warning,
                    ),
                    oxideterm_update::NativeInstallStatus::InstallerLaunched => (
                        "settings_view.help.installer_launched",
                        "lucide/check-circle.svg",
                        UpdateTone::Success,
                    ),
                    oxideterm_update::NativeInstallStatus::ReplacementScheduled => (
                        "settings_view.help.replacement_scheduled",
                        "lucide/check-circle.svg",
                        UpdateTone::Success,
                    ),
                };
                (
                    self.i18n.t(title_key),
                    icon,
                    tone,
                    Some(localized_native_install_detail(detail, self.i18n)),
                    None,
                )
            }
            NativeUpdateRenderState::Error(error) => (
                self.i18n.t("settings_view.help.update_error"),
                "lucide/alert-circle.svg",
                UpdateTone::Error,
                (!error.is_empty()).then(|| crate::help_page::wrappable_url_text(error)),
                None,
            ),
            NativeUpdateRenderState::Idle
            | NativeUpdateRenderState::Checking
            | NativeUpdateRenderState::UpToDate
            | NativeUpdateRenderState::ManagedByNix => return None,
        };

        let tokens = self.tokens;
        let theme = tokens.ui;
        let tone_color = tone.color(tokens);
        let is_error = matches!(tone, UpdateTone::Error);
        let border_color = match tone {
            UpdateTone::Accent => rgba((theme.border << 8) | 0xd9),
            _ => rgba((tone_color << 8) | 0x73),
        };

        let icon_badge = div()
            .flex_none()
            .size(px(32.0))
            .rounded(px(tokens.radii.md))
            .border_1()
            .border_color(rgba((tone_color << 8) | 0x3d))
            .bg(rgba((tone_color << 8) | 0x1c))
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .path(icon_path)
                    .size(px(15.0))
                    .text_color(rgb(tone_color)),
            );

        let close_button = icon_button(
            tokens,
            svg()
                .path("lucide/x.svg")
                .size(px(14.0))
                .text_color(rgb(theme.text_muted))
                .into_any_element(),
            IconButtonOptions::compact(24.0),
        )
        .on_mouse_down(
            MouseButton::Left,
            self.action(NativeUpdateNotificationAction::Dismiss),
        );

        let header = div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(10.0))
            .child(icon_badge)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text))
                            .child(title),
                    )
                    .when_some(self.description.clone(), |col, version_text| {
                        col.child(
                            div().flex().items_center().child(
                                div()
                                    .rounded(px(tokens.radii.sm))
                                    .border_1()
                                    .border_color(rgba((theme.border << 8) | 0x80))
                                    .bg(rgba((theme.bg_panel << 8) | 0xcc))
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .font_family("monospace")
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(version_text),
                            ),
                        )
                    }),
            )
            .child(div().flex_none().child(close_button));

        let progress_block = progress.map(|progress| {
            let bar_color = if progress.verifying {
                theme.success
            } else {
                theme.accent
            };
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family("monospace")
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(progress.bytes_label),
                        )
                        .when_some(progress.percent_label, |row, percent| {
                            row.child(
                                div()
                                    .flex_none()
                                    .font_family("monospace")
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if progress.verifying {
                                        theme.success
                                    } else {
                                        theme.text
                                    }))
                                    .child(percent),
                            )
                        }),
                )
                .child(
                    div()
                        .h(px(6.0))
                        .w_full()
                        .overflow_hidden()
                        .rounded_full()
                        .bg(rgba((theme.border << 8) | 0x73))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(bar_color))
                                .with_spring(
                                    "native-update-progress",
                                    motion::spatial_spring(
                                        tokens,
                                        MotionDuration::Control,
                                        progress.ratio.clamp(0.0, 1.0),
                                    ),
                                    |bar, value| bar.w(relative(value.clamp(0.0, 1.0))),
                                ),
                        ),
                )
                .when(
                    progress.speed_label.is_some() || progress.eta_label.is_some(),
                    |col| {
                        col.child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family("monospace")
                                        .children(progress.speed_label),
                                )
                                .when_some(progress.eta_label, |row, eta| {
                                    row.child(div().flex_none().child(eta))
                                }),
                        )
                    },
                )
        });

        let detail_block = detail_text.map(|text| {
            let mut slot = div()
                .w_full()
                .min_w_0()
                .rounded(px(tokens.radii.md))
                .border_1()
                .px(px(10.0))
                .py(px(8.0))
                .whitespace_normal()
                .text_size(px(tokens.metrics.ui_text_xs));
            if is_error {
                slot = slot
                    .border_color(rgba((theme.error << 8) | 0x59))
                    .bg(rgba((theme.error << 8) | 0x14))
                    .font_family("monospace")
                    .text_color(rgb(theme.error));
            } else {
                slot = slot
                    .border_color(rgba((theme.border << 8) | 0x66))
                    .bg(rgba((theme.bg << 8) | 0x99))
                    .text_color(rgb(theme.text_muted));
            }
            slot.child(text)
        });

        let actions = self.render_native_update_notification_actions();

        let modern = tokens.is_modern_shell();
        let card_radius = if modern {
            tokens.radii.modern_toast()
        } else {
            tokens.radii.lg
        };
        let card = update_card_surface(tokens, tone)
            .relative()
            .w_full()
            .max_w(px(tokens.metrics.ui_toast_width))
            .overflow_hidden()
            .rounded(px(card_radius))
            .when(modern, |card| card.clip_rounded())
            .border_1()
            .border_color(border_color)
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens))
            .child(
                div()
                    .w_full()
                    .p(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(header)
                    .when_some(progress_block, |body, block| body.child(block))
                    .when_some(detail_block, |body, block| body.child(block))
                    .when_some(actions, |body, footer| body.child(footer)),
            );

        Some(motion::slide_fade_x(
            tokens,
            gpui::ElementId::Name("toast-motion-native-update".into()),
            card,
            14.0,
            MotionDuration::Control,
            self.phase == ExitPhase::Visible,
        ))
    }

    fn render_native_update_notification_actions(&self) -> Option<AnyElement> {
        let mut secondary = Vec::new();

        if self.has_release_notes {
            secondary.push(self.notice_button(
                NativeUpdateNotificationAction::ReleaseNotes,
                self.i18n.t("settings_view.help.release_notes"),
                Some("lucide/book-open.svg"),
                ButtonVariant::Ghost,
            ));
        }

        if matches!(self.state, NativeUpdateRenderState::Available { .. }) {
            secondary.push(self.notice_button(
                NativeUpdateNotificationAction::SkipVersion,
                self.i18n.t("settings_view.help.skip_version"),
                None,
                ButtonVariant::Ghost,
            ));
        }

        // Only positive forward steps use the solid accent primary style;
        // canceling an in-flight download stays a subdued outline action.
        let trailing = match &self.state {
            NativeUpdateRenderState::Available { .. } => Some((
                NativeUpdateNotificationAction::Download,
                self.i18n.t("settings_view.help.download_update"),
                Some("lucide/download.svg"),
                ButtonVariant::Default,
            )),
            NativeUpdateRenderState::Downloading(_, _) | NativeUpdateRenderState::Verifying(_) => {
                Some((
                    NativeUpdateNotificationAction::Cancel,
                    self.i18n.t("settings_view.help.cancel"),
                    None,
                    ButtonVariant::Outline,
                ))
            }
            NativeUpdateRenderState::Downloaded => Some((
                NativeUpdateNotificationAction::Install,
                self.i18n.t("settings_view.help.install_update"),
                Some("lucide/download.svg"),
                ButtonVariant::Default,
            )),
            NativeUpdateRenderState::Error(_) => Some((
                NativeUpdateNotificationAction::Retry,
                self.i18n.t("settings_view.help.retry"),
                Some("lucide/refresh-cw.svg"),
                ButtonVariant::Default,
            )),
            _ => None,
        };

        if secondary.is_empty() && trailing.is_none() {
            return None;
        }

        Some(
            div()
                .w_full()
                .pt(px(10.0))
                .border_t_1()
                .border_color(rgba((self.tokens.ui.border << 8) | 0x59))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(4.0))
                        .children(secondary),
                )
                .when_some(trailing, |row, (action, label, icon, variant)| {
                    row.child(self.notice_button(action, label, icon, variant))
                })
                .into_any_element(),
        )
    }

    fn notice_button(
        &self,
        action: NativeUpdateNotificationAction,
        label: String,
        icon: Option<&'static str>,
        variant: ButtonVariant,
    ) -> AnyElement {
        let icon_color = match variant {
            ButtonVariant::Default => self.tokens.ui.accent_text,
            ButtonVariant::Ghost => self.tokens.ui.text_muted,
            _ => self.tokens.ui.text,
        };
        toolbar_button(
            self.tokens,
            label,
            icon.map(|path| {
                svg()
                    .path(path)
                    .size(px(13.0))
                    .text_color(rgb(icon_color))
                    .into_any_element()
            }),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                icon_position: ToolbarButtonIconPosition::Leading,
                icon_gap: Some(5.0),
                ..Default::default()
            },
        )
        .on_mouse_down(MouseButton::Left, self.action(action))
        .into_any_element()
    }
}

pub fn release_notes_dialog(
    tokens: &ThemeTokens,
    i18n: &I18n,
    phase: ExitPhase,
    focus: Option<ConfirmDialogAction>,
    description: Option<String>,
    body: AnyElement,
    close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let backdrop = dismissible_dialog_backdrop().on_mouse_down(MouseButton::Left, close.clone());
    let header = dialog_header(tokens).child(
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(10.0))
                    .child(dialog_title(
                        tokens,
                        i18n.t("settings_view.help.release_notes"),
                    ))
                    .when_some(description, |row, version_meta| {
                        row.child(
                            div()
                                .rounded(px(tokens.radii.sm))
                                .border_1()
                                .border_color(rgba((tokens.ui.accent << 8) | 0x45))
                                .bg(rgba((tokens.ui.accent << 8) | 0x16))
                                .px(px(7.0))
                                .py(px(2.0))
                                .font_family("monospace")
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(tokens.ui.accent))
                                .child(version_meta),
                        )
                    }),
            )
            .child(
                icon_button(
                    tokens,
                    svg()
                        .path("lucide/x.svg")
                        .size(px(14.0))
                        .text_color(rgb(tokens.ui.text_muted))
                        .into_any_element(),
                    IconButtonOptions::compact(26.0),
                )
                .on_mouse_down(MouseButton::Left, close.clone()),
            ),
    );
    let form = overlay_content_boundary(
        dialog_content(tokens)
            .flex()
            .flex_col()
            .w(px(NATIVE_UPDATE_RELEASE_NOTES_WIDTH))
            .max_w(relative(0.92))
            .h(px(NATIVE_UPDATE_RELEASE_NOTES_HEIGHT))
            .max_h(relative(0.90))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .border_t_1()
                    .border_b_1()
                    .border_color(rgba((tokens.ui.border << 8) | 0x66))
                    .p(px(16.0))
                    .bg(rgb(tokens.ui.bg))
                    .text_color(rgb(tokens.ui.text))
                    .child(body),
            )
            .child(
                dialog_footer(tokens).child(
                    toolbar_button(
                        tokens,
                        i18n.t("settings_view.help.legal_notice_close"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                            focus_visible: focus == Some(ConfirmDialogAction::Cancel),
                            ..Default::default()
                        },
                    )
                    .on_mouse_down(MouseButton::Left, close),
                ),
            ),
    );
    settings_dialog_transition(
        tokens,
        "native-update-release-notes-form",
        backdrop,
        form,
        phase,
    )
}
