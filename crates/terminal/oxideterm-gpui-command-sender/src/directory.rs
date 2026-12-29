//! Current-directory controls. The host resolves paths against the originating session.
use crate::{
    cwd::{Entry, Kind},
    toolbar::{
        TERMINAL_COMMAND_BAR_POPOVER_BOTTOM, TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH, icon as glyph,
    },
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    CommandPanelOptions, SurfacePadding,
    button::{ButtonRadius, ContextChipOptions, IconButtonOptions, context_chip},
    command_panel,
    context_menu::context_menu_pointer_event_boundary,
    icons::LucideIcon,
    scroll::Scrollbar,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_list},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::hash::{DefaultHasher, Hash, Hasher};
pub const TERMINAL_CWD_MENU_WIDTH: f32 = 420.0;
pub const TERMINAL_CWD_MENU_MAX_HEIGHT: f32 = 360.0;
pub const TERMINAL_CWD_MENU_MARGIN: f32 = 12.0;
pub fn terminal_cwd_browse_element_id(path: &str) -> u64 {
    // GPUI ElementId supports numeric tuple keys here; hashing keeps path-based
    // row identity stable without forcing a String into the element id type.
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

pub enum DirectoryAction<'a> {
    Highlight(&'a str),
    Browse(String),
    Insert(String),
    Switch(String, bool),
    Hint(&'a str, Option<(String, Point<Pixels>)>),
}

pub fn directory_chip(
    tokens: &ThemeTokens,
    path: String,
    active: bool,
    pending: bool,
) -> Stateful<Div> {
    let theme = tokens.ui;
    let foreground = if active {
        rgb(theme.accent)
    } else {
        rgb(theme.text)
    };
    let icon_color = if active {
        rgb(theme.accent)
    } else {
        rgb(theme.text_muted)
    };
    let modern = tokens.is_modern_shell();
    let bg = if modern {
        crate::dock::modern_context_chip_fill(tokens, active)
    } else {
        rgba(0x00000000)
    };
    let hover_bg = if modern {
        oxideterm_gpui_ui::control_soft_hover_color(tokens)
    } else {
        rgb(theme.bg_hover)
    };
    let chip = context_chip(
        tokens,
        ContextChipOptions::new()
            .height(if modern { 22.0 } else { 20.0 })
            .padding_x(if modern { 8.0 } else { 6.0 })
            .max_width(TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH)
            .radius(ButtonRadius::Sm)
            .border_color(rgba(0x00000000))
            .background_color(bg)
            .text_color(foreground)
            .hover_background_color(hover_bg),
        Some(glyph(LucideIcon::Folder, 12.0, icon_color)),
        div()
            .min_w(px(0.0))
            .truncate()
            .when(pending, |this| {
                this.italic().text_color(rgb(theme.text_muted))
            })
            .child(path)
            .into_any_element(),
        Vec::new(),
    );
    chip.when(modern, |chip| {
        chip.rounded(px(tokens.radii.modern_capsule(22.0)))
    })
    .id("terminal-cwd-chip")
}

pub fn picker_left(chip: Bounds<Pixels>, bar: Bounds<Pixels>) -> f32 {
    let bar_width = f32::from(bar.size.width);
    let desired = f32::from(chip.left() - bar.left());
    let max_left = (bar_width - TERMINAL_CWD_MENU_WIDTH - TERMINAL_CWD_MENU_MARGIN)
        .max(TERMINAL_CWD_MENU_MARGIN);
    desired.clamp(TERMINAL_CWD_MENU_MARGIN, max_left)
}

pub fn directory_panel(
    tokens: &ThemeTokens,
    left: f32,
    search: AnyElement,
    context: Option<AnyElement>,
    body: AnyElement,
) -> Div {
    context_menu_pointer_event_boundary(
        command_panel(
            tokens,
            CommandPanelOptions::new()
                .width(TERMINAL_CWD_MENU_WIDTH)
                .max_width_ratio(0.96)
                .padding(SurfacePadding::Compact)
                .terminal_owned(),
        )
        .gap(px(6.0))
        .absolute()
        // Anchor cleanly above the 32px command bar with the shared popover gap.
        .bottom(px(TERMINAL_COMMAND_BAR_POPOVER_BOTTOM))
        .left(px(left))
        .occlude()
        .text_size(px(12.0))
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
            cx.stop_propagation();
        }),
    )
    .child(search)
    .children(context)
    .child(body)
}

