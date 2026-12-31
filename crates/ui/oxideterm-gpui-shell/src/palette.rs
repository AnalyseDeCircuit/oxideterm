//! Window-local command picker. Native providers retain their executable payloads.
pub mod catalog;
mod directory;
pub mod model;
pub use directory::{PaletteDirectory, PaletteResults, Source};
mod session;
mod state;
use gpui::{
    AnchoredPositionMode, AnyElement, App, Bounds, Context, Corner, CursorStyle, Entity,
    MouseButton, MouseDownEvent, ObjectFit, Pixels, Rgba, SharedString, StyledImage, Window,
    anchored, div, img, point, prelude::*, px, rgb, rgba, svg,
};
use model::*;
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    modal::{
        TauriBackdropRole, dialog_content, overlay_content_boundary, rounded_shell_child_radius,
        staged_overlay_root, staged_overlay_scrim,
    },
    motion::{ExitPhase, MotionDuration, UserSegmentedControlMotionState},
    virtual_list::*,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::CommandPaletteMode as PaletteMode;
pub use session::*;
pub use state::*;
use std::rc::Rc;

#[derive(Clone)]
pub enum ShellPaletteRequest {
    Execute(String),
    Close,
    QueryChanged(String),
    Select(usize, String),
}

pub fn needs_results(stroke: &gpui::Keystroke) -> bool {
    matches!(
        stroke.key.as_str(),
        "arrowdown" | "down" | "arrowup" | "up" | "pagedown" | "pageup" | "home" | "end"
    ) || (stroke.key == "enter" && !stroke.modifiers.platform)
}

pub fn key_request<A, R: AsRef<[RankedItem<A>]>>(
    stroke: &gpui::Keystroke,
    query: &str,
    selected: Option<usize>,
    items: impl FnOnce() -> R,
) -> Option<ShellPaletteRequest> {
    use ShellPaletteRequest::*;
    let step = match stroke.key.as_str() {
        "escape" if !stroke.modifiers.platform => return Some(Close),
        "enter" if !stroke.modifiers.platform => {
            let items = items();
            let items = items.as_ref();
            return resolve_command_palette_selected_index(items, selected)
                .map(|i| Execute(items[i].item.id.clone()));
        }
        "arrowdown" | "down" => PaletteStep::Forward(1),
        "arrowup" | "up" => PaletteStep::Backward(1),
        "pagedown" => PaletteStep::Forward(8),
        "pageup" => PaletteStep::Backward(8),
        "home" => PaletteStep::First,
        "end" => PaletteStep::Last,
        "backspace" if !stroke.modifiers.platform => {
            let mut query = query.to_owned();
            query.pop()?;
            return Some(QueryChanged(query));
        }
        _ => {
            let text = stroke.key_char.as_deref()?;
            return (!stroke.modifiers.platform
                && !stroke.modifiers.control
                && !text.chars().any(char::is_control))
            .then(|| QueryChanged(format!("{query}{text}")));
        }
    };
    let items = items();
    let items = items.as_ref();
    let index = match selected {
        Some(index) => next_enabled_palette_index(items, index, step),
        None if matches!(step, PaletteStep::Last | PaletteStep::Backward(_)) => {
            items.iter().rposition(|row| !row.item.disabled)
        }
        None => items.iter().position(|row| !row.item.disabled),
    };
    index.map(|i| Select(i, items[i].item.id.clone()))
}

