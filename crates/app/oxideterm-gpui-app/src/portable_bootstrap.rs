// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Startup gate for the portable keystore and the installed credential vault.

use std::ops::Range;

use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Element, ElementId, FocusHandle, Focusable,
    GlobalElementId, InputHandler, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, ParentElement, Pixels, Render, SharedString, Styled,
    StyledImage, Task, UTF16Selection, Window, WindowDecorations, div, prelude::FluentBuilder, px,
    relative, rgb, rgba, svg,
};
use oxideterm_editor_core::utf16::utf16_offset_for_char_index;
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_gpui_ui::text_input::{
    TextInputViewport, text_input_visual_range, text_input_with_viewport,
};
use oxideterm_gpui_ui::{
    ButtonTone, TextInputView, apply_ui_font, button, text_input_anchor_probe,
};
use oxideterm_i18n::I18n;
use oxideterm_portable_runtime::{PortableBootstrapStatus, PortableStatusSnapshot};
use oxideterm_secret_store::vault::{self, VaultBootstrapStatus, VaultError, VaultStatusSnapshot};
use oxideterm_settings::{AppIconVariant, PersistedSettings, WindowUiState};
use oxideterm_theme::ThemeTokens;
use zeroize::{Zeroize, Zeroizing};

use crate::single_instance::SingleInstanceReceiver;
use crate::workspace::{
    locale_from_settings, lock_screen_visual, portable_bootstrap_tokens_from_settings,
};

const BOOTSTRAP_CONSOLE_WIDE_WIDTH: f32 = 860.0;
const BOOTSTRAP_CONSOLE_NARROW_WIDTH: f32 = 460.0;
const BOOTSTRAP_CONSOLE_WIDE_BREAKPOINT: f32 = 860.0;
const BOOTSTRAP_CHAMBER_WIDE_RATIO: f32 = 0.38;
const BOOTSTRAP_BRAND_ICON_SIZE: f32 = 22.0;

#[derive(Clone, Copy, Eq, PartialEq)]
enum BootstrapInput {
    Password,
    ConfirmPassword,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum BootstrapAction {
    CreatePortable,
    UnlockPortable,
    CreateVault,
    UnlockVault,
    RetryOsKeychain,
}

impl BootstrapAction {
    fn is_setup(self) -> bool {
        matches!(self, Self::CreatePortable | Self::CreateVault)
    }