pub fn context_row(
    tokens: &ThemeTokens,
    mono_font: SharedString,
    display_path: String,
    trailing: Vec<AnyElement>,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    div()
        .w_full()
        .min_w_0()
        .px(px(6.0))
        .pb(px(6.0))
        .border_b_1()
        .border_color(if modern {
            oxideterm_gpui_ui::hairline_divider_color(tokens, false)
        } else {
            rgba((theme.border << 8) | 0x66)
        })
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(glyph(LucideIcon::FolderOpen, 13.0, rgb(theme.text_muted)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(mono_font)
                .text_size(px(11.5))
                .text_color(rgb(theme.text_secondary))
                .child(display_path),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.0))
                .children(trailing),
        )
        .into_any_element()
}

pub fn action_options(tokens: &ThemeTokens, switch: bool) -> IconButtonOptions {
    let theme = tokens.ui;
    if switch {
        IconButtonOptions {
            background: Some(rgba((theme.accent << 8) | 0x24)),
            hover_background: Some(rgba((theme.accent << 8) | 0x38)),
            ..IconButtonOptions::opaque_toolbar(22., ButtonRadius::Sm)
        }
    } else {
        IconButtonOptions {
            idle_opacity: 0.78,
            hover_background: Some(rgb(theme.bg_hover)),
            ..IconButtonOptions::opaque_toolbar(22., ButtonRadius::Sm)
        }
    }
}

const TERMINAL_CWD_LIST_ESTIMATED_HEIGHT: f32 = 31.0;
const TERMINAL_CWD_LIST_OVERSCAN: usize = 8;

pub fn list_spec() -> TauriVirtualListSpec {
    TauriVirtualListSpec::new(
        px(TERMINAL_CWD_LIST_ESTIMATED_HEIGHT),
        TERMINAL_CWD_LIST_OVERSCAN,
    )
}

pub fn directory_list(
    state: ListState,
    spec: TauriVirtualListSpec,
    total: usize,
    item: impl Fn(usize, &mut App) -> AnyElement + 'static,
) -> AnyElement {
    directory_list_with_max_height(state, spec, total, TERMINAL_CWD_MENU_MAX_HEIGHT, item)
}

pub fn directory_list_with_max_height(
    state: ListState,
    spec: TauriVirtualListSpec,
    total: usize,
    max_height: f32,
    item: impl Fn(usize, &mut App) -> AnyElement + 'static,
) -> AnyElement {
    let estimated_row_height = f32::from(spec.row_height);
    let max_height = max_height.max(estimated_row_height);
    let list_height = (total as f32 * estimated_row_height).clamp(estimated_row_height, max_height);
    div()
        .relative()
        .min_h(px(0.0))
        .h(px(list_height))
        .max_h(px(max_height))
        .overflow_hidden()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(tauri_virtual_list(
            state.clone(),
            spec,
            move |index, _, cx| {
                if index >= total {
                    return div().into_any_element();
                }
                div()
                    .when(index + 1 < total, |item| item.pb(px(1.)))
                    .child(item(index, cx))
                    .into_any_element()
            },
        ))
        .child(Scrollbar::for_list(&state))
        .into_any_element()
}

