use super::*;
use oxideterm_gpui_ui::scroll::{Scrollbar, ScrollbarAxis};

const EDITOR_TEXT_SIZE: f32 = 12.0;

impl HostToolsDialogs {
    fn multiline_viewport(
        &self,
        id: &'static str,
        input: HostToolsTextInput,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.tokens.ui;
        let focused = self.host_tools.read(cx).ui.input_is_focused(input);
        div()
            .id(id)
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba(if focused {
                (theme.accent << 8) | 0x99
            } else {
                (theme.border << 8) | 0xFF
            }))
            .bg(rgb(theme.bg))
            .px_3()
            .py(px(HOST_REDIS_VALUE_EDITOR_VERTICAL_PADDING))
            .cursor(CursorStyle::IBeam)
            .text_size(px(EDITOR_TEXT_SIZE))
            .line_height(px(HOST_REDIS_VALUE_EDITOR_LINE_HEIGHT))
            .font_family(self.mono_font.clone())
            .text_color(rgb(theme.text))
    }

    pub(super) fn render_container_run_spec_area(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: String,
        cx: &App,
    ) -> AnyElement {
        let id = match input {
            HostToolsTextInput::ContainerRunPorts => "host-container-run-ports-scroll",
            HostToolsTextInput::ContainerRunVolumes => "host-container-run-volumes-scroll",
            _ => unreachable!(),
        };
        let viewport = self
            .multiline_viewport(id, input, cx)
            .w_full()
            .h(px(66.0))
            .overflow_y_scroll();
        self.window
            .multiline_input(input, value, Some(placeholder), None, viewport, cx)
    }

    pub(super) fn scalar_value_input(
        &self,
        value: &str,
        height: f32,
        scroll: &gpui::ScrollHandle,
        cx: &App,
    ) -> AnyElement {
        let input = HostToolsTextInput::RedisSetValue;
        // The scroll band must fit the widest line in the same font as the editor.
        let content_width = value
            .lines()
            .map(|line| oxideterm_gpui_ui::estimate_text_width(line, EDITOR_TEXT_SIZE))
            .fold(0.0_f32, f32::max)
            + HOST_REDIS_VALUE_SCROLL_SLACK;
        let viewport = self
            .multiline_viewport("host-redis-value-editor-scroll", input, cx)
            .size_full()
            .overflow_scroll()
            .track_scroll(scroll);
        // The bars are siblings of the scroll viewport, so they cannot scroll out of view.
        div()
            .relative()
            .w_full()
            .min_w_0()
            .h(px(height))
            .child(self.window.multiline_input(
                input,
                value,
                None,
                Some(content_width),
                viewport,
                cx,
            ))
            .child(
                Scrollbar::new(scroll)
                    .id("host-redis-value-editor-scrollbar")
                    .axis(ScrollbarAxis::Both),
            )
            .into_any_element()
    }
}