    fn run(self, password: &str) -> anyhow::Result<()> {
        use oxideterm_portable_runtime::keystore;
        match self {
            Self::CreatePortable => keystore::create_portable_keystore(password)?,
            Self::UnlockPortable => keystore::unlock_portable_keystore(password)?,
            Self::CreateVault => vault::create_password_vault(password).map(|_| ())?,
            Self::UnlockVault => vault::unlock_with_password(password).map(|_| ())?,
            Self::RetryOsKeychain => vault::retry_os_unlock().map(|_| ())?,
        }
        Ok(())
    }
}

struct BootstrapLaunch {
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    desktop_presence_menu: oxideterm_desktop_presence::DesktopPresenceMenu,
    single_instance_rx: Option<SingleInstanceReceiver>,
    window_ui: WindowUiState,
}

/// Owns password drafts until the background unlock task takes them.
///
/// This type intentionally has no `Debug` implementation. Both drafts zeroize
/// on replacement, successful handoff, window closure, and entity release.
struct BootstrapWindow {
    action: BootstrapAction,
    portable_status: Option<PortableStatusSnapshot>,
    title: SharedString,
    i18n: I18n,
    tokens: ThemeTokens,
    ui_font_family: String,
    app_icon: AppIconVariant,
    focus_handle: FocusHandle,
    active_input: BootstrapInput,
    password: Zeroizing<String>,
    confirm_password: Zeroizing<String>,
    selection: Range<usize>,
    selection_reversed: bool,
    input_viewports: [TextInputViewport; 2],
    drag_anchor: Option<usize>,
    password_bounds: Option<Bounds<Pixels>>,
    confirm_password_bounds: Option<Bounds<Pixels>>,
    error: Option<String>,
    launch: Option<BootstrapLaunch>,
    action_task: Option<Task<()>>,
}

pub(crate) fn portable_startup_requires_bootstrap(status: PortableBootstrapStatus) -> bool {
    matches!(
        status,
        PortableBootstrapStatus::NeedsSetup | PortableBootstrapStatus::Locked
    )
}

pub(crate) fn open_portable_bootstrap_window(
    cx: &mut App,
    status: PortableStatusSnapshot,
    settings: PersistedSettings,
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    desktop_presence_menu: oxideterm_desktop_presence::DesktopPresenceMenu,
    single_instance_rx: Option<SingleInstanceReceiver>,
) -> anyhow::Result<Task<anyhow::Result<()>>> {
    let action = match status.status {
        PortableBootstrapStatus::NeedsSetup => BootstrapAction::CreatePortable,
        PortableBootstrapStatus::Locked => BootstrapAction::UnlockPortable,
        _ => anyhow::bail!("portable keystore does not require bootstrap"),
    };
    open_bootstrap_window(
        cx,
        action,
        Some(status),
        settings,
        native_connection_launch,
        desktop_presence_menu,
        single_instance_rx,
    )
}

pub(crate) fn vault_startup_requires_bootstrap(status: VaultBootstrapStatus) -> bool {
    status != VaultBootstrapStatus::Ready
}

pub(crate) fn open_vault_bootstrap_window(
    cx: &mut App,
    status: VaultStatusSnapshot,
    settings: PersistedSettings,
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    desktop_presence_menu: oxideterm_desktop_presence::DesktopPresenceMenu,
    single_instance_rx: Option<SingleInstanceReceiver>,
) -> anyhow::Result<Task<anyhow::Result<()>>> {
    let action = match status.bootstrap_status {
        VaultBootstrapStatus::NeedsPasswordSetup => BootstrapAction::CreateVault,
        VaultBootstrapStatus::Locked => BootstrapAction::UnlockVault,
        VaultBootstrapStatus::OsKeychainUnavailable => BootstrapAction::RetryOsKeychain,
        VaultBootstrapStatus::Ready => anyhow::bail!("credential vault is already ready"),
    };
    open_bootstrap_window(
        cx,
        action,
        None,
        settings,
        native_connection_launch,
        desktop_presence_menu,
        single_instance_rx,
    )
}

fn open_bootstrap_window(
    cx: &mut App,
    action: BootstrapAction,
    portable_status: Option<PortableStatusSnapshot>,
    settings: PersistedSettings,
    native_connection_launch: Option<oxideterm_ssh_launch::NativeConnectionHandoff>,
    desktop_presence_menu: oxideterm_desktop_presence::DesktopPresenceMenu,
    single_instance_rx: Option<SingleInstanceReceiver>,
) -> anyhow::Result<Task<anyhow::Result<()>>> {
    let window_ui = settings.window_ui.clone();
    let bounds = crate::default_window_bounds(cx);
    let mut options = crate::platform::window_options(bounds);
    // The workspace paints its own title bar. The bootstrap window instead
    // uses system decorations so close/minimize remain available before the
    // full workspace and its title-bar owner exist.
    options.window_decorations = Some(WindowDecorations::Server);
    if let Some(titlebar) = options.titlebar.as_mut() {
        titlebar.title = Some(SharedString::from("OxideTerm"));
        titlebar.appears_transparent = false;
        titlebar.traffic_light_position = None;
    }

    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| {
            BootstrapWindow::new(
                action,
                portable_status,
                settings,
                BootstrapLaunch {
                    native_connection_launch,
                    desktop_presence_menu,
                    single_instance_rx,
                    window_ui,
                },
                window,
                cx,
            )
        })
    });
    Ok(cx.spawn(async move |_| opening.await.map(|_| ())))
}

