//! Favorite commands share the launcher store and the host's normal execution path.
use crate::TerminalQuickCommandsState;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{ActionChipOptions, ActionChipTextTone, action_chip},
    icons::LucideIcon,
    scroll::ScrollableElement,
};
use oxideterm_i18n::I18n;
use oxideterm_quick_commands::{QuickCommand, QuickCommandIcon, QuickCommandTargetContext};
use oxideterm_theme::ThemeTokens;
use zeroize::Zeroizing;

const QUICK_BAR_COMMAND_MAX_WIDTH: f32 = 220.0;
const QUICK_BAR_PREVIEW_MAX_CHARS: usize = 600;
const QUICK_BAR_PREVIEW_MAX_LINES: usize = 8;
const QUICK_BAR_PREVIEW_MAX_WIDTH: f32 = 480.0;

struct QuickCommandPreview {
    tokens: ThemeTokens,
    text: Zeroizing<String>,
}

impl Render for QuickCommandPreview {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // Keep command text out of tooltip animation identities and diagnostic state.
        oxideterm_gpui_ui::tooltip::tooltip_surface(&self.tokens, self.text.to_string(), None)
            .max_w(px(
                QUICK_BAR_PREVIEW_MAX_WIDTH.min(f32::from(window.viewport_size().width))
            ))
    }
}

pub fn quick_command_preview(name: &str, command: &str) -> Zeroizing<String> {
    let mut preview = Zeroizing::new(format!("{name}\n"));
    let mut lines = 1;
    for (index, ch) in command.chars().enumerate() {
        if index == QUICK_BAR_PREVIEW_MAX_CHARS
            || (ch == '\n' && lines == QUICK_BAR_PREVIEW_MAX_LINES)
        {
            preview.push('…');
            break;
        }
        preview.push(ch);
        if ch == '\n' {
            lines += 1;
        }
    }
    preview
}

fn icon(glyph: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(glyph.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

pub struct Favorites<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
    pub commands: &'a TerminalQuickCommandsState,
    pub category: Option<&'a str>,
    pub background: Rgba,
    pub border: Rgba,
}
impl Favorites<'_> {
    pub fn render<H: 'static>(
        &self,
        target: Option<&QuickCommandTargetContext>,
        pick: fn(&mut H, &mut Window, &mut Context<H>),
        run: fn(&mut H, &QuickCommand, &mut Window, &mut Context<H>),
        cx: &Context<H>,
    ) -> AnyElement {
        let (categories, commands, groups) =
            self.commands.quick_bar_snapshot(target, self.category);
        let selected = self
            .category
            .and_then(|id| categories.iter().find(|category| category.id == id));
        let label = selected
            .map(|category| category.name.clone())
            .unwrap_or_else(|| self.i18n.t("terminal.quick_commands.all_groups"));
        let workspace = cx.entity().downgrade();
        let selector_width = oxideterm_gpui_ui::select::estimate_select_trigger_width(
            &self.tokens,
            160.0,
            260.0,
            [label.as_str()],
        );
        let modern = self.tokens.is_modern_shell();
        let selector =
            oxideterm_gpui_ui::select::select_trigger(&self.tokens, label.clone(), false, false)
                .id("quick-bar-category")
                .w(px(selector_width))
                .h(px(28.0))
                .when(modern, |trigger| {
                    trigger.rounded(px(self.tokens.radii.modern_row()))
                })
                .flex_none()
                .role(gpui::Role::Button)
                .aria_label(label)
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                    let _ = workspace.update(cx, |this, cx| pick(this, window, cx));
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        pick(this, window, cx);
                        cx.stop_propagation();
                    }),
                );
        let filtered = selected.is_some();

        let mut content_row = div()
            .h_full()
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .when(commands.is_empty(), |row| {
                row.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("terminal.quick_commands.group_empty")),
                )
            });
        for category in categories {
            if selected.is_some_and(|c| c.id != category.id) {
                continue;
            }
            let Some(category_commands) = groups.get(&category.id) else {
                continue;
            };
            let category_icon = terminal_quick_bar_icon(category.icon);
            let icon_color = category
                .icon_color
                .as_deref()
                .and_then(oxideterm_quick_commands::parse_icon_color)
                .unwrap_or(self.tokens.ui.text_muted);
            content_row = content_row.when(!filtered, |row| {
                row.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .when(modern, |tag| {
                            tag.px(px(6.0))
                                .h(px(22.0))
                                .rounded(px(self.tokens.radii.sm))
                                .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                        })
                        .text_size(px(10.0))
                        .font_weight(if modern {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(icon(category_icon, 11.0, rgb(icon_color)))
                        .child(category.name.clone()),
                )
            });
            for command in category_commands.iter() {
                let command_for_run = command.clone();
                let tooltip = command.clone();
                let tokens = self.tokens;
                content_row = content_row.child(
                    action_chip(
                        &self.tokens,
                        command.name.clone(),
                        Some(icon(category_icon, 11.0, rgb(icon_color))),
                        ActionChipOptions::new()
                            .idle_text_tone(ActionChipTextTone::Muted)
                            .max_width(QUICK_BAR_COMMAND_MAX_WIDTH),
                    )
                    .id(format!("quick-bar-command-{}", command.id))
                    .tooltip(move |_, cx| {
                        cx.new(|_| QuickCommandPreview {
                            tokens,
                            text: quick_command_preview(&tooltip.name, &tooltip.command),
                        })
                        .into()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            run(this, &command_for_run, window, cx);
                            cx.stop_propagation();
                        }),
                    ),
                );
            }
        }
        // Scrollable transfers the viewport style to its outer wrapper, so the
        // content row must remain a child to preserve horizontal flex layout.
        div()
            .flex_none()
            .h(px(if modern { 38.0 } else { 34.0 }))
            .min_w_0()
            .flex()
            .items_center()
            .pl(px(self.tokens.spacing.two))
            .when_some(
                oxideterm_gpui_ui::in_app_frosted_glass_blur(14.0),
                |bar, radius| bar.backdrop_blur(radius),
            )
            .border_t_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
            } else {
                self.border
            })
            .bg(self.background)
            .child(selector)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scrollbar()
                    .child(content_row),
            )
            .into_any_element()
    }
    pub fn choices(&self) -> Vec<(Option<String>, String, LucideIcon)> {
        let mut choices = vec![(
            None,
            self.i18n.t("terminal.quick_commands.all_groups"),
            LucideIcon::Layers,
        )];
        choices.extend(self.commands.store.categories.iter().map(|category| {
            (
                Some(category.id.clone()),
                category.name.clone(),
                terminal_quick_bar_icon(category.icon),
            )
        }));
        choices
    }
}
fn terminal_quick_bar_icon(icon: QuickCommandIcon) -> LucideIcon {
    match icon {
        QuickCommandIcon::Terminal => LucideIcon::Terminal,
        QuickCommandIcon::Server => LucideIcon::Server,
        QuickCommandIcon::Folder => LucideIcon::Folder,
        QuickCommandIcon::Docker => LucideIcon::Server,
        QuickCommandIcon::Zap => LucideIcon::Zap,
    }
}
