//! The empty workbench has one layout. Hosts own catalog identities, effective
//! key bindings and the platform's activation and tooltip conventions.
use gpui::{
    AnyElement, App, Context, Div, ImageSource, MouseButton, ObjectFit, SharedString, Window, div,
    prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

pub const RECENT_CONNECTION_LIMIT: usize = 4;

pub trait WelcomeHost: Sized + 'static {
    type Action: Copy + 'static;
    type Target: 'static;

    fn open_welcome_recent_target(
        &mut self,
        target: &Self::Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn run_welcome_action(
        &mut self,
        action: Self::Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn bind_welcome_action(
        &self,
        element: Div,
        title_key: &str,
        description: String,
        action: Self::Action,
        cx: &Context<Self>,
    ) -> AnyElement;
    fn welcome_shortcut(&self, id: &str, cx: &App) -> Option<String>;
}

/// No connection configuration or credentials cross this boundary.
pub struct RecentConnection<T> {
    pub name: String,
    pub subtitle: String,
    pub kind: WelcomeRecentKind,
    pub target: T,
    pub element_id: Option<SharedString>,
}

pub enum TerminalLaunch<A> {
    Local(A),
    Gateway(A),
}

/// An absent action has no hit target, tooltip or reserved space.
pub struct WelcomeActions<A> {
    pub new_connection: Option<A>,
    pub terminal: Option<TerminalLaunch<A>>,
    pub import: Option<(A, &'static str)>,
    pub session_manager: Option<A>,
    pub cloud_sync: Option<(A, &'static str)>,
    pub bluetooth: Option<A>,
}

pub enum BrandIcon {
    Trimmed(ImageSource),
    Padded { source: ImageSource, scale: f32 },
}

pub struct WelcomePage<'a, H: WelcomeHost> {
    pub host: &'a H,
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    /// None inherits the font already resolved by the host window.
    pub ui_font: Option<&'a str>,
    pub mono_font: SharedString,
    pub privacy_mode: bool,
    pub saved_count: usize,
    pub actions: WelcomeActions<H::Action>,
}

fn render_lucide_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

const WELCOME_PAGE_PADDING: f32 = 24.0;
const WELCOME_COMPACT_LAYOUT_WIDTH: f32 = 800.0;

/// Compact section spacing follows the usable width after page gutters.
fn welcome_layout_is_compact(available_width: f32) -> bool {
    available_width - 2.0 * WELCOME_PAGE_PADDING < WELCOME_COMPACT_LAYOUT_WIDTH
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Identifies the transport without carrying any connection credentials.
pub enum WelcomeRecentKind {
    Ssh,
    Sftp,
    Ble,
    Serial,
    Telnet,
    Mosh,
    Et,
    Rdp,
    Vnc,
    Spice,
}

impl<H: WelcomeHost> WelcomePage<'_, H> {
    pub fn render(
        &self,
        available_width: f32,
        has_background: bool,
        icon: BrandIcon,
        recent: impl ExactSizeIterator<Item = RecentConnection<H::Target>>,
        cx: &Context<H>,
    ) -> AnyElement {
        const WELCOME_CONTENT_MAX_WIDTH: f32 = 860.0;

        let theme = self.tokens.ui;
        let compact = welcome_layout_is_compact(available_width);
        div()
            .size_full()
            // The enclosing `tab_canvas_surface` owns the uniform base tint when
            // a background is active so cards below retain their panel vibrancy step.
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .text_color(rgb(theme.text_muted))
            .when_some(self.ui_font, oxideterm_gpui_ui::apply_ui_font)
            .child(
                div()
                    .id("welcome-workspace-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .w_full()
                            .min_h_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .px(px(WELCOME_PAGE_PADDING))
                            .pt(px(28.0))
                            .pb(px(48.0))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(WELCOME_CONTENT_MAX_WIDTH))
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap(px(22.0))
                                    .child(self.render_welcome_header(icon))
                                    .child(self.render_welcome_workbench(
                                        recent.take(RECENT_CONNECTION_LIMIT),
                                        compact,
                                        has_background,
                                        cx,
                                    ))
                                    .child(self.render_welcome_shortcuts(has_background, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_welcome_header(&self, icon: BrandIcon) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .pb(px(18.0))
            .border_b_1()
            .border_color(if self.tokens.is_modern_shell() {
                oxideterm_gpui_ui::hairline_divider_color(self.tokens, false)
            } else {
                rgba((theme.border << 8) | 0x66)
            })
            .flex()
            .flex_col()
            .items_start()
            .child(self.render_welcome_brand(icon))
            .into_any_element()
    }

    fn render_welcome_brand(&self, icon: BrandIcon) -> AnyElement {
        let theme = self.tokens.ui;
        let wordmark_size = self.tokens.metrics.welcome_wordmark_font_size;
        // Bundled images can have transparent Dock margins. Clip only those
        // sources; already-trimmed icons keep their original pixel alignment.
        let (icon_source, scale) = match icon {
            BrandIcon::Trimmed(source) => (source, None),
            BrandIcon::Padded { source, scale } => (source, Some(scale)),
        };
        let badge = oxideterm_gpui_ui::theme_card_surface_shadow(
            div()
                .size(px(WELCOME_BRAND_BADGE_SIZE))
                .relative()
                .flex_none()
                .when(scale.is_some(), |badge| {
                    badge
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                })
                .rounded(px(WELCOME_BRAND_BADGE_RADIUS))
                .child(
                    gpui::img(icon_source)
                        .size(px(WELCOME_BRAND_BADGE_SIZE * scale.unwrap_or(1.0)))
                        .when(scale.is_some(), |image| image.flex_none())
                        .object_fit(ObjectFit::Contain),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(WELCOME_BRAND_BADGE_RADIUS))
                        .border_1()
                        .border_color(rgba((theme.border << 8) | 0x80)),
                ),
            self.tokens,
        );

        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.0))
            .child(badge)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(px(wordmark_size))
                    .line_height(px(wordmark_size + 4.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(self.i18n.t("layout.empty.title")),
            )
            .into_any_element()
    }

    fn render_welcome_workbench(
        &self,
        recent: impl ExactSizeIterator<Item = RecentConnection<H::Target>>,
        compact: bool,
        has_background: bool,
        cx: &Context<H>,
    ) -> AnyElement {
        let recent = self.render_welcome_recent_connections(recent, has_background, cx);
        match self.render_welcome_guidance(has_background, cx) {
            Some(guidance) => welcome_workbench_layout(compact, recent, guidance),
            None => recent.w_full(),
        }
        .into_any_element()
    }

    fn render_welcome_recent_connections(
        &self,
        recent: impl ExactSizeIterator<Item = RecentConnection<H::Target>>,
        has_background: bool,
        cx: &Context<H>,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let count_label = self
            .i18n
            .t("layout.empty.saved_count")
            .replace("{{count}}", &self.saved_count.to_string());
        let mut surface = div().flex().flex_col().gap(px(10.0)).child(
            div()
                .w_full()
                .h(px(20.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("layout.empty.recent_connections")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(count_label),
                ),
        );

        let card_alpha = oxideterm_gpui_ui::theme_glass_card_background_alpha(self.tokens);
        let modern = self.tokens.is_modern_shell();
        let card_radius = if modern {
            self.tokens.radii.lg.max(14.0)
        } else {
            self.tokens.radii.lg
        };
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, has_background);
        let container = div()
            .w_full()
            .rounded(px(card_radius))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(self.tokens)
            } else {
                seam
            })
            .bg(oxideterm_gpui_ui::color_for_background(
                welcome_card_background(theme),
                has_background,
                card_alpha,
            ))
            .overflow_hidden();
        let container = if has_background {
            container
        } else if modern {
            container.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(self.tokens))
        } else {
            oxideterm_gpui_ui::theme_card_surface_shadow(container, &self.tokens)
        };

        if recent.len() == 0 {
            surface = surface.child(container.child(self.render_welcome_recent_empty(cx)));
        } else {
            let count = recent.len();
            let mut list = div().w_full().flex().flex_col();
            for (index, connection) in recent.enumerate() {
                if index > 0 {
                    list = list.child(div().h(px(1.0)).bg(rgba((theme.border << 8) | 0x45)));
                }
                list = list.child(self.render_welcome_recent_row(
                    connection,
                    index == 0,
                    index + 1 == count,
                    has_background,
                    cx,
                ));
            }
            surface = surface.child(container.child(list));
        }

        surface
    }

    fn render_welcome_recent_empty(&self, cx: &Context<H>) -> AnyElement {
        let action = self
            .actions
            .session_manager
            .map(|action| {
                (
                    action,
                    LucideIcon::LayoutList,
                    "layout.empty.open_session_manager",
                )
            })
            .or_else(|| {
                self.actions.bluetooth.map(|action| {
                    (
                        action,
                        LucideIcon::Bluetooth,
                        "modals.new_connection.transport_ble",
                    )
                })
            });
        let theme = self.tokens.ui;
        let soft_fill = oxideterm_gpui_ui::control_soft_fill_color(&self.tokens);
        let soft_hover = oxideterm_gpui_ui::control_soft_hover_color(&self.tokens);
        div()
            .w_full()
            .min_h(px(196.0))
            .px(px(20.0))
            .py(px(24.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .text_center()
            .gap(px(10.0))
            .child(
                div()
                    .size(px(36.0))
                    .rounded(px(self.tokens.radii.md))
                    .bg(soft_fill)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(render_lucide_icon(
                        LucideIcon::Terminal,
                        16.0,
                        rgb(theme.text_muted),
                    )),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("layout.empty.recent_connections_empty")),
            )
            .when_some(action, |col, (action, icon, title)| {
                col.child(
                    div()
                        .id("welcome-recent-open-manager")
                        .mt(px(2.0))
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(self.tokens.radii.md))
                        .bg(soft_fill)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.accent))
                        .cursor_pointer()
                        .hover(move |row| row.bg(soft_hover).text_color(rgb(theme.accent_hover)))
                        .child(render_lucide_icon(icon, 13.0, rgb(theme.accent)))
                        .child(self.i18n.t(title))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, window, cx| {
                                this.run_welcome_action(action, window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_welcome_recent_row(
        &self,
        connection: RecentConnection<H::Target>,
        is_first: bool,
        is_last: bool,
        has_background: bool,
        cx: &Context<H>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let metrics = welcome_workbench_metrics(self.tokens);
        let card_alpha = oxideterm_gpui_ui::theme_glass_card_background_alpha(self.tokens);
        let card_radius = if self.tokens.is_modern_shell() {
            self.tokens.radii.lg.max(14.0)
        } else {
            self.tokens.radii.lg
        };
        let inner_radius = oxideterm_gpui_ui::modal::rounded_shell_child_radius(card_radius);
        let target = connection.target;
        let row = div()
            .w_full()
            .min_w_0()
            .h(px(metrics.recent_row_height))
            .px(px(12.0))
            // GPUI overflow_hidden masks to a rectangle; round edge rows to match the outer card.
            .when(is_first, |row| row.rounded_t(px(inner_radius)))
            .when(is_last, |row| row.rounded_b(px(inner_radius)))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(move |row| {
                row.bg(oxideterm_gpui_ui::color_for_background(
                    theme.bg_hover,
                    has_background,
                    0x80,
                ))
            })
            .child(
                div()
                    .size(px(28.0))
                    .flex_none()
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x66))
                    .bg(oxideterm_gpui_ui::color_for_background(
                        theme.bg_sunken,
                        has_background,
                        card_alpha,
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(render_lucide_icon(
                        self.welcome_recent_icon(connection.kind),
                        14.0,
                        rgb(theme.text_secondary),
                    )),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .line_height(px(metrics.sm_line_height))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(if self.privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&connection.name, None)
                            } else {
                                connection.name
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(metrics.xs_line_height))
                            .text_color(rgb(theme.text_muted))
                            .child(if self.privacy_mode {
                                oxideterm_gpui_ui::mask_endpoint(&connection.subtitle)
                            } else {
                                connection.subtitle
                            }),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .rounded(px(self.tokens.radii.xs))
                            .border_1()
                            .border_color(rgba((theme.border << 8) | 0x66))
                            .bg(oxideterm_gpui_ui::color_for_background(
                                theme.bg_sunken,
                                has_background,
                                card_alpha,
                            ))
                            .px(px(6.0))
                            .py(px(1.0))
                            .font_family(self.mono_font.clone())
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t(self.welcome_recent_kind_label(connection.kind))),
                    )
                    .child(render_lucide_icon(
                        LucideIcon::ChevronRight,
                        13.0,
                        rgb(theme.text_muted),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.open_welcome_recent_target(&target, window, cx);
                    cx.stop_propagation();
                }),
            );
        match connection.element_id {
            Some(id) => row.id(id).into_any_element(),
            None => row.into_any_element(),
        }
    }

    fn render_welcome_guidance(&self, has_background: bool, cx: &Context<H>) -> Option<Div> {
        let theme = self.tokens.ui;
        let metrics = welcome_workbench_metrics(self.tokens);
        let card_alpha = oxideterm_gpui_ui::theme_glass_card_background_alpha(self.tokens);
        let primary_actions = [
            self.actions.new_connection.map(|action| {
                (
                    LucideIcon::Plus,
                    "layout.empty.new_connection",
                    "layout.empty.new_connection_hint",
                    action,
                    true,
                )
            }),
            self.actions.terminal.as_ref().map(|launch| match launch {
                TerminalLaunch::Local(action) => (
                    LucideIcon::Terminal,
                    "layout.empty.new_local_terminal",
                    "layout.empty.new_local_terminal_hint",
                    *action,
                    false,
                ),
                TerminalLaunch::Gateway(action) => (
                    LucideIcon::Terminal,
                    "menu.new_terminal",
                    "onboarding.gateway_terminal_desc",
                    *action,
                    false,
                ),
            }),
        ];
        let utility_actions = [
            self.actions.import.map(|(action, hint)| {
                (
                    LucideIcon::Download,
                    "layout.empty.import_connections",
                    hint,
                    action,
                )
            }),
            self.actions.session_manager.map(|action| {
                (
                    LucideIcon::LayoutList,
                    "layout.empty.open_session_manager",
                    "layout.empty.open_session_manager_hint",
                    action,
                )
            }),
            self.actions.cloud_sync.map(|(action, hint)| {
                (
                    LucideIcon::Cloud,
                    "plugin.cloud_sync.panel_title",
                    hint,
                    action,
                )
            }),
        ];
        let primary_count = primary_actions.iter().flatten().count();
        let utility_count = utility_actions.iter().flatten().count();
        if primary_count == 0 && utility_count == 0 {
            return None;
        }
        let modern = self.tokens.is_modern_shell();
        let card_radius = if modern {
            self.tokens.radii.lg.max(14.0)
        } else {
            self.tokens.radii.lg
        };
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, has_background);
        let mut utility_list = div()
            .w_full()
            .rounded(px(card_radius))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(self.tokens)
            } else {
                seam
            })
            .bg(oxideterm_gpui_ui::color_for_background(
                welcome_card_background(theme),
                has_background,
                card_alpha,
            ))
            .overflow_hidden()
            .flex()
            .flex_col();
        if !has_background {
            utility_list = if modern {
                utility_list.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(self.tokens))
            } else {
                oxideterm_gpui_ui::theme_card_surface_shadow(utility_list, &self.tokens)
            };
        }
        for (index, (icon, title_key, desc_key, action)) in
            utility_actions.into_iter().flatten().enumerate()
        {
            if index > 0 {
                utility_list =
                    utility_list.child(div().h(px(1.0)).bg(rgba((theme.border << 8) | 0x45)));
            }
            utility_list = utility_list.child(self.render_welcome_utility_row(
                icon,
                title_key,
                desc_key,
                action,
                index == 0,
                index + 1 == utility_count,
                has_background,
                cx,
            ));
        }

        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div().w_full().h(px(20.0)).flex().items_center().child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("layout.empty.get_started")),
                    ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(metrics.guidance_stack_gap))
                        .when(primary_count > 0, |stack| {
                            stack.child(
                                div()
                                    .w_full()
                                    .grid()
                                    .grid_cols(primary_count as u16)
                                    .gap(px(10.0))
                                    .children(primary_actions.into_iter().flatten().map(
                                        |(icon, title_key, desc_key, action, primary)| {
                                            self.render_welcome_primary_tile(
                                                icon,
                                                title_key,
                                                desc_key,
                                                action,
                                                primary,
                                                has_background,
                                                cx,
                                            )
                                        },
                                    )),
                            )
                        })
                        .when(utility_count > 0, |stack| stack.child(utility_list)),
                ),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_welcome_primary_tile(
        &self,
        icon: LucideIcon,
        title_key: &str,
        description_key: &str,
        action: H::Action,
        primary: bool,
        has_background: bool,
        cx: &Context<H>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let metrics = welcome_workbench_metrics(self.tokens);
        let card_alpha = oxideterm_gpui_ui::theme_glass_card_background_alpha(self.tokens);
        let modern = self.tokens.is_modern_shell();
        let card_radius = if modern {
            self.tokens.radii.lg.max(14.0)
        } else {
            self.tokens.radii.lg
        };
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, has_background);
        let base_card = div()
            .w_full()
            .min_w_0()
            .h(px(metrics.primary_tile_height))
            .rounded(px(card_radius))
            .border_1()
            .border_color(if primary {
                rgba((theme.accent << 8) | 0x66)
            } else if modern {
                oxideterm_gpui_ui::control_border_color(self.tokens)
            } else {
                seam
            })
            .bg(if primary {
                rgba((theme.accent << 8) | 0x1a)
            } else {
                oxideterm_gpui_ui::color_for_background(
                    welcome_card_background(theme),
                    has_background,
                    card_alpha,
                )
            })
            .when(modern && !primary && !has_background, |card| {
                card.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(self.tokens))
            })
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .hover(move |tile| {
                tile.bg(if primary {
                    rgba((theme.accent << 8) | 0x2b)
                } else {
                    oxideterm_gpui_ui::color_for_background(theme.bg_hover, has_background, 0x80)
                })
            });
        let card = if has_background || primary {
            base_card
        } else {
            oxideterm_gpui_ui::theme_card_surface_shadow(base_card, &self.tokens)
        }
        .cursor_pointer()
        .child(
            div()
                .size(px(28.0))
                .flex_none()
                .rounded(px(self.tokens.radii.sm))
                .when(!primary, |badge| {
                    badge
                        .border_1()
                        .border_color(rgba((theme.border << 8) | 0x66))
                        .bg(oxideterm_gpui_ui::color_for_background(
                            theme.bg_sunken,
                            has_background,
                            card_alpha,
                        ))
                })
                .when(primary, |badge| badge.bg(rgb(theme.accent)))
                .flex()
                .items_center()
                .justify_center()
                .child(render_lucide_icon(
                    icon,
                    15.0,
                    rgb(if primary {
                        theme.accent_text
                    } else {
                        theme.text
                    }),
                )),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .line_height(px(metrics.sm_line_height))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(theme.text))
                .child(self.i18n.t(title_key)),
        );

        self.host
            .bind_welcome_action(card, title_key, self.i18n.t(description_key), action, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_welcome_utility_row(
        &self,
        icon: LucideIcon,
        title_key: &str,
        description_key: &str,
        action: H::Action,
        is_first: bool,
        is_last: bool,
        has_background: bool,
        cx: &Context<H>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let metrics = welcome_workbench_metrics(self.tokens);
        let card_radius = if self.tokens.is_modern_shell() {
            self.tokens.radii.lg.max(14.0)
        } else {
            self.tokens.radii.lg
        };
        let inner_radius = oxideterm_gpui_ui::modal::rounded_shell_child_radius(card_radius);
        let row = div()
            .w_full()
            .min_w_0()
            .h(px(metrics.utility_row_height))
            .px(px(12.0))
            .when(is_first, |row| row.rounded_t(px(inner_radius)))
            .when(is_last, |row| row.rounded_b(px(inner_radius)))
            .flex()
            .items_center()
            .gap(px(10.0))
            .hover(move |row| {
                row.bg(oxideterm_gpui_ui::color_for_background(
                    theme.bg_hover,
                    has_background,
                    0x80,
                ))
            })
            .cursor_pointer()
            .child(render_lucide_icon(icon, 14.0, rgb(theme.text_muted)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .line_height(px(metrics.sm_line_height))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t(title_key)),
            )
            .child(render_lucide_icon(
                LucideIcon::ChevronRight,
                13.0,
                rgb(theme.text_muted),
            ));

        self.host
            .bind_welcome_action(row, title_key, self.i18n.t(description_key), action, cx)
    }

    fn welcome_recent_icon(&self, kind: WelcomeRecentKind) -> LucideIcon {
        match kind {
            WelcomeRecentKind::Ssh => LucideIcon::Server,
            WelcomeRecentKind::Sftp => LucideIcon::FolderSync,
            WelcomeRecentKind::Ble => LucideIcon::Bluetooth,
            WelcomeRecentKind::Serial => LucideIcon::Radio,
            WelcomeRecentKind::Telnet => LucideIcon::Terminal,
            WelcomeRecentKind::Mosh => LucideIcon::Wifi,
            WelcomeRecentKind::Et => LucideIcon::Wifi,
            WelcomeRecentKind::Rdp => LucideIcon::Monitor,
            WelcomeRecentKind::Vnc => LucideIcon::Layers,
            WelcomeRecentKind::Spice => LucideIcon::Gpu,
        }
    }

    fn welcome_recent_kind_label(&self, kind: WelcomeRecentKind) -> &'static str {
        match kind {
            WelcomeRecentKind::Ssh => "terminal.typeSsh",
            WelcomeRecentKind::Sftp => "sidebar.panels.sftp",
            WelcomeRecentKind::Ble => "modals.new_connection.transport_ble",
            WelcomeRecentKind::Serial => "modals.new_connection.transport_serial",
            WelcomeRecentKind::Telnet => "modals.new_connection.transport_telnet",
            WelcomeRecentKind::Mosh => "terminal.typeMosh",
            WelcomeRecentKind::Et => "terminal.typeEt",
            WelcomeRecentKind::Rdp => "modals.new_connection.transport_rdp",
            WelcomeRecentKind::Vnc => "modals.new_connection.transport_vnc",
            WelcomeRecentKind::Spice => "modals.new_connection.transport_spice",
        }
    }

    fn render_welcome_shortcuts(&self, has_background: bool, cx: &App) -> AnyElement {
        const WELCOME_SHORTCUTS: [(&str, &str); 6] = [
            ("app.commandPalette", "command_palette.title"),
            ("app.newConnection", "layout.empty.new_connection"),
            ("app.newTerminal", "layout.empty.new_local_terminal"),
            ("app.settings", "command_palette.cmd_settings"),
            ("app.toggleSidebar", "command_palette.cmd_toggle_sidebar"),
            ("app.showShortcuts", "layout.empty.keyboard_shortcuts"),
        ];

        let theme = self.tokens.ui;
        div()
            .pt(px(16.0))
            .w_full()
            .border_t_1()
            .border_color(rgba((theme.border << 8) | 0x55))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_start()
            .gap_x(px(18.0))
            .gap_y(px(8.0))
            // Invalid registry entries are omitted instead of showing a shortcut that cannot fire.
            .children(
                WELCOME_SHORTCUTS
                    .into_iter()
                    .filter_map(|(action_id, label_key)| {
                        let label_key = match action_id {
                            "app.newConnection" if self.actions.new_connection.is_none() => {
                                return None;
                            }
                            "app.newTerminal" => match self.actions.terminal.as_ref()? {
                                TerminalLaunch::Local(_) => label_key,
                                TerminalLaunch::Gateway(_) => "menu.new_terminal",
                            },
                            _ => label_key,
                        };
                        self.host
                            .welcome_shortcut(action_id, cx)
                            .map(|key| self.render_welcome_shortcut(key, label_key, has_background))
                    }),
            )
            .into_any_element()
    }

    fn render_welcome_shortcut(
        &self,
        key: String,
        label_key: &str,
        has_background: bool,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let card_alpha = oxideterm_gpui_ui::theme_glass_card_background_alpha(self.tokens);
        // Window imagery needs the stronger semantic text color to remain legible.
        let label_color = if has_background {
            theme.text
        } else {
            theme.text_muted
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(label_color))
            .child(
                div()
                    .rounded(px(self.tokens.radii.xs))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x80))
                    .bg(oxideterm_gpui_ui::color_for_background(
                        welcome_keycap_background(theme),
                        has_background,
                        card_alpha,
                    ))
                    .px(px(5.0))
                    .py(px(1.5))
                    .font_family(self.mono_font.clone())
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .line_height(px(14.0))
                    .text_color(rgb(theme.text))
                    .child(key),
            )
            .child(self.i18n.t(label_key))
            .into_any_element()
    }
}

