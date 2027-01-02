// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod charts;
mod context_menu;
mod er;
mod inspector;
mod modals;
mod overview;
mod query;
mod table;
mod toolbar;
mod tools;
mod tree;

use crate::session::{
    DropdownTarget, InnerTab, InnerTabKind, MAX_PAGE_SIZE, MIN_PAGE_SIZE, PAGE_SIZE_OPTIONS,
    PaginationPopoverKind, PaginationPopoverState, SqliteContextMenuTarget, SqliteDropdown,
    SqliteTabSession, TableViewMode,
};
use crate::state::SqliteWorkbenchEntity;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    disclosure_motion::DisclosureMotions,
    icons::LucideIcon,
    motion::{self, DrawerEdge, MotionDuration, SidebarMotion, UserSegmentedControlMotionState},
    surface,
};
use oxideterm_sqlite::SqliteOpenMode;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabId;

pub(crate) const SQLITE_TREE_DEFAULT_WIDTH: f32 = 232.0;
pub(crate) const SQLITE_TREE_MIN_WIDTH: f32 = 176.0;
pub(crate) const SQLITE_TREE_MAX_WIDTH: f32 = 420.0;
pub(crate) const SQLITE_INSPECTOR_DEFAULT_WIDTH: f32 = 292.0;
pub(crate) const SQLITE_INSPECTOR_MIN_WIDTH: f32 = 220.0;
pub(crate) const SQLITE_INSPECTOR_MAX_WIDTH: f32 = 520.0;
pub(crate) const SQLITE_QUERY_EDITOR_DEFAULT_HEIGHT: f32 = 200.0;
pub(crate) const SQLITE_QUERY_EDITOR_MIN_HEIGHT: f32 = 96.0;
pub(crate) const SQLITE_STRUCTURE_DETAIL_DEFAULT_HEIGHT: f32 = 196.0;
pub(crate) const SQLITE_STRUCTURE_DETAIL_MIN_HEIGHT: f32 = 104.0;

#[derive(Clone, Debug)]
pub(crate) enum WorkbenchDrag {
    Tree {
        start_x: f32,
        start_width: f32,
    },
    Inspector {
        start_x: f32,
        start_width: f32,
    },
    QuerySplit {
        start_y: f32,
        start_height: f32,
    },
    StructureSplit {
        start_y: f32,
        start_height: f32,
    },
    ErPan {
        last_mouse: (f32, f32),
    },
    ErNode {
        table: String,
        start_mouse: (f32, f32),
        start_pos: (f32, f32),
        zoom: f32,
    },
}

impl WorkbenchDrag {
    fn cursor(&self) -> CursorStyle {
        match self {
            Self::Tree { .. } | Self::Inspector { .. } => CursorStyle::ResizeColumn,
            Self::QuerySplit { .. } | Self::StructureSplit { .. } => CursorStyle::ResizeRow,
            Self::ErPan { .. } | Self::ErNode { .. } => CursorStyle::ClosedHand,
        }
    }
}

// Retain only the last painted label for an exit, never an editor or a database page.
struct InnerTabVisual {
    id: u64,
    title: SharedString,
    icon: LucideIcon,
    active: bool,
    dirty: bool,
    exit: Option<(Instant, Pixels)>,
}

#[derive(Default)]
struct InnerTabStrip {
    items: Vec<InnerTabVisual>,
    bounds: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
}

impl InnerTabStrip {
    fn sync(
        &mut self,
        session: &SqliteTabSession,
        now: Instant,
        duration: std::time::Duration,
    ) -> bool {
        // Inner tabs are appended with increasing IDs. A single merge keeps
        // concurrent exits in their old slots, including batch closes.
        let mut live = session.tabs.iter().peekable();
        let bounds = self.bounds.borrow();
        let mut slots = bounds.iter();
        let mut animating = false;
        self.items.retain_mut(|item| {
            let slot = slots.next();
            if let Some(tab) = live.next_if(|tab| tab.id == item.id) {
                item.active = session.active_inner_tab == Some(tab.id);
                item.dirty = tab.dirty();
                if item.title.as_ref() != tab.title.as_str() {
                    item.title = tab.title.clone().into();
                }
                return true;
            }
            if duration.is_zero() {
                return false;
            }
            if item.exit.is_none() {
                let Some(slot) = slot else { return false };
                item.exit = Some((now, slot.size.width));
            }
            let keep = item
                .exit
                .is_some_and(|(start, _)| now.saturating_duration_since(start) < duration);
            animating |= keep;
            keep
        });
        self.items.extend(live.map(|tab| InnerTabVisual {
            id: tab.id,
            title: tab.title.clone().into(),
            icon: match &tab.kind {
                InnerTabKind::Table(_) => LucideIcon::Table,
                InnerTabKind::Query(_) => LucideIcon::Terminal,
                InnerTabKind::ErDiagram(_) => LucideIcon::GitFork,
                InnerTabKind::Overview(_) => LucideIcon::Gauge,
            },
            active: session.active_inner_tab == Some(tab.id),
            dirty: tab.dirty(),
            exit: None,
        }));
        animating
    }
}

pub struct SqliteWorkbenchView {
    pub(crate) tab_id: TabId,
    pub(crate) entity: Entity<SqliteWorkbenchEntity>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) user_motion: UserSegmentedControlMotionState,
    pub(crate) tree_motion: SidebarMotion,
    pub(crate) inspector_motion: SidebarMotion,
    pub(crate) disclosure_motions: DisclosureMotions,
    inner_tabs: InnerTabStrip,
    pub(crate) tree_width: f32,
    pub(crate) inspector_width: f32,
    pub(crate) query_editor_height: f32,
    pub(crate) structure_detail_height: f32,
    pub(crate) active_drag: Option<WorkbenchDrag>,
    pub(crate) snippets_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    pub(crate) history_anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    tree_cache: std::cell::RefCell<tree::TreeCache>,
    _observer: Subscription,
}

pub(super) fn anchor_bounds_probe(
    element: impl IntoElement,
    slot: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
) -> Div {
    div()
        .relative()
        .flex_none()
        .child(
            gpui::canvas(move |bounds, _, _| slot.set(Some(bounds)), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .child(element)
}

pub(super) fn popover_surface(tokens: &ThemeTokens) -> Div {
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.modern_scaled(10.0, 12.0)
    } else {
        tokens.radii.md
    };
    let border = if modern {
        surface::modern_popover_border_color(tokens)
    } else {
        surface::control_border_color(tokens)
    };
    let panel = surface::material_surface(tokens, div(), surface::MaterialRole::Popover)
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .clip_rounded();
    surface::theme_overlay_surface_shadow(panel, tokens)
}

pub(super) fn dialog_card(tokens: &ThemeTokens, preferred_width: f32) -> Div {
    oxideterm_gpui_ui::modal::dialog_content(tokens)
        .w(px(preferred_width))
        .max_w_full()
        .max_h_full()
        .flex()
        .flex_col()
}

pub(super) fn dialog_overlay(
    tokens: &ThemeTokens,
    id: (&'static str, u64),
    card: Div,
    on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    // Use staged_dialog_overlay so scrim blur/fade and card spring zoom-fade
    // match every other modal in OxideTerm.
    let dismiss_root = oxideterm_gpui_ui::modal::staged_overlay_root()
        .p_4()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_dismiss(window, cx);
            cx.stop_propagation();
        });
    // Exempt floating dialogs from any enclosing `tab_canvas_surface` tint limit
    // so modal cards keep full legibility over wallpapers.
    surface::opaque_control_surface(oxideterm_gpui_ui::modal::staged_dialog_overlay(
        tokens,
        id,
        oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
        dismiss_root,
        oxideterm_gpui_ui::modal::overlay_content_boundary(card),
        8.0,
        MotionDuration::Control,
        true,
    ))
}

pub(super) fn toolbar_sep(tokens: &ThemeTokens) -> Div {
    oxideterm_gpui_ui::separator::separator(
        tokens,
        oxideterm_gpui_ui::separator::SeparatorOrientation::Vertical,
    )
    .h(px(12.0))
    .flex_none()
}

pub(super) fn toolbar_action(
    tokens: &ThemeTokens,
    label: String,
    icon: Option<LucideIcon>,
    enabled: bool,
    active: bool,
) -> Div {
    use oxideterm_gpui_ui::button::{ButtonRadius, ContextChipOptions, context_chip};
    let color = rgb(if active {
        tokens.ui.accent
    } else {
        tokens.ui.text
    });
    let leading = icon.map(|ic| {
        svg()
            .path(ic.path())
            .size(px(12.0))
            .flex_none()
            .text_color(if active {
                rgb(tokens.ui.accent)
            } else {
                rgb(tokens.ui.text_muted)
            })
            .into_any_element()
    });
    context_chip(
        tokens,
        ContextChipOptions::new()
            .disabled(!enabled)
            .radius(ButtonRadius::Sm)
            .border_color(rgba(0x00000000))
            .text_color(color),
        leading,
        div().whitespace_nowrap().child(label).into_any_element(),
        Vec::new(),
    )
    .flex_none()
    .when(!enabled, |el| el.opacity(0.45))
}

pub(super) fn toolbar_strip(
    id: (&'static str, u64),
    tokens: &ThemeTokens,
    bg: Hsla,
    row: Div,
) -> Div {
    use oxideterm_gpui_ui::ScrollableElement;
    let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
    div()
        .h(px(36.0))
        .w_full()
        .flex_none()
        .border_b_1()
        .border_color(seam)
        .bg(bg)
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_x_scrollbar()
                .child(row.h_full().min_w_full().px(px(10.0)).flex().items_center()),
        )
}

