use super::super::*;

use oxideterm_gpui_terminal::background_display_target;

struct BundledWorkspaceBackground {
    file_name: &'static str,
    bytes: &'static [u8],
}

// Bundled gallery assets are installed on startup and protected from user deletion.
const BUNDLED_WORKSPACE_BACKGROUNDS: &[BundledWorkspaceBackground] = &[
    BundledWorkspaceBackground {
        file_name: "oxide-ambient-v1.png",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/backgrounds/oxide-ambient-v1.png"
        )),
    },
    BundledWorkspaceBackground {
        file_name: "oxide-nocturne-v1.webp",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/backgrounds/oxide-nocturne-v1.webp"
        )),
    },
    BundledWorkspaceBackground {
        file_name: "oxide-verdant-v1.webp",
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/backgrounds/oxide-verdant-v1.webp"
        )),
    },
];

pub(in crate::workspace) fn ensure_bundled_workspace_backgrounds(
    settings_path: &Path,
) -> Result<()> {
    for background in BUNDLED_WORKSPACE_BACKGROUNDS {
        ensure_bundled_background_image(settings_path, background.file_name, background.bytes)?;
    }
    Ok(())
}

pub(in crate::workspace) fn is_bundled_workspace_background(
    settings_path: &Path,
    image_path: &Path,
) -> bool {
    let background_directory = background_images_directory(settings_path);
    BUNDLED_WORKSPACE_BACKGROUNDS
        .iter()
        .any(|background| image_path == background_directory.join(background.file_name))
}

impl WorkspaceApp {
    fn begin_theme_transition_from(&mut self, previous: ThemeTokens, cx: &mut Context<Self>) {
        if !self.tokens.motion.enabled || cx.reduce_motion() || previous.ui == self.tokens.ui {
            return;
        }

        let duration = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        if duration.is_zero() {
            return;
        }
        let target = self.tokens;
        self.interpolate_theme_colors(previous, target, 0.0);
        let started = cx.background_executor().now();
        // Only repaint UI colors via VSync in `advance_theme_transition`. Persistence,
        // plugin events and terminal target palettes are applied once beforehand, while
        // terminal panes interpolate their own view themes independently.
        self.theme_transition = Some(ThemeTransitionState {
            from: previous,
            to: target,
            started,
            duration,
        });
        cx.notify();
    }

    pub(in crate::workspace) fn edit_settings_with_theme_transition(
        &mut self,
        edit: impl FnOnce(&mut PersistedSettings),
        cx: &mut Context<Self>,
    ) {
        self.settle_expired_theme_transition(cx);
        let previous = self.tokens;
        self.edit_settings(edit, cx);
        self.begin_theme_transition_from(previous, cx);
    }

    fn settle_expired_theme_transition(&mut self, cx: &App) -> bool {
        let Some(transition) = self.theme_transition else {
            return false;
        };
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(transition.started);
        if elapsed >= transition.duration {
            self.interpolate_theme_colors(transition.from, transition.to, 1.0);
            self.theme_transition = None;
            false
        } else {
            true
        }
    }

    pub(in crate::workspace) fn advance_theme_transition(&mut self, window: &mut Window, cx: &App) {
        let Some(transition) = self.theme_transition else {
            return;
        };
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(transition.started);
        let progress = if transition.duration.is_zero() {
            1.0
        } else {
            (elapsed.as_secs_f32() / transition.duration.as_secs_f32()).min(1.0)
        };
        // Match the background crossfade's smooth start and finish.
        let eased = progress * progress * (3.0 - 2.0 * progress);
        self.interpolate_theme_colors(transition.from, transition.to, eased);
        if progress >= 1.0 {
            self.theme_transition = None;
            // Force cached descendant views (Settings, Welcome, AI, Host Tools)
            // to repaint with the final settled palette.
            window.on_next_frame(|window, _| window.refresh());
        } else {
            // `request_animation_frame` only marks `WorkspaceShell` dirty; refresh the
            // window on the next frame so cached descendant views inside the Modern
            // sheet also interpolate smoothly on every VSync tick.
            window.request_animation_frame();
            window.on_next_frame(|window, _| window.refresh());
        }
    }