impl BootstrapWindow {
    fn new(
        action: BootstrapAction,
        portable_status: Option<PortableStatusSnapshot>,
        settings: PersistedSettings,
        launch: BootstrapLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let i18n = I18n::new(locale_from_settings(settings.general.language));
        let title = SharedString::from(i18n.t(if portable_status.is_some() {
            "portable_bootstrap.title"
        } else {
            "vault_bootstrap.title"
        }));
        window.set_window_title(&title);
        Self {
            action,
            portable_status,
            title,
            i18n,
            tokens: portable_bootstrap_tokens_from_settings(
                &settings,
                matches!(
                    window.appearance(),
                    gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
                ),
            ),
            ui_font_family: settings.appearance.ui_font_family.clone(),
            app_icon: settings.appearance.app_icon,
            focus_handle,
            active_input: BootstrapInput::Password,
            password: Zeroizing::new(String::new()),
            confirm_password: Zeroizing::new(String::new()),
            selection: 0..0,
            selection_reversed: false,
            input_viewports: Default::default(),
            drag_anchor: None,
            password_bounds: None,
            confirm_password_bounds: None,
            error: None,
            launch: Some(launch),
            action_task: None,
        }
    }

    fn accepts_input(&self) -> bool {
        self.action != BootstrapAction::RetryOsKeychain && self.action_task.is_none()
    }

    fn input_value(&self, input: BootstrapInput) -> &str {
        match input {
            BootstrapInput::Password => self.password.as_str(),
            BootstrapInput::ConfirmPassword => self.confirm_password.as_str(),
        }
    }

    fn input_value_mut(&mut self, input: BootstrapInput) -> &mut String {
        match input {
            BootstrapInput::Password => &mut self.password,
            BootstrapInput::ConfirmPassword => &mut self.confirm_password,
        }
    }

    fn input_viewport(&self, input: BootstrapInput) -> &TextInputViewport {
        &self.input_viewports[match input {
            BootstrapInput::Password => 0,
            BootstrapInput::ConfirmPassword => 1,
        }]
    }

    fn input_index_for_position(
        &self,
        input: BootstrapInput,
        position: gpui::Point<Pixels>,
    ) -> Option<usize> {
        let byte = self
            .input_viewport(input)
            .byte_index_for_position(position)?;
        Some(utf16_offset_for_char_index(
            self.input_value(input),
            byte / '•'.len_utf8(),
        ))
    }

