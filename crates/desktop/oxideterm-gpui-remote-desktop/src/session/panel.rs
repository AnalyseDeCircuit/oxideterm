// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnchoredPositionMode, AnyElement, Corner, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Render, ScrollEvent, WeakEntity, anchored, deferred, svg,
};
use oxideterm_gpui_ui::{
    ScrollableElement,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions, icon_button, toolbar_button,
    },
    context_menu::{
        ContextMenuActionableStyle, context_menu_action, context_menu_actionable_row,
        context_menu_backdrop, context_menu_event_boundary, context_menu_item_height_estimate,
        context_menu_separator_height_estimate,
    },
    dropdown_menu::{
        DropdownMenuItemKind, dropdown_menu_content, dropdown_menu_item, dropdown_menu_label,
        dropdown_menu_separator,
    },
    modal::overlay_content_boundary,
    select::{SelectAnchorId, select_anchor_probe},
    surface::{color_for_background, color_for_background_or_alpha},
};
use oxideterm_i18n::I18n;
use oxideterm_remote_desktop::REMOTE_DESKTOP_COMMON_RESOLUTIONS;

mod certificate;
mod keys_menu;
use super::*;
use crate::remote_desktop_surface_with_appearance;

const REMOTE_DESKTOP_BG_ACTIVE_PANEL_ALPHA: u32 = 0x66;
const REMOTE_DESKTOP_BG_ACTIVE_BORDER_ALPHA: u32 = 0x66;

#[derive(Clone)]
pub struct RemoteDesktopPanelAppearance {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
}

#[derive(Clone)]
pub enum DesktopWindowAction {
    FocusKeyboard(TabId),
    OpenKeyMappingSettings,
    Reconnect(TabId),
    Disconnect(TabId),
    DismissOverlays,
    CertificateSaveFailed,
    ShowCapabilityTooltip {
        text: String,
        position: Point<Pixels>,
    },
    ClearCapabilityTooltip,
}

type WindowActionHandler = Rc<dyn Fn(DesktopWindowAction, &mut Window, &mut App)>;

struct CapabilitySummary {
    locale: oxideterm_i18n::Locale,
    protocol: RemoteDesktopProtocol,
    capabilities: Option<NegotiatedCapabilities>,
    live: Option<(oxideterm_remote_desktop::VncPerformance, String, Rc<str>)>,
    label: String,
    tooltip: Rc<str>,
}

pub(super) struct DesktopChrome<'a> {
    capability_summary: &'a RefCell<Option<CapabilitySummary>>,
    pub(super) tokens: &'a ThemeTokens,
    pub(super) i18n: &'a I18n,
    pub(super) has_background: bool,
    desktops: Entity<RemoteDesktopWorkspaceEntity>,
    window_action: WindowActionHandler,
}

type DesktopAppearance = Box<dyn Fn(&App) -> Option<RemoteDesktopPanelAppearance>>;
type CertificateFont = Box<dyn Fn(&App) -> SharedString>;

pub struct RemoteDesktopPanelView {
    capability_summary: RefCell<Option<CapabilitySummary>>,
    _displays_changed: Subscription,
    session: WeakEntity<RemoteDesktopSessionEntity>,
    desktops: WeakEntity<RemoteDesktopWorkspaceEntity>,
    appearance: DesktopAppearance,
    certificate_font: CertificateFont,
    window_action: WindowActionHandler,
    _session_changed: Subscription,
}

impl RemoteDesktopPanelView {
    pub fn mount(
        session: &Entity<RemoteDesktopSessionEntity>,
        desktops: &Entity<RemoteDesktopWorkspaceEntity>,
        appearance: impl Fn(&App) -> Option<RemoteDesktopPanelAppearance> + 'static,
        certificate_font: impl Fn(&App) -> SharedString + 'static,
        window_action: impl Fn(DesktopWindowAction, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) {
        let panel = cx.new(|cx: &mut Context<Self>| {
            let session_changed = cx.observe(session, |_, _, cx| cx.notify());
            let owner = session.downgrade();
            let displays_changed = cx.observe_displays(move |_, cx| {
                let _ = owner.update(cx, |session, cx| {
                    if session.worker.is_some() {
                        session.sync_monitor_layout(cx);
                    }
                });
            });
            Self {
                capability_summary: RefCell::default(),
                _displays_changed: displays_changed,
                session: session.downgrade(),
                desktops: desktops.downgrade(),
                appearance: Box::new(appearance),
                certificate_font: Box::new(certificate_font),
                window_action: Rc::new(window_action),
                _session_changed: session_changed,
            }
        });
        session.update(cx, |session, _| session.panel = Some(panel));
    }
}

impl Render for RemoteDesktopPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(session), Some(desktops), Some(appearance)) = (
            self.session.upgrade(),
            self.desktops.upgrade(),
            (self.appearance)(cx),
        ) else {
            return div().into_any_element();
        };
        let tab_id = session.read(cx).tab_id;
        let resize_menu_open = desktops.read(cx).resize_menu_open(tab_id);

        let chrome = DesktopChrome {
            capability_summary: &self.capability_summary,
            tokens: &appearance.tokens,
            i18n: &appearance.i18n,
            has_background: appearance.has_background,
            desktops,
            window_action: self.window_action.clone(),
        };
        let certificate_dialog =
            session
                .read(cx)
                .certificate_prompt()
                .map(|(generation, challenge)| {
                    chrome.render_remote_desktop_certificate_dialog(
                        tab_id,
                        generation,
                        challenge,
                        self.certificate_font.as_ref(),
                        cx,
                    )
                });
        session.update(cx, |session, cx| {
            session.bind_local_clipboard(window, cx);
            chrome.render(session, window, cx, resize_menu_open, certificate_dialog)
        })
    }
}