    pub(in crate::workspace) fn toggle_titlebar_theme(&mut self, cx: &mut Context<Self>) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        if self.settle_expired_theme_transition(cx) {
            return;
        }
        match oxideterm_settings_model::next_appearance_scheme(
            self.settings_store.settings(),
            self.system_dark,
        ) {
            Ok(scheme) => self.change_appearance_mode(Some(scheme), cx),
            Err(error) => self.show_appearance_scheme_error(error, cx),
        }
    }

    pub(in crate::workspace) fn show_appearance_scheme_error(
        &mut self,
        error: oxideterm_settings_model::AppearanceSchemeError,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_settings_model::AppearanceSchemeError;
        let (message, scheme) = match error {
            AppearanceSchemeError::Unassigned => (
                self.i18n.t("settings_view.appearance.legacy_scheme_hint"),
                None,
            ),
            AppearanceSchemeError::Identical => (
                self.i18n.t("settings_view.appearance.schemes_identical"),
                self.settings_workspace.read(cx).appearance_edit_dark,
            ),
            AppearanceSchemeError::Unavailable(scheme) => (
                self.i18n
                    .t("settings_view.appearance.scheme_unavailable")
                    .replace(
                        "{{scheme}}",
                        &self.i18n.t(if scheme.is_dark() {
                            "settings_view.appearance.system_dark"
                        } else {
                            "settings_view.appearance.system_light"
                        }),
                    ),
                Some(scheme.is_dark()),
            ),
        };
        self.apply_workspace_overlay_intent(
            overlay::WorkspaceOverlayIntent::AppearanceSetup {
                notice: TerminalNotice {
                    title: message,
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Warning,
                },
                scheme,
                label: self.i18n.t("settings_view.appearance.configure_schemes"),
                workspace: cx.entity().downgrade(),
            },
            cx,
        );
    }

    fn validate_appearance_mode(
        &self,
        scheme: Option<oxideterm_settings::AppearanceScheme>,
    ) -> Result<(), oxideterm_settings_model::AppearanceSchemeError> {
        use oxideterm_settings::AppearanceScheme;
        for candidate in [AppearanceScheme::Light, AppearanceScheme::Dark] {
            if scheme.is_none_or(|scheme| scheme == candidate) {
                oxideterm_settings_model::validate_appearance_scheme(
                    self.settings_store.settings(),
                    candidate,
                )?;
            }
        }
        Ok(())
    }

    pub(in crate::workspace) fn change_appearance_mode(
        &mut self,
        scheme: Option<oxideterm_settings::AppearanceScheme>,
        cx: &mut Context<Self>,
    ) {
        if self.settle_expired_theme_transition(cx) {
            return;
        }
        if let Err(error) = self.validate_appearance_mode(scheme) {
            self.show_appearance_scheme_error(error, cx);
            return;
        }
        let appearance = &self.settings_store.settings().appearance;
        if match scheme {
            None => appearance.follow_system_appearance,
            Some(scheme) => {
                !appearance.follow_system_appearance && appearance.manual_scheme == Some(scheme)
            }
        } {
            return;
        }
        let previous = self.tokens;
        self.apply_appearance_mode(scheme, cx);
        self.begin_theme_transition_from(previous, cx);
    }

    fn interpolate_theme_colors(&mut self, from: ThemeTokens, to: ThemeTokens, progress: f32) {
        use oxideterm_gpui_ui::motion::lerp;
        self.tokens.ui = from.ui.interpolate(to.ui, progress);
        self.tokens.metrics.window_vibrancy_tint_alpha = lerp(
            from.metrics.window_vibrancy_tint_alpha,
            to.metrics.window_vibrancy_tint_alpha,
            progress,
        );
        self.tokens.metrics.panel_vibrancy_alpha = lerp(
            from.metrics.panel_vibrancy_alpha,
            to.metrics.panel_vibrancy_alpha,
            progress,
        );
        self.tokens.metrics.sidebar_vibrancy_alpha = lerp(
            from.metrics.sidebar_vibrancy_alpha,
            to.metrics.sidebar_vibrancy_alpha,
            progress,
        );
    }

    fn apply_appearance_mode(
        &mut self,
        scheme: Option<oxideterm_settings::AppearanceScheme>,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self.validate_appearance_mode(scheme) {
            self.show_appearance_scheme_error(error, cx);
            return;
        }
        self.edit_settings(
            |settings| oxideterm_settings_model::apply_appearance_mode(settings, scheme),
            cx,
        );
    }

    pub(in crate::workspace) fn sync_system_appearance(
        &mut self,
        appearance: gpui::WindowAppearance,
        cx: &mut Context<Self>,
    ) {
        let dark = matches!(
            appearance,
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        if self.system_dark == dark {
            return;
        }
        self.settle_expired_theme_transition(cx);
        let previous = self.tokens;
        let previous_theme = oxideterm_settings_model::ThemeTarget::Application
            .resolved_id(self.settings_store.settings(), self.system_dark)
            .to_string();
        self.system_dark = dark;
        self.theme_transition = None;
        let settings = self.settings_store.settings();
        self.tokens = tokens_from_settings(settings, dark);
        oxideterm_gpui_ui::app_prompt::sync_app_prompt_tokens(self.tokens, cx);
        self.active_background = settings.resolved_background(dark);
        // Appearance events update visual state without saving settings or resetting PTYs.
        let panes: Vec<_> = self
            .tab_host
            .read(cx)
            .panes()
            .iter()
            .map(|(id, pane)| (*id, pane.clone()))
            .collect();
        let layout = self.terminal_layout(cx);
        let (transparent, workbench_canvas_tint) = self.terminal_canvas_flags();
        let mut backgrounds = HashMap::new();
        for (id, pane) in panes {
            let key = layout
                .get(&id)
                .map_or("local_terminal", |(kind, _)| tab_background_key(kind));
            let background = backgrounds
                .entry(key)
                .or_insert_with(|| self.pane_background(key, cx))
                .clone();
            pane.update(cx, |pane, cx| {
                pane.set_appearance(
                    TerminalUiTheme::from_tokens(self.tokens),
                    background,
                    transparent,
                    workbench_canvas_tint,
                    cx,
                )
            });
        }
        self.sync_terminal_command_sender_appearance(cx);
        self.sync_search_editor_appearance(cx);
        self.apply_ide_runtime_settings_to_surfaces(cx);
        self.remote_desktop
            .update(cx, |desktops, cx| desktops.notify_panels(cx));
        let theme = oxideterm_settings_model::ThemeTarget::Application
            .resolved_id(self.settings_store.settings(), dark)
            .to_string();
        if theme != previous_theme {
            self.emit_native_plugin_event_to_subscribers(plugin_host::NATIVE_PLUGIN_APP_THEME_CHANGED_EVENT,
                serde_json::json!({ "theme": crate::workspace::plugin_lifecycle::native_plugin_theme_snapshot(&theme) }), cx);
        }
        self.begin_theme_transition_from(previous, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn render_workspace_window_background(
        &mut self,
        window_background: &Entity<window_shell::WorkspaceWindowBackgroundEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let background = self.window_background_preferences()?;
        Some(self.render_workspace_background_layer(window_background, background, window, cx))
    }

    pub(in crate::workspace) fn is_main_window(&self, window: &Window) -> bool {
        self.window_registry
            .handle_for_role(window_registry::WindowRole::Main)
            .is_some_and(|main| main.window_id() == window.window_handle().window_id())
    }

    pub(in crate::workspace) fn workbench_glass(&self, window: &Window) -> bool {
        // Detached windows have an opaque root and no native workbench backdrop.
        self.workbench_glass_enabled() && self.is_main_window(window)
    }

    pub(in crate::workspace) fn glass_page(&self, content: AnyElement) -> AnyElement {
        // The base must be outside the nested card budget.
        div()
            .size_full()
            .bg(oxideterm_gpui_ui::surface::in_app_frosted_glass_canvas_background(&self.tokens))
            .child(oxideterm_gpui_ui::surface::frosted_glass_page_surface(
                &self.tokens,
                content,
            ))
            .into_any_element()
    }

    pub(in crate::workspace) fn wrap_content_background(
        &mut self,
        window_background: &Entity<window_shell::WorkspaceWindowBackgroundEntity>,
        content: AnyElement,
        background_key: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if matches!(background_key, Some("terminal" | "local_terminal")) {
            return content;
        }
        let background = background_key.and_then(|key| self.terminal_background_preferences(key));
        let content = if background.is_some() || self.window_background_active() {
            oxideterm_gpui_ui::surface::tab_canvas_surface(&self.tokens, content)
        } else if self.workbench_glass(window) {
            self.glass_page(content)
        } else if self.native_vibrancy_active() && self.is_main_window(window) {
            // On macOS native vibrancy without in-app frosted glass, workspace-root
            // already paints `window_vibrancy_tint_alpha`. Budget nested cards and
            // grids (such as DataGrid and editors) without stacking a second base tint.
            oxideterm_gpui_ui::surface::frosted_glass_page_surface(&self.tokens, content)
        } else {
            content
        };
        let Some(background) = background else {
            return content;
        };
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            // A content-only wallpaper must not blend with the window's native glass.
            .bg(rgb(self.tokens.ui.bg))
            .child(self.render_workspace_background_layer(
                window_background,
                background,
                window,
                cx,
            ))
            .child(div().relative().size_full().child(content))
            .into_any_element()
    }

    fn render_workspace_background_layer(
        &mut self,
        window_background: &Entity<window_shell::WorkspaceWindowBackgroundEntity>,
        mut background: TerminalBackgroundPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let byte_limit = self.render_policy.image_cache_bytes;
        background.on_failure = Some(self.background_failure_handler(cx));
        window_background.update(cx, |window_background, cx| {
            window_background.cache.set_byte_limit(byte_limit);
            window_background.render_layer(background, window, cx)
        })
    }
}

impl window_shell::WorkspaceWindowBackgroundEntity {
    fn render_layer(
        &mut self,
        background: TerminalBackgroundPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let display = background_display_target(window.bounds().size, window.scale_factor());
        let image = if oxideterm_gpui_background::is_streaming_source(&background.path) {
            None
        } else {
            self.cache.render_background_image(&background, display)
        };
        self.drop_retired_images(Some(window), cx);
        if let Some(ready) = self.cache.take_completion() {
            self.decode_completion_task = Some(cx.spawn(async move |window_background, cx| {
                ready.await;
                let _ = window_background.update(cx, |window_background, cx| {
                    window_background.decode_completion_task = None;
                    if window_background.cache.drain_completed() {
                        window_background.drop_retired_images(None, cx);
                        cx.notify();
                    }
                });
            }));
        }
        oxideterm_gpui_background::background_layer(background, image, window, cx)
    }

    fn drop_retired_images(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        for image in self.cache.take_retired_images() {
            // RenderImage entries painted by gpui::img also stay in the atlas
            // until the app explicitly drops their image id.
            if let Some(window) = window.as_mut() {
                cx.drop_image(image, Some(*window));
            } else {
                cx.drop_image(image, None);
            }
        }
    }
}

pub(in crate::workspace) fn default_connections_path() -> PathBuf {
    default_settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("connections.json")
}

pub(in crate::workspace) fn default_saved_forwards_path() -> PathBuf {
    default_settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("forwards.json")
}

pub(in crate::workspace) fn default_session_tree_path() -> PathBuf {
    default_settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("session_tree.json")
}

pub(in crate::workspace) fn default_ai_conversations_path() -> PathBuf {
    default_settings_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("chat_history.redb")
}
