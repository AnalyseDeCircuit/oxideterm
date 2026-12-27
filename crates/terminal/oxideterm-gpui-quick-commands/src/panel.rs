use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, Context, CursorStyle, MouseButton, MouseMoveEvent, Pixels, div, prelude::*, px,
    rgb, rgba,
};

use oxideterm_quick_commands::QuickCommandTargetContext;

use crate::{bridge::QuickCommandsRequest, view::QuickCommandsView};

const DEFAULT_HEIGHT: f32 = 248.0;
const MIN_HEIGHT: f32 = 156.0;
const MIN_TERMINAL_HEIGHT: f32 = 180.0;
const RESIZE_HOTZONE: f32 = 6.0;

pub struct QuickCommandsPanelState {
    // Layout measurements exclude the toolbar, quick bar, and sender input.
    pub available_height: Rc<Cell<f32>>,
    height: f32,
    drag: Option<(Pixels, f32)>,
}

impl Default for QuickCommandsPanelState {
    fn default() -> Self {
        Self {
            available_height: Rc::new(Cell::new(0.0)),
            height: DEFAULT_HEIGHT,
            drag: None,
        }
    }
}

impl QuickCommandsPanelState {
    fn clamp_height(&self, height: f32) -> f32 {
        let available = self.available_height.get();
        let maximum = (available - MIN_TERMINAL_HEIGHT)
            .max(0.0)
            .min(available * 0.5);
        height.clamp(MIN_HEIGHT.min(maximum), maximum)
    }

    fn height(&self) -> f32 {
        self.clamp_height(self.height)
    }

    pub fn is_resizing(&self) -> bool {
        self.drag.is_some()
    }

    pub fn update_drag(&mut self, event: &MouseMoveEvent) -> (bool, bool) {
        let Some((start_y, start_height)) = self.drag else {
            return (false, false);
        };
        if !event.dragging() {
            return (self.finish_resize(), true);
        }
        let height = self.clamp_height(start_height - f32::from(event.position.y - start_y));
        let changed = (height - self.height).abs() > 0.1;
        self.height = height;
        (changed, false)
    }

    pub fn finish_resize(&mut self) -> bool {
        self.drag.take().is_some()
    }
}

fn panel_frame(
    tokens: &oxideterm_theme::ThemeTokens,
    has_background: bool,
    height: f32,
    body: AnyElement,
) -> gpui::Stateful<gpui::Div> {
    let modern = tokens.is_modern_shell();
    div()
        .id("terminal-quick-commands-panel")
        .relative()
        .w_full()
        .h(px(height))
        .flex_none()
        .min_h_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .border_t_1()
        .border_color(if modern {
            oxideterm_gpui_ui::hairline_divider_color(tokens, has_background)
        } else {
            rgb(tokens.ui.border)
        })
        .bg(if modern {
            rgba(0x00000000)
        } else if has_background {
            rgba((tokens.ui.bg << 8) | oxideterm_gpui_ui::theme_glass_card_background_alpha(tokens))
        } else {
            rgb(tokens.ui.bg)
        })
        .child(body)
}

impl QuickCommandsView {
    pub(crate) fn render_terminal_quick_commands_panel(
        &self,
        target: Option<&QuickCommandTargetContext>,
        execution_targets: &[QuickCommandTargetContext],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let commands = self.state.read(cx);
        let open = commands.is_open() && self.enabled;
        let height = commands.panel.height();
        let resizing = commands.panel.is_resizing();
        let mut tokens = self.tokens;
        if resizing {
            tokens.motion.spatial_enabled = false;
        }
        let snapshot = open.then(|| self.quick_commands_render_snapshot(target, cx));
        let has_background = self.has_background;
        let content = snapshot.map(|snapshot| {
            let category_menu = (self.category_menu_open && snapshot.pending_execution.is_none())
                .then(|| self.render_launcher_category_dropdown(&snapshot, cx));
            let panel = panel_frame(
                &tokens,
                has_background,
                height,
                self.render_quick_command_body(&snapshot, execution_targets, cx),
            )
            .text_size(px(tokens.metrics.ui_text_sm))
            .font_family(self.ui_font.clone())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .children(category_menu)
            .child(
                div()
                    .id("quick-commands-resize")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(RESIZE_HOTZONE))
                    .cursor(CursorStyle::ResizeRow)
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                            this.state.update(cx, |terminal, _| {
                                let panel = &mut terminal.panel;
                                if event.click_count >= 2 {
                                    panel.height = DEFAULT_HEIGHT;
                                    panel.finish_resize();
                                } else {
                                    panel.drag = Some((event.position.y, panel.height()));
                                }
                            });
                            this.dispatch(QuickCommandsRequest::WindowLayoutChanged, None, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element();
            if has_background {
                oxideterm_gpui_ui::surface::tab_surface(&tokens, panel)
            } else {
                panel
            }
        });
        oxideterm_gpui_ui::motion::auto_height(&tokens, "quick-commands-panel-height", content)
            .target_height(if open { height } else { 0.0 })
            .into_any_element()
    }
}