pub fn query_placeholder(i18n: &I18n, palette: &CommandPaletteView) -> String {
    i18n.t(match palette.content {
        PaletteContent::TabScopes => "sidebar.tab_scope.search",
        PaletteContent::QuickBarCategories => "terminal.quick_commands.search_groups",
        PaletteContent::BackgroundTasks => "sidebar.background_tasks.search",
        PaletteContent::Commands => command_palette_placeholder_key(palette.mode),
    })
}
pub fn query_input(
    tokens: &ThemeTokens,
    i18n: &I18n,
    palette: &CommandPaletteView,
    viewport: &oxideterm_gpui_ui::text_input::TextInputViewport,
    caret_visible: bool,
    selected_range: Option<std::ops::Range<usize>>,
    active_offset: Option<usize>,
    marked_text: Option<&str>,
) -> gpui::Div {
    let placeholder = query_placeholder(i18n, palette);

    oxideterm_gpui_ui::text_input::text_input_with_viewport(
        tokens,
        oxideterm_gpui_ui::text_input::TextInputView {
            value: &palette.raw_query,
            placeholder,
            focused: true,
            caret_visible,
            secret: false,
            selected_all: false,
            selected_range,
            marked_text,
        },
        viewport,
        active_offset,
    )
    .flex_1()
    .min_w_0()
    .border_0()
    .bg(rgba(0))
    .px(px(0.))
    .text_size(px(tokens.metrics.ui_text_sm))
    .line_height(px(20.))
}
pub type PaletteDispatch = Rc<dyn Fn(ShellPaletteRequest, &mut Window, &mut App)>;
pub struct PaletteFrame<A> {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub palette: CommandPaletteView,
    pub ranked_items: Rc<PaletteResults<A>>,
    pub selected: Option<usize>,
    pub preview_selected: bool,
    pub titlebar_height: f32,
    pub scope_counts: Option<String>,
    /// Optional trigger bounds for popovers that emerge directly from a chrome pill
    /// (such as the titlebar tab-scope selector).
    pub anchor: Option<Bounds<Pixels>>,
    /// Platform text field including selection, marked text and caret hit testing.
    pub input: AnyElement,
}
type FrameSource<A> = dyn Fn(&mut Window, &mut App) -> Option<PaletteFrame<A>>;
pub struct ShellPalette<A: 'static> {
    frame: Box<FrameSource<A>>,
    request: PaletteDispatch,
}
impl<A: 'static> ShellPalette<A> {
    pub fn new<P: PaletteProvider>(
        model: &Entity<PaletteModel<P>>,
        frame: impl Fn(&mut Window, &mut App) -> Option<PaletteFrame<A>> + 'static,
        request: PaletteDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(model, |_, _, cx| cx.notify()).detach();
        Self {
            frame: Box::new(frame),
            request,
        }
    }
}
impl<A: Clone + 'static> Render for ShellPalette<A> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = (self.frame)(window, cx) else {
            return div().into_any_element();
        };
        let PaletteFrame {
            tokens,
            i18n,
            mono_font,
            palette,
            ranked_items,
            selected,
            preview_selected,
            titlebar_height,
            scope_counts,
            anchor,
            input,
        } = frame;
        let selected_index = resolve_command_palette_selected_index(&ranked_items, selected);
        let preview = selected_index
            .filter(|_| preview_selected)
            .map(|i| command_palette_connection_preview(&tokens, &ranked_items[i].item));
        Rc::new(PaletteStyle {
            tokens,
            i18n,
            mono_font,
            request: self.request.clone(),
            content: palette.content,
        })
        .panel(
            window,
            palette,
            ranked_items,
            selected_index,
            preview,
            titlebar_height,
            scope_counts,
            anchor,
            input,
        )
    }
}
struct PaletteStyle {
    tokens: ThemeTokens,
    i18n: I18n,
    mono_font: SharedString,
    request: PaletteDispatch,
    content: PaletteContent,
}
fn icon_element(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}
impl PaletteStyle {
    fn listener(
        &self,
        event: ShellPaletteRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let request = self.request.clone();
        move |_, window, cx| {
            request(event.clone(), window, cx);
            cx.stop_propagation();
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn panel<A: Clone + 'static>(
        self: Rc<Self>,
        window: &Window,
        palette: CommandPaletteView,
        ranked_items: Rc<PaletteResults<A>>,
        selected_index: Option<usize>,
        preview: Option<gpui::Stateful<gpui::Div>>,
        titlebar_height: f32,
        scope_counts: Option<String>,
        anchor: Option<Bounds<Pixels>>,
        input: AnyElement,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let compact = palette.content != PaletteContent::Commands;
        let anchored_bubble = palette.content == PaletteContent::TabScopes && anchor.is_some();
        let modern = self.tokens.is_modern_shell();
        let bubble_placement = anchor.filter(|_| anchored_bubble).map(|bounds| {
            let viewport_w = f32::from(viewport.width);
            let viewport_h = f32::from(viewport.height);
            let width = 292.0_f32.min((viewport_w - 16.0).max(220.0));
            let left = (f32::from(bounds.left()) + self.tokens.spacing.two)
                .clamp(8.0, (viewport_w - width - 8.0).max(8.0));
            let top = (f32::from(bounds.bottom()) + 4.0).clamp(4.0, (viewport_h - 160.0).max(4.0));
            let origin_x = ((f32::from(bounds.center().x) - left) / width).clamp(0.08, 0.92);
            (width, left, top, origin_x)
        });
        let palette_top = if let Some((_, _, top, _)) = bubble_placement {
            top
        } else if compact {
            titlebar_height + 4.0
        } else {
            f32::from(viewport.height) * COMMAND_PALETTE_TOP_RATIO
        };
        let preview_height = if preview.is_some() {
            COMMAND_PALETTE_CONNECTION_PREVIEW_HEIGHT
        } else {
            0.0
        };
        let list_max_height = command_palette_list_max_height(
            f32::from(viewport.height),
            palette_top,
            preview_height,
            compact,
        );
        let mode = palette.mode;
        let row_count = ranked_items.rows.len();
        let rows_height =
            (row_count as f32 * COMMAND_PALETTE_VIRTUAL_ROW_HEIGHT).min(list_max_height);
        let virtual_rows = ranked_items;
        let style = self.clone();
        let shell_radius = if modern {
            if anchored_bubble {
                self.tokens.radii.modern_menu()
            } else {
                self.tokens.radii.modern_palette()
            }
        } else if anchored_bubble {
            self.tokens.radii.lg.max(12.0)
        } else {
            self.tokens.radii.lg
        };
        let divider_color = if modern || anchored_bubble {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
        } else {
            rgba((self.tokens.ui.border << 8) | 0x59)
        };
        let footer_bg = if modern {
            rgba(0x00000000)
        } else if anchored_bubble {
            oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
        } else {
            rgba((self.tokens.ui.bg_panel << 8) | 0x26)
        };
        let footer_left = self.i18n.t(if compact {
            "sidebar.tab_scope.hint"
        } else {
            "command_palette.mode_hint"
        });
        let footer_right = if compact {
            scope_counts
        } else {
            Some(self.i18n.t("command_palette.footer_hint"))
        };

        let panel_shell = if let Some((width, _, _, _)) = bubble_placement {
            let border_color = if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.border)
            };
            let surface = oxideterm_gpui_ui::surface::material_surface(
                &self.tokens,
                div(),
                oxideterm_gpui_ui::surface::MaterialRole::Popover,
            )
            .when(oxideterm_gpui_ui::modal::backdrop_blur_allowed(), |s| {
                s.bg(oxideterm_gpui_ui::surface::color_with_alpha(
                    self.tokens.ui.bg_elevated,
                    0xf2,
                ))
            })
            .w(px(width))
            .overflow_hidden()
            .rounded(px(shell_radius))
            .when(modern, |s| s.clip_rounded())
            .border_1()
            .border_color(border_color)
            .font_family(oxideterm_gpui_ui::tauri_ui_font_family(
                self.tokens.metrics.font_family,
            ))
            .text_color(rgb(self.tokens.ui.text));
            oxideterm_gpui_ui::surface::theme_overlay_surface_shadow(surface, &self.tokens)
        } else {
            dialog_content(&self.tokens)
                .when(modern, |s| s.rounded(px(shell_radius)))
                .w(px(if compact {
                    compact_palette_panel_width(f32::from(viewport.width))
                } else {
                    command_palette_panel_width(f32::from(viewport.width))
                }))
        };
        let search_row_height = if anchored_bubble {
            36.0
        } else {
            COMMAND_PALETTE_INPUT_HEIGHT
        };