pub(super) fn select_trigger(
    tokens: &ThemeTokens,
    id: (&'static str, u64),
    label: String,
    placeholder: bool,
    compact: bool,
    mono_font: Option<&SharedString>,
    on_open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let border = surface::control_border_color(tokens);
    let hover_bg = surface::control_soft_hover_color(tokens);
    let radius = if modern {
        tokens.radii.modern_scaled(6.0, 8.0)
    } else {
        tokens.radii.sm
    };
    let mut trigger = div()
        .id(id)
        .h(px(if compact { 24.0 } else { 28.0 }))
        .px(px(if compact { 8.0 } else { 10.0 }))
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(surface::control_soft_fill_color(tokens))
        .hover(move |s| s.bg(hover_bg))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.0))
        .on_mouse_down(MouseButton::Left, on_open);
    if modern {
        trigger = trigger.shadow(surface::modern_control_shadow(tokens));
    }
    let mut text = div()
        .min_w_0()
        .flex_1()
        .truncate()
        .text_size(px(if compact {
            tokens.metrics.ui_text_2xs
        } else {
            tokens.metrics.ui_text_xs
        }))
        .text_color(if placeholder {
            rgb(theme.text_muted)
        } else {
            rgb(theme.text)
        })
        .child(label);
    if let Some(mono) = mono_font {
        text = text.font_family(mono.clone());
    }
    trigger.child(text).child(
        svg()
            .path(LucideIcon::ChevronDown.path())
            .size(px(if compact { 11.0 } else { 12.0 }))
            .flex_none()
            .text_color(rgb(theme.text_muted)),
    )
}

impl SqliteWorkbenchView {
    fn render_active_dropdown(
        &self,
        dropdown: &SqliteDropdown,
        tokens: &ThemeTokens,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::{
            ScrollableElement,
            context_menu::{clamp_context_menu_position, context_menu_viewport_backdrop},
            modal::TAURI_POPOVER_LAYER_PRIORITY,
        };
        let theme = tokens.ui;
        let hover_bg = surface::control_soft_hover_color(tokens);
        let selected_bg =
            surface::color_with_alpha(theme.accent, if theme.is_light() { 0x16 } else { 0x24 });
        let tab_id = self.tab_id;
        let close_left = self.entity.clone();
        let close_right = self.entity.clone();
        let item_h = 28.0_f32;
        let vertical_chrome = 10.0_f32;
        let max_list_h = 260.0_f32;
        let estimated_h = (dropdown.options.len() as f32 * item_h + vertical_chrome)
            .min(max_list_h + vertical_chrome);
        let longest_chars = dropdown
            .options
            .iter()
            .map(|o| o.label.chars().count())
            .max()
            .unwrap_or(8);
        let width = (longest_chars as f32 * 7.5 + 48.0)
            .max(dropdown.min_width)
            .clamp(120.0, 320.0);
        let viewport = window.viewport_size();
        let placement = clamp_context_menu_position(
            dropdown.x,
            dropdown.y + 4.0,
            f32::from(viewport.width),
            f32::from(viewport.height),
            width,
            estimated_h,
            8.0,
        );

        let mut list = div()
            .id(("sqlite-dropdown-scroll", tab_id.0))
            .w_full()
            .max_h(px(max_list_h))
            .overflow_y_scrollbar()
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(1.0));

