use gpui::{
    AnyElement, Bounds, Context, CursorStyle, MouseButton, MouseDownEvent, Pixels, Point, Rgba,
    SharedString, Window, div, prelude::*, px, relative, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    icons::LucideIcon,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::{
    PaneId, PaneNode, SplitDirection, TabId, TerminalSessionId, adjusted_split_sizes,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
pub const SPLIT_HANDLE_LINE_ALPHA: u32 = 0x59;
const SPLIT_HANDLE_HOVER_BG_ALPHA: u32 = 0x10;
const SPLIT_HANDLE_ACTIVE_BG_ALPHA: u32 = 0x1a;
const SPLIT_HANDLE_HOVER_LINE_ALPHA: u32 = 0xb3;
const SPLIT_HANDLE_ACTIVE_LINE_ALPHA: u32 = 0xff;
const SPLIT_HANDLE_LINE_WIDTH: f32 = 1.0;
const SPLIT_HANDLE_HOVER_LINE_WIDTH: f32 = 2.0;
const SPLIT_HANDLE_ACTIVE_LINE_WIDTH: f32 = 2.0;

#[derive(Clone)]
pub struct SplitDrag {
    pub tab_id: TabId,
    group_id: PaneId,
    handle_index: usize,
    direction: SplitDirection,
    start_position: gpui::Point<Pixels>,
    start_sizes: Vec<f32>,
    start_extent: f32,
}

impl SplitDrag {
    pub fn resize_at(&self, point: Point<Pixels>) -> ShellPaneRequest {
        let distance = match self.direction {
            SplitDirection::Horizontal => point.x - self.start_position.x,
            SplitDirection::Vertical => point.y - self.start_position.y,
        };
        let delta = f32::from(distance) / self.start_extent.max(1.0) * 100.;
        ShellPaneRequest::Resize(
            self.tab_id,
            self.group_id,
            adjusted_split_sizes(&self.start_sizes, self.handle_index, delta),
        )
    }
}

#[derive(Clone, Copy)]
pub enum PaneContent {
    Page(TabId),
    Terminal(TerminalSessionId),
}

#[derive(Clone)]
struct DraggedPane {
    tab: TabId,
    pane: PaneId,
    title: SharedString,
    tokens: ThemeTokens,
}
impl Render for DraggedPane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(self.tokens.radii.sm))
            .bg(rgb(self.tokens.ui.bg_panel))
            .text_color(rgb(self.tokens.ui.text))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .child(self.title.clone())
    }
}

pub struct MountedPane {
    pub title: String,
    pub body: AnyElement,
    /// Embedded views own their pointer events, so select them during capture.
    pub capture_focus: bool,
    pub toolbar: Option<(AnyElement, f32)>,
    pub overlays: Vec<AnyElement>,
}

#[derive(Clone)]
pub enum ShellPaneRequest {
    Focus(TabId, PaneId, PaneContent),
    ToggleZoom(TabId, PaneId),
    Swap(TabId, PaneId, PaneId),
    MoveOut(TabId, PaneId, PaneContent, bool),
    ClosePane(TabId, PaneId, PaneContent),
    StartResize(SplitDrag),
    Resize(TabId, PaneId, Vec<f32>),
    Reset(TabId, PaneId),
    Drop {
        source: TabId,
        target: SplitDropTarget,
    },
}

/// Outer rounded-sheet edges touching a pane tree leaf (true only when no tab
/// bar, split header, docked rail, or bottom dock already buffers that edge).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaneSheetEdges {
    pub clearance: f32,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl PaneSheetEdges {
    pub fn modern_clearance(tokens: &ThemeTokens) -> f32 {
        if tokens.is_modern_shell() {
            (oxideterm_gpui_ui::surface::modern_workspace_sheet_radius(tokens) * 0.5).ceil()
        } else {
            0.0
        }
    }
}