        let panel = panel_shell.child(
            div()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .h(px(search_row_height))
                        .px(px(if anchored_bubble { 10.0 } else { 12.0 }))
                        .flex()
                        .items_center()
                        .border_b_1()
                        .border_color(divider_color)
                        // The search row is the first painted child inside
                        // the rounded command palette shell; match the
                        // shell's inner curve instead of the outer border.
                        .rounded_t(px(rounded_shell_child_radius(shell_radius)))
                        .when(mode != PaletteMode::All, |row| {
                            row.child(self.render_command_palette_mode_badge(mode))
                        })
                        .child(self.render_command_palette_icon_slot(
                            LucideIcon::Search,
                            None,
                            false,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(div().ml(px(8.0)).flex_1().min_w_0().child(input)),
                )
                .child(
                    div().py(px(COMMAND_PALETTE_LIST_PADDING_Y)).child(
                        div()
                            .relative()
                            .id("command-palette-scroll")
                            .w_full()
                            .h(px(rows_height))
                            .max_h(px(list_max_height))
                            .child(tauri_virtual_uniform_list(
                                "command-palette-virtual-list",
                                row_count,
                                palette.scroll_handle.clone(),
                                TauriVirtualListSpec::new(
                                    px(COMMAND_PALETTE_VIRTUAL_ROW_HEIGHT),
                                    COMMAND_PALETTE_VIRTUAL_OVERSCAN,
                                ),
                                move |range, _window, _cx| {
                                    range
                                        .map(|row_index| {
                                            style.render_command_palette_virtual_row(
                                                virtual_rows.rows[row_index],
                                                &virtual_rows,
                                                selected_index,
                                                &palette.selection_motion,
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                },
                            )),
                    ),
                )
                .when_some(preview, |root, preview| root.child(preview))
                .when_some(palette.error, |root, error| {
                    root.child(
                        div()
                            .border_t_1()
                            .border_color(divider_color)
                            .px(px(12.0))
                            .py(px(8.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.error))
                            .child(error),
                    )
                })
                .child(
                    div()
                        .border_t_1()
                        .border_color(divider_color)
                        .bg(footer_bg)
                        .rounded_b(px(rounded_shell_child_radius(shell_radius)))
                        .px(px(12.0))
                        .py(px(6.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .line_height(px(16.0))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(footer_left)
                        .when_some(footer_right, |footer, right_label| {
                            footer.child(
                                div()
                                    .flex_none()
                                    .when(compact, |el| el.font_family(self.mono_font.clone()))
                                    .child(right_label),
                            )
                        }),
                ),
        );

        let visible = palette.phase == ExitPhase::Visible;
        if let Some((_, left, top, origin_x)) = bubble_placement {
            return staged_overlay_root()
                .on_mouse_down(MouseButton::Left, self.listener(ShellPaletteRequest::Close))
                .on_mouse_down(
                    MouseButton::Right,
                    self.listener(ShellPaletteRequest::Close),
                )
                .child(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .position(point(px(left), px(top)))
                        .position_mode(AnchoredPositionMode::Window)
                        .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                            &self.tokens,
                            ("command-palette-panel-motion", palette.motion_generation),
                            div().child(overlay_content_boundary(panel)),
                            -10.0,
                            0.86,
                            point(origin_x, 0.0),
                            MotionDuration::Control,
                            visible,
                        )),
                )
                .into_any_element();
        }
        staged_overlay_root()
            .items_start()
            .justify_center()
            .on_mouse_down(MouseButton::Left, self.listener(ShellPaletteRequest::Close))
            .on_mouse_down(
                MouseButton::Right,
                self.listener(ShellPaletteRequest::Close),
            )
            .child(staged_overlay_scrim(
                &self.tokens,
                ("command-palette-scrim", palette.motion_generation),
                TauriBackdropRole::CommandPalette,
                visible,
            ))
            .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                &self.tokens,
                ("command-palette-panel-motion", palette.motion_generation),
                div()
                    .mt(px(palette_top))
                    .child(overlay_content_boundary(panel)),
                -6.0,
                0.95,
                point(0.5, 0.0),
                MotionDuration::Control,
                visible,
            ))
            .into_any_element()
    }
    fn render_command_palette_mode_badge(&self, mode: PaletteMode) -> AnyElement {
        div()
            .mr(px(8.0))
            .rounded(px(self.tokens.radii.xs))
            .bg(rgba(
                (self.tokens.ui.accent << 8) | COMMAND_PALETTE_MODE_BADGE_ALPHA,
            ))
            .px(px(6.0))
            .py(px(2.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_family(self.mono_font.clone())
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(self.tokens.ui.accent))
            .child(match mode {
                PaletteMode::All => "",
                PaletteMode::Commands => ">",
                PaletteMode::Sessions => "@",
                PaletteMode::Connections => "#",
                PaletteMode::QuickCommands => "!",
            })
            .into_any_element()
    }

    fn render_command_palette_section_heading(
        &self,
        section: PaletteSection,
        show_separator: bool,
    ) -> AnyElement {
        let key = if self.content == PaletteContent::QuickBarCategories {
            "terminal.quick_commands.groups"
        } else if self.content == PaletteContent::TabScopes {
            if section == PaletteSection::Connections {
                "sidebar.tab_scope.connections"
            } else {
                "sidebar.tab_scope.categories"
            }
        } else {
            section_label_key(section)
        };
        let label = self.i18n.t(key);
        div()
            .w_full()
            .h(px(COMMAND_PALETTE_VIRTUAL_ROW_HEIGHT))
            .px(px(14.0))
            .when(show_separator, |heading| {
                heading
                    .border_t_1()
                    .border_color(if self.tokens.is_modern_shell() {
                        oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
                    } else {
                        rgba((self.tokens.ui.border << 8) | 0x40)
                    })
            })
            .flex()
            .items_center()
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .line_height(px(16.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(label)
            .into_any_element()
    }

    fn render_shortcut_keycap(&self, shortcut: String) -> AnyElement {
        let modern = self.tokens.is_modern_shell();
        div()
            .flex_none()
            .rounded(px(if modern {
                self.tokens.radii.modern_scaled(6.0, 10.0)
            } else {
                self.tokens.radii.sm
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgba((self.tokens.ui.border << 8) | 0x4d)
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.bg_panel)
            })
            .px(px(6.0))
            .py(px(2.0))
            .font_family(self.mono_font.clone())
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .line_height(px(14.0))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(shortcut)
            .into_any_element()
    }

    fn render_command_palette_row<A>(
        &self,
        ranked: &RankedItem<A>,
        detail_highlights: &[usize],
        index: usize,
        selected_index: Option<usize>,
        selection_motion: &UserSegmentedControlMotionState,
    ) -> AnyElement {
        let disabled = ranked.item.disabled;
        let selected = !disabled && selected_index == Some(index);
        let id = ranked.item.id.clone();
        let has_detail = ranked.item.detail.is_some();
        let primary_label = self.render_highlighted_palette_text(
            &ranked.item.label,
            &ranked.highlights,
            selected,
            disabled,
            false,
        );
        let mut label_row = div()
            .flex()
            .flex_1()
            .items_center()
            .min_w_0()
            .child(if has_detail {
                // Protect the primary title from being crushed by long secondary
                // paths or host details; detail truncates first.
                div()
                    .flex_shrink_0()
                    .max_w(gpui::relative(0.6))
                    .min_w_0()
                    .overflow_hidden()
                    .child(primary_label)
            } else {
                div().flex_1().min_w_0().child(primary_label)
            });
        if let Some(detail) = ranked.item.detail.as_ref() {
            label_row = label_row.child(
                div()
                    .ml(px(8.0))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .line_height(px(16.0))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.render_highlighted_palette_text(
                        detail,
                        detail_highlights,
                        false,
                        disabled,
                        true,
                    )),
            );
        }
        let modern = self.tokens.is_modern_shell();
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.bg_hover)
        };
        let has_trailing = ranked.item.count.is_some()
            || ranked.item.active
            || disabled
            || ranked.item.shortcut.is_some();

        let pill_radius = if modern {
            oxideterm_theme::UiRadii::modern_concentric(self.tokens.radii.modern_palette(), 9.0)
        } else {
            self.tokens.radii.sm
        };
        let selection_surface = selected.then(|| {
            let surface = div()
                .absolute()
                .inset_0()
                .rounded(px(pill_radius))
                .bg(if modern {
                    // Keep row selection neutral so accent-highlighted match glyphs
                    // remain crisp across vivid themes.
                    if self.tokens.ui.is_light() {
                        rgb(self.tokens.ui.bg_card)
                    } else {
                        rgba(0xffffff14)
                    }
                } else {
                    rgb(self.tokens.ui.bg_hover)
                })
                .when(modern, |surface| {
                    surface
                        .border_1()
                        .border_color(oxideterm_gpui_ui::control_border_color(&self.tokens))
                });
            selection_motion.render_vertical(
                COMMAND_PALETTE_SELECTION_MOTION_ID,
                index,
                &self.tokens,
                surface,
            )
        });

        let row_pill = div()
            .id(("command-palette-row", index))
            .role(gpui::Role::ListBoxOption)
            .aria_label(ranked.item.label.clone())
            .aria_selected(selected)
            .when(selected, |row| row.aria_active_descendant())
            .relative()
            .w_full()
            .h_full()
            .px(px(if modern { 10.0 } else { 8.0 }))
            .rounded(px(pill_radius))
            .flex()
            .items_center()
            .gap(px(COMMAND_PALETTE_ITEM_GAP))
            .bg(rgba(0x00000000))
            .text_color(if selected {
                rgb(self.tokens.ui.text_heading)
            } else if disabled {
                rgb(self.tokens.ui.text_muted)
            } else {
                rgb(self.tokens.ui.text)
            })
            .when(!selected && !disabled, |row| {
                row.hover(move |row| row.bg(hover_bg))
            })
            .cursor(if disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .when(!disabled, |row| {
                row.on_mouse_move({
                    let request = self.request.clone();
                    let hover_id = id.clone();
                    move |_: &gpui::MouseMoveEvent, window, cx| {
                        request(
                            ShellPaletteRequest::Select(index, hover_id.clone()),
                            window,
                            cx,
                        )
                    }
                })
                .on_mouse_down(
                    MouseButton::Left,
                    self.listener(ShellPaletteRequest::Execute(id)),
                )
            })
            .when_some(selection_surface, |row, surface| row.child(surface))
            .child(self.render_command_palette_icon_slot(
                ranked.item.icon,
                ranked.item.icon_appearance,
                selected,
                if selected {
                    rgb(self.tokens.ui.accent)
                } else {
                    rgb(self.tokens.ui.text_muted)
                },
            ))
            .child(label_row)
            .when(has_trailing, |row| {
                let mut trailing = div()
                    .ml_auto()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0));
                if let Some(count) = ranked.item.count.as_ref() {
                    let badge = div()
                        .font_family(self.mono_font.clone())
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(if ranked.item.active {
                            self.tokens.ui.accent
                        } else {
                            self.tokens.ui.text_muted
                        }))
                        .child(count.clone());
                    trailing =
                        trailing.child(if ranked.item.section == PaletteSection::Connections {
                            badge
                                .px(px(6.0))
                                .py(px(1.5))
                                .rounded(px(self.tokens.radii.xs))
                                .bg(if modern {
                                    oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                                } else {
                                    rgba((self.tokens.ui.bg_panel << 8) | 0x99)
                                })
                                .border_1()
                                .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
                        } else {
                            badge
                        });
                }
                if ranked.item.active {
                    trailing = trailing.child(icon_element(
                        LucideIcon::Check,
                        13.0,
                        rgb(self.tokens.ui.accent),
                    ));
                }
                if disabled {
                    trailing = trailing.child(
                        div()
                            .rounded(px(if modern {
                                self.tokens.radii.modern_scaled(6.0, 10.0)
                            } else {
                                self.tokens.radii.xs
                            }))
                            .bg(if modern {
                                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                            } else {
                                rgb(self.tokens.ui.bg_panel)
                            })
                            .px(px(6.0))
                            .py(px(2.0))
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t("common.disabled")),
                    );
                }
                if let Some(shortcut) = ranked.item.shortcut.as_ref() {
                    trailing = trailing.child(self.render_shortcut_keycap(shortcut.clone()));
                }
                row.child(trailing)
            });

        div()
            .w_full()
            .h(px(COMMAND_PALETTE_VIRTUAL_ROW_HEIGHT))
            .px(px(6.0))
            .child(row_pill)
            .into_any_element()
    }

    fn render_command_palette_virtual_row<A>(
        &self,
        row: CommandPaletteVirtualRow,
        results: &PaletteResults<A>,
        selected_index: Option<usize>,
        selection_motion: &UserSegmentedControlMotionState,
    ) -> AnyElement {
        match row {
            CommandPaletteVirtualRow::Heading {
                section,
                show_separator,
            } => self.render_command_palette_section_heading(section, show_separator),
            CommandPaletteVirtualRow::Item { item_index } => self.render_command_palette_row(
                &results[item_index],
                &results.details[item_index],
                item_index,
                selected_index,
                selection_motion,
            ),
            CommandPaletteVirtualRow::Empty => div()
                .w_full()
                .h(px(COMMAND_PALETTE_VIRTUAL_ROW_HEIGHT))
                .px(px(16.0))
                .flex()
                .items_center()
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("command_palette.no_results"))
                .into_any_element(),
        }
    }

    fn render_command_palette_icon_slot(
        &self,
        icon: LucideIcon,
        appearance: Option<PaletteIconAppearance>,
        selected: bool,
        fallback_color: Rgba,
    ) -> AnyElement {
        let Some(appearance) = appearance else {
            return div()
                .w(px(COMMAND_PALETTE_ICON_SLOT))
                .h(px(COMMAND_PALETTE_ICON_SLOT))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(icon_element(
                    icon,
                    COMMAND_PALETTE_ICON_SLOT,
                    fallback_color,
                ))
                .into_any_element();
        };

        let has_bg = appearance.background.is_some();
        let draw_size = if has_bg {
            13.0
        } else {
            COMMAND_PALETTE_ICON_SLOT
        };
        let dark_surface = !self.tokens.ui.is_light();
        let glyph = if let Some(path) = appearance.artwork_path {
            if dark_surface && let Some(tint) = appearance.artwork_dark_tint {
                let tinted = rgba((tint << 8) | if selected { 0xff } else { 0xd4 });
                if let Some((w, h)) = appearance.artwork_aspect {
                    let aspect = w as f32 / h as f32;
                    let (draw_w, draw_h) = if aspect >= 1.0 {
                        (draw_size, draw_size / aspect)
                    } else {
                        (draw_size * aspect, draw_size)
                    };
                    svg()
                        .path(path)
                        .w(px(draw_w))
                        .h(px(draw_h))
                        .text_color(tinted)
                        .into_any_element()
                } else {
                    svg()
                        .path(path)
                        .size(px(draw_size))
                        .text_color(tinted)
                        .into_any_element()
                }
            } else {
                img(path)
                    .size(px(draw_size))
                    .object_fit(ObjectFit::Contain)
                    .opacity(if selected { 1.0 } else { 0.86 })
                    .into_any_element()
            }
        } else {
            let color = appearance.color.map(rgb).unwrap_or(fallback_color);
            icon_element(icon, draw_size, color).into_any_element()
        };

        let mut slot = div()
            .w(px(if has_bg {
                20.0
            } else {
                COMMAND_PALETTE_ICON_SLOT
            }))
            .h(px(if has_bg {
                20.0
            } else {
                COMMAND_PALETTE_ICON_SLOT
            }))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(glyph);

        if let Some(bg_hex) = appearance.background {
            slot = slot
                .rounded(px(5.0))
                .bg(rgba((bg_hex << 8) | 0x2e))
                .border_1()
                .border_color(rgba((bg_hex << 8) | 0x55));
        }

        slot.into_any_element()
    }

    fn render_highlighted_palette_text(
        &self,
        text: &str,
        highlights: &[usize],
        selected: bool,
        disabled: bool,
        muted: bool,
    ) -> AnyElement {
        let label = div()
            .min_w_0()
            .truncate()
            .text_size(px(if muted {
                self.tokens.metrics.ui_text_xs
            } else {
                self.tokens.metrics.ui_text_sm
            }))
            .line_height(px(if muted { 16.0 } else { 20.0 }))
            .text_color(rgb(if selected {
                self.tokens.ui.text_heading
            } else if muted || disabled {
                self.tokens.ui.text_muted
            } else {
                self.tokens.ui.text
            }));
        if highlights.is_empty() {
            return label.child(text.to_owned()).into_any_element();
        }
        let mut positions = highlights.iter().copied().peekable();
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        // Search returns character indices; styled text uses UTF-8 byte ranges.
        for (index, (offset, ch)) in text.char_indices().enumerate() {
            if positions.peek().is_none() {
                break;
            }
            if positions.next_if_eq(&index).is_some() {
                let end = offset + ch.len_utf8();
                if let Some(previous) = ranges.last_mut()
                    && previous.end == offset
                {
                    previous.end = end;
                } else {
                    ranges.push(offset..end);
                }
            }
        }
        let highlighted = gpui::StyledText::new(text.to_owned()).with_highlights(
            ranges.into_iter().map(|range| {
                (
                    range,
                    gpui::HighlightStyle {
                        color: Some(rgb(self.tokens.ui.accent).into()),
                        font_weight: Some(gpui::FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )
            }),
        );
        label.child(highlighted).into_any_element()
    }
}