        for (idx, opt) in dropdown.options.iter().enumerate() {
            let pick_e = self.entity.clone();
            let value = opt.value.clone();
            let selected = opt.selected;
            list = list.child(
                div()
                    .id(("sqlite-dropdown-opt", (tab_id.0 << 12) | idx as u64))
                    .h(px(item_h))
                    .px(px(8.0))
                    .rounded(px(tokens.radii.xs))
                    .when(selected, |el| el.bg(selected_bg))
                    .hover(move |s| s.bg(if selected { selected_bg } else { hover_bg }))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, window, cx| {
                            pick_e.update(cx, |s, cx| {
                                s.select_dropdown_option(tab_id, value.clone(), window, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(if selected {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text)
                            })
                            .child(opt.label.clone()),
                    )
                    .when(selected, |row| {
                        row.child(
                            svg()
                                .path(LucideIcon::Check.path())
                                .size(px(12.0))
                                .flex_none()
                                .text_color(rgb(theme.accent)),
                        )
                    }),
            );
        }

        let popup = oxideterm_gpui_ui::modal::overlay_content_boundary(
            popover_surface(tokens).w(px(width)).child(list),
        );

        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(point(px(0.0), px(0.0)))
                .position_mode(AnchoredPositionMode::Window)
                .child(
                    context_menu_viewport_backdrop(viewport)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                close_left.update(cx, |s, cx| s.close_dropdown(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, _, _, cx| {
                                close_right.update(cx, |s, cx| s.close_dropdown(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(placement.x))
                                .top(px(placement.y))
                                .child(surface::opaque_control_surface(
                                    motion::popover_zoom_enter(
                                        tokens,
                                        ("sqlite-dropdown-anim", tab_id.0),
                                        popup,
                                        -4.0,
                                        point(0.5, 0.0),
                                    ),
                                )),
                        ),
                ),
        )
        .with_priority(TAURI_POPOVER_LAYER_PRIORITY + 1)
        .into_any_element()
    }

    fn render_pagination_popover(
        &self,
        popover: &PaginationPopoverState,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &oxideterm_i18n::I18n,
        mono_font: &SharedString,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::{
            context_menu::{clamp_context_menu_position, context_menu_viewport_backdrop},
            modal::TAURI_POPOVER_LAYER_PRIORITY,
        };
        let theme = tokens.ui;
        let seam = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let selected_bg =
            surface::color_with_alpha(theme.accent, if theme.is_light() { 0x16 } else { 0x24 });
        let tab_id = self.tab_id;
        let inner_id = popover.inner_id;

        let (current_page, total_pages, current_size) = session
            .tabs
            .iter()
            .find(|t| t.id == inner_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(tbl) => {
                    let total_pages = tbl.page_bound();
                    Some((tbl.page_index + 1, total_pages, tbl.page_size))
                }
                _ => None,
            })
            .unwrap_or((1, 1, crate::session::DEFAULT_PAGE_SIZE));

        let width = match popover.kind {
            PaginationPopoverKind::PageSize => 176.0_f32,
            PaginationPopoverKind::JumpPage => 188.0_f32,
        };
        let estimated_h = match popover.kind {
            PaginationPopoverKind::PageSize => 68.0 + PAGE_SIZE_OPTIONS.len() as f32 * 28.0,
            PaginationPopoverKind::JumpPage => {
                if total_pages > 2 {
                    104.0
                } else {
                    68.0
                }
            }
        };
        let viewport = window.viewport_size();
        // Status bar sits at the bottom edge; anchor above the trigger when space permits.
        let desired_y = (popover.y - estimated_h - 10.0).max(8.0);
        let placement = clamp_context_menu_position(
            popover.x - width * 0.5,
            desired_y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            width,
            estimated_h,
            8.0,
        );

        let (title, hint) = match popover.kind {
            PaginationPopoverKind::PageSize => (
                i18n.t("sqlite.pagination.rows_per_page"),
                format!("{MIN_PAGE_SIZE}–{MAX_PAGE_SIZE}"),
            ),
            PaginationPopoverKind::JumpPage => (
                i18n.t("sqlite.pagination.jump_to_page"),
                format!("1–{total_pages}"),
            ),
        };

        let apply_e = self.entity.clone();
        let mut body = div().w_full().flex().flex_col().child(
            div()
                .px(px(10.0))
                .pt(px(8.0))
                .pb(px(6.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_muted))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .font_family(mono_font.clone())
                                .text_color(rgb(theme.text_muted))
                                .opacity(0.75)
                                .child(hint),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(div().flex_1().min_w_0().child(popover.field.clone()))
                        .child(
                            div()
                                .id(("sqlite-page-pop-apply", tab_id.0))
                                .size(px(24.0))
                                .flex_none()
                                .rounded(px(tokens.radii.xs))
                                .bg(selected_bg)
                                .hover(move |s| {
                                    s.bg(surface::color_with_alpha(
                                        theme.accent,
                                        if theme.is_light() { 0x26 } else { 0x38 },
                                    ))
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        apply_e.update(cx, |s, cx| {
                                            s.apply_pagination_popover(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::CornerDownLeft.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.accent)),
                                ),
                        ),
                ),
        );

        match popover.kind {
            PaginationPopoverKind::PageSize => {
                let mut presets = div()
                    .w_full()
                    .border_t_1()
                    .border_color(seam)
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0));
                for (idx, &size) in PAGE_SIZE_OPTIONS.iter().enumerate() {
                    let pick_e = self.entity.clone();
                    let selected = current_size == size;
                    presets = presets.child(
                        div()
                            .id(("sqlite-page-size-preset", (tab_id.0 << 8) | idx as u64))
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(tokens.radii.xs))
                            .when(selected, |el| el.bg(selected_bg))
                            .hover(move |s| s.bg(if selected { selected_bg } else { hover_bg }))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    pick_e.update(cx, |s, cx| {
                                        s.close_pagination_popover(tab_id, cx);
                                        s.set_table_page_size(tab_id, inner_id, size, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_family(mono_font.clone())
                                    .font_weight(if selected {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if selected {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.text)
                                    })
                                    .child(format!("{size} / page")),
                            )
                            .when(selected, |row| {
                                row.child(
                                    svg()
                                        .path(LucideIcon::Check.path())
                                        .size(px(12.0))
                                        .flex_none()
                                        .text_color(rgb(theme.accent)),
                                )
                            }),
                    );
                }
                body = body.child(presets);
            }
            PaginationPopoverKind::JumpPage if total_pages > 2 => {
                let first_e = self.entity.clone();
                let last_e = self.entity.clone();
                let can_first = current_page > 1;
                let can_last = current_page < total_pages;
                body = body.child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(seam)
                        .p(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .id(("sqlite-page-jump-first", tab_id.0))
                                .flex_1()
                                .h(px(24.0))
                                .px(px(6.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(4.0))
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .when(can_first, |el| {
                                    el.cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg).text_color(rgb(theme.text)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                first_e.update(cx, |s, cx| {
                                                    s.close_pagination_popover(tab_id, cx);
                                                    s.jump_to_table_page(tab_id, inner_id, 1, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                })
                                .when(!can_first, |el| el.opacity(0.38))
                                .child(format!("{} (1)", i18n.t("sqlite.pagination.first_page"))),
                        )
                        .child(
                            div()
                                .id(("sqlite-page-jump-last", tab_id.0))
                                .flex_1()
                                .h(px(24.0))
                                .px(px(6.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(4.0))
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .when(can_last, |el| {
                                    el.cursor_pointer()
                                        .hover(move |s| s.bg(hover_bg).text_color(rgb(theme.text)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                last_e.update(cx, |s, cx| {
                                                    s.close_pagination_popover(tab_id, cx);
                                                    s.jump_to_table_page(
                                                        tab_id,
                                                        inner_id,
                                                        total_pages,
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                })
                                .when(!can_last, |el| el.opacity(0.38))
                                .child(format!(
                                    "{} ({total_pages})",
                                    i18n.t("sqlite.pagination.last_page")
                                )),
                        ),
                );
            }
            PaginationPopoverKind::JumpPage => {}
        }

        let close_left = self.entity.clone();
        let close_right = self.entity.clone();
        let popup = oxideterm_gpui_ui::modal::overlay_content_boundary(
            popover_surface(tokens).w(px(width)).child(body),
        );

        deferred(
            anchored()
                .anchor(Corner::TopLeft)
                .position(point(px(0.0), px(0.0)))
                .position_mode(AnchoredPositionMode::Window)
                .child(
                    context_menu_viewport_backdrop(viewport)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                close_left
                                    .update(cx, |s, cx| s.close_pagination_popover(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, _, _, cx| {
                                close_right
                                    .update(cx, |s, cx| s.close_pagination_popover(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(placement.x))
                                .top(px(placement.y))
                                .child(surface::opaque_control_surface(
                                    motion::popover_zoom_enter(
                                        tokens,
                                        ("sqlite-pagination-pop-anim", tab_id.0),
                                        popup,
                                        4.0,
                                        point(0.5, 1.0),
                                    ),
                                )),
                        ),
                ),
        )
        .with_priority(TAURI_POPOVER_LAYER_PRIORITY + 1)
        .into_any_element()
    }
    pub(super) fn animated_popover(
        &self,
        tokens: &ThemeTokens,
        id: impl Into<ElementId>,
        panel: Div,
        kind: crate::state::Popover,
        y_offset: f32,
        origin: Point<f32>,
    ) -> AnyElement {
        // Exempt popovers from enclosing `tab_canvas_surface` alpha clamping so
        // floating SQL menus do not turn washed-out transparent over wallpapers.
        surface::opaque_control_surface(motion::popover_zoom_enter(
            tokens,
            id,
            self.popover(panel, kind),
            y_offset,
            origin,
        ))
    }

    fn popover(&self, panel: Div, kind: crate::state::Popover) -> Div {
        let entity = self.entity.downgrade();
        let id = self.tab_id;
        oxideterm_gpui_ui::select::select_event_boundary(panel.occlude().on_mouse_down_out(
            move |_, _, cx| {
                // Let the pressed control act first. Its own trigger can toggle
                // closed, and a different trigger can open without a second click.
                let entity = entity.clone();
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |state, cx| state.dismiss_popover(id, kind, cx));
                });
            },
        ))
    }

    pub fn new(
        tab_id: TabId,
        entity: Entity<SqliteWorkbenchEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (initial_tree_width, initial_inspector_width) =
            entity
                .read(cx)
                .session(tab_id)
                .map_or((SQLITE_TREE_DEFAULT_WIDTH, 0.0), |session| {
                    (
                        if session.tree_visible {
                            SQLITE_TREE_DEFAULT_WIDTH
                        } else {
                            0.0
                        },
                        if session.inspector_open {
                            SQLITE_INSPECTOR_DEFAULT_WIDTH
                        } else {
                            0.0
                        },
                    )
                });
        let observer = cx.observe(&entity, |_, _, cx| cx.notify());
        Self {
            tab_id,
            entity,
            focus_handle: cx.focus_handle(),
            user_motion: UserSegmentedControlMotionState::default(),
            tree_motion: SidebarMotion::new(initial_tree_width),
            inspector_motion: SidebarMotion::new(initial_inspector_width),
            disclosure_motions: DisclosureMotions::default(),
            inner_tabs: InnerTabStrip::default(),
            tree_width: SQLITE_TREE_DEFAULT_WIDTH,
            inspector_width: SQLITE_INSPECTOR_DEFAULT_WIDTH,
            query_editor_height: SQLITE_QUERY_EDITOR_DEFAULT_HEIGHT,
            structure_detail_height: SQLITE_STRUCTURE_DETAIL_DEFAULT_HEIGHT,
            active_drag: None,
            snippets_anchor: std::rc::Rc::new(std::cell::Cell::new(None)),
            history_anchor: std::rc::Rc::new(std::cell::Cell::new(None)),
            tree_cache: Default::default(),
            _observer: observer,
        }
    }

    pub(crate) fn clamp_query_editor_height(&self, window: &Window) -> f32 {
        let max_height = (f32::from(window.viewport_size().height) - 240.0).max(160.0);
        self.query_editor_height
            .clamp(SQLITE_QUERY_EDITOR_MIN_HEIGHT, max_height)
    }

    pub(crate) fn clamp_structure_detail_height(&self, window: &Window) -> f32 {
        let max_height = (f32::from(window.viewport_size().height) - 260.0).max(140.0);
        self.structure_detail_height
            .clamp(SQLITE_STRUCTURE_DETAIL_MIN_HEIGHT, max_height)
    }

    pub(crate) fn begin_tree_resize(&mut self, mouse_x: f32, cx: &mut Context<Self>) {
        self.tree_motion.settle(self.tree_width);
        self.active_drag = Some(WorkbenchDrag::Tree {
            start_x: mouse_x,
            start_width: self.tree_width,
        });
        cx.notify();
    }

    pub(crate) fn reset_tree_width(&mut self, cx: &mut Context<Self>) {
        self.tree_width = SQLITE_TREE_DEFAULT_WIDTH;
        self.tree_motion.settle(self.tree_width);
        self.active_drag = None;
        cx.notify();
    }

    pub(crate) fn begin_inspector_resize(&mut self, mouse_x: f32, cx: &mut Context<Self>) {
        self.inspector_motion.settle(self.inspector_width);
        self.active_drag = Some(WorkbenchDrag::Inspector {
            start_x: mouse_x,
            start_width: self.inspector_width,
        });
        cx.notify();
    }

    pub(crate) fn reset_inspector_width(&mut self, cx: &mut Context<Self>) {
        self.inspector_width = SQLITE_INSPECTOR_DEFAULT_WIDTH;
        self.inspector_motion.settle(self.inspector_width);
        self.active_drag = None;
        cx.notify();
    }

    pub(crate) fn begin_query_split_resize(
        &mut self,
        mouse_y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let start_height = self.clamp_query_editor_height(window);
        self.query_editor_height = start_height;
        self.active_drag = Some(WorkbenchDrag::QuerySplit {
            start_y: mouse_y,
            start_height,
        });
        cx.notify();
    }

    pub(crate) fn reset_query_split_height(&mut self, cx: &mut Context<Self>) {
        self.query_editor_height = SQLITE_QUERY_EDITOR_DEFAULT_HEIGHT;
        self.active_drag = None;
        cx.notify();
    }

    pub(crate) fn begin_structure_split_resize(
        &mut self,
        mouse_y: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let start_height = self.clamp_structure_detail_height(window);
        self.structure_detail_height = start_height;
        self.active_drag = Some(WorkbenchDrag::StructureSplit {
            start_y: mouse_y,
            start_height,
        });
        cx.notify();
    }

    pub(crate) fn reset_structure_split_height(&mut self, cx: &mut Context<Self>) {
        self.structure_detail_height = SQLITE_STRUCTURE_DETAIL_DEFAULT_HEIGHT;
        self.active_drag = None;
        cx.notify();
    }

    pub(crate) fn begin_er_pan(
        &mut self,
        mouse: (f32, f32),
        _pan: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.active_drag = Some(WorkbenchDrag::ErPan { last_mouse: mouse });
        cx.notify();
    }

    pub(crate) fn begin_er_node_drag(
        &mut self,
        table: String,
        start_mouse: (f32, f32),
        start_pos: (f32, f32),
        zoom: f32,
        cx: &mut Context<Self>,
    ) {
        self.active_drag = Some(WorkbenchDrag::ErNode {
            table,
            start_mouse,
            start_pos,
            zoom: zoom.max(0.1),
        });
        cx.notify();
    }

    fn update_active_drag(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.end_active_drag(cx);
            return;
        }
        let Some(drag) = self.active_drag.clone() else {
            return;
        };
        let viewport = window.viewport_size();
        match drag {
            WorkbenchDrag::Tree {
                start_x,
                start_width,
            } => {
                let max_w = (f32::from(viewport.width) * 0.4).min(SQLITE_TREE_MAX_WIDTH);
                let next = (start_width + (f32::from(event.position.x) - start_x))
                    .clamp(SQLITE_TREE_MIN_WIDTH, max_w.max(SQLITE_TREE_MIN_WIDTH));
                if (next - self.tree_width).abs() > 0.5 {
                    self.tree_width = next;
                    self.tree_motion.settle(next);
                    cx.notify();
                }
            }
            WorkbenchDrag::Inspector {
                start_x,
                start_width,
            } => {
                let max_w = (f32::from(viewport.width) * 0.45).min(SQLITE_INSPECTOR_MAX_WIDTH);
                let next = (start_width - (f32::from(event.position.x) - start_x)).clamp(
                    SQLITE_INSPECTOR_MIN_WIDTH,
                    max_w.max(SQLITE_INSPECTOR_MIN_WIDTH),
                );
                if (next - self.inspector_width).abs() > 0.5 {
                    self.inspector_width = next;
                    self.inspector_motion.settle(next);
                    cx.notify();
                }
            }
            WorkbenchDrag::QuerySplit {
                start_y,
                start_height,
            } => {
                let max_h = (f32::from(viewport.height) - 240.0).max(160.0);
                let next = (start_height + (f32::from(event.position.y) - start_y))
                    .clamp(SQLITE_QUERY_EDITOR_MIN_HEIGHT, max_h);
                if (next - self.query_editor_height).abs() > 0.5 {
                    self.query_editor_height = next;
                    cx.notify();
                }
            }
            WorkbenchDrag::StructureSplit {
                start_y,
                start_height,
            } => {
                let max_h = (f32::from(viewport.height) - 260.0).max(140.0);
                let next = (start_height - (f32::from(event.position.y) - start_y))
                    .clamp(SQLITE_STRUCTURE_DETAIL_MIN_HEIGHT, max_h);
                if (next - self.structure_detail_height).abs() > 0.5 {
                    self.structure_detail_height = next;
                    cx.notify();
                }
            }
            WorkbenchDrag::ErPan { last_mouse } => {
                let cur = (f32::from(event.position.x), f32::from(event.position.y));
                let dx = cur.0 - last_mouse.0;
                let dy = cur.1 - last_mouse.1;
                if dx.abs() > 0.25 || dy.abs() > 0.25 {
                    self.active_drag = Some(WorkbenchDrag::ErPan { last_mouse: cur });
                    let tab_id = self.tab_id;
                    self.entity
                        .update(cx, |s, cx| s.pan_er_canvas(tab_id, dx, dy, cx));
                }
            }
            WorkbenchDrag::ErNode {
                table,
                start_mouse,
                start_pos,
                zoom,
            } => {
                let nx = start_pos.0 + (f32::from(event.position.x) - start_mouse.0) / zoom;
                let ny = start_pos.1 + (f32::from(event.position.y) - start_mouse.1) / zoom;
                let tab_id = self.tab_id;
                self.entity
                    .update(cx, |s, cx| s.move_er_node(tab_id, &table, nx, ny, cx));
            }
        }
    }

    fn end_active_drag(&mut self, cx: &mut Context<Self>) {
        if self.active_drag.take().is_some() {
            cx.notify();
        }
    }

    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mods = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let primary = if cfg!(target_os = "macos") {
            mods.platform && !mods.control
        } else {
            mods.control && !mods.platform
        };
        let tab_id = self.tab_id;

        if key == "escape" && !mods.platform && !mods.control && !mods.alt {
            let grid_first = self
                .entity
                .read(cx)
                .session(tab_id)
                .and_then(|s| s.active_tab())
                .and_then(InnerTab::visible_grid)
                .is_some_and(|g| {
                    g.focus_handle(cx).contains_focused(window, cx)
                        && (g.read(cx).is_editing() || g.read(cx).selection_info().is_some())
                });
            let dismissed = self
                .entity
                .update(cx, |s, cx| s.dismiss_active_overlay(tab_id, grid_first, cx));
            if dismissed {
                return true;
            }
            return false;
        }

        let refresh =
            key.eq_ignore_ascii_case("f5") && !mods.platform && !mods.control && !mods.alt;
        if refresh || (primary && !mods.alt && matches!(key, "r" | "n" | "o" | "f")) {
            let inner = self
                .entity
                .read(cx)
                .session(tab_id)
                .and_then(|s| s.active_inner_tab);
            if inner.is_some_and(|id| {
                self.entity
                    .update(cx, |s, cx| !s.flush_grid_edit(tab_id, id, cx))
            }) {
                return true;
            }
            if refresh {
                self.refresh_active_view(cx);
                return true;
            }
        }

        // Format SQL: Alt+Shift+F inside a query tab
        if mods.alt
            && mods.shift
            && !mods.platform
            && !mods.control
            && key.eq_ignore_ascii_case("f")
        {
            if let Some(inner_id) = self.active_query_inner_id(cx) {
                self.entity
                    .update(cx, |s, cx| s.format_query_sql(tab_id, inner_id, cx));
                return true;
            }
            return false;
        }

        // Ctrl+PageUp / Ctrl+PageDown inner tab navigation (cross-platform)
        if mods.control && !mods.platform && !mods.alt && !mods.shift {
            if key == "pageup" {
                self.entity
                    .update(cx, |s, cx| s.step_inner_tab(tab_id, -1, cx));
                return true;
            }
            if key == "pagedown" {
                self.entity
                    .update(cx, |s, cx| s.step_inner_tab(tab_id, 1, cx));
                return true;
            }
        }

        if !primary || mods.alt {
            return false;
        }

        match key.to_ascii_lowercase().as_str() {
            "s" => {
                let save_as = mods.shift;
                let active = self.entity.read(cx).session(tab_id).and_then(|s| {
                    let tab = s.active_tab()?;
                    match &tab.kind {
                        InnerTabKind::Query(_) => Some((tab.id, true, false)),
                        InnerTabKind::Table(t) => Some((
                            tab.id,
                            false,
                            t.has_changes() || t.data_grid.read(cx).is_editing(),
                        )),
                        _ => None,
                    }
                });
                match active {
                    Some((inner_id, true, _)) => {
                        self.entity
                            .update(cx, |s, cx| s.save_query(tab_id, inner_id, save_as, cx));
                        true
                    }
                    Some((inner_id, false, true)) if !save_as => {
                        self.entity
                            .update(cx, |s, cx| s.commit_pending_edits(tab_id, inner_id, cx));
                        true
                    }
                    _ => false,
                }
            }
            "o" if !mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.request_open_query_file(tab_id, cx));
                true
            }
            "enter" => {
                let Some(inner_id) = self.active_query_inner_id(cx) else {
                    return false;
                };
                self.entity.update(cx, |s, cx| {
                    if mods.shift {
                        s.run_current(tab_id, inner_id, cx);
                    } else {
                        s.run_query(tab_id, inner_id, cx);
                    }
                });
                true
            }
            "e" if mods.shift => {
                let Some(inner_id) = self.active_query_inner_id(cx) else {
                    return false;
                };
                self.entity
                    .update(cx, |s, cx| s.explain_query(tab_id, inner_id, cx));
                true
            }
            "f" if mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.open_global_search(tab_id, cx));
                if let Some(field) = self
                    .entity
                    .read(cx)
                    .session(tab_id)
                    .and_then(|s| s.global_search_modal.as_ref())
                    .map(|m| m.query_field.clone())
                {
                    window.focus(&field.focus_handle(cx), cx);
                }
                true
            }
            "f" if !mods.shift => {
                let where_field = self.entity.read(cx).session(tab_id).and_then(|s| {
                    match &s.active_tab()?.kind {
                        InnerTabKind::Table(t)
                            if t.column_picker_open
                                && t.result.as_ref().is_some_and(|page| {
                                    page.columns.len() >= crate::session::COLUMN_SEARCH_THRESHOLD
                                }) =>
                        {
                            Some(t.column_search.clone())
                        }
                        InnerTabKind::Table(t) => Some(t.where_field.clone()),
                        _ => None,
                    }
                });
                if let Some(field) = where_field {
                    window.focus(&field.focus_handle(cx), cx);
                    true
                } else {
                    false
                }
            }
            "r" if !mods.shift => {
                self.refresh_active_view(cx);
                true
            }
            "n" if !mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.open_query_tab(tab_id, None, cx));
                if let Some(editor) =
                    self.entity
                        .read(cx)
                        .session(tab_id)
                        .and_then(|s| match &s.active_tab()?.kind {
                            InnerTabKind::Query(q) => Some(q.editor.clone()),
                            _ => None,
                        })
                {
                    window.focus(&editor.focus_handle(cx), cx);
                }
                true
            }
            "w" if mods.shift => {
                let inner_to_close = self
                    .entity
                    .read(cx)
                    .session(tab_id)
                    .and_then(|s| s.active_inner_tab);
                if let Some(inner_id) = inner_to_close {
                    self.entity.update(cx, |s, cx| {
                        s.request_inner_close(tab_id, inner_id, window, cx)
                    });
                    true
                } else {
                    false
                }
            }
            "[" if !mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.step_inner_tab(tab_id, -1, cx));
                true
            }
            "]" if !mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.step_inner_tab(tab_id, 1, cx));
                true
            }
            "i" if !mods.shift => {
                self.entity
                    .update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
                true
            }
            "\\" if !mods.shift => {
                self.entity.update(cx, |s, cx| s.toggle_tree(tab_id, cx));
                true
            }
            "z" => {
                if self.text_input_focused(window, cx) {
                    return false;
                }
                let inner_id = self.entity.read(cx).session(tab_id).and_then(|s| {
                    let tab = s.active_tab()?;
                    (s.mode() == SqliteOpenMode::ReadWrite
                        && matches!(&tab.kind, InnerTabKind::Table(t) if !t.is_view))
                    .then_some(tab.id)
                });
                if let Some(inner_id) = inner_id {
                    self.entity.update(cx, |s, cx| {
                        if mods.shift {
                            s.redo_pending_edits(tab_id, inner_id, cx);
                        } else {
                            s.undo_pending_edits(tab_id, inner_id, cx);
                        }
                    });
                    true
                } else {
                    false
                }
            }
            "y" if !cfg!(target_os = "macos") && !mods.shift => {
                if self.text_input_focused(window, cx) {
                    return false;
                }
                let inner_id = self.entity.read(cx).session(tab_id).and_then(|s| {
                    let tab = s.active_tab()?;
                    (s.mode() == SqliteOpenMode::ReadWrite
                        && matches!(&tab.kind, InnerTabKind::Table(t) if !t.is_view))
                    .then_some(tab.id)
                });
                if let Some(inner_id) = inner_id {
                    self.entity
                        .update(cx, |s, cx| s.redo_pending_edits(tab_id, inner_id, cx));
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn active_query_inner_id(&self, cx: &App) -> Option<u64> {
        let s = self.entity.read(cx).session(self.tab_id)?;
        let tab = s.active_tab()?;
        matches!(tab.kind, InnerTabKind::Query(_)).then_some(tab.id)
    }

    fn refresh_active_view(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.tab_id;
        let kind = self.entity.read(cx).session(tab_id).and_then(|s| {
            Some(match &s.active_tab()?.kind {
                InnerTabKind::ErDiagram(_) => 1u8,
                InnerTabKind::Overview(_) => 2u8,
                _ => 0u8,
            })
        });
        match kind {
            Some(1) => self.entity.update(cx, |s, cx| s.refresh_er_tab(tab_id, cx)),
            Some(2) => self
                .entity
                .update(cx, |s, cx| s.refresh_overview_tab(tab_id, cx)),
            Some(_) => self.entity.update(cx, |s, cx| s.refresh_all(tab_id, cx)),
            None => {}
        }
    }

    fn text_input_focused(&self, window: &Window, cx: &App) -> bool {
        let Some(s) = self.entity.read(cx).session(self.tab_id) else {
            return false;
        };
        if s.tree_filter_field.focus_handle(cx).is_focused(window)
            || s.inspector_edit_field.focus_handle(cx).is_focused(window)
            || s.snippet_title_field.focus_handle(cx).is_focused(window)
            || s.global_search_modal.is_some()
            || s.ddl_dialog.is_some()
            || s.mock_modal.is_some()
            || s.import_modal.is_some()
            || s.pending_param_prompt.is_some()
            || s.pagination_popover.is_some()
        {
            return true;
        }
        if let Some(InnerTab {
            kind: InnerTabKind::Table(t),
            ..
        }) = s.active_tab()
        {
            if t.data_grid.read(cx).is_editing()
                || (t.column_picker_open && t.column_search.focus_handle(cx).is_focused(window))
                || t.where_field.focus_handle(cx).is_focused(window)
                || t.filter_rules
                    .iter()
                    .any(|r| r.value_field.focus_handle(cx).is_focused(window))
                || t.insert_draft.as_ref().is_some_and(|d| {
                    d.fields
                        .iter()
                        .any(|f| f.field.focus_handle(cx).is_focused(window))
                })
            {
                return true;
            }
        }
        false
    }

    pub(crate) fn begin_disclosure_motion(
        &mut self,
        key: String,
        expanded: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        if !tokens.motion.enabled {
            self.disclosure_motions.remove(&key);
            return;
        }
        let generation = self.disclosure_motions.begin(key.clone(), expanded);
        let delay = motion::duration(tokens, MotionDuration::Micro);
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |this, cx| {
                if this.disclosure_motions.finish(&key, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn begin_segmented_transition(
        &mut self,
        control_id: &'static str,
        previous_index: usize,
        target_index: usize,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) {
        if previous_index == target_index {
            return;
        }
        let Some(motion) = oxideterm_gpui_ui::segmented_control_motion(tokens) else {
            self.user_motion.clear(control_id);
            return;
        };
        let generation = self.user_motion.begin_with_previous_index(
            control_id,
            Some(previous_index),
            target_index,
            None,
        );
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(motion.duration).await;
            let _ = weak.update(cx, |this, cx| {
                if this.user_motion.finish(control_id, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn chrome_bg(&self, tokens: &ThemeTokens, has_background: bool) -> Hsla {
        if has_background {
            rgba(0x00000000).into()
        } else if tokens.is_modern_shell() {
            rgb(tokens.ui.shell_bg()).into()
        } else {
            rgb(tokens.ui.bg_panel).into()
        }
    }

    pub(crate) fn canvas_bg(&self, tokens: &ThemeTokens, has_background: bool) -> Hsla {
        if has_background {
            rgba(0x00000000).into()
        } else {
            rgb(tokens.ui.bg).into()
        }
    }

    pub(crate) fn card_bg(&self, tokens: &ThemeTokens, has_background: bool) -> Hsla {
        if has_background {
            rgba(
                (tokens.ui.bg_panel << 8)
                    | oxideterm_gpui_ui::theme_glass_card_background_alpha(tokens),
            )
            .into()
        } else {
            rgb(tokens.ui.bg_panel).into()
        }
    }

    fn render_inner_tab_strip(
        &mut self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        has_background: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let now = cx.background_executor().now();
        let animated = tokens.motion.enabled && !cx.reduce_motion();
        let duration = if animated {
            motion::exit_duration(tokens, MotionDuration::Control)
        } else {
            std::time::Duration::ZERO
        };
        if self.inner_tabs.sync(session, now, duration) {
            window.request_animation_frame();
        }
        let measured = self.inner_tabs.bounds.clone();
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let mut strip = div()
            .when(animated, |strip| {
                strip.on_children_prepainted(move |bounds, _, _| {
                    *measured.borrow_mut() = bounds;
                })
            })
            .id(("sqlite-inner-tabs", tab_id.0))
            .h(px(34.0))
            .w_full()
            .flex_none()
            .px(px(6.0))
            .border_b_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .overflow_x_scroll();

        for inner in &self.inner_tabs.items {
            let inner_id = inner.id;
            let active = inner.active;
            let dirty = inner.dirty;
            let icon = inner.icon;
            let live = inner.exit.is_none();
            let select_entity = entity.clone();
            let close_entity = entity.clone();
            let mid_close_entity = entity.clone();
            let ctx_entity = entity.clone();

            let tab = div()
                .id(("sqlite-inner-tab", inner_id))
                .flex_none()
                .h(px(28.0))
                .px(px(10.0))
                .rounded_t(px(tokens.radii.sm))
                .border_b_2()
                .border_color(if active {
                    rgb(theme.accent)
                } else {
                    rgba(0x00000000)
                })
                .bg(if active {
                    self.canvas_bg(tokens, has_background)
                } else {
                    rgba(0x00000000).into()
                })
                .flex()
                .items_center()
                .gap(px(6.0))
                .when(live, |tab| {
                    tab.hover(|s| if active { s } else { s.bg(rgb(theme.bg_hover)) })
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                select_entity.update(cx, |state, cx| {
                                    state.select_inner_tab(tab_id, inner_id, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |_, _, window, cx| {
                                mid_close_entity.update(cx, |state, cx| {
                                    state.request_inner_close(tab_id, inner_id, window, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                ctx_entity.update(cx, |state, cx| {
                                    state.open_context_menu(
                                        tab_id,
                                        event.position,
                                        SqliteContextMenuTarget::InnerTab { inner_id },
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            }),
                        )
                })
                .child(
                    svg()
                        .path(icon.path())
                        .size(px(12.0))
                        .flex_none()
                        .text_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_muted)
                        }),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            rgb(theme.text_heading)
                        } else {
                            rgb(theme.text_muted)
                        })
                        .whitespace_nowrap()
                        .child(inner.title.clone()),
                )
                .when(dirty, |row| {
                    row.child(
                        div()
                            .size(px(5.0))
                            .rounded_full()
                            .flex_none()
                            .bg(rgb(theme.warning)),
                    )
                })
                .child(
                    div()
                        .id(("sqlite-inner-tab-close", inner_id))
                        .size(px(16.0))
                        .rounded(px(tokens.radii.xs))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(theme.text_muted))
                        .when(live, |close| {
                            close
                                .hover(|s| s.bg(rgb(theme.bg_hover)).text_color(rgb(theme.text)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, window, cx| {
                                        close_entity.update(cx, |state, cx| {
                                            state.request_inner_close(tab_id, inner_id, window, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                        })
                        .child(
                            svg()
                                .path(LucideIcon::X.path())
                                .size(px(11.0))
                                .text_color(rgb(theme.text_muted)),
                        ),
                );
            // Include the inter-tab gap in the measured slot so it collapses
            // with the label instead of jumping when the exit is removed.
            let slot = div().flex_none().h(px(28.)).flex().items_center();
            if let Some((started, width)) = inner.exit {
                let elapsed = now.saturating_duration_since(started);
                let visibility =
                    1. - motion::ease_in_out_cubic(elapsed.as_secs_f32() / duration.as_secs_f32());
                strip = strip.child(
                    slot.w(if tokens.motion.spatial_enabled {
                        width * visibility
                    } else {
                        width
                    })
                    .overflow_hidden()
                    .opacity(visibility)
                    .child(tab.opacity((visibility * 1.45).min(1.))),
                );
            } else {
                let slot = slot.pr(px(2.)).child(tab);
                strip = strip.child(if animated {
                    motion::slide_fade_in_x(
                        tokens,
                        ("sqlite-inner-tab-open", inner_id),
                        slot,
                        -12.,
                        MotionDuration::Control,
                    )
                } else {
                    slot.into_any_element()
                });
            }
        }

        if !session.can_query() {
            return strip.into_any_element();
        }
        let add_entity = entity;
        strip = strip.child(
            div()
                .id(("sqlite-inner-tab-add", tab_id.0))
                .ml(px(2.0))
                .size(px(24.0))
                .rounded(px(tokens.radii.sm))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme.bg_hover)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        add_entity.update(cx, |state, cx| {
                            state.open_query_tab(tab_id, None, cx);
                        });
                        cx.stop_propagation();
                    }),
                )
                .child(
                    svg()
                        .path(LucideIcon::Plus.path())
                        .size(px(13.0))
                        .text_color(rgb(theme.text_muted)),
                ),
        );

        strip.into_any_element()
    }

    fn render_status_bar(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let cell_coord = session
            .active_tab()
            .and_then(InnerTab::visible_grid)
            .and_then(|grid| grid.read(cx).selection_info())
            .map(|(focus, rows, cols)| {
                if rows == 1 && cols == 1 {
                    let mut label = format!("R{} · C{}", focus.row + 1, focus.col + 1);
                    if let Some(cell) = session.selected_cell.as_ref().filter(|c| {
                        Some(c.inner_tab_id) == session.active_inner_tab
                            && (c.row_index, c.col_index) == (focus.row, focus.col)
                    }) {
                        label.push_str(&format!(
                            " · {} ({})",
                            cell.column_name,
                            cell.value.type_name()
                        ));
                    }
                    label
                } else {
                    entity
                        .read(cx)
                        .env
                        .i18n
                        .t("sqlite.grid.selected")
                        .replace("{{count}}", &format!("{rows} × {cols}"))
                }
            });
        let left_summary = if session
            .active_tab()
            .and_then(InnerTab::visible_grid)
            .is_some_and(|grid| grid.read(cx).has_invalid_edit())
        {
            (entity.read(cx).env.i18n.t("sqlite.work.hex"), true)
        } else if let Some((notice, is_error)) = &session.status_notice {
            (notice.clone(), *is_error)
        } else if let Some(active) = session.active_tab() {
            match &active.kind {
                InnerTabKind::Table(table) => {
                    if let Some(ref error) = table.last_error {
                        (error.clone(), true)
                    } else if let Some(ref res) = table.result {
                        (
                            format!("{} · {:.1} ms", table.table_name, res.duration_ms),
                            false,
                        )
                    } else {
                        (table.table_name.clone(), false)
                    }
                }
                InnerTabKind::Query(query) => {
                    if let Some(ref err) = query.last_error {
                        (err.clone(), true)
                    } else if let Some(ref msg) = query.message {
                        (msg.clone(), false)
                    } else {
                        (active.title.clone(), false)
                    }
                }
                InnerTabKind::ErDiagram(er) => {
                    if let Some(ref err) = er.error {
                        (err.clone(), true)
                    } else if let Some(ref g) = er.graph {
                        (
                            format!(
                                "{} · {} tables · {} FKs",
                                active.title,
                                g.graph.nodes.len(),
                                g.graph.edges.len()
                            ),
                            false,
                        )
                    } else {
                        (active.title.clone(), false)
                    }
                }
                InnerTabKind::Overview(ov) => {
                    if let Some(info) = &ov.info {
                        (
                            format!("{} · SQLite {}", active.title, info.pragma.sqlite_version),
                            false,
                        )
                    } else {
                        (active.title.clone(), false)
                    }
                }
            }
        } else {
            (session.display_name.clone(), false)
        };

        let can_export = session.can_transfer()
            && session.active_tab().is_some_and(|tab| match &tab.kind {
                InnerTabKind::Table(t) => t.mode == TableViewMode::Data && t.result.is_some(),
                InnerTabKind::Query(q) => q.result.is_some(),
                InnerTabKind::ErDiagram(_) | InnerTabKind::Overview(_) => false,
            });
        let table_paging = session.active_tab().and_then(|tab| match &tab.kind {
            InnerTabKind::Table(t) if t.mode == TableViewMode::Data => {
                let unknown = t.result.as_ref().is_some_and(|r| r.total_rows.is_none());
                let total_rows = t.result.as_ref().map_or(0, |r| {
                    r.total_rows
                        .map_or(t.page_index * t.page_size + r.rows.len(), |n| n as usize)
                });
                let total_pages = t.page_bound();
                let current_page = (t.page_index + 1).min(total_pages);
                let start_row = if total_rows == 0 {
                    0
                } else {
                    t.page_index * t.page_size + 1
                };
                let end_row = ((t.page_index + 1) * t.page_size).min(total_rows);
                Some((
                    tab.id,
                    current_page,
                    total_pages,
                    start_row,
                    end_row,
                    total_rows,
                    t.page_size,
                    t.page_index > 0,
                    current_page < total_pages,
                    unknown,
                ))
            }
            _ => None,
        });

        let bar = div()
            .h(px(28.0))
            .w_full()
            .flex_none()
            .px(px(10.0))
            .border_t_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(px(tokens.metrics.ui_text_2xs))
            .font_family(mono_font.clone());

        let mut left = div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(if left_summary.1 {
                        rgb(theme.error)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .child(left_summary.0),
            );
        if let Some(coord) = cell_coord {
            left = left
                .child(div().w(px(1.0)).h(px(11.0)).flex_none().bg(seam))
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(300.))
                        .truncate()
                        .text_color(rgb(theme.text_muted))
                        .child(coord),
                );
        }

        let mut right = div().flex_none().flex().items_center().gap(px(8.0));
        if let Some((
            inner_id,
            current_page,
            total_pages,
            start_row,
            end_row,
            total_rows,
            page_size,
            can_prev,
            can_next,
            unknown,
        )) = table_paging
        {
            let prev_entity = entity.clone();
            let next_entity = entity.clone();
            let size_entity = entity.clone();
            let jump_entity = entity.clone();
            right = right.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(rgb(theme.text_muted))
                    .child(
                        div()
                            .id(("sqlite-page-size-dd", inner_id))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(tokens.radii.xs))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .hover(move |s| s.bg(hover_bg).text_color(rgb(theme.text)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, event: &MouseDownEvent, window, cx| {
                                    size_entity.update(cx, |s, cx| {
                                        s.open_pagination_popover(
                                            tab_id,
                                            inner_id,
                                            PaginationPopoverKind::PageSize,
                                            event.position,
                                            window,
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(format!("{page_size}/p"))
                            .child(
                                svg()
                                    .path(LucideIcon::ChevronDown.path())
                                    .size(px(10.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).flex_none().bg(seam))
                    .child(
                        div()
                            .id(("sqlite-page-prev", inner_id))
                            .size(px(20.0))
                            .rounded(px(tokens.radii.xs))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(can_prev, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            prev_entity.update(cx, |s, cx| {
                                                s.step_table_page(tab_id, inner_id, -1, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                            })
                            .when(!can_prev, |el| el.opacity(0.35))
                            .child(
                                svg()
                                    .path(LucideIcon::ChevronLeft.path())
                                    .size(px(12.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-page-jump", inner_id))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(tokens.radii.xs))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg).text_color(rgb(theme.text)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, event: &MouseDownEvent, window, cx| {
                                    jump_entity.update(cx, |s, cx| {
                                        s.open_pagination_popover(
                                            tab_id,
                                            inner_id,
                                            PaginationPopoverKind::JumpPage,
                                            event.position,
                                            window,
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .child(if unknown {
                                current_page.to_string()
                            } else {
                                format!("{current_page} / {total_pages}")
                            }),
                    )
                    .child(
                        div()
                            .id(("sqlite-page-next", inner_id))
                            .size(px(20.0))
                            .rounded(px(tokens.radii.xs))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(can_next, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            next_entity.update(cx, |s, cx| {
                                                s.step_table_page(tab_id, inner_id, 1, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                            })
                            .when(!can_next, |el| el.opacity(0.35))
                            .child(
                                svg()
                                    .path(LucideIcon::ChevronRight.path())
                                    .size(px(12.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    )
                    .child(div().pl(px(2.0)).opacity(0.75).child(if unknown {
                        format!("{start_row}–{end_row}")
                    } else {
                        format!("{start_row}–{end_row} / {total_rows}")
                    })),
            );
        }

        if can_export && session.busy.is_none() {
            if table_paging.is_some() {
                right = right.child(div().w(px(1.0)).h(px(11.0)).flex_none().bg(seam));
            }
            let export_entity = entity.clone();
            let export_label = entity.read(cx).env.i18n.t("sqlite.codegen.export");
            right = right.child(
                div()
                    .id(("sqlite-export-dd", tab_id.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(tokens.radii.xs))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_color(rgb(theme.text_muted))
                    .hover(move |s| s.bg(hover_bg).text_color(rgb(theme.text)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                            export_entity.update(cx, |s, cx| {
                                s.open_dropdown(
                                    tab_id,
                                    event.position,
                                    168.0,
                                    DropdownTarget::ExportActive,
                                    cx,
                                );
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        svg()
                            .path(LucideIcon::Download.path())
                            .size(px(11.0))
                            .text_color(rgb(theme.text_muted)),
                    )
                    .child(export_label)
                    .child(
                        svg()
                            .path(LucideIcon::ChevronDown.path())
                            .size(px(10.0))
                            .text_color(rgb(theme.text_muted)),
                    ),
            );
        }

        bar.child(left).child(right).into_any_element()
    }
}

impl Focusable for SqliteWorkbenchView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SqliteWorkbenchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (tree_visible, inspector_open) = {
            let state = self.entity.read(cx);
            state
                .session(self.tab_id)
                .map_or((false, false), |session| {
                    (session.tree_visible, session.inspector_open)
                })
        };
        self.tree_motion
            .retarget(if tree_visible { self.tree_width } else { 0.0 });
        self.inspector_motion.retarget(if inspector_open {
            self.inspector_width
        } else {
            0.0
        });

        let state = self.entity.read(cx);
        let tokens = state.env.tokens;
        let i18n = state.env.i18n.clone();
        let mono_font = state.env.mono_font.clone();
        let has_background = state.env.has_background;
        let Some(session) = state.session(self.tab_id) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(self.canvas_bg(&tokens, has_background))
                .text_color(rgb(tokens.ui.text_muted))
                .child(i18n.t("sqlite.empty_session"))
                .into_any_element();
        };

        let top_bar = self.render_toolbar(session, &tokens, &i18n, &mono_font, has_background, cx);
        let is_rw = session.mode() == SqliteOpenMode::ReadWrite;
        let pragma_popover = session
            .pragma_popover_open
            .then(|| self.render_pragma_popover(session, &tokens, &i18n, &mono_font, cx));
        let tools_popover = session
            .tools_menu_open
            .then(|| self.render_tools_menu_popover(session, &tokens, &i18n, cx));
        let context_menu_overlay = session
            .context_menu
            .as_ref()
            .map(|menu| self.render_context_menu(menu, session, &tokens, &i18n, window, cx));
        let active_query_inner = session.active_tab().and_then(|tab| match tab.kind {
            InnerTabKind::Query(_) => Some(tab.id),
            _ => None,
        });
        let snippets_popover = session.snippets_open.then(|| {
            self.render_snippets_popover(
                session,
                active_query_inner,
                &tokens,
                &i18n,
                &mono_font,
                cx,
            )
        });
        let ddl_modal = session.ddl_dialog.as_ref().map(|ddl| {
            self.render_ddl_dialog(ddl, session.busy.is_some(), &tokens, &i18n, &mono_font, cx)
        });
        let import_modal = session
            .import_modal
            .as_ref()
            .map(|modal| self.render_import_modal(modal, &tokens, &i18n, &mono_font, cx));
        let restore_modal = session
            .restore_progress
            .as_ref()
            .map(|restore| self.render_restore_progress(restore, &tokens, &i18n, &mono_font, cx));
        let param_modal = session
            .pending_param_prompt
            .as_ref()
            .map(|prompt| self.render_param_prompt(prompt, &tokens, &i18n, &mono_font, cx));
        let risk_modal = session
            .pending_risk_confirm
            .as_ref()
            .map(|risk| self.render_risk_confirm(risk, &tokens, &i18n, &mono_font, cx));
        let global_search_modal = session
            .global_search_modal
            .as_ref()
            .map(|modal| self.render_global_search_modal(modal, &tokens, &i18n, &mono_font, cx));
        let compare_modal = session
            .compare_modal
            .as_ref()
            .map(|modal| self.render_compare_modal(modal, &tokens, &i18n, &mono_font, cx));
        let mock_modal = session
            .mock_modal
            .as_ref()
            .map(|modal| self.render_mock_modal(modal, is_rw, &tokens, &i18n, &mono_font, cx));
        let codegen_modal = session
            .codegen_modal
            .as_ref()
            .map(|modal| self.render_codegen_modal(modal, &tokens, &i18n, &mono_font, cx));
        let dropdown_overlay = session
            .active_dropdown
            .as_ref()
            .map(|dd| self.render_active_dropdown(dd, &tokens, window, cx));
        let pagination_overlay = session.pagination_popover.as_ref().map(|pop| {
            self.render_pagination_popover(pop, session, &tokens, &i18n, &mono_font, window, cx)
        });
        let drop_entity = self.entity.clone();
        let drop_tab_id = self.tab_id;
        let tree_drawer = self.tree_motion.animate_drawer(
            &tokens,
            "sqlite-object-tree-drawer",
            self.tree_width,
            DrawerEdge::Left,
            if self.tree_motion.retains_content() {
                self.render_object_tree(session, &tokens, &i18n, &mono_font, has_background, cx)
            } else {
                div().into_any_element()
            },
        );
        let tab_strip = self.render_inner_tab_strip(session, &tokens, has_background, window, cx);
        let active_inner_id = session.active_inner_tab.unwrap_or(0);
        let active_body = if let Some(inner) = session.active_tab() {
            let content = match &inner.kind {
                InnerTabKind::Table(table) => self.render_table_tab(
                    inner.id,
                    table,
                    session,
                    &tokens,
                    &i18n,
                    &mono_font,
                    has_background,
                    window,
                    cx,
                ),
                InnerTabKind::Query(query) => self.render_query_tab(
                    inner.id,
                    query,
                    session,
                    &tokens,
                    &i18n,
                    &mono_font,
                    has_background,
                    window,
                    cx,
                ),
                InnerTabKind::ErDiagram(er) => {
                    self.render_er_tab(inner.id, er, &tokens, &i18n, &mono_font, has_background, cx)
                }
                InnerTabKind::Overview(overview) => self.render_overview_tab(
                    inner.id,
                    overview,
                    session,
                    &tokens,
                    &i18n,
                    &mono_font,
                    has_background,
                    window,
                    cx,
                ),
            };
            motion::fade_in(
                &tokens,
                ("sqlite-inner-tab-body", active_inner_id),
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(content),
                MotionDuration::Micro,
            )
        } else {
            let tab_id = self.tab_id;
            let new_q_e = self.entity.clone();
            let open_q_e = self.entity.clone();
            let er_e = self.entity.clone();
            let dash_e = self.entity.clone();
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .p_6()
                .child(
                    svg()
                        .path(LucideIcon::Database.path())
                        .size(px(24.0))
                        .text_color(rgb(tokens.ui.text_muted)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(tokens.ui.text_heading))
                        .child(session.display_name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .when(session.can_query(), |row| {
                            row.child(
                                oxideterm_gpui_ui::button::button(
                                    &tokens,
                                    i18n.t("sqlite.query.new"),
                                    oxideterm_gpui_ui::button::ButtonTone::Primary,
                                )
                                .h(px(28.0))
                                .px(px(12.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        new_q_e
                                            .update(cx, |s, cx| s.open_query_tab(tab_id, None, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                        })
                        .when(session.capabilities().is_none_or(|c| c.er_diagram), |row| {
                            row.child(
                                oxideterm_gpui_ui::button::button(
                                    &tokens,
                                    i18n.t("sqlite.query.open_sql"),
                                    oxideterm_gpui_ui::button::ButtonTone::Secondary,
                                )
                                .h(px(28.0))
                                .px(px(10.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        open_q_e.update(cx, |s, cx| {
                                            s.request_open_query_file(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                        })
                        .child(
                            oxideterm_gpui_ui::button::button(
                                &tokens,
                                i18n.t("sqlite.tools.er_diagram"),
                                oxideterm_gpui_ui::button::ButtonTone::Secondary,
                            )
                            .h(px(28.0))
                            .px(px(10.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    er_e.update(cx, |s, cx| s.open_er_tab(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                        .child(
                            oxideterm_gpui_ui::button::button(
                                &tokens,
                                i18n.t("sqlite.tools.overview"),
                                oxideterm_gpui_ui::button::ButtonTone::Secondary,
                            )
                            .h(px(28.0))
                            .px(px(10.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    dash_e.update(cx, |s, cx| s.open_overview_tab(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                        ),
                )
                .into_any_element()
        };
        let inspector_drawer = self.inspector_motion.animate_drawer(
            &tokens,
            "sqlite-inspector-drawer",
            self.inspector_width,
            DrawerEdge::Right,
            if self.inspector_motion.retains_content() {
                self.render_inspector(session, &tokens, &i18n, &mono_font, has_background, cx)
            } else {
                div().into_any_element()
            },
        );
        let status_bar = self.render_status_bar(session, &tokens, &mono_font, has_background, cx);

        let accent_hover = surface::color_with_alpha(tokens.ui.accent, 0xcc);
        let resizing_tree = matches!(self.active_drag, Some(WorkbenchDrag::Tree { .. }));
        let resizing_inspector = matches!(self.active_drag, Some(WorkbenchDrag::Inspector { .. }));
        let tree_resize_handle = tree_visible.then(|| {
            div()
                .id(("sqlite-tree-resize-handle", self.tab_id.0))
                .group("sqlite-tree-resize-handle")
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(self.tree_width - 3.5))
                .w(px(7.0))
                .flex()
                .justify_center()
                .cursor(CursorStyle::ResizeColumn)
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.reset_tree_width(cx);
                        } else {
                            this.begin_tree_resize(f32::from(event.position.x), cx);
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .w(px(if resizing_tree { 2.0 } else { 1.0 }))
                        .bg(if resizing_tree {
                            rgb(tokens.ui.accent)
                        } else {
                            rgba(0x00000000)
                        })
                        .group_hover("sqlite-tree-resize-handle", move |bar| {
                            bar.w(px(2.0)).bg(accent_hover)
                        }),
                )
        });
        let inspector_resize_handle = inspector_open.then(|| {
            div()
                .id(("sqlite-inspector-resize-handle", self.tab_id.0))
                .group("sqlite-inspector-resize-handle")
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(self.inspector_width - 3.5))
                .w(px(7.0))
                .flex()
                .justify_center()
                .cursor(CursorStyle::ResizeColumn)
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            this.reset_inspector_width(cx);
                        } else {
                            this.begin_inspector_resize(f32::from(event.position.x), cx);
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .w(px(if resizing_inspector { 2.0 } else { 1.0 }))
                        .bg(if resizing_inspector {
                            rgb(tokens.ui.accent)
                        } else {
                            rgba(0x00000000)
                        })
                        .group_hover("sqlite-inspector-resize-handle", move |bar| {
                            bar.w(px(2.0)).bg(accent_hover)
                        }),
                )
        });

        let drag_cursor = self.active_drag.as_ref().map(WorkbenchDrag::cursor);
        let drag_capture = self.active_drag.is_some().then(|| {
            let on_move = cx.listener(Self::update_active_drag);
            let on_up = cx.listener(|this, _: &MouseUpEvent, _, cx| {
                this.end_active_drag(cx);
            });
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            on_move(event, window, cx);
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            on_up(event, window, cx);
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
        });

        let tab_id = self.tab_id;
        let owner = self.entity.clone();
        let active_grid = session.active_tab().and_then(|tab| match &tab.kind {
            InnerTabKind::Table(t) if t.mode == TableViewMode::Data => {
                Some((tab.id, t.data_grid.clone()))
            }
            _ => None,
        });
        div()
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.focus_handle)
            .when_some(active_grid, |root, (inner, grid)| {
                root.on_mouse_down_all(move |event, phase, _, window, cx| {
                    if phase == DispatchPhase::Capture
                        && !window.has_active_prompt()
                        && grid.read(cx).editing_outside(event.position)
                        && !owner.update(cx, |s, cx| s.flush_grid_edit(tab_id, inner, cx))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                })
            })
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_key_down(event, window, cx) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .bg(self.canvas_bg(&tokens, has_background))
            .text_color(rgb(tokens.ui.text))
            .when_some(drag_cursor, |root, cursor| root.cursor(cursor))
            .on_drop::<gpui::ExternalPaths>(cx.listener(
                move |_, paths: &gpui::ExternalPaths, _, cx| {
                    for path in paths.paths() {
                        if oxideterm_sqlite::is_sqlite_database_path(path) {
                            drop_entity.update(cx, |s, cx| {
                                s.request_open_path(
                                    drop_tab_id,
                                    path.clone(),
                                    None,
                                    SqliteOpenMode::ReadOnly,
                                    cx,
                                );
                            });
                        }
                    }
                },
            ))
            .child(top_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(tree_drawer)
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .flex()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .min_h_0()
                                            .flex()
                                            .flex_col()
                                            .child(tab_strip)
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .min_h_0()
                                                    .flex()
                                                    .flex_col()
                                                    .child(active_body),
                                            ),
                                    )
                                    .child(inspector_drawer)
                                    .when_some(inspector_resize_handle, |row, handle| {
                                        row.child(handle)
                                    }),
                            )
                            .child(status_bar),
                    )
                    .when_some(tree_resize_handle, |row, handle| row.child(handle)),
            )
            .when_some(pragma_popover, |root, popover| root.child(popover))
            .when_some(tools_popover, |root, popover| root.child(popover))
            .when_some(context_menu_overlay, |root, menu| root.child(menu))
            .when_some(snippets_popover, |root, popover| root.child(popover))
            .when_some(ddl_modal, |root, modal| root.child(modal))
            .when_some(import_modal, |root, modal| root.child(modal))
            .when_some(restore_modal, |root, modal| root.child(modal))
            .when_some(param_modal, |root, modal| root.child(modal))
            .when_some(risk_modal, |root, modal| root.child(modal))
            .when_some(global_search_modal, |root, modal| root.child(modal))
            .when_some(compare_modal, |root, modal| root.child(modal))
            .when_some(mock_modal, |root, modal| root.child(modal))
            .when_some(codegen_modal, |root, modal| root.child(modal))
            .when_some(dropdown_overlay, |root, dd| root.child(dd))
            .when_some(pagination_overlay, |root, pop| root.child(pop))
            .when_some(drag_capture, |root, capture| root.child(capture))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{SqliteOpenMode, SqliteWorkbenchEntity, SqliteWorkbenchView, TabId};
    use gpui::{AppContext, Modifiers, TestAppContext, point, px};

    fn workbench(cx: &mut TestAppContext) -> (TabId, gpui::Entity<SqliteWorkbenchEntity>) {
        use crate::SqliteWorkspaceEnvironment;
        use oxideterm_sqlite::DatabaseWorker;

        let id = TabId(1);
        let mode = SqliteOpenMode::ReadWrite;
        let opened = gpui::block_on(DatabaseWorker::open(":memory:".into(), mode, None)).unwrap();
        let entity = cx.new(|cx| {
            let mut tokens = oxideterm_theme::default_tokens();
            tokens.motion.enabled = false;
            let mut workbench = SqliteWorkbenchEntity::new(SqliteWorkspaceEnvironment {
                tokens,
                i18n: oxideterm_i18n::I18n::default(),
                mono_font: "monospace".into(),
                has_background: false,
            });
            workbench.open_tab_with_origin(id, ":memory:".into(), None, mode, None, opened, cx);
            workbench
        });
        (id, entity)
    }

    #[gpui::test]
    fn er_opens_centered_in_the_canvas_and_reset_refits_moved_cards(cx: &mut TestAppContext) {
        let (id, entity) = workbench(cx);
        let submit = |sql: &'static str| {
            let task = cx.read(|app| {
                entity
                    .read(app)
                    .session(id)
                    .unwrap()
                    .worker()
                    .unwrap()
                    .submit(move |db| db.execute_sql(sql))
            });
            gpui::block_on(task).unwrap().0.unwrap();
        };
        submit(
            "CREATE TABLE a(id INTEGER PRIMARY KEY); CREATE TABLE b(id INTEGER, parent INTEGER REFERENCES a);",
        );
        cx.update(|app| entity.update(app, |s, cx| s.open_er_tab(id, cx)));
        // The worker serializes the graph read and this barrier.
        submit("SELECT 1");
        cx.run_until_parked();
        let (_, cx) = cx.add_window_view(|_, cx| SqliteWorkbenchView::new(id, entity.clone(), cx));
        cx.simulate_resize(gpui::size(px(760.), px(560.)));
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|w, app| {
                w.draw(app).clear(app);
                w.draw(app).clear(app);
                let ui = entity.read(app).env.tokens.ui;
                let dots = super::surface::color_with_alpha(
                    ui.border,
                    if ui.is_light() { 0x66 } else { 0x44 },
                );
                let quads = w.painted_quads();
                let canvas = quads
                    .iter()
                    .find(|q| {
                        q.background == dots.into()
                            && q.bounds.size.width.0 <= 2. * w.scale_factor()
                    })
                    .expect("ER grid")
                    .content_mask
                    .bounds;
                let mut cards: Vec<_> = quads
                    .iter()
                    .filter(|q| {
                        q.background == gpui::rgb(ui.bg_panel).into()
                            && q.bounds.size.width.0 >= 100. * w.scale_factor()
                            && canvas.contains(&q.bounds.origin)
                    })
                    .map(|q| q.bounds)
                    .collect();
                // Rounded clipping can paint several quads for one card.
                cards.dedup();
                assert_eq!(cards.len(), 2, "{cards:?}");
                (canvas, cards[0].union(&cards[1]))
            })
        };
        let (canvas, layout) = draw(cx);
        let centered = |layout: gpui::Bounds<gpui::ScaledPixels>| {
            assert!(
                (layout.center().x.0 - canvas.center().x.0).abs() <= 2.,
                "{layout:?} in {canvas:?}"
            );
            assert!(
                (layout.center().y.0 - canvas.center().y.0).abs() <= 2.,
                "{layout:?} in {canvas:?}"
            );
            assert!(layout.left() > canvas.left() && layout.right() < canvas.right());
        };
        centered(layout);
        cx.update(|_, app| entity.update(app, |s, cx| s.pan_er_canvas(id, 10., 12., cx)));
        let (_, panned) = draw(cx);
        assert!(panned.left() > layout.left() && panned.top() > layout.top());
        cx.update(|_, app| {
            entity.update(app, |s, cx| {
                s.move_er_node(id, "a", -60., -50., cx);
                s.reset_er_view(id, cx);
            })
        });
        centered(draw(cx).1);
    }

    #[gpui::test]
    fn popovers_keep_inside_clicks_and_pass_outside_clicks_to_their_target(
        cx: &mut TestAppContext,
    ) {
        let (id, entity) = workbench(cx);
        cx.update(|app| entity.update(app, |s, cx| s.toggle_tools_menu(id, cx)));
        let (_, cx) = cx.add_window_view(|_, cx| SqliteWorkbenchView::new(id, entity.clone(), cx));
        let padding = cx.update(|window, app| {
            window.draw(app).clear(app);
            point(window.viewport_size().width - px(100.), px(43.))
        });
        cx.simulate_click(padding, Modifiers::default());
        cx.update(|_, app| assert!(entity.read(app).session(id).unwrap().tools_menu_open));

        // One click on the tree toggle closes the menu and toggles the tree.
        let tree = point(px(22.), px(18.));
        cx.simulate_click(tree, Modifiers::default());
        cx.update(|window, app| {
            let session = entity.read(app).session(id).unwrap();
            assert!(!session.tools_menu_open);
            assert!(!session.tree_visible);
            entity.update(app, |s, cx| s.toggle_snippets_drawer(id, cx));
            window.draw(app).clear(app);
        });
        cx.simulate_click(tree, Modifiers::default());
        cx.update(|_, app| {
            let session = entity.read(app).session(id).unwrap();
            assert!(!session.snippets_open);
            assert!(session.tree_visible);
        });
    }
}