    fn focus_input(&mut self, input: BootstrapInput, window: &mut Window, cx: &mut Context<Self>) {
        self.active_input = input;
        self.drag_anchor = None;
        let end = self.input_value(input).encode_utf16().count();
        self.selection = end..end;
        self.selection_reversed = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn replace_active_text(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_input() {
            return;
        }
        let value_len = self.input_value(self.active_input).encode_utf16().count();
        let range = replacement_range.unwrap_or_else(|| self.selection.clone());
        let clamped = range.start.min(value_len)..range.end.min(value_len);
        let inserted_len = text.encode_utf16().count();
        replace_utf16(
            self.input_value_mut(self.active_input),
            clamped.clone(),
            text,
        );
        let inserted_range = clamped.start..clamped.start + inserted_len;
        self.selection = inserted_range.end..inserted_range.end;
        self.selection_reversed = false;
        cx.notify();
    }

    fn delete_backward(&mut self, cx: &mut Context<Self>) {
        if self.selection.start != self.selection.end {
            self.replace_active_text(None, "", cx);
            return;
        }
        let caret = self.selection.start;
        if caret == 0 {
            return;
        }
        let value = self.input_value(self.active_input);
        let previous = previous_utf16_boundary(value, caret);
        self.replace_active_text(Some(previous..caret), "", cx);
    }

    fn paste_item(&mut self, item: gpui::ClipboardItem, cx: &mut Context<Self>) {
        if !self.accepts_input() {
            return;
        }
        let Some(text) = item.into_text() else {
            return;
        };
        let clipboard_text = Zeroizing::new(text);
        // Browser password inputs are single-line. Keep that contract while
        // zeroizing both the clipboard copy and its normalized replacement.
        let normalized = Zeroizing::new(clipboard_text.replace(['\r', '\n'], ""));
        self.replace_active_text(None, normalized.as_str(), cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.action_task.is_some() || (self.accepts_input() && self.password.is_empty()) {
            return;
        }
        if self.action.is_setup() && self.password.encode_utf16().count() < 6 {
            self.error = Some(self.i18n.t("portable_bootstrap.password_too_short"));
            cx.notify();
            return;
        }
        if self.action.is_setup() && self.password != self.confirm_password {
            self.error = Some(self.i18n.t("portable_bootstrap.password_mismatch"));
            cx.notify();
            return;
        }

        let password = std::mem::replace(&mut self.password, Zeroizing::new(String::new()));
        self.confirm_password.zeroize();
        self.selection = 0..0;
        self.error = None;
        let action = self.action;
        let window_handle = window.window_handle();

        // Argon2 deliberately consumes substantial CPU and memory. The secret
        // moves into one bounded background task and is zeroized when it exits.
        let keystore_task = cx
            .background_executor()
            .spawn(async move { action.run(password.as_str()) });
        self.action_task = Some(cx.spawn(async move |weak, cx| {
            let result = keystore_task.await;
            let _ = cx.update_window(window_handle, |_root, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.finish_action(result, window, cx);
                });
            });
        }));
        cx.notify();
    }

    fn finish_action(
        &mut self,
        result: anyhow::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.action_task = None;
        let Err(error) = result else {
            let Some(launch) = self.launch.take() else {
                self.error = Some(self.i18n.t("vault_bootstrap.restart_required"));
                cx.notify();
                return;
            };
            let opening = crate::open_main_workspace_window(
                cx,
                launch.native_connection_launch,
                launch.desktop_presence_menu,
                launch.single_instance_rx,
                launch.window_ui,
                // Bootstrap may have changed the active store or unlocked the vault.
                None,
            );
            let window_handle = window.window_handle();
            self.action_task = Some(cx.spawn(async move |weak, cx| {
                let result = opening.await;
                let _ = cx.update_window(window_handle, |_root, window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.action_task = None;
                        match result {
                            Ok(()) => {
                                if let Err(error) = crate::confirm_update_after_initial_workspace() {
                                    tracing::warn!(error = %error, "failed to confirm the applied update");
                                }
                                window.remove_window();
                            }
                            Err(error) => {
                                this.error = Some(error.to_string());
                                cx.notify();
                            }
                        }
                    });
                });
            }));
            cx.notify();
            return;
        };

        self.error = Some(match error.downcast_ref::<VaultError>() {
            Some(VaultError::InvalidPassword) => self
                .i18n
                .t("settings_view.general.app_lock_incorrect_password"),
            Some(VaultError::OsKeychainUnavailable) => self.i18n.t("vault_bootstrap.retry_failed"),
            _ => error.to_string(),
        });
        if self.accepts_input() {
            self.focus_input(BootstrapInput::Password, window, cx);
        } else {
            cx.notify();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.action_task.is_some() {
            cx.stop_propagation();
            return;
        }

        #[cfg(target_os = "macos")]
        if self.accepts_input()
            && self.focus_handle.is_focused(window)
            && let Some(text) = crate::platform::password_key_text(&event.keystroke)
        {
            self.replace_active_text(None, text, cx);
            cx.stop_propagation();
            return;
        }

        let modifiers = event.keystroke.modifiers;
        let text_edit_modifier = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.platform || modifiers.control
        };
        if text_edit_modifier {
            match event.keystroke.key.as_str() {
                "a" => {
                    let end = self.input_value(self.active_input).encode_utf16().count();
                    self.selection = 0..end;
                    self.selection_reversed = false;
                    cx.stop_propagation();
                    cx.notify();
                }
                // Passwords must never leave the bootstrap owner via
                // an ordinary copy or cut action.
                "c" | "x" => cx.stop_propagation(),
                _ => {}
            }
            return;
        }

        match event.keystroke.key.as_str() {
            "backspace" => {
                self.delete_backward(cx);
                cx.stop_propagation();
            }
            "tab" if self.action.is_setup() => {
                let next = if self.active_input == BootstrapInput::Password {
                    BootstrapInput::ConfirmPassword
                } else {
                    BootstrapInput::Password
                };
                self.focus_input(next, window, cx);
                cx.stop_propagation();
            }
            "enter" => {
                self.submit(window, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn render_password_input(
        &self,
        input: BootstrapInput,
        label_key: &str,
        placeholder_key: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let modern = self.tokens.is_modern_shell();
        let control_radius = if modern {
            self.tokens.radii.modern_scaled(10.0, 12.0)
        } else {
            self.tokens.radii.md
        };
        let focused = self.active_input == input;
        let entity = cx.entity();
        let input_id = match input {
            BootstrapInput::Password => 1,
            BootstrapInput::ConfirmPassword => 2,
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(self.i18n.t(label_key)),
            )
            .child(text_input_anchor_probe(
                oxideterm_gpui_ui::text_input::TextInputAnchorId(input_id),
                text_input_with_viewport(
                    &self.tokens,
                    TextInputView {
                        value: self.input_value(input),
                        placeholder: self.i18n.t(placeholder_key),
                        focused,
                        caret_visible: focused,
                        secret: true,
                        selected_all: false,
                        selected_range: focused.then(|| self.selection.clone()),
                        marked_text: None,
                    },
                    self.input_viewport(input),
                    focused.then_some(if self.selection_reversed {
                        self.selection.start
                    } else {
                        self.selection.end
                    }),
                )
                .w_full()
                .when(modern, |field| {
                    field
                        .h(px(38.0))
                        .px(px(14.0))
                        .rounded(px(control_radius))
                })
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        this.focus_input(input, window, cx);
                        let index = this
                            .input_index_for_position(input, event.position)
                            .unwrap_or(this.selection.end);
                        this.selection = index..index;
                        this.selection_reversed = false;
                        this.drag_anchor = Some(index);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(cx.listener(
                    move |this, event: &gpui::MouseMoveEvent, _window, cx| {
                        if event.pressed_button == Some(MouseButton::Left)
                            && this.active_input == input
                            && let Some(anchor) = this.drag_anchor
                            && let Some(index) =
                                this.input_index_for_position(input, event.position)
                        {
                            this.selection = anchor.min(index)..anchor.max(index);
                            this.selection_reversed = index < anchor;
                            cx.notify();
                            cx.stop_propagation();
                        }
                    },
                )),
                move |anchor, _window, cx| {
                    let _ = entity.update(cx, |this, _cx| match input {
                        BootstrapInput::Password => {
                            this.password_bounds = Some(anchor.bounds);
                        }
                        BootstrapInput::ConfirmPassword => {
                            this.confirm_password_bounds = Some(anchor.bounds);
                        }
                    });
                },
            ))
    }

    fn render_path_item(
        &self,
        icon: LucideIcon,
        label_key: &str,
        value: String,
    ) -> impl IntoElement {
        let text_size = self.tokens.metrics.ui_text_xs;
        div()
            .w_full()
            .min_w(px(0.0))
            .px(px(12.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        svg()
                            .path(icon.path())
                            .size(px(12.0))
                            .flex_none()
                            .text_color(rgb(self.tokens.ui.text_muted)),
                    )
                    .child(
                        div()
                            .text_size(px(text_size))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t(label_key)),
                    ),
            )
            // Wrap full filesystem paths across lines so neither data_dir nor
            // keystore_path is silently clipped on narrower windows or deep drives.
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .font_family(SharedString::from(
                        self.tokens.metrics.markdown_code_font_family,
                    ))
                    .text_size(px(text_size))
                    .line_height(px(text_size + 5.0))
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(value),
            )
    }

    fn render_portable_paths_card(&self, status: &PortableStatusSnapshot) -> impl IntoElement {
        let modern = self.tokens.is_modern_shell();
        let divider_color = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(self.tokens.ui.border)
        };
        div()
            .w_full()
            .min_w(px(0.0))
            .rounded(px(if modern {
                self.tokens.radii.modern_row()
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.border)
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.bg_sunken)
            })
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.render_path_item(
                LucideIcon::Folder,
                "portable_bootstrap.data_dir_label",
                status.data_dir.clone(),
            ))
            .child(div().w_full().h(px(1.0)).bg(divider_color))
            .child(
                self.render_path_item(
                    LucideIcon::FileLock,
                    "portable_bootstrap.keystore_path_label",
                    status
                        .keystore_path
                        .clone()
                        .unwrap_or_else(|| self.i18n.t("portable_bootstrap.keystore_pending")),
                ),
            )
    }
}

