//! Host Tools overlays occupy one contiguous span of the desktop portal stack.
use super::*;
use gpui::{Entity, Render};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
    ToolbarButtonOptions, toolbar_action_button,
};
use std::hash::{Hash, Hasher};

mod confirm;
mod container;
mod editors;
mod multiplexer;
mod redis;
mod redis_create;

pub trait HostToolDialogWindow {
    fn input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: String,
        height: f32,
        cx: &App,
    ) -> AnyElement;
    fn multiline_input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: Option<String>,
        min_content_width: Option<f32>,
        viewport: gpui::Stateful<gpui::Div>,
        cx: &App,
    ) -> AnyElement;
    fn selection(
        &self,
        group: u64,
        scope: &'static str,
        order: usize,
        text: String,
        color: u32,
        font: Option<SharedString>,
        cx: &mut App,
    ) -> AnyElement;
    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool;
    fn clear_composition(&self, cx: &mut App);
    fn clear_confirm_focus(&self, cx: &mut App);
}

pub struct HostToolsDialogs {
    host_tools: Entity<HostToolsEntity>,
    window: Box<dyn HostToolDialogWindow>,
    tokens: ThemeTokens,
    i18n: I18n,
    mono_font: SharedString,
    focus: Option<ConfirmDialogAction>,
}

impl HostToolsDialogs {
    pub fn new(
        host_tools: Entity<HostToolsEntity>,
        window: Box<dyn HostToolDialogWindow>,
        tokens: ThemeTokens,
        i18n: I18n,
        mono_font: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&host_tools, |_, _, cx| cx.notify()).detach();
        Self {
            host_tools,
            window,
            tokens,
            i18n,
            mono_font,
            focus: None,
        }
    }

    pub fn sync_window(
        &mut self,
        tokens: ThemeTokens,
        i18n: &I18n,
        mono_font: SharedString,
        focus: Option<ConfirmDialogAction>,
    ) {
        self.tokens = tokens;
        if self.i18n.locale() != i18n.locale() {
            self.i18n = i18n.clone();
        }
        self.mono_font = mono_font;
        self.focus = focus;
    }

    fn input(
        &self,
        input: HostToolsTextInput,
        value: impl AsRef<str>,
        placeholder: String,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match input {
            HostToolsTextInput::ContainerRunPorts | HostToolsTextInput::ContainerRunVolumes => {
                self.render_container_run_spec_area(input, value.as_ref(), placeholder, cx)
            }
            _ => self
                .window
                .input(input, value.as_ref(), placeholder, height, cx),
        }
    }

    fn submit_input(
        &self,
        modal: HostToolsWindowModalSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.host_tools.update(cx, |host, cx| {
            host.submit_dialog_input(modal, &self.i18n, window, cx)
        }) {
            self.window.clear_composition(cx);
        }
    }

    fn footer_button(
        &self,
        label: String,
        variant: ButtonVariant,
        action: ConfirmDialogAction,
        disabled: bool,
        focused: Option<ConfirmDialogAction>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        toolbar_action_button(
            &self.tokens,
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                focus_visible: focused == Some(action),
                ..Default::default()
            },
            cx.listener(listener),
        )
    }
}

impl Render for HostToolsDialogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(self.render_existing_confirm(ConfirmPortal::Process, cx))
            .children(self.render_package_confirm(cx))
            .children(self.render_existing_confirm(ConfirmPortal::Docker, cx))
            .children(self.render_logs_dialog(LogsPortal::Docker, cx))
            .children(self.render_container_confirm(cx))
            .children(self.render_host_container_text_dialog(cx))
            .children(self.render_host_container_input_dialog(cx))
            .children(self.render_host_redis_value_dialog(window, cx))
            .children(self.render_existing_confirm(ConfirmPortal::RedisDelete, cx))
            .children(self.render_host_redis_create_key_dialog(cx))
            .children(self.render_existing_confirm(ConfirmPortal::Service, cx))
            .children(self.render_logs_dialog(LogsPortal::Service, cx))
            .children(self.render_tmux_confirm(cx))
            .children(self.render_multiplexer_input(HostToolsWindowModalSnapshot::TmuxInput, cx))
            .children(self.render_existing_confirm(ConfirmPortal::Mux, cx))
            .children(self.render_multiplexer_input(HostToolsWindowModalSnapshot::MuxInput, cx))
            .children(self.host_tools.update(cx, |host, cx| {
                host.render_mux_read_dialog(&self.tokens, &self.i18n, self.mono_font.clone(), cx)
            }))
            .children(self.render_existing_confirm(ConfirmPortal::Schedule, cx))
            .children(self.render_logs_dialog(LogsPortal::Schedule, cx))
    }
}

use confirm::{ConfirmPortal, LogsPortal};

fn selection_group(scope: &str, key: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    scope.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}