impl DesktopChrome<'_> {
    /// Modern mode docks the remote desktop control bar at the top of the
    /// workbench sheet so it absorbs the top rounded corner and lets the
    /// framebuffer run full-bleed to the bottom edge.
    pub(super) fn bar_on_top(&self) -> bool {
        self.tokens.is_modern_shell()
    }

    /// Computes vertical popover placement and enter-motion direction so menus
    /// open downward from the Modern top bar and upward from the Classic footer.
    pub(super) fn bar_popover_layout(
        &self,
        anchor: oxideterm_gpui_ui::select::OverlayAnchor,
        menu_height: f32,
        gap: f32,
    ) -> (f32, f32, Point<f32>) {
        if self.bar_on_top() {
            (
                f32::from(anchor.bounds.bottom()) + gap,
                -4.0,
                gpui::point(0.5, 0.0),
            )
        } else {
            (
                f32::from(anchor.bounds.top()) - menu_height - gap,
                4.0,
                gpui::point(0.5, 1.0),
            )
        }
    }

    fn request(
        &self,
        action: DesktopWindowAction,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let action_handler = self.window_action.clone();
        move |_, window, cx| action_handler(action.clone(), window, cx)
    }

    fn render(
        &self,
        session: &RemoteDesktopSessionEntity,
        window: &mut Window,
        cx: &mut Context<RemoteDesktopSessionEntity>,
        resize_menu_open: bool,
        certificate_dialog: Option<AnyElement>,
    ) -> AnyElement {
        let tab_id = session.tab_id;
        let resize_session = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let scale_factor = Some(remote_desktop_scale_factor_percent(window.scale_factor()));
            let _ = resize_session.update(cx, |session, cx| {
                // Canvas geometry is final only after layout.
                if session.schedule_viewport_resize(scale_factor, cx) {
                    cx.notify();
                }
            });
        });
        let mut desktop = div()
            .id(("remote-desktop-surface", tab_id.0))
            .min_h(px(0.0))
            .flex_1()
            .relative()
            .on_hover(cx.listener(|session, hovered: &bool, window, cx| {
                if *hovered && window.is_window_active() {
                    session.sync_local_clipboard(cx);
                } else if !*hovered {
                    session.reset_local_pointer();
                }
            }))
            .child(remote_desktop_surface_with_appearance(
                self.tokens,
                &session.state,
                Some(session.geometry.clone()),
                Some(self.i18n),
                self.has_background,
            ))
            .on_mouse_move(cx.listener(|session, event: &MouseMoveEvent, window, cx| {
                let before = (session.state.cursor().x, session.state.cursor().y);
                session.handle_mouse_move(event.position, event.relative_delta);
                let cursor = session.state.cursor();
                if !session.cursor_repaint_pending
                    && (!session.state.local_cursor || session.pointer_is_captured())
                    && (cursor.visible || session.pointer_is_captured())
                    && before != (cursor.x, cursor.y)
                {
                    session.cursor_repaint_pending = true;
                    let owner = cx.entity().downgrade();
                    window.on_next_frame(move |_, cx| {
                        let _ = owner.update(cx, |session, cx| {
                            session.cursor_repaint_pending = false;
                            if let Some(panel) = &session.panel {
                                App::notify(cx, panel.entity_id());
                            }
                        });
                    });
                }
                cx.stop_propagation();
            }))
            .on_scroll(cx.listener(|session, event: &ScrollEvent, _window, cx| {
                if session.handle_wheel(event.position, &event.delta) {
                    cx.notify();
                }
                cx.stop_propagation();
            }));
        for button in [
            MouseButton::Left,
            MouseButton::Right,
            MouseButton::Middle,
            MouseButton::Navigate(gpui::NavigationDirection::Back),
            MouseButton::Navigate(gpui::NavigationDirection::Forward),
        ] {
            let Some(remote_button) = remote_desktop_mouse_button_from_gpui(button) else {
                continue;
            };
            let action = self.window_action.clone();
            let owner = cx.entity().downgrade();
            desktop = desktop
                .on_mouse_down(button, move |event: &MouseDownEvent, window, cx| {
                    if owner
                        .update(cx, |session, cx| {
                            session.sync_local_clipboard(cx);
                            let captured = session.capture_pointer(window, cx);
                            if session.handle_mouse_button(
                                event.position,
                                remote_button,
                                RemoteDesktopMouseButtonState::Pressed,
                            ) || captured
                            {
                                cx.notify();
                            }
                        })
                        .is_ok()
                    {
                        action(DesktopWindowAction::FocusKeyboard(tab_id), window, cx);
                    }
                    cx.stop_propagation();
                })
                .on_mouse_up(
                    button,
                    cx.listener(move |session, event: &MouseUpEvent, _window, cx| {
                        if session.handle_mouse_button(
                            event.position,
                            remote_button,
                            RemoteDesktopMouseButtonState::Released,
                        ) {
                            cx.notify();
                        }
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(move |session, _, _, cx| {
                        if session.release_mouse_button_out(remote_button) {
                            cx.notify();
                        }
                    }),
                );
        }
        let bar = self.render_remote_desktop_bar(session, resize_menu_open, cx);
        let root = div().size_full().min_h(px(0.0)).flex().flex_col();
        let root = if self.bar_on_top() {
            root.child(bar).child(desktop)
        } else {
            root.child(desktop).child(bar)
        };
        root.when(resize_menu_open, |surface| {
            surface.child(
                context_menu_backdrop()
                    .on_mouse_down(
                        MouseButton::Left,
                        self.request(DesktopWindowAction::DismissOverlays),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        self.request(DesktopWindowAction::DismissOverlays),
                    )
                    .child(self.render_remote_desktop_resize_menu(session, window, cx)),
            )
        })
        .when(session.keys_menu.open, |surface| {
            let dismiss = self.keys_menu_action(keys_menu::KeysMenuAction::Dismiss, cx);
            surface.child(
                context_menu_backdrop()
                    .on_mouse_down(MouseButton::Left, dismiss.clone())
                    .on_mouse_down(MouseButton::Right, dismiss)
                    .child(self.render_remote_desktop_keys_menu(session, window, cx)),
            )
        })
        .when(session.spice.usb_menu_open, |surface| {
            surface.child(
                context_menu_backdrop()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.close_spice_menus(cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| this.close_spice_menus(cx)),
                    )
                    .child(self.render_spice_usb_menu(session, window, cx)),
            )
        })
        .when(session.decode.menu_open, |surface| {
            surface.child(
                context_menu_backdrop()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.close_spice_menus(cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| this.close_spice_menus(cx)),
                    )
                    .child(self.render_display_menu(session, window, cx)),
            )
        })
        .children(certificate_dialog)
        .when(session.vnc_files.open, |surface| {
            surface.child(self.render_vnc_file_browser(
                session.vnc_files.clone(),
                session.vnc_file_upload_available(),
                session.vnc_file_download_available(),
                cx,
            ))
        })
        .into_any_element()
    }

    pub(super) fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub(super) fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let actionable = !(options.button.disabled || options.loading);
        toolbar_button(self.tokens, label, icon, options)
            .when(actionable, |button| {
                button.on_mouse_down(MouseButton::Left, listener)
            })
            .when(!actionable, |button| {
                button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
    }

    fn workspace_icon_action_button(
        &self,
        icon: LucideIcon,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        icon_button(
            self.tokens,
            Self::render_lucide_icon(icon, size, color),
            options,
        )
        .on_mouse_down(MouseButton::Left, listener)
    }

    fn remote_desktop_footer_action_button(
        &self,
        group_id: impl Into<SharedString>,
        icon: LucideIcon,
        label: String,
        disabled: bool,
        danger_hover: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.tokens.ui;
        let group_id: SharedString = group_id.into();
        let idle_color = if disabled {
            theme.text_muted
        } else {
            theme.text_secondary
        };
        let hover_color = if danger_hover {
            theme.error
        } else {
            theme.text
        };
        // Match sidebar session actions: keep the persistent footer calm at rest and
        // reveal the error tint for icon + label together only on hover.
        let hover_background = danger_hover.then(|| rgba((theme.error << 8) | 0x1a));
        let mut icon_element = svg()
            .path(icon.path())
            .size(px(12.0))
            .text_color(rgb(idle_color));
        if !disabled {
            icon_element = icon_element.group_hover(group_id.clone(), move |icon| {
                icon.text_color(rgb(hover_color))
            });
        }
        self.workspace_toolbar_action_button(
            label,
            Some(icon_element.into_any_element()),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                height: Some(24.0),
                padding_x: Some(8.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                text_color: Some(rgb(idle_color)),
                hover_text_color: (!disabled).then(|| rgb(hover_color)),
                hover_background,
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
        .id(group_id.clone())
        .group(group_id)
    }

    fn render_remote_desktop_resize_control(
        &self,
        tab_id: TabId,
        menu_open: bool,
        disabled: bool,
        fit_label: String,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let session = cx.entity().downgrade();
        let desktops = self.desktops.clone();
        let anchor_desktops = self.desktops.clone();
        let fit_button = self.remote_desktop_footer_action_button(
            format!("remote-desktop-fit-{}", tab_id.0),
            LucideIcon::Monitor,
            fit_label,
            disabled,
            false,
            cx.listener(move |this, _event, window, cx| {
                this.fit_current_viewport_immediately(
                    remote_desktop_scale_factor_percent(window.scale_factor()),
                    cx,
                );
                cx.stop_propagation();
            }),
        );
        let menu_button = self.workspace_icon_action_button(
            LucideIcon::ChevronDown,
            12.0,
            rgb(theme.text_secondary),
            IconButtonOptions {
                radius: ButtonRadius::Md,
                has_background: menu_open,
                ..IconButtonOptions::compact(24.0)
            },
            cx.listener(move |this, _event, _window, cx| {
                this.close_keys_menu(cx);
                desktops.update(cx, |desktops, _| desktops.toggle_resize_menu(tab_id));
                cx.stop_propagation();
                cx.notify();
            }),
        );
        let trigger = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .child(fit_button)
            .child(menu_button);

        // Keep the split-button bounds warm so the first menu open can be
        // placed above the footer without relying on pointer coordinates.
        select_anchor_probe(
            SelectAnchorId::RemoteDesktopResizeMenu(tab_id.0),
            trigger,
            move |anchor, _window, cx| {
                let open = anchor_desktops.read(cx).resize_menu_open(tab_id);
                let _ = session.update(cx, |session, cx| {
                    if session.resize_anchor.replace(anchor) != Some(anchor) && open {
                        cx.notify();
                    }
                });
            },
        )
        .into_any_element()
    }

    fn render_remote_desktop_resize_menu(
        &self,
        session: &RemoteDesktopSessionEntity,
        window: &Window,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let Some(anchor) = session.resize_anchor else {
            return div().into_any_element();
        };
        let desktops = self.desktops.clone();
        let snapshot = session.state.presentation();
        let disabled = session.uses_monitor_layout() || !session.resize_capability().is_supported();
        let follow_window_size = session.follow_window_size && !disabled;
        let current_size = snapshot.size;
        let viewport = window.viewport_size();
        let actionable_or_value_count = 4 + REMOTE_DESKTOP_COMMON_RESOLUTIONS.len();
        let menu_label_count = 2;
        let menu_separator_count = 2.0;
        let menu_height = context_menu_item_height_estimate(self.tokens)
            * (actionable_or_value_count + menu_label_count) as f32
            + context_menu_separator_height_estimate(self.tokens) * menu_separator_count
            + self.tokens.metrics.ui_menu_padding * 2.0;
        let (preferred_y, slide_y, origin) =
            self.bar_popover_layout(anchor, menu_height, REMOTE_DESKTOP_RESIZE_MENU_GAP);
        let placement = clamp_context_menu_position(
            f32::from(anchor.bounds.right()) - REMOTE_DESKTOP_RESIZE_MENU_WIDTH,
            preferred_y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            REMOTE_DESKTOP_RESIZE_MENU_WIDTH,
            menu_height,
            REMOTE_DESKTOP_RESIZE_MENU_VIEWPORT_PADDING,
        );
        let follow_item = dropdown_menu_item(
            self.tokens,
            self.i18n.t("remote_desktop.follow_window_size"),
            DropdownMenuItemKind::Checkbox(follow_window_size),
            false,
            disabled,
        );
        let mut menu = context_menu_event_boundary(
            dropdown_menu_content(self.tokens).w(px(REMOTE_DESKTOP_RESIZE_MENU_WIDTH)),
        )
        .child(menu_action(
            follow_item,
            disabled,
            false,
            oxideterm_gpui_ui::context_menu::ContextMenuActionableStyle::default(),
            cx.listener(move |this, _event, window, cx| {
                if this.set_follow_window_size(
                    !follow_window_size,
                    remote_desktop_scale_factor_percent(window.scale_factor()),
                    cx,
                ) {
                    cx.notify();
                }
            }),
        ))
        .child(menu_action(
            dropdown_menu_item(
                self.tokens,
                self.i18n.t("remote_desktop.stretch_to_fill"),
                DropdownMenuItemKind::Checkbox(session.state.stretch_to_fill),
                false,
                false,
            ),
            false,
            false,
            Default::default(),
            cx.listener(|this, _event, _window, cx| {
                this.state.stretch_to_fill = !this.state.stretch_to_fill;
                cx.notify();
            }),
        ))
        .child(menu_action(
            dropdown_menu_item(
                self.tokens,
                self.i18n.t("remote_desktop.local_cursor"),
                DropdownMenuItemKind::Checkbox(session.state.local_cursor),
                false,
                false,
            ),
            false,
            false,
            Default::default(),
            cx.listener(|this, _event, _window, cx| {
                this.state.local_cursor = !this.state.local_cursor;
                if this.state.local_cursor {
                    this.release_pointer();
                }
                cx.notify();
            }),
        ))
        .child(dropdown_menu_separator(self.tokens))
        .child(dropdown_menu_label(
            self.tokens,
            self.i18n.t("remote_desktop.current_remote_size"),
            false,
        ));
        let current_size_label = current_size
            .map(remote_desktop_resolution_label)
            .unwrap_or_else(|| self.i18n.t("remote_desktop.size_unavailable"));
        menu = menu
            .child(dropdown_menu_item(
                self.tokens,
                current_size_label,
                DropdownMenuItemKind::Plain,
                false,
                true,
            ))
            .child(dropdown_menu_separator(self.tokens))
            .child(dropdown_menu_label(
                self.tokens,
                self.i18n.t("remote_desktop.common_resolutions"),
                false,
            ));
        for size in REMOTE_DESKTOP_COMMON_RESOLUTIONS {
            let selected = !follow_window_size && current_size == Some(size);
            let item = dropdown_menu_item(
                self.tokens,
                remote_desktop_resolution_label(size),
                DropdownMenuItemKind::Radio(selected),
                false,
                disabled,
            );
            menu = menu.child(menu_action(
                item,
                disabled,
                false,
                oxideterm_gpui_ui::context_menu::ContextMenuActionableStyle::default(),
                {
                    let desktops = desktops.clone();
                    cx.listener(move |this, _event, window, cx| {
                        desktops.update(cx, |desktops, _| {
                            desktops.close_resize_menu();
                        });
                        this.request_preset_size(
                            size,
                            remote_desktop_scale_factor_percent(window.scale_factor()),
                            cx,
                        );
                        cx.notify();
                    })
                },
            ));
        }

        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    self.tokens,
                    "remote-desktop-resize-menu",
                    div().child(overlay_content_boundary(menu)),
                    slide_y,
                    origin,
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    fn render_remote_desktop_bar(
        &self,
        session: &RemoteDesktopSessionEntity,
        resize_menu_open: bool,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let tab_id = session.tab_id;
        let theme = self.tokens.ui;
        let snapshot = session.state.presentation();
        let status = snapshot.status;
        let status_color = remote_desktop_status_color(self.tokens, status);
        let reconnect_disabled = !remote_desktop_reconnect_enabled(status);
        let resize_capability = snapshot
            .negotiated_capabilities
            .as_ref()
            .map(|capabilities| capabilities.resize)
            .unwrap_or_else(|| {
                if session.provider.capabilities.resize {
                    NegotiatedCapabilityStatus::Unknown
                } else {
                    NegotiatedCapabilityStatus::Unsupported
                }
            });
        let resize_capability_label = match resize_capability {
            NegotiatedCapabilityStatus::Supported => {
                self.i18n.t("remote_desktop.fit_current_window")
            }
            NegotiatedCapabilityStatus::Unsupported => self.i18n.t("remote_desktop.resize_fixed"),
            NegotiatedCapabilityStatus::Unknown => self.i18n.t("remote_desktop.resize_unknown"),
        };
        let vnc_file_browser_available = session.vnc_file_browser_available();
        let show_capability_presentation = snapshot.negotiated_capabilities.is_some()
            || matches!(
                status,
                RemoteDesktopSessionStatus::Connecting
                    | RemoteDesktopSessionStatus::Reconnecting
                    | RemoteDesktopSessionStatus::Connected
            );
        let vnc_capability_presentation = if show_capability_presentation
            && matches!(
                snapshot.protocol,
                RemoteDesktopProtocol::Vnc | RemoteDesktopProtocol::Spice
            ) {
            let performance = session
                .vnc_performance
                .filter(|_| status == RemoteDesktopSessionStatus::Connected);
            let mut cache = self.capability_summary.borrow_mut();
            let locale = self.i18n.locale();
            if cache.as_ref().is_none_or(|old| {
                old.locale != locale
                    || old.protocol != snapshot.protocol
                    || old.capabilities.as_ref() != snapshot.negotiated_capabilities
            }) {
                let (label, tooltip) = if snapshot.protocol == RemoteDesktopProtocol::Vnc {
                    self.remote_desktop_vnc_capability_presentation(
                        snapshot.negotiated_capabilities,
                    )
                } else {
                    self.remote_desktop_spice_capability_presentation(
                        snapshot.negotiated_capabilities,
                    )
                };
                *cache = Some(CapabilitySummary {
                    locale,
                    protocol: snapshot.protocol,
                    capabilities: snapshot.negotiated_capabilities.cloned(),
                    live: None,
                    label,
                    tooltip: tooltip.into(),
                });
            }
            cache.as_mut().map(|item| {
                if let Some(stats) = performance {
                    if item.live.as_ref().is_none_or(|(old, _, _)| *old != stats) {
                        let (metrics, tooltip) =
                            self.vnc_metrics(stats, &item.label, &item.tooltip);
                        item.live = Some((stats, metrics, tooltip.into()));
                    }
                    if let Some((_, metrics, tooltip)) = &item.live {
                        return (metrics.clone(), tooltip.clone());
                    }
                }
                (item.label.clone(), item.tooltip.clone())
            })
        } else {
            None
        };
        let endpoint_text = format!(
            "{}:{}",
            session.profile.endpoint.host, session.profile.endpoint.port
        );
        let endpoint_text = oxideterm_gpui_ui::mask_if_privacy_endpoint(&endpoint_text);
        let label = format!("{} · {endpoint_text}", session.provider.name);

        let bar_on_top = self.bar_on_top();
        div()
            .flex_none()
            .h(px(oxideterm_gpui_ui::WORKSPACE_STATUS_BAR_HEIGHT))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .bg(color_for_background(
                if bar_on_top { theme.bg } else { theme.bg_panel },
                self.has_background,
                REMOTE_DESKTOP_BG_ACTIVE_PANEL_ALPHA,
            ))
            .when(bar_on_top, |bar| {
                bar.border_b_1()
                    .border_color(oxideterm_gpui_ui::hairline_divider_color(
                        &self.tokens,
                        self.has_background,
                    ))
            })
            .when(!bar_on_top, |bar| {
                bar.border_t_1().border_color(color_for_background_or_alpha(
                    theme.border,
                    self.has_background,
                    REMOTE_DESKTOP_BG_ACTIVE_BORDER_ALPHA,
                    0x80,
                ))
            })
            .child(remote_desktop_protocol_chip(self.tokens, snapshot.protocol))
            .when(snapshot.read_only, |footer| {
                footer.child(remote_desktop_view_only_chip(
                    self.tokens,
                    self.i18n.t("remote_desktop.view_only_badge"),
                    Self::render_lucide_icon(LucideIcon::Eye, 11.0, rgb(theme.warning)),
                ))
            })
            .child(
                div()
                    .size(px(7.0))
                    .rounded_full()
                    .bg(rgb(status_color))
                    .flex_none(),
            )
            // Relative-pointer servers lock the local cursor, so advertise the Esc release hatch.
            .when(session.pointer_is_captured(), |footer| {
                footer.child(
                    div()
                        .id("remote-desktop-pointer-release")
                        .h(px(20.0))
                        .px(px(self.tokens.spacing.two))
                        .flex_none()
                        .flex()
                        .items_center()
                        .rounded(px(if self.tokens.is_modern_shell() {
                            999.0
                        } else {
                            self.tokens.radii.sm
                        }))
                        .bg(rgba((theme.accent << 8) | 0x1a))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.accent))
                        .cursor_pointer()
                        .child(self.i18n.t("remote_desktop.pointer_captured_release"))
                        .on_click(cx.listener(|session, _event, _window, cx| {
                            if session.release_pointer() {
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(label),
            )
            .child(self.render_remote_desktop_resize_control(
                tab_id,
                resize_menu_open,
                session.uses_monitor_layout() || !resize_capability.is_supported(),
                resize_capability_label,
                cx,
            ))
            .when_some(
                vnc_capability_presentation,
                |footer, (capability_label, capability_tooltip)| {
                    let tooltip_for_move = capability_tooltip;
                    footer
                        .when(!resize_capability.is_supported(), |footer| {
                            footer.child(
                                div()
                                    .flex_none()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgba((theme.text_muted << 8) | 0x80))
                                    .child("·"),
                            )
                        })
                        .child(
                            remote_desktop_footer_status_label(self.tokens, capability_label)
                                .id(SharedString::from(format!(
                                    "remote-desktop-vnc-capabilities-{}",
                                    tab_id.0
                                )))
                                .hover(move |style| style.text_color(rgb(theme.text_secondary)))
                                .on_mouse_move({
                                    let action = self.window_action.clone();
                                    move |event: &MouseMoveEvent, window, cx| {
                                        action(
                                            DesktopWindowAction::ShowCapabilityTooltip {
                                                text: tooltip_for_move.to_string(),
                                                position: event.position,
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .on_hover({
                                    let action = self.window_action.clone();
                                    move |hovered: &bool, window, cx| {
                                        if !*hovered {
                                            action(
                                                DesktopWindowAction::ClearCapabilityTooltip,
                                                window,
                                                cx,
                                            );
                                        }
                                    }
                                }),
                        )
                },
            )
            .child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(12.0))
                    .mx(px(self.tokens.spacing.one))
                    .bg(rgba((theme.border << 8) | 0x66)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.one))
                    .when(!snapshot.read_only, |actions| {
                        actions.child(self.render_remote_desktop_keys_control(
                            tab_id,
                            status != RemoteDesktopSessionStatus::Connected,
                            session.keys_menu.open,
                            session.effective_modifier_preset()
                                != RemoteDesktopModifierPreset::Passthrough,
                            cx,
                        ))
                    })
                    .when(vnc_file_browser_available, |actions| {
                        actions.child(self.remote_desktop_footer_action_button(
                            format!("remote-desktop-files-{}", tab_id.0),
                            LucideIcon::FolderOpen,
                            self.i18n.t("remote_desktop.file_browser"),
                            false,
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.open_vnc_file_browser(cx);
                            }),
                        ))
                    })
                    .when(session.spice_usb_cdrom_available(), |actions| {
                        let mounted = session.spice.mounted_iso_name.clone();
                        let full_label = match mounted.as_deref() {
                            Some(name) => {
                                format!("{}: {name}", self.i18n.t("remote_desktop.spice_eject_iso"))
                            }
                            None => self.i18n.t("remote_desktop.spice_mount_iso"),
                        };
                        let label = match mounted.as_deref() {
                            Some(name) => format!(
                                "{}: {}",
                                self.i18n.t("remote_desktop.spice_eject_iso"),
                                truncate_spice_iso_name(name, 18)
                            ),
                            None => full_label.clone(),
                        };
                        let is_mounted = mounted.is_some();
                        let tooltip_tokens = *self.tokens;
                        let button = self.remote_desktop_footer_action_button(
                            format!("remote-desktop-spice-iso-{}", tab_id.0),
                            LucideIcon::HardDrive,
                            label,
                            false,
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                if is_mounted {
                                    this.eject_spice_iso(cx);
                                } else {
                                    this.pick_and_mount_spice_iso(cx);
                                }
                            }),
                        );
                        actions.child(button.when(is_mounted, |btn| {
                            let tip = full_label.clone();
                            btn.tooltip(move |_, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tooltip_tokens,
                                    tip.clone(),
                                    None,
                                    cx,
                                )
                            })
                        }))
                    })
                    .when(session.spice_file_upload_available(), |actions| {
                        actions.child(self.remote_desktop_footer_action_button(
                            format!("remote-desktop-spice-upload-{}", tab_id.0),
                            LucideIcon::Upload,
                            self.i18n.t("remote_desktop.spice_upload_files"),
                            false,
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.pick_and_upload_spice_files(cx);
                            }),
                        ))
                    })
                    .when(session.spice_usb_redirection_available(), |actions| {
                        let session_entity = cx.entity().downgrade();
                        let trigger = self.remote_desktop_footer_action_button(
                            format!("remote-desktop-spice-usb-{}", tab_id.0),
                            LucideIcon::HardDrive,
                            self.i18n.t("remote_desktop.spice_usb_devices"),
                            false,
                            false,
                            cx.listener(move |this, _event, _window, cx| {
                                this.toggle_spice_usb_menu(cx);
                            }),
                        );
                        actions.child(select_anchor_probe(
                            SelectAnchorId::RemoteDesktopSpiceUsbMenu(tab_id.0),
                            trigger,
                            move |anchor, _window, cx| {
                                let _ = session_entity.update(cx, |session, cx| {
                                    if session.spice.usb_anchor.replace(anchor) != Some(anchor)
                                        && session.spice.usb_menu_open
                                    {
                                        cx.notify();
                                    }
                                });
                            },
                        ))
                    })
                    .when(
                        session.spice_display_tuning_available() || session.decode_available(),
                        |actions| {
                            let session_entity = cx.entity().downgrade();
                            let menu_open = session.decode.menu_open;
                            let decode_override = session.decode.choice().is_some();
                            let decode_attention = session.decode.needs_attention();
                            let icon_color = if decode_attention {
                                theme.warning
                            } else if decode_override || menu_open {
                                theme.accent
                            } else {
                                theme.text_secondary
                            };
                            let text_color = if menu_open {
                                theme.text_heading
                            } else {
                                theme.text_secondary
                            };
                            let trigger = self
                                .workspace_toolbar_action_button(
                                    self.i18n.t("remote_desktop.spice_display_tuning"),
                                    Some(Self::render_lucide_icon(
                                        LucideIcon::Monitor,
                                        12.0,
                                        rgb(icon_color),
                                    )),
                                    ToolbarButtonOptions {
                                        button: ButtonOptions {
                                            variant: ButtonVariant::Ghost,
                                            size: ButtonSize::Sm,
                                            radius: ButtonRadius::Md,
                                            disabled: false,
                                        },
                                        height: Some(24.0),
                                        padding_x: Some(8.0),
                                        font_size: Some(self.tokens.metrics.ui_text_xs),
                                        text_color: Some(rgb(text_color)),
                                        hover_text_color: Some(rgb(theme.text)),
                                        hover_background: menu_open.then(|| {
                                            if self.tokens.is_modern_shell() {
                                                oxideterm_gpui_ui::control_soft_hover_color(
                                                    self.tokens,
                                                )
                                            } else {
                                                rgba((theme.bg_hover << 8) | 0xcc)
                                            }
                                        }),
                                        ..ToolbarButtonOptions::default()
                                    },
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.toggle_display_menu(cx);
                                    }),
                                )
                                .when(menu_open, |btn| {
                                    btn.bg(if self.tokens.is_modern_shell() {
                                        oxideterm_gpui_ui::control_soft_fill_color(self.tokens)
                                    } else {
                                        rgba((theme.bg_hover << 8) | 0xaa)
                                    })
                                })
                                .id(SharedString::from(format!(
                                    "remote-desktop-spice-display-{}",
                                    tab_id.0
                                )));
                            actions.child(select_anchor_probe(
                                SelectAnchorId::RemoteDesktopSpiceDisplayMenu(tab_id.0),
                                trigger,
                                move |anchor, _window, cx| {
                                    let _ = session_entity.update(cx, |session, cx| {
                                        if session.decode.anchor.replace(anchor) != Some(anchor)
                                            && session.decode.menu_open
                                        {
                                            cx.notify();
                                        }
                                    });
                                },
                            ))
                        },
                    )
                    .child(self.remote_desktop_footer_action_button(
                        format!("remote-desktop-reconnect-{}", tab_id.0),
                        LucideIcon::RefreshCw,
                        self.i18n.t("remote_desktop.reconnect"),
                        reconnect_disabled,
                        false,
                        self.request(DesktopWindowAction::Reconnect(tab_id)),
                    ))
                    .child(self.remote_desktop_footer_action_button(
                        format!("remote-desktop-disconnect-{}", tab_id.0),
                        LucideIcon::Power,
                        self.i18n.t("remote_desktop.disconnect"),
                        false,
                        true,
                        self.request(DesktopWindowAction::Disconnect(tab_id)),
                    )),
            )
            .into_any_element()
    }

    fn remote_desktop_vnc_capability_presentation(
        &self,
        capabilities: Option<&NegotiatedCapabilities>,
    ) -> (String, String) {
        let unknown_capabilities = NegotiatedCapabilities::default();
        let is_pending = capabilities.is_none();
        let capabilities = capabilities.unwrap_or(&unknown_capabilities);
        let supported = self.i18n.t("remote_desktop.capability_supported");
        let unsupported = self.i18n.t("remote_desktop.capability_unsupported");
        let unknown = self.i18n.t("remote_desktop.capability_unknown");
        let status = |value: NegotiatedCapabilityStatus| match value {
            NegotiatedCapabilityStatus::Supported => supported.as_str(),
            NegotiatedCapabilityStatus::Unsupported => unsupported.as_str(),
            NegotiatedCapabilityStatus::Unknown => unknown.as_str(),
        };
        let feature_statuses = [
            capabilities.resize,
            capabilities.multi_monitor,
            capabilities.extended_clipboard,
            capabilities.tight,
            capabilities.jpeg,
            capabilities.continuous_updates,
            capabilities.fence,
            capabilities.last_rect,
            capabilities.h264,
            capabilities.qemu_audio,
            capabilities.vendor_files,
            capabilities.extended_key_events,
            capabilities.extended_mouse_buttons,
            capabilities.lock_key_sync,
        ];
        let supported_count = feature_statuses
            .iter()
            .filter(|value| value.is_supported())
            .count();
        let label = if is_pending {
            self.i18n.t("remote_desktop.capabilities_pending")
        } else {
            self.i18n
                .t("remote_desktop.capabilities_summary")
                .replace("{{supported}}", &supported_count.to_string())
                .replace("{{total}}", &feature_statuses.len().to_string())
        };
        let security_method = capabilities
            .selected_security_method
            .as_deref()
            .or_else(|| capabilities.security_methods.first().map(String::as_str))
            .unwrap_or(unknown.as_str());
        let clipboard_formats = match capabilities.extended_clipboard {
            NegotiatedCapabilityStatus::Supported
                if !capabilities.extended_clipboard_formats.is_empty() =>
            {
                capabilities.extended_clipboard_formats.join(", ")
            }
            value => status(value).to_string(),
        };
        let lines = [
            format!(
                "{}: {security_method}",
                self.i18n.t("remote_desktop.capability_security_method")
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_encryption"),
                status(capabilities.encrypted)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_identity_verified"),
                status(capabilities.peer_identity_verified)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_resize"),
                status(capabilities.resize)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_multi_monitor"),
                status(capabilities.multi_monitor)
            ),
            format!(
                "{}: {clipboard_formats}",
                self.i18n.t("remote_desktop.capability_extended_clipboard")
            ),
            format!("Tight: {}", status(capabilities.tight)),
            format!("JPEG: {}", status(capabilities.jpeg)),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_continuous_updates"),
                status(capabilities.continuous_updates)
            ),
            format!("Fence: {}", status(capabilities.fence)),
            format!("LastRect: {}", status(capabilities.last_rect)),
            format!("H.264: {}", status(capabilities.h264)),
            format!("QEMU Audio: {}", status(capabilities.qemu_audio)),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_vendor_files"),
                status(capabilities.vendor_files)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_extended_keys"),
                status(capabilities.extended_key_events)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_extended_mouse"),
                status(capabilities.extended_mouse_buttons)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_lock_sync"),
                status(capabilities.lock_key_sync)
            ),
        ];

        (label, lines.join("\n"))
    }

    fn vnc_metrics(
        &self,
        stats: oxideterm_remote_desktop::VncPerformance,
        label: &str,
        capabilities: &str,
    ) -> (String, String) {
        let encoding = match stats.encoding {
            0 => "Raw",
            1 => "CopyRect",
            2 => "RRE",
            4 => "CoRRE",
            5 => "Hextile",
            6 => "Zlib",
            7 if stats.jpeg => "Tight JPEG",
            7 => "Tight",
            9 => "Ultra",
            16 => "ZRLE",
            17 => "ZYWRLE",
            50 => "H.264",
            _ => "RFB",
        };
        let latency = match stats.rtt_ms {
            None => "—".to_string(),
            Some(ms) if stats.estimated => format!("≈{ms} ms"),
            Some(ms) => format!("{ms} ms"),
        };
        let rate = stats.bytes_per_second as f64 * 8.0 / 1_000_000.0;
        let metrics = self
            .i18n
            .t("remote_desktop.vnc_metrics")
            .replace("{{encoding}}", encoding)
            .replace("{{fps}}", &stats.fps.to_string())
            .replace("{{rate}}", &format!("{rate:.1}"))
            .replace("{{latency}}", &latency);
        let mode = if stats.continuous {
            self.i18n.t("remote_desktop.capability_continuous_updates")
        } else {
            self.i18n.t("remote_desktop.vnc_polling")
        };
        let banner = if stats.apple { " · RFB 3.889" } else { "" };
        let delay = if stats.estimated {
            self.i18n.t("remote_desktop.vnc_response_estimate")
        } else {
            self.i18n.t("remote_desktop.vnc_fence_rtt")
        };
        let tooltip =
            format!("{metrics}\n{mode}{banner} · {delay}: {latency}\n\n{label}\n{capabilities}");
        (metrics, tooltip)
    }

    fn render_spice_usb_menu(
        &self,
        session: &RemoteDesktopSessionEntity,
        window: &Window,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        let Some(anchor) = session.spice.usb_anchor else {
            return div().into_any_element();
        };
        let menu_width = 260.0;
        let row_count = 1 + session.spice.usb_devices.len().max(1);
        let menu_height = context_menu_item_height_estimate(self.tokens) * row_count as f32
            + self.tokens.metrics.ui_menu_padding * 2.0;
        let viewport = window.viewport_size();
        let (preferred_y, slide_y, origin) =
            self.bar_popover_layout(anchor, menu_height, REMOTE_DESKTOP_RESIZE_MENU_GAP);
        let placement = clamp_context_menu_position(
            f32::from(anchor.bounds.right()) - menu_width,
            preferred_y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            menu_height,
            REMOTE_DESKTOP_RESIZE_MENU_VIEWPORT_PADDING,
        );
        let mut menu =
            context_menu_event_boundary(dropdown_menu_content(self.tokens).w(px(menu_width)))
                .child(dropdown_menu_label(
                    self.tokens,
                    self.i18n.t("remote_desktop.spice_usb_devices"),
                    false,
                ));
        if session.spice.usb_devices.is_empty() {
            menu = menu.child(dropdown_menu_item(
                self.tokens,
                self.i18n.t("remote_desktop.spice_usb_empty"),
                DropdownMenuItemKind::Plain,
                false,
                true,
            ));
        } else {
            for device in &session.spice.usb_devices {
                let device_id = device.id.clone();
                let next_redirected = !device.redirected;
                let item_label = format!(
                    "{} ({:04x}:{:04x})",
                    device.label, device.vendor_id, device.product_id
                );
                let item = dropdown_menu_item(
                    self.tokens,
                    item_label,
                    DropdownMenuItemKind::Checkbox(device.redirected),
                    false,
                    false,
                );
                menu = menu.child(menu_action(
                    item,
                    false,
                    false,
                    ContextMenuActionableStyle::default(),
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_spice_usb_redirected(device_id.clone(), next_redirected, cx);
                        this.close_spice_menus(cx);
                    }),
                ));
            }
        }
        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    self.tokens,
                    "remote-desktop-spice-usb-menu",
                    div().child(overlay_content_boundary(menu)),
                    slide_y,
                    origin,
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    fn render_display_menu(
        &self,
        session: &RemoteDesktopSessionEntity,
        window: &Window,
        cx: &mut Context<RemoteDesktopSessionEntity>,
    ) -> AnyElement {
        use oxideterm_remote_desktop::{
            RemoteDesktopSpiceCompression, RemoteDesktopSpiceVideoCodec,
        };
        let Some(anchor) = session.decode.anchor else {
            return div().into_any_element();
        };
        let current_compression = session.spice.image_compression;
        let current_codec = session.spice.video_codec;
        let auto_label = self.i18n.t("remote_desktop.spice_option_auto");
        let off_label = self.i18n.t("remote_desktop.spice_option_off");
        let compressions = [
            (RemoteDesktopSpiceCompression::Auto, auto_label.clone()),
            (RemoteDesktopSpiceCompression::Off, off_label),
            (RemoteDesktopSpiceCompression::Glz, "GLZ".to_string()),
            (RemoteDesktopSpiceCompression::Lz, "LZ".to_string()),
            (RemoteDesktopSpiceCompression::Quic, "QUIC".to_string()),
            (RemoteDesktopSpiceCompression::Lz4, "LZ4".to_string()),
        ];
        let codecs = [
            (RemoteDesktopSpiceVideoCodec::Auto, auto_label),
            (RemoteDesktopSpiceVideoCodec::Mjpeg, "MJPEG".to_string()),
            (RemoteDesktopSpiceVideoCodec::Vp8, "VP8".to_string()),
            (RemoteDesktopSpiceVideoCodec::H264, "H.264".to_string()),
            (RemoteDesktopSpiceVideoCodec::Vp9, "VP9".to_string()),
        ];
        let spice = session.spice_display_tuning_available();
        let decode = session.decode_available();
        let menu_width = if decode { 300.0 } else { 220.0 };
        let diagnostic = decode.then(|| session.decode.diagnostic(self.i18n));
        let item_count = if spice {
            2 + compressions.len() + codecs.len()
        } else {
            0
        } + if decode { 5 } else { 0 };
        let diagnostic_height = match &diagnostic {
            Some(diag) if diag.counters.is_some() => 58.0,
            Some(_) => 38.0,
            None => 0.0,
        };
        let separator_count = if decode && spice {
            2.0
        } else if spice {
            1.0
        } else {
            0.0
        };
        let menu_padding = self.tokens.metrics.ui_menu_padding * 2.0;
        let menu_height = context_menu_item_height_estimate(self.tokens) * item_count as f32
            + context_menu_separator_height_estimate(self.tokens) * separator_count
            + diagnostic_height
            + menu_padding;
        let viewport = window.viewport_size();
        let max_menu_height = (f32::from(viewport.height) - 72.0).max(120.0);
        let menu_height = menu_height.min(max_menu_height);
        let max_inner_height = (max_menu_height - menu_padding).max(80.0);
        let (preferred_y, slide_y, origin) =
            self.bar_popover_layout(anchor, menu_height, REMOTE_DESKTOP_RESIZE_MENU_GAP);
        let placement = clamp_context_menu_position(
            f32::from(anchor.bounds.right()) - menu_width,
            preferred_y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            menu_height,
            REMOTE_DESKTOP_RESIZE_MENU_VIEWPORT_PADDING,
        );
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        let mut items = div()
            .id("desktop-display-scroll")
            .w_full()
            .max_h(px(max_inner_height))
            .overflow_y_scrollbar()
            .stop_scroll_propagation()
            .flex()
            .flex_col();
        if decode {
            use oxideterm_remote_desktop::VideoDecodePreference as Mode;
            items = items.child(dropdown_menu_label(
                self.tokens,
                self.i18n.t("remote_desktop.decode_mode"),
                false,
            ));
            for choice in std::iter::once(None).chain(Mode::ALL.map(Some)) {
                let label = choice.map_or_else(
                    || self.i18n.t("remote_desktop.decode_follow"),
                    |mode| self.i18n.t(mode.label_key()),
                );
                let item = dropdown_menu_item(
                    self.tokens,
                    label,
                    DropdownMenuItemKind::Radio(session.decode.choice() == choice),
                    false,
                    false,
                );
                items = items.child(menu_action(
                    item,
                    false,
                    false,
                    ContextMenuActionableStyle::default(),
                    cx.listener(move |this, _, _, cx| this.choose_decode(choice, cx)),
                ));
            }
            if let Some(diag) = diagnostic {
                let card = div()
                    .w_full()
                    .mt(px(4.0))
                    .mb(px(2.0))
                    .px(px(9.0))
                    .py(px(7.0))
                    .rounded(px(if modern {
                        self.tokens.radii.modern_row()
                    } else {
                        self.tokens.radii.sm
                    }))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(self.tokens, false)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_field_fill_color(self.tokens)
                    } else {
                        rgb(theme.bg_sunken)
                    })
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(oxideterm_gpui_ui::status_pill(
                                self.tokens,
                                diag.state_label,
                                oxideterm_gpui_ui::StatusPillOptions::new(diag.tone).compact(),
                            ))
                            .when_some(diag.backend_codec, |row, backend_codec| {
                                row.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_secondary))
                                        .child(backend_codec),
                                )
                            }),
                    )
                    .when_some(diag.counters, |card, counters| {
                        card.child(
                            div()
                                .w_full()
                                .truncate()
                                .font_family(SharedString::from(
                                    self.tokens.metrics.markdown_code_font_family,
                                ))
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(counters),
                        )
                    });
                items = items.child(div().w_full().px(px(4.0)).child(card));
            }
            if spice {
                items = items.child(dropdown_menu_separator(self.tokens));
            }
        }
        if spice {
            items = items.child(dropdown_menu_label(
                self.tokens,
                self.i18n.t("remote_desktop.spice_image_compression"),
                false,
            ));
            for (choice, label) in compressions {
                let item = dropdown_menu_item(
                    self.tokens,
                    label,
                    DropdownMenuItemKind::Radio(current_compression == choice),
                    false,
                    false,
                );
                items = items.child(menu_action(
                    item,
                    false,
                    false,
                    ContextMenuActionableStyle::default(),
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_spice_display_tuning(choice, current_codec, cx);
                        this.close_spice_menus(cx);
                    }),
                ));
            }
            items = items
                .child(dropdown_menu_separator(self.tokens))
                .child(dropdown_menu_label(
                    self.tokens,
                    self.i18n.t("remote_desktop.spice_video_codec"),
                    false,
                ));
            for (choice, label) in codecs {
                let item = dropdown_menu_item(
                    self.tokens,
                    label,
                    DropdownMenuItemKind::Radio(current_codec == choice),
                    false,
                    false,
                );
                items = items.child(menu_action(
                    item,
                    false,
                    false,
                    ContextMenuActionableStyle::default(),
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_spice_display_tuning(current_compression, choice, cx);
                        this.close_spice_menus(cx);
                    }),
                ));
            }
        }
        // Keep scrolling inside the menu frame so its rounded border, blur, and drop shadow stay intact.
        let menu = context_menu_event_boundary(
            dropdown_menu_content(self.tokens)
                .w(px(menu_width))
                .child(items),
        );
        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(gpui::point(px(placement.x), px(placement.y)))
                .position_mode(AnchoredPositionMode::Window)
                .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                    self.tokens,
                    "remote-desktop-spice-display-menu",
                    div().child(overlay_content_boundary(menu)),
                    slide_y,
                    origin,
                )),
        )
        .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
        .into_any_element()
    }

    fn remote_desktop_spice_capability_presentation(
        &self,
        capabilities: Option<&NegotiatedCapabilities>,
    ) -> (String, String) {
        let supported = self.i18n.t("remote_desktop.capability_supported");
        let unsupported = self.i18n.t("remote_desktop.capability_unsupported");
        let unknown = self.i18n.t("remote_desktop.capability_unknown");
        let status = |value: NegotiatedCapabilityStatus| match value {
            NegotiatedCapabilityStatus::Supported => supported.as_str(),
            NegotiatedCapabilityStatus::Unsupported => unsupported.as_str(),
            NegotiatedCapabilityStatus::Unknown => unknown.as_str(),
        };
        let is_pending = capabilities.is_none();
        let unknown_capabilities = NegotiatedCapabilities::default();
        let capabilities = capabilities.unwrap_or(&unknown_capabilities);
        let feature_statuses = [
            capabilities.resize,
            capabilities.multi_monitor,
            capabilities.extended_clipboard,
            capabilities.spice_webdav,
            capabilities.spice_usb_cdrom,
            capabilities.spice_usb_redirection,
            capabilities.spice_file_upload,
        ];
        let supported_count = feature_statuses
            .iter()
            .filter(|value| value.is_supported())
            .count();
        let label = if is_pending {
            self.i18n.t("remote_desktop.capabilities_pending")
        } else {
            self.i18n
                .t("remote_desktop.capabilities_summary")
                .replace("{{supported}}", &supported_count.to_string())
                .replace("{{total}}", &feature_statuses.len().to_string())
        };
        let lines = [
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_encryption"),
                status(capabilities.encrypted)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_resize"),
                status(capabilities.resize)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_multi_monitor"),
                status(capabilities.multi_monitor)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_extended_clipboard"),
                status(capabilities.extended_clipboard)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_spice_webdav"),
                status(capabilities.spice_webdav)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_spice_usb_cdrom"),
                status(capabilities.spice_usb_cdrom)
            ),
            format!(
                "{}: {}",
                self.i18n
                    .t("remote_desktop.capability_spice_usb_redirection"),
                status(capabilities.spice_usb_redirection)
            ),
            format!(
                "{}: {}",
                self.i18n.t("remote_desktop.capability_spice_file_upload"),
                status(capabilities.spice_file_upload)
            ),
        ];
        (label, lines.join("\n"))
    }
}