pub const WELCOME_BRAND_BADGE_SIZE: f32 = 42.0;
const WELCOME_BRAND_BADGE_RADIUS: f32 = 9.5;

fn welcome_card_background(theme: oxideterm_theme::AppUiColors) -> u32 {
    if theme.is_light() {
        theme.bg_panel
    } else {
        theme.bg_card
    }
}

fn welcome_keycap_background(theme: oxideterm_theme::AppUiColors) -> u32 {
    if theme.is_light() {
        theme.bg_sunken
    } else {
        theme.bg_card
    }
}

#[derive(Clone, Copy, Debug)]
struct WelcomeWorkbenchMetrics {
    sm_line_height: f32,
    xs_line_height: f32,
    recent_row_height: f32,
    utility_row_height: f32,
    guidance_stack_gap: f32,
    primary_tile_height: f32,
}

fn welcome_workbench_metrics(tokens: &oxideterm_theme::ThemeTokens) -> WelcomeWorkbenchMetrics {
    // Explicit row and line heights keep CJK and ASCII labels at identical box
    // heights and align the full 4-row recent card bottom edge with the right
    // guidance stack without forcing `< 4` recent rows to stretch.
    let sm_line_height = (tokens.metrics.ui_text_sm + 5.0).round();
    let xs_line_height = (tokens.metrics.ui_text_xs + 4.0).round();
    let recent_row_height = (sm_line_height + 2.0 + xs_line_height + 16.0).max(48.0);
    let utility_row_height = sm_line_height + 26.0;
    let guidance_stack_gap = 12.0;
    let full_recent_card_height = 4.0 * recent_row_height + 5.0;
    let utility_card_height = 3.0 * utility_row_height + 4.0;
    let primary_tile_height =
        (full_recent_card_height - guidance_stack_gap - utility_card_height).max(52.0);
    WelcomeWorkbenchMetrics {
        sm_line_height,
        xs_line_height,
        recent_row_height,
        utility_row_height,
        guidance_stack_gap,
        primary_tile_height,
    }
}

fn welcome_workbench_layout(compact: bool, recent: gpui::Div, guidance: gpui::Div) -> gpui::Div {
    let container = div()
        .w_full()
        .min_w_0()
        .grid()
        .grid_cols(if compact { 1 } else { 2 })
        .items_start()
        .gap(px(if compact { 22.0 } else { 28.0 }));
    if compact {
        container
            .child(guidance.w_full().min_w_0())
            .child(recent.w_full().min_w_0())
    } else {
        container
            .child(recent.w_full().min_w_0())
            .child(guidance.w_full().min_w_0())
    }
}