pub trait PaneHost: crate::ShellHost {
    fn overlay_visible(&self, window: &Window) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn mount_pane(
        &mut self,
        tab: TabId,
        pane: PaneId,
        content: PaneContent,
        split: bool,
        edges: PaneSheetEdges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<MountedPane>;
    fn pane_request(
        &mut self,
        request: ShellPaneRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;
}

pub struct PaneTree<'a> {
    pub tab: TabId,
    pub active: Option<PaneId>,
    pub zoomed: Option<PaneId>,
    pub drag: Option<SplitDrag>,
    pub dim_inactive_panes: bool,
    pub blur_inactive_panes: bool,
    pub sheet_edges: PaneSheetEdges,
    pub supports_detach: bool,
    pub drop_regions: Option<Rc<RefCell<Vec<SplitDropRegion>>>>,
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
    pub header_background: Rgba,
    pub divider: Rgba,
    pub canvas_tint: Option<Rgba>,
}

pub fn split_ratio_badge(tokens: &ThemeTokens, first_pct: f32, second_pct: f32) -> gpui::Div {
    let first = first_pct.round().clamp(1.0, 99.0) as i32;
    let second = second_pct.round().clamp(1.0, 99.0) as i32;
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    div()
        .flex_none()
        .px(px(7.0))
        .py(px(2.0))
        .when_else(
            modern,
            |pill| pill.rounded_full(),
            |pill| pill.rounded(px(tokens.radii.sm)),
        )
        .border_1()
        .border_color(if modern {
            oxideterm_gpui_ui::modern_popover_border_color(tokens)
        } else {
            rgb(theme.border_strong)
        })
        .bg(rgb(theme.bg_elevated))
        .shadow(oxideterm_gpui_ui::theme_overlay_shadow(tokens))
        .whitespace_nowrap()
        .text_size(px(11.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .font_features(oxideterm_gpui_ui::tabular_nums_features())
        .text_color(rgb(theme.text_heading))
        .child(format!("{first}% · {second}%"))
}

fn inactive_pane_dim_veil_rgba(tokens: &ThemeTokens) -> u32 {
    if tokens.ui.is_light() {
        // Subtle neutral recess on light panes so inactive backgrounds separate
        // clearly even when mostly empty, without washing out dark text.
        return 0x0000_0016;
    }
    let bg = tokens.terminal.background;
    let max_channel = ((bg >> 16) & 0xff).max((bg >> 8) & 0xff).max(bg & 0xff);
    if max_channel <= 0x10 {
        // Pitch-black / OLED themes have no headroom to darken further; lift
        // slightly toward the elevated surface so inactive panes stay distinct.
        return (tokens.ui.bg_elevated << 8) | 0x38;
    }
    // Darken unfocused dark panes evenly (~22%) so both empty backgrounds and
    // foreground text recede together instead of only fading foreground text.
    0x0000_0038
}

pub fn inactive_pane_dim_scrim(tokens: &ThemeTokens) -> gpui::Div {
    div()
        .absolute()
        .inset_0()
        .bg(rgba(inactive_pane_dim_veil_rgba(tokens)))
}

/// Privacy blur curtain rendered over inactive panes or the active viewport
/// when Privacy Curtain is enabled. Hovering temporarily reveals the underlying
/// content without mutating focus or blocking clicks.
pub fn privacy_blur_curtain(tokens: &ThemeTokens, blur_allowed: bool) -> gpui::Div {
    let veil_alpha: u32 = if blur_allowed { 0x88 } else { 0xe6 };
    let veil = rgba((tokens.ui.bg_panel << 8) | veil_alpha);
    div()
        .absolute()
        .inset_0()
        .when(blur_allowed, |el| el.backdrop_blur(px(14.0)))
        .bg(veil)
        .hover(|style| style.opacity(0.0))
}

impl PaneTree<'_> {
    pub fn render<H: PaneHost>(
        &self,
        root: &PaneNode,
        host: &mut H,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> AnyElement {
        let split = root.pane_count() > 1;
        if split
            && let Some((pane, content)) = self.zoomed.and_then(|pane| {
                root.session_id_for_pane(pane)
                    .map(|session| (pane, PaneContent::Terminal(session)))
                    .or_else(|| {
                        root.page_id_for_pane(pane)
                            .map(|page| (pane, PaneContent::Page(page)))
                    })
            })
        {
            return self.leaf(pane, content, split, self.sheet_edges, host, window, cx);
        }
        self.render_node(root, split, self.sheet_edges, host, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn leaf<H: PaneHost>(
        &self,
        pane: PaneId,
        content: PaneContent,
        split: bool,
        mut edges: PaneSheetEdges,
        host: &mut H,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> AnyElement {
        let tab = self.tab;
        if split {
            // Split panes render a 28px header bar at the top, clearing the rounded top corners.
            edges.top = false;
        }
        let Some(mount) = host.mount_pane(tab, pane, content, split, edges, window, cx) else {
            return div().size_full().into_any_element();
        };
        let id = match content {
            PaneContent::Page(_) => "workspace-page",
            PaneContent::Terminal(_) => "workspace-pane",
        };
        let focus = cx.listener(move |host, _: &MouseDownEvent, window, cx| {
            if host.overlay_visible(window) {
                host.request(crate::ShellRequest::DismissOverlay, window, cx);
                if matches!(content, PaneContent::Terminal(_)) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
            host.pane_request(ShellPaneRequest::Focus(tab, pane, content), window, cx);
        });
        let inactive_split =
            split && self.zoomed.is_none() && self.active.is_some_and(|active| active != pane);
        let blur_inactive = inactive_split && self.blur_inactive_panes;
        let dim_inactive = inactive_split && !blur_inactive && self.dim_inactive_panes;
        let header = split.then(|| self.header(pane, content, mount.title, cx));
        let frame = div()
            .id((id, pane.0))
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();
        let frame = if mount.capture_focus {
            frame
                .flex()
                .flex_col()
                .capture_any_mouse_down(focus)
                .children(header)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .relative()
                        .child(mount.body)
                        .when(blur_inactive, |body| {
                            body.child(privacy_blur_curtain(
                                &self.tokens,
                                oxideterm_gpui_ui::modal::backdrop_blur_allowed(),
                            ))
                        })
                        .when(dim_inactive, |body| {
                            body.child(inactive_pane_dim_scrim(&self.tokens))
                        }),
                )
        } else {
            let top = mount.toolbar.as_ref().map_or(0., |(_, height)| *height)
                + if split { 28. } else { 0. };
            frame
                .relative()
                .when(host.overlay_visible(window), |frame| {
                    frame.capture_any_mouse_down(cx.listener(move |host, _, window, cx| {
                        if host.overlay_visible(window) {
                            host.request(crate::ShellRequest::DismissOverlay, window, cx);
                            if matches!(content, PaneContent::Terminal(_)) {
                                host.pane_request(
                                    ShellPaneRequest::Focus(tab, pane, content),
                                    window,
                                    cx,
                                );
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        }
                    }))
                })
                .on_mouse_down(MouseButton::Left, focus)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .children(header)
                        .children(mount.toolbar.map(|(bar, _)| bar)),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .child(mount.body)
                        .when(blur_inactive, |body| {
                            body.child(privacy_blur_curtain(
                                &self.tokens,
                                oxideterm_gpui_ui::modal::backdrop_blur_allowed(),
                            ))
                        })
                        .when(dim_inactive, |body| {
                            body.child(inactive_pane_dim_scrim(&self.tokens))
                        }),
                )
        }
        .on_drop(cx.listener(move |host, drag: &DraggedPane, window, cx| {
            if drag.tab == tab && drag.pane != pane {
                host.pane_request(ShellPaneRequest::Swap(tab, drag.pane, pane), window, cx);
                cx.stop_propagation()
            }
        }))
        .children(mount.overlays)
        .into_any_element();
        if let Some(regions) = &self.drop_regions {
            measure_drop_region(tab, Some(pane), frame, regions.clone(), |_, _| {})
        } else {
            frame
        }
    }

    fn header<H: PaneHost>(
        &self,
        pane: PaneId,
        content: PaneContent,
        title: String,
        cx: &mut Context<H>,
    ) -> AnyElement {
        let tab = self.tab;
        let tokens = self.tokens;
        let action =
            |icon: LucideIcon, key: &'static str, accent: bool, request: ShellPaneRequest| {
                let label = self.i18n.t(key);
                let mut options = IconButtonOptions::opaque_toolbar(22., ButtonRadius::Md);
                if accent {
                    options.has_background = true;
                    options.background = Some(rgba((tokens.ui.accent << 8) | 0x22));
                }
                icon_button(
                    &tokens,
                    svg()
                        .path(icon.path())
                        .size(px(13.))
                        .text_color(rgb(if accent {
                            tokens.ui.accent
                        } else {
                            tokens.ui.text_muted
                        }))
                        .into_any_element(),
                    options,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |host, _, window, cx| {
                        host.pane_request(request.clone(), window, cx);
                        cx.stop_propagation()
                    }),
                )
                .id(key)
                .active(|style| style.opacity(0.76))
                .flex_none()
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
                })
            };
        let zoomed = self.zoomed == Some(pane);
        let is_active = self.active == Some(pane);
        let header_group = SharedString::from(format!("pane-header-group-{}", pane.0));
        let actions_row = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .when(!is_active && !zoomed, |row| {
                row.opacity(0.0)
                    .group_hover(header_group.clone(), |style| style.opacity(1.0))
            })
            .child(action(
                if zoomed {
                    LucideIcon::Layers
                } else {
                    LucideIcon::Square
                },
                if zoomed {
                    "tabbar.restore_pane_layout"
                } else {
                    "tabbar.zoom_pane"
                },
                zoomed,
                ShellPaneRequest::ToggleZoom(tab, pane),
            ))
            .child(action(
                LucideIcon::AppWindow,
                "tabbar.move_pane_to_tab",
                false,
                ShellPaneRequest::MoveOut(tab, pane, content, false),
            ))
            .when(self.supports_detach, |row| {
                row.child(action(
                    LucideIcon::ExternalLink,
                    "tabbar.move_pane_to_window",
                    false,
                    ShellPaneRequest::MoveOut(tab, pane, content, true),
                ))
            })
            .child(action(
                LucideIcon::X,
                "command_palette.cmd_close_pane",
                false,
                ShellPaneRequest::ClosePane(tab, pane, content),
            ));

        div()
            .group(header_group)
            .h(px(28.))
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(6.))
            .when_some(
                oxideterm_gpui_ui::in_app_frosted_glass_blur(14.0),
                |header, radius| header.backdrop_blur(radius),
            )
            .bg(self.header_background)
            .border_b_1()
            .border_color(if is_active {
                rgba((tokens.ui.accent << 8) | 0x80)
            } else {
                self.divider
            })
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(if is_active {
                tokens.ui.text_heading
            } else {
                tokens.ui.text_muted
            }))
            .when(is_active, |row| {
                row.child(
                    div()
                        .flex_none()
                        .size(px(5.0))
                        .rounded_full()
                        .bg(rgb(tokens.ui.accent)),
                )
            })
            .child(
                div()
                    .id(("pane-drag-title", pane.0))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(is_active, |label| {
                        label.font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .cursor(CursorStyle::OpenHand)
                    .on_drag(
                        DraggedPane {
                            tab,
                            pane,
                            title: title.clone().into(),
                            tokens,
                        },
                        |drag, _, _, cx| cx.new(|_| drag.clone()),
                    )
                    .child(title),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host, event: &MouseDownEvent, window, cx| {
                    if event.click_count == 2 {
                        host.pane_request(ShellPaneRequest::ToggleZoom(tab, pane), window, cx);
                        cx.stop_propagation()
                    }
                }),
            )
            .child(actions_row)
            .into_any_element()
    }

    fn render_node<H: PaneHost>(
        &self,
        node: &PaneNode,
        split: bool,
        edges: PaneSheetEdges,
        host: &mut H,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> AnyElement {
        let tab_id = self.tab;
        match node {
            PaneNode::Leaf {
                pane_id,
                session_id,
            } => self.leaf(
                *pane_id,
                PaneContent::Terminal(*session_id),
                split,
                edges,
                host,
                window,
                cx,
            ),
            PaneNode::Page { pane_id, tab_id } => self.leaf(
                *pane_id,
                PaneContent::Page(*tab_id),
                split,
                edges,
                host,
                window,
                cx,
            ),
            PaneNode::Group {
                id,
                direction,
                children,
            } => {
                let sizes = node.split_sizes();
                let extent = Rc::new(Cell::new(1.0_f32));
                let mut group = div()
                    .id(("workspace-pane-group", id.0))
                    .size_full()
                    .flex()
                    .overflow_hidden();
                group = match direction {
                    SplitDirection::Horizontal => group.flex_row(),
                    SplitDirection::Vertical => group.flex_col(),
                };

                let child_count = children.len();
                for (index, child) in children.iter().enumerate() {
                    let child_edges = match direction {
                        SplitDirection::Horizontal => PaneSheetEdges {
                            left: edges.left && index == 0,
                            right: edges.right && index + 1 == child_count,
                            ..edges
                        },
                        SplitDirection::Vertical => PaneSheetEdges {
                            top: edges.top && index == 0,
                            bottom: edges.bottom && index + 1 == child_count,
                            ..edges
                        },
                    };
                    let basis = relative(sizes.get(index).copied().unwrap_or(0.0) / 100.0);
                    group = group.child(
                        div()
                            .flex_none()
                            .flex_basis(basis)
                            .flex_shrink_1()
                            .relative()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .child(self.render_node(
                                        &child.node,
                                        split,
                                        child_edges,
                                        host,
                                        window,
                                        cx,
                                    )),
                            ),
                    );
                    if index + 1 < children.len() {
                        let group_id = *id;
                        let direction = *direction;
                        let start_sizes = sizes.clone();
                        let drag_extent = extent.clone();
                        let active_drag = self.drag.as_ref().is_some_and(|drag| {
                            drag.tab_id == tab_id
                                && drag.group_id == group_id
                                && drag.handle_index == index
                                && drag.direction == direction
                        });
                        // Glass canvases tint only the handle strip; pane bodies keep their
                        // own base tint so overlapping fills never compound alpha.
                        let handle_bg = if active_drag {
                            rgba((self.tokens.ui.accent << 8) | SPLIT_HANDLE_ACTIVE_BG_ALPHA)
                        } else {
                            self.canvas_tint.unwrap_or(rgba(0x00000000))
                        };
                        let handle_hover_bg =
                            (active_drag || self.canvas_tint.is_none()).then(|| {
                                let alpha = if active_drag {
                                    SPLIT_HANDLE_ACTIVE_BG_ALPHA
                                } else {
                                    SPLIT_HANDLE_HOVER_BG_ALPHA
                                };
                                rgba((self.tokens.ui.accent << 8) | alpha)
                            });
                        let line_color = if active_drag {
                            rgba((self.tokens.ui.accent << 8) | SPLIT_HANDLE_ACTIVE_LINE_ALPHA)
                        } else {
                            self.divider
                        };
                        let line_width = if active_drag {
                            SPLIT_HANDLE_ACTIVE_LINE_WIDTH
                        } else {
                            SPLIT_HANDLE_LINE_WIDTH
                        };
                        let highlighted_line_width = if active_drag {
                            SPLIT_HANDLE_ACTIVE_LINE_WIDTH
                        } else {
                            SPLIT_HANDLE_HOVER_LINE_WIDTH
                        };
                        let highlighted_line_alpha = if active_drag {
                            SPLIT_HANDLE_ACTIVE_LINE_ALPHA
                        } else {
                            SPLIT_HANDLE_HOVER_LINE_ALPHA
                        };
                        let highlighted_line_color =
                            rgba((self.tokens.ui.accent << 8) | highlighted_line_alpha);
                        let split_handle_size = self.tokens.metrics.split_handle_size;
                        let handle_group = SharedString::from(format!(
                            "workspace-split-handle-{}-{index}",
                            group_id.0
                        ));
                        // The full handle remains easy to acquire while only the
                        // centered visual line grows on hover and during drag.
                        let line = div()
                            .absolute()
                            .bg(line_color)
                            .when(direction == SplitDirection::Horizontal, |line| {
                                line.top_0()
                                    .bottom_0()
                                    .left(px((split_handle_size - line_width) / 2.0))
                                    .w(px(line_width))
                            })
                            .when(direction == SplitDirection::Vertical, |line| {
                                line.left_0()
                                    .right_0()
                                    .top(px((split_handle_size - line_width) / 2.0))
                                    .h(px(line_width))
                            })
                            .group_hover(handle_group.clone(), move |style| {
                                let style = style.bg(highlighted_line_color);
                                match direction {
                                    SplitDirection::Horizontal => style
                                        .left(
                                            px((split_handle_size - highlighted_line_width) / 2.0),
                                        )
                                        .w(px(highlighted_line_width)),
                                    SplitDirection::Vertical => style
                                        .top(px((split_handle_size - highlighted_line_width) / 2.0))
                                        .h(px(highlighted_line_width)),
                                }
                            });
                        let ratio_badge = active_drag.then(|| {
                            let first = sizes.get(index).copied().unwrap_or(50.0);
                            let second = sizes.get(index + 1).copied().unwrap_or(50.0);
                            gpui::deferred(split_ratio_badge(&self.tokens, first, second))
                                .with_priority(10)
                        });
                        let mut handle = div()
                            .flex_none()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .group(handle_group)
                            .bg(handle_bg)
                            .when_some(handle_hover_bg, |handle, bg| {
                                handle.hover(move |style| style.bg(bg))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |host, event: &MouseDownEvent, window, cx| {
                                    let request = if event.click_count >= 2 {
                                        ShellPaneRequest::Reset(tab_id, group_id)
                                    } else {
                                        ShellPaneRequest::StartResize(SplitDrag {
                                            tab_id,
                                            group_id,
                                            handle_index: index,
                                            direction,
                                            start_position: event.position,
                                            start_sizes: start_sizes.clone(),
                                            start_extent: drag_extent.get(),
                                        })
                                    };
                                    host.pane_request(request, window, cx);
                                }),
                            )
                            .child(line)
                            .children(ratio_badge);
                        handle = match direction {
                            SplitDirection::Horizontal => handle
                                .w(px(self.tokens.metrics.split_handle_size))
                                .h_full()
                                .cursor(CursorStyle::ResizeColumn),
                            SplitDirection::Vertical => handle
                                .h(px(self.tokens.metrics.split_handle_size))
                                .w_full()
                                .cursor(CursorStyle::ResizeRow),
                        };
                        group = group.child(handle);
                    }
                }

                let direction = *direction;
                let handle_extent =
                    self.tokens.metrics.split_handle_size * children.len().saturating_sub(1) as f32;
                div()
                    .size_full()
                    .child(group)
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            extent.set(
                                f32::from(match direction {
                                    SplitDirection::Horizontal => bounds.size.width,
                                    SplitDirection::Vertical => bounds.size.height,
                                }) - handle_extent,
                            );
                        }
                    })
                    .into_any_element()
            }
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitDropEdge {
    Left,
    Right,
    Top,
    Bottom,
}

impl SplitDropEdge {
    pub fn placement(self) -> (SplitDirection, bool) {
        match self {
            Self::Left => (SplitDirection::Horizontal, true),
            Self::Right => (SplitDirection::Horizontal, false),
            Self::Top => (SplitDirection::Vertical, true),
            Self::Bottom => (SplitDirection::Vertical, false),
        }
    }
}

#[derive(Clone, Copy)]
pub struct SplitDropRegion {
    pub tab: TabId,
    pub pane: Option<PaneId>,
    pub bounds: Bounds<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitDropTarget {
    pub tab: TabId,
    pub pane: Option<PaneId>,
    pub edge: SplitDropEdge,
    pub bounds: Bounds<Pixels>,
}

pub fn drop_edge(bounds: Bounds<Pixels>, point: Point<Pixels>) -> Option<SplitDropEdge> {
    if !bounds.contains(&point) || bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
        return None;
    }
    let x = f32::from(point.x - bounds.origin.x) / f32::from(bounds.size.width);
    let y = f32::from(point.y - bounds.origin.y) / f32::from(bounds.size.height);
    [
        (x, SplitDropEdge::Left),
        (1.0 - x, SplitDropEdge::Right),
        (y, SplitDropEdge::Top),
        (1.0 - y, SplitDropEdge::Bottom),
    ]
    .into_iter()
    .filter(|(distance, _)| *distance <= 0.25)
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, edge)| edge)
}