fn menu_action(
    item: gpui::Div,
    disabled: bool,
    loading: bool,
    style: ContextMenuActionableStyle,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    context_menu_action(
        context_menu_actionable_row(item, disabled, loading, style),
        disabled,
        loading,
        move |event, window, cx| {
            listener(event, window, cx);
            cx.stop_propagation();
        },
    )
}

fn truncate_spice_iso_name(name: &str, max_chars: usize) -> String {
    let mut chars = name.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn clamp_context_menu_position(
    x: f32,
    y: f32,
    viewport_width: f32,
    viewport_height: f32,
    width: f32,
    height: f32,
    margin: f32,
) -> Point<f32> {
    gpui::point(
        x.min(viewport_width - width - margin).max(margin),
        y.min(viewport_height - height - margin).max(margin),
    )
}

#[derive(Clone, Copy)]
pub(super) enum LucideIcon {
    Monitor,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Eye,
    Keyboard,
    FolderOpen,
    RefreshCw,
    Power,
    Folder,
    Square,
    CheckSquare,
    ArrowUp,
    Download,
    HardDrive,
    Settings,
    Upload,
}
impl LucideIcon {
    fn path(self) -> &'static str {
        match self {
            Self::Monitor => "lucide/monitor.svg",
            Self::ChevronDown => "lucide/chevron-down.svg",
            Self::ChevronLeft => "lucide/chevron-left.svg",
            Self::ChevronRight => "lucide/chevron-right.svg",
            Self::Eye => "lucide/eye.svg",
            Self::Keyboard => "lucide/keyboard.svg",
            Self::FolderOpen => "lucide/folder-open.svg",
            Self::RefreshCw => "lucide/refresh-cw.svg",
            Self::Power => "lucide/power.svg",
            Self::Folder => "lucide/folder.svg",
            Self::Square => "lucide/square.svg",
            Self::CheckSquare => "lucide/check-square.svg",
            Self::ArrowUp => "lucide/arrow-up.svg",
            Self::Download => "lucide/download.svg",
            Self::HardDrive => "lucide/hard-drive.svg",
            Self::Settings => "lucide/settings.svg",
            Self::Upload => "lucide/upload.svg",
        }
    }
}
