// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub mod visual;
use gpui::{prelude::*, *};
use oxideterm_theme::ThemeTokens;
use std::time::Instant;
const APP_LOCK_CONSOLE_WIDE_WIDTH: f32 = 820.0;
const APP_LOCK_CONSOLE_NARROW_WIDTH: f32 = 420.0;
const APP_LOCK_CONSOLE_WIDE_BREAKPOINT: f32 = 820.0;
const APP_LOCK_CHAMBER_WIDE_RATIO: f32 = 0.42;
pub const APP_LOCK_BRAND_ICON_SIZE: f32 = 22.0;

// The window keeps the credential and IME owners, even while the exit animation runs.
pub struct LockControls {
    pub password: AnyElement,
    pub unlock_button: AnyElement,
    pub biometric_button: Option<AnyElement>,
    pub icon_source: ImageSource,
}
pub struct LockScreen<'a> {
    pub tokens: ThemeTokens,
    pub settings: &'a oxideterm_settings::PersistedSettings,
    pub i18n: &'a oxideterm_i18n::I18n,
    pub error: Option<&'a str>,
    pub quit_pending: bool,
    pub lock_enter_gen: u64,
    pub error_shake_gen: u64,
    pub lock_anim_started: Option<Instant>,
    pub unlock_anim_started: Option<Instant>,
}
impl LockScreen<'_> {
    fn hero(
        &self,
        interactive: bool,
        wide: bool,
        padlock: visual::PadlockVisual,
        hide_chamber_padlock: bool,
        controls: LockControls,
    ) -> Div {
        let LockControls {
            password,
            unlock_button,
            biometric_button,
            icon_source,
        } = controls;
        let description_key = if self.quit_pending {
            "menu.unlock_to_finish_quit"
        } else {
            "settings_view.general.app_lock_locked_description"
        };
        let padlock_size = if wide {
            visual::APP_LOCK_CHAMBER_SIZE_WIDE
        } else {
            visual::APP_LOCK_CHAMBER_SIZE_NARROW
        };
        let modern = self.tokens.is_modern_shell();
        let card_radius = if modern {
            self.tokens.radii.modern_modal()
        } else if self.tokens.radii.lg > 0.0 {
            self.tokens.radii.lg + 4.0
        } else {
            0.0
        };
        let seam_color = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(self.tokens.ui.border)
        };
        let chamber = div()
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.bg_panel)
            })
            .when(wide, |chamber| {
                chamber
                    .w(relative(APP_LOCK_CHAMBER_WIDE_RATIO))
                    .flex_none()
                    .border_r_1()
                    .border_color(seam_color)
            })
            .when(!wide, |chamber| {
                chamber.w_full().border_b_1().border_color(seam_color)
            })
            .px(px(28.0))
            .py(px(28.0))
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(!wide, |row| row.justify_center())
                    .gap(px(8.0))
                    .child(
                        gpui::img(icon_source)
                            .size(px(APP_LOCK_BRAND_ICON_SIZE))
                            .flex_none()
                            .object_fit(gpui::ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .line_height(px(20.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(self.tokens.ui.text_heading))
                            .child("OxideTerm"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(px(4.0))
                    .when(hide_chamber_padlock, |slot| slot.opacity(0.0))
                    .child(visual::render_padlock_mechanism_styled(
                        self.tokens.ui,
                        modern,
                        padlock_size,
                        padlock,
                    )),
            )
            .child(
                div()
                    .when(interactive, |desc| {
                        desc.debug_selector(move || description_key.into())
                    })
                    .w_full()
                    .when(!wide, |desc| desc.text_center())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(description_key)),
            );

        let actions_row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(unlock_button)
            .when_some(biometric_button, |row, button| row.child(button));

        let form_panel = div()
            .flex_1()
            .min_w(px(0.0))
            .px(px(if wide { 36.0 } else { 26.0 }))
            .py(px(if wide { 36.0 } else { 26.0 }))
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(18.0))
            .child(
                div()
                    .text_size(px(20.0))
                    .line_height(px(26.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(self.tokens.ui.text_heading))
                    .child(self.i18n.t("settings_view.general.app_lock_locked_title")),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(div().w_full().child(password))
                    .when_some(self.error.map(str::to_owned), |form, error| {
                        form.child(crate::app_lock_page::render_app_lock_error(
                            &self.tokens,
                            self.i18n,
                            error,
                        ))
                    })
                    .child(actions_row),
            );

        let light = self.tokens.ui.is_light();
        let console_shadows = vec![
            gpui::BoxShadow {
                color: gpui::rgba(if light { 0x00000014 } else { 0x0000005c }).into(),
                offset: gpui::point(px(0.0), px(22.0)),
                blur_radius: px(48.0),
                spread_radius: px(-8.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: gpui::rgba(if light { 0x0000000c } else { 0x00000038 }).into(),
                offset: gpui::point(px(0.0), px(6.0)),
                blur_radius: px(16.0),
                spread_radius: px(-2.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: gpui::rgba(if light { 0xffffff80 } else { 0xffffff12 }).into(),
                offset: gpui::point(px(0.0), px(1.0)),
                blur_radius: px(0.0),
                spread_radius: px(0.0),
                inset: true,
            },
        ];

        div()
            .w_full()
            .max_w(px(if wide {
                APP_LOCK_CONSOLE_WIDE_WIDTH
            } else {
                APP_LOCK_CONSOLE_NARROW_WIDTH
            }))
            .when(wide, |card| card.min_h(px(412.0)))
            .rounded(px(card_radius))
            .bg(rgb(self.tokens.ui.bg_card))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::modern_popover_border_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.border)
            })
            .shadow(console_shadows)
            .overflow_hidden()
            // Clip child panels (especially the tinted left chamber) to the card's
            // rounded silhouette; GPUI's overflow_hidden only applies a rectangular mask.
            .when(card_radius > 0.0, |card| card.clip_rounded())
            .flex()
            .when(wide, |card| card.flex_row())
            .when(!wide, |card| card.flex_col())
            .child(chamber)
            .child(form_panel)
    }

    pub fn render(
        &self,
        window: &mut Window,
        controls: LockControls,
        titlebar: Option<AnyElement>,
    ) -> gpui::Stateful<Div> {
        let viewport_w = f32::from(window.viewport_size().width);
        let wide = viewport_w >= APP_LOCK_CONSOLE_WIDE_BREAKPOINT;
        let generation = self.lock_enter_gen;
        let chamber_padlock_size = if wide {
            visual::APP_LOCK_CHAMBER_SIZE_WIDE
        } else {
            visual::APP_LOCK_CHAMBER_SIZE_NARROW
        };
        let target_scale = chamber_padlock_size / visual::APP_LOCK_RITUAL_SIZE;

        let enter_frame = if self.tokens.motion.enabled && self.tokens.motion.spatial_enabled {
            self.lock_anim_started.and_then(|started| {
                let total = oxideterm_gpui_ui::motion::scaled_duration(
                    &self.tokens,
                    visual::APP_LOCK_ENTER_BASE_MS,
                );
                let t = if total.is_zero() {
                    1.0
                } else {
                    (started.elapsed().as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
                };
                if t < 1.0 {
                    window.request_animation_frame();
                    Some(visual::app_lock_enter_frame(t, target_scale))
                } else {
                    None
                }
            })
        } else {
            None
        };

        let ritual_active = enter_frame.is_some_and(|enter| enter.ritual_visible);
        let padlock = if self.error.is_some() {
            visual::PadlockVisual::settled_error()
        } else {
            visual::PadlockVisual::settled_locked()
        };
        let lock_hero = self.hero(true, wide, padlock, ritual_active, controls);
        let console: AnyElement = if let Some(enter) = enter_frame {
            div()
                .w_full()
                .flex()
                .justify_center()
                .opacity(enter.screen_opacity)
                .relative()
                .top(px(enter.screen_offset_y))
                .child(lock_hero)
                .into_any_element()
        } else if self.error_shake_gen > 0
            && self.tokens.motion.enabled
            && self.tokens.motion.spatial_enabled
        {
            let shake_duration = oxideterm_gpui_ui::motion::scaled_duration(&self.tokens, 280);
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(lock_hero)
                .with_animation(
                    ("app-lock-shake", self.error_shake_gen),
                    gpui::Animation::new(shake_duration),
                    |el, delta| {
                        let offset =
                            (delta * std::f32::consts::TAU * 3.0).sin() * (1.0 - delta) * 7.0;
                        el.relative().left(px(offset))
                    },
                )
                .into_any_element()
        } else if self.tokens.motion.enabled && !self.tokens.motion.spatial_enabled {
            oxideterm_gpui_ui::motion::fade_in(
                &self.tokens,
                ("app-lock-enter", generation),
                div().w_full().flex().justify_center().child(lock_hero),
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            )
        } else {
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(lock_hero)
                .into_any_element()
        };

        // Compute the resting center of the chamber padlock relative to the stage center
        // so the single ritual padlock glides directly into its slot without double-rendering.
        let console_w = (viewport_w - 64.0)
            .min(if wide {
                APP_LOCK_CONSOLE_WIDE_WIDTH
            } else {
                APP_LOCK_CONSOLE_NARROW_WIDTH
            })
            .max(0.0);
        let (target_dx, target_dy) = if wide {
            (-console_w * (0.5 - APP_LOCK_CHAMBER_WIDE_RATIO * 0.5), -6.0)
        } else {
            (0.0, -104.0)
        };

        oxideterm_gpui_ui::apply_ui_font(
            div()
                .id("app-lock-root")
                .size_full()
                .relative()
                .flex()
                .flex_col()
                // The lock surface stays opaque even when a workspace image or vibrancy is active.
                .bg(rgb(self.tokens.ui.bg))
                .text_color(rgb(self.tokens.ui.text)),
            &self.settings.appearance.ui_font_family,
        )
        .child(visual::render_lock_screen_backdrop(self.tokens.ui))
        .when_some(titlebar, |root, bar| root.child(bar))
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .px(px(32.0))
                .py(px(28.0))
                .child(console)
                .when_some(
                    enter_frame.filter(|enter| enter.ritual_visible),
                    |stage, enter| {
                        let glide_x = target_dx * enter.handoff_progress;
                        let glide_y = target_dy * enter.handoff_progress;
                        stage.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .opacity(enter.ritual_opacity)
                                .child(div().relative().left(px(glide_x)).top(px(glide_y)).child(
                                    visual::render_padlock_mechanism_styled(
                                        self.tokens.ui,
                                        self.tokens.is_modern_shell(),
                                        visual::APP_LOCK_RITUAL_SIZE,
                                        enter.ritual_visual,
                                    ),
                                )),
                        )
                    },
                ),
        )
    }
    pub fn render_exit(
        &self,
        window: &mut Window,
        controls: LockControls,
        titlebar: Option<AnyElement>,
    ) -> AnyElement {
        let wide = f32::from(window.viewport_size().width) >= APP_LOCK_CONSOLE_WIDE_BREAKPOINT;
        let spatial = self.tokens.motion.spatial_enabled;
        let total = if spatial {
            oxideterm_gpui_ui::motion::scaled_duration(&self.tokens, visual::APP_LOCK_EXIT_BASE_MS)
        } else {
            oxideterm_gpui_ui::motion::exit_duration(
                &self.tokens,
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            )
        };
        let t = match self.unlock_anim_started {
            Some(started) if !total.is_zero() => {
                (started.elapsed().as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 1.0,
        };
        if t < 1.0 {
            window.request_animation_frame();
        }
        let exit = visual::app_lock_exit_frame(t, spatial);
        let lock_hero = self.hero(false, wide, exit.padlock, false, controls);

        div()
            .absolute()
            .inset_0()
            .opacity(exit.curtain_opacity)
            .child(
                oxideterm_gpui_ui::apply_ui_font(
                    div()
                        .size_full()
                        .relative()
                        .flex()
                        .flex_col()
                        .bg(rgb(self.tokens.ui.bg))
                        .text_color(rgb(self.tokens.ui.text)),
                    &self.settings.appearance.ui_font_family,
                )
                .child(visual::render_lock_screen_backdrop(self.tokens.ui))
                .when_some(titlebar, |root, bar| root.child(bar))
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(px(32.0))
                        .py(px(28.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .justify_center()
                                .relative()
                                .top(px(exit.curtain_offset_y))
                                .child(lock_hero),
                        ),
                ),
            )
            .into_any_element()
    }
}