pub fn preview_bounds(mut bounds: Bounds<Pixels>, edge: SplitDropEdge) -> Bounds<Pixels> {
    match edge {
        SplitDropEdge::Left | SplitDropEdge::Right => {
            bounds.size.width /= 2.0;
            if edge == SplitDropEdge::Right {
                bounds.origin.x += bounds.size.width;
            }
        }
        SplitDropEdge::Top | SplitDropEdge::Bottom => {
            bounds.size.height /= 2.0;
            if edge == SplitDropEdge::Bottom {
                bounds.origin.y += bounds.size.height;
            }
        }
    }
    bounds
}

pub fn measure_drop_region(
    tab: TabId,
    pane: Option<PaneId>,
    content: AnyElement,
    regions: Rc<RefCell<Vec<SplitDropRegion>>>,
    after: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .size_full()
        .child(content)
        .on_children_prepainted(move |bounds, window, cx| {
            if let Some(bounds) = bounds.first() {
                regions.borrow_mut().push(SplitDropRegion {
                    tab,
                    pane,
                    bounds: Bounds::new(bounds.origin + window.bounds().origin, bounds.size),
                });
                after(window, cx);
            }
        })
        .into_any_element()
}

pub fn split_drop_target<A: Eq + std::hash::Hash + Clone, M>(
    layout: &crate::tabs::TabLayout<A, M>,
    regions: &[SplitDropRegion],
    source: TabId,
    point: Point<Pixels>,
) -> Option<SplitDropTarget> {
    regions.iter().find_map(|region| {
        if !layout.can_receive_tab_drop(source, region.tab) {
            return None;
        }
        let tab = layout.tab_by_id(region.tab)?;
        if region.pane.is_none() && tab.root_pane.is_some() {
            return None;
        }
        if region.pane.is_some_and(|pane| {
            tab.root_pane
                .as_ref()
                .is_none_or(|root| !root.contains_pane(pane))
        }) {
            return None;
        }
        Some(SplitDropTarget {
            tab: region.tab,
            pane: region.pane,
            edge: drop_edge(region.bounds, point)?,
            bounds: region.bounds,
        })
    })
}

impl SplitDropTarget {
    pub fn preview(self, window: &Window, tokens: &ThemeTokens) -> AnyElement {
        let mut bounds = preview_bounds(self.bounds, self.edge);
        bounds.origin -= window.bounds().origin;
        div()
            .absolute()
            .left(bounds.origin.x)
            .top(bounds.origin.y)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .bg(rgba((tokens.ui.accent << 8) | 0x30))
            .border_2()
            .border_color(rgb(tokens.ui.accent))
            .rounded(px(tokens.radii.md))
            .into_any_element()
    }
}