pub fn directory_entry<H: 'static>(
    tokens: &ThemeTokens,
    i18n: &I18n,
    mono_font: SharedString,
    entry: Entry,
    active: bool,
    dispatch: fn(&mut H, DirectoryAction<'_>, &mut Window, &mut Context<H>),
    cx: &Context<H>,
) -> AnyElement {
    let theme = tokens.ui;
    let (icon, label, icon_color, label_color) = match entry.kind {
        Kind::Parent => (
            LucideIcon::ArrowUp,
            i18n.t("terminal.cwd.parent_directory"),
            rgb(theme.text_muted),
            if active {
                rgb(theme.accent)
            } else {
                rgb(theme.text_secondary)
            },
        ),
        Kind::Directory => (
            LucideIcon::Folder,
            entry.name.clone(),
            if active {
                rgb(theme.accent)
            } else {
                rgb(theme.text_muted)
            },
            if active {
                rgb(theme.accent)
            } else {
                rgb(theme.text)
            },
        ),
        Kind::File => (
            LucideIcon::FileText,
            entry.name.clone(),
            rgb(theme.text_muted),
            if active {
                rgb(theme.accent)
            } else {
                rgb(theme.text_secondary)
            },
        ),
        Kind::TypedPath => (
            LucideIcon::CornerDownLeft,
            i18n.t("terminal.cwd.go_to_path"),
            rgb(theme.accent),
            rgb(theme.accent),
        ),
    };
    let path = entry.path.clone();
    let entry_kind = entry.kind;
    let is_directory = matches!(entry.kind, Kind::Parent | Kind::Directory);
    let inline_detail = match entry.kind {
        Kind::Parent | Kind::TypedPath => Some(entry.path.clone()),
        Kind::Directory | Kind::File => None,
    };
    let switch_path = path.clone();
    let switch_tooltip_id = format!("terminal-cwd-switch-{switch_path}");
    let switch_tooltip_label = i18n.t("terminal.cwd.switch_to_directory");
    let switch_element_id = terminal_cwd_browse_element_id(&switch_path);

    let modern = tokens.is_modern_shell();
    let row_hover_bg = if modern {
        oxideterm_gpui_ui::control_soft_hover_color(tokens)
    } else {
        rgba((theme.bg_hover << 8) | 0xb3)
    };
    div()
        .w_full()
        .h(px(30.0))
        .rounded(px(if modern {
            tokens.radii.md
        } else {
            tokens.radii.sm
        }))
        .px(px(8.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .bg(if active {
            row_hover_bg
        } else {
            rgba(0x00000000)
        })
        .hover(move |style| style.bg(row_hover_bg))
        .on_mouse_move(cx.listener({
            let path = path.clone();
            move |this, _event: &gpui::MouseMoveEvent, window, cx| {
                dispatch(this, DirectoryAction::Highlight(&path), window, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event: &gpui::MouseDownEvent, window, cx| {
                let action = match entry_kind {
                    Kind::Parent | Kind::Directory => DirectoryAction::Browse(path.clone()),
                    Kind::File => DirectoryAction::Insert(path.clone()),
                    Kind::TypedPath => DirectoryAction::Switch(path.clone(), false),
                };
                dispatch(this, action, window, cx);
                cx.stop_propagation();
            }),
        )
        .child(glyph(icon, 13.0, icon_color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .when(inline_detail.is_none(), |el| el.flex_1())
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(label_color)
                        .child(label),
                )
                .when_some(inline_detail, |row, detail| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(11.0))
                            .text_color(rgb(theme.text_muted))
                            .child(detail),
                    )
                }),
        )
        .when(is_directory, |row| {
            row.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .when(active, |actions| {
                        actions.child(
                            div()
                                .size(px(22.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(tokens.radii.sm))
                                .id(("terminal-cwd-switch-entry", switch_element_id))
                                .hover(move |style| style.bg(rgba((theme.accent << 8) | 0x26)))
                                .on_mouse_move({
                                    let tooltip_id = switch_tooltip_id.clone();
                                    let tooltip_label = switch_tooltip_label;
                                    cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                                        dispatch(
                                            this,
                                            DirectoryAction::Hint(
                                                &tooltip_id,
                                                Some((
                                                    tooltip_label.clone(),
                                                    event.position + point(px(12.), px(16.)),
                                                )),
                                            ),
                                            window,
                                            cx,
                                        );
                                    })
                                })
                                .on_hover(cx.listener({
                                    let tooltip_id = switch_tooltip_id.clone();
                                    move |this, hovered: &bool, window, cx| {
                                        if !*hovered {
                                            dispatch(
                                                this,
                                                DirectoryAction::Hint(&tooltip_id, None),
                                                window,
                                                cx,
                                            );
                                        }
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, window, cx| {
                                        dispatch(
                                            this,
                                            DirectoryAction::Hint(&switch_tooltip_id, None),
                                            window,
                                            cx,
                                        );
                                        dispatch(
                                            this,
                                            DirectoryAction::Switch(switch_path.clone(), true),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(glyph(LucideIcon::CornerDownLeft, 12.0, rgb(theme.accent))),
                        )
                    })
                    .child(glyph(
                        LucideIcon::ChevronRight,
                        12.0,
                        rgba((theme.text_muted << 8) | 0x99),
                    )),
            )
        })
        .into_any_element()
}

pub fn directory_message(tokens: &ThemeTokens, icon: AnyElement, message: String) -> AnyElement {
    let modern = tokens.is_modern_shell();
    div()
        .min_h(px(72.0))
        .rounded(px(if modern {
            tokens.radii.md
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(if modern {
            oxideterm_gpui_ui::hairline_divider_color(tokens, false)
        } else {
            rgba((tokens.ui.border << 8) | 0x66)
        })
        .bg(if modern {
            oxideterm_gpui_ui::control_soft_fill_color(tokens)
        } else {
            rgba((tokens.ui.bg_panel << 8) | 0x4d)
        })
        .p(px(10.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.0))
        .text_color(rgb(tokens.ui.text_muted))
        .child(icon)
        .child(message)
        .into_any_element()
}