impl Focusable for BootstrapWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BootstrapWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let setup = self.action.is_setup();
        let pending = self.action_task.is_some();
        let description = match self.action {
            BootstrapAction::CreatePortable => self.i18n.t("portable_bootstrap.setup_description"),
            BootstrapAction::UnlockPortable => self.i18n.t("portable_bootstrap.unlock_description"),
            BootstrapAction::CreateVault => self.i18n.t("vault_bootstrap.setup_description"),
            BootstrapAction::UnlockVault => self.i18n.t("vault_bootstrap.unlock_description"),
            BootstrapAction::RetryOsKeychain => self.i18n.t("vault_bootstrap.retry_description"),
        };
        let submit_label = match (self.action, pending) {
            (BootstrapAction::CreatePortable | BootstrapAction::CreateVault, false) => {
                self.i18n.t("portable_bootstrap.setup_submit")
            }
            (BootstrapAction::UnlockPortable | BootstrapAction::UnlockVault, false) => {
                self.i18n.t("portable_bootstrap.unlock_submit")
            }
            (BootstrapAction::RetryOsKeychain, false) => {
                self.i18n.t("vault_bootstrap.retry_submit")
            }
            (BootstrapAction::RetryOsKeychain, true) => {
                self.i18n.t("vault_bootstrap.retry_pending")
            }
            (BootstrapAction::CreatePortable, true) => {
                self.i18n.t("portable_bootstrap.setup_pending")
            }
            (BootstrapAction::UnlockPortable, true) => {
                self.i18n.t("portable_bootstrap.unlock_pending")
            }
            (BootstrapAction::CreateVault, true) => self.i18n.t("vault_bootstrap.setup_pending"),
            (BootstrapAction::UnlockVault, true) => self.i18n.t("vault_bootstrap.unlock_pending"),
        };
        let modern = self.tokens.is_modern_shell();
        let control_radius = if modern {
            self.tokens.radii.modern_scaled(10.0, 12.0)
        } else {
            self.tokens.radii.md
        };
        let submit_disabled = pending || (self.accepts_input() && self.password.is_empty());
        let submit = button(&self.tokens, submit_label, ButtonTone::Primary)
            .w_full()
            .h(px(if modern { 38.0 } else { 36.0 }))
            .justify_center()
            .when(modern, |button| button.rounded(px(control_radius)))
            .opacity(if submit_disabled { 0.55 } else { 1.0 })
            .when(!pending, |button| {
                button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        this.submit(window, cx);
                        cx.stop_propagation();
                    }),
                )
            });

        let mut form = div().w_full().flex().flex_col().gap(px(14.0));
        if self.action != BootstrapAction::RetryOsKeychain {
            form = form.child(self.render_password_input(
                BootstrapInput::Password,
                if self.portable_status.is_some() {
                    "portable_bootstrap.password_label"
                } else {
                    "vault_bootstrap.password_label"
                },
                "portable_bootstrap.password_placeholder",
                cx,
            ));
        }
        if setup {
            form = form.child(self.render_password_input(
                BootstrapInput::ConfirmPassword,
                if self.portable_status.is_some() {
                    "portable_bootstrap.confirm_password_label"
                } else {
                    "vault_bootstrap.confirm_password_label"
                },
                "portable_bootstrap.confirm_password_placeholder",
                cx,
            ));
        }
        if let Some(error) = self.error.clone() {
            form = form.child(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.error << 8) | 0x4d))
                    .bg(rgba((self.tokens.ui.error << 8) | 0x1a))
                    .px(px(10.0))
                    .py(px(8.0))
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        svg()
                            .path(LucideIcon::AlertCircle.path())
                            .size(px(14.0))
                            .mt(px(2.0))
                            .flex_none()
                            .text_color(rgb(self.tokens.ui.error)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(self.tokens.ui.error))
                            .child(error),
                    ),
            );
        }
        form = form.child(submit);

        let wide = f32::from(window.viewport_size().width) >= BOOTSTRAP_CONSOLE_WIDE_BREAKPOINT;
        let padlock = if self.error.is_some() {
            lock_screen_visual::PadlockVisual::settled_error()
        } else {
            lock_screen_visual::PadlockVisual::settled_locked()
        };
        let padlock_size = if wide {
            lock_screen_visual::APP_LOCK_CHAMBER_SIZE_WIDE
        } else {
            88.0
        };
        let icon_source = crate::app_icon::app_icon_trimmed_source_sized(
            self.app_icon,
            BOOTSTRAP_BRAND_ICON_SIZE,
        );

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
                    .w(relative(BOOTSTRAP_CHAMBER_WIDE_RATIO))
                    .flex_none()
                    .border_r_1()
                    .border_color(seam_color)
            })
            .when(!wide, |chamber| {
                chamber
                    .w_full()
                    .border_b_1()
                    .border_color(seam_color)
            })
            .px(px(if wide { 28.0 } else { 24.0 }))
            .py(px(if wide { 28.0 } else { 20.0 }))
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(if wide { 16.0 } else { 12.0 }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .when(!wide, |row| row.justify_center())
                    .gap(px(8.0))
                    .child(
                        gpui::img(icon_source)
                            .size(px(BOOTSTRAP_BRAND_ICON_SIZE))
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
                    .child(lock_screen_visual::render_padlock_mechanism(
                        self.tokens.ui,
                        padlock_size,
                        padlock,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .when(!wide, |desc| desc.text_center())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .line_height(px(18.0))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(description),
            );

        let form_panel = div()
            .flex_1()
            .min_w(px(0.0))
            .px(px(if wide { 36.0 } else { 26.0 }))
            .py(px(if wide { 34.0 } else { 24.0 }))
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
                    .child(self.title.clone()),
            )
            .when_some(self.portable_status.as_ref(), |panel, status| {
                panel.child(self.render_portable_paths_card(status))
            })
            .child(form);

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

        let console = div()
            .w_full()
            .max_w(px(if wide {
                BOOTSTRAP_CONSOLE_WIDE_WIDTH
            } else {
                BOOTSTRAP_CONSOLE_NARROW_WIDTH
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
            // Clip child panels to the rounded silhouette; GPUI's overflow_hidden
            // only clips to a rectangular mask.
            .when(card_radius > 0.0, |card| card.clip_rounded())
            .flex()
            .when(wide, |card| card.flex_row())
            .when(!wide, |card| card.flex_col())
            .child(chamber)
            .child(form_panel);

        apply_ui_font(
            div()
                .id("bootstrap-window")
                .size_full()
                .relative()
                .bg(rgb(self.tokens.ui.bg))
                .text_color(rgb(self.tokens.ui.text)),
            &self.ui_font_family,
        )
        .track_focus(&self.focus_handle)
        .on_key_down(cx.listener(Self::handle_key_down))
        .on_action(cx.listener(|_this, _: &crate::Copy, _window, cx| {
            cx.stop_propagation();
        }))
        .on_action(cx.listener(|_this, _: &crate::Cut, _window, cx| {
            cx.stop_propagation();
        }))
        .on_action(cx.listener(|this, _: &crate::Paste, _window, cx| {
            if let Some(item) = cx.read_from_clipboard() {
                this.paste_item(item, cx);
            }
            cx.stop_propagation();
        }))
        .child(lock_screen_visual::render_lock_screen_backdrop(
            self.tokens.ui,
        ))
        .child(
            div()
                .size_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .px(px(32.0))
                .py(px(28.0))
                .child(console),
        )
        .when(self.accepts_input(), |root| {
            root.child(BootstrapInputElement {
                entity: cx.entity(),
                focus_handle: self.focus_handle.clone(),
            })
        })
    }
}

struct BootstrapInputElement {
    entity: gpui::Entity<BootstrapWindow>,
    focus_handle: FocusHandle,
}

impl Element for BootstrapInputElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = gpui::Style {
            size: gpui::Size {
                width: px(0.0).into(),
                height: px(0.0).into(),
            },
            ..Default::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(
            &self.focus_handle,
            BootstrapInputHandler {
                entity: self.entity.clone(),
            },
            cx,
        );
    }
}

struct BootstrapInputHandler {
    entity: gpui::Entity<BootstrapWindow>,
}

impl InputHandler for BootstrapInputHandler {
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        Some(self.entity.update(cx, |this, _cx| UTF16Selection {
            range: this.selection.clone(),
            reversed: this.selection_reversed,
        }))
    }

    fn marked_text_range(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
        None
    }

    fn text_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<String> {
        // Password controls accept replacement events but never return their
        // plaintext contents to the platform text service.
        None
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut App,
    ) {
        self.entity.update(cx, |this, cx| {
            this.replace_active_text(replacement_range, text, cx);
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut App) {}

    fn paste(&mut self, item: gpui::ClipboardItem, _: &mut Window, cx: &mut App) {
        self.entity.update(cx, |this, cx| this.paste_item(item, cx));
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.entity.update(cx, |this, _cx| {
            let bounds = match this.active_input {
                BootstrapInput::Password => this.password_bounds,
                BootstrapInput::ConfirmPassword => this.confirm_password_bounds,
            }?;
            let offset =
                text_input_visual_range(this.input_value(this.active_input), true, range_utf16).end;
            this.input_viewport(this.active_input)
                .caret_bounds_for_byte_index(
                    offset * '•'.len_utf8(),
                    px(this.tokens.metrics.form_caret_width),
                    px(this.tokens.metrics.form_caret_height),
                )
                .or(Some(bounds))
        })
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.entity.update(cx, |this, _cx| {
            this.input_index_for_position(this.active_input, point)
        })
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut App,
    ) -> gpui::TextInputConfiguration {
        gpui::TextInputConfiguration {
            secure: true,
            ..Default::default()
        }
    }
}

fn byte_index_for_utf16(value: &str, offset: usize) -> usize {
    let mut utf16_count = 0;
    for (byte_index, character) in value.char_indices() {
        if utf16_count >= offset {
            return byte_index;
        }
        utf16_count += character.len_utf16();
    }
    value.len()
}

fn replace_utf16(value: &mut String, range: Range<usize>, replacement: &str) {
    oxideterm_editor_core::utf16::replace_secret_utf16(value, Some(range), replacement);
}

fn previous_utf16_boundary(value: &str, offset: usize) -> usize {
    let byte_index = byte_index_for_utf16(value, offset);
    value[..byte_index]
        .chars()
        .next_back()
        .map(|character| offset.saturating_sub(character.len_utf16()))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_gate_blocks_only_locked_portable_states() {
        assert!(!portable_startup_requires_bootstrap(
            PortableBootstrapStatus::Disabled
        ));
        assert!(portable_startup_requires_bootstrap(
            PortableBootstrapStatus::NeedsSetup
        ));
        assert!(portable_startup_requires_bootstrap(
            PortableBootstrapStatus::Locked
        ));
        assert!(!portable_startup_requires_bootstrap(
            PortableBootstrapStatus::Unlocked
        ));
    }

    #[test]
    fn utf16_edits_preserve_multibyte_password_text() {
        let mut value = "a🔐b".to_string();
        replace_utf16(&mut value, 1..3, "密");

        assert_eq!(value, "a密b");
        assert_eq!(previous_utf16_boundary(&value, 2), 1);
    }
}
