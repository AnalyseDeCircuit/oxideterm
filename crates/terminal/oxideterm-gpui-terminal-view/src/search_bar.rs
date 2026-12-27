use gpui::{prelude::*, *};
use oxideterm_gpui_editor::TextEditorView;
use oxideterm_gpui_ui::search_bar::*;
use oxideterm_i18n::I18n;
use oxideterm_terminal_emulator::search::scrollback::TerminalSearchOptions;
use oxideterm_theme::ThemeTokens;

pub enum TerminalSearchAction {
    Focus,
    Toggle(fn(&mut TerminalSearchOptions)),
    Navigate(bool),
    Close,
    ReturnToTerminal,
}

impl TerminalSearchAction {
    // Hosts resolve composition and user-defined shortcuts before search navigation.
    pub fn for_key(event: &KeyDownEvent) -> Option<Self> {
        match event.keystroke.key.as_str() {
            "enter" => Some(Self::Navigate(!event.keystroke.modifiers.shift)),
            "escape" => Some(Self::Close),
            "tab" => Some(Self::ReturnToTerminal),
            _ => None,
        }
    }
}

pub struct TerminalSearchBar<'a> {
    pub id: u64,
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub editor: Entity<TextEditorView>,
    pub visible: bool,
    pub options: TerminalSearchOptions,
    pub has_query: bool,
    pub invalid_pattern: bool,
    pub pending: bool,
    pub match_count: usize,
    pub active_match: Option<usize>,
}

impl TerminalSearchBar<'_> {
    pub fn render<H: 'static>(
        self,
        cx: &mut Context<H>,
        dispatch: impl Fn(&mut H, TerminalSearchAction, &mut Window, &mut Context<H>) + Copy + 'static,
    ) -> AnyElement {
        let Self {
            id,
            tokens,
            i18n,
            editor,
            visible,
            options,
            has_query,
            invalid_pattern,
            pending,
            match_count,
            active_match,
        } = self;
        let theme = tokens.ui;
        let input = editor.read(cx);
        let lines = input.buffer().line_count();
        let line_height = input.line_height();
        let input_height = search_input_height(lines, line_height);
        // The inline editor paints from its viewport origin. Center that viewport,
        // keeping the caret, IME anchor and placeholder on the same baseline.
        let padding_y = (input_height - lines.max(1) as f32 * line_height).max(0.0) / 2.0;
        let active_match = active_match.filter(|index| *index < match_count);
        let navigation_disabled = !has_query || match_count == 0;
        let result_label = if invalid_pattern {
            i18n.t("search.invalid_regex")
        } else if !has_query || (pending && match_count == 0) {
            String::new()
        } else if match_count == 0 {
            i18n.t("search.no_results")
        } else {
            format!("{}/{}", active_match.unwrap_or(0) + 1, match_count)
        };

        let panel = search_panel(tokens)
            .id(("terminal-search", id))
            .relative()
            .top_0()
            .right_0()
            .when(visible, |panel| {
                panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(
                search_row()
                    .child({
                        let tokens = *tokens;
                        let hint = i18n.t("search.visible_terminal_hint");
                        div()
                            .id(("terminal-search-icon", id))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(move |_, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tokens,
                                    hint.clone(),
                                    None,
                                    cx,
                                )
                            })
                            .child(
                                svg()
                                    .path("lucide/search.svg")
                                    .size(px(15.0))
                                    .text_color(rgb(theme.text_muted)),
                            )
                    })
                    .child(
                        div()
                            .id(("terminal-search-input", id))
                            .aria_label(i18n.t("search.placeholder"))
                            .flex_1()
                            .min_w(px(160.0))
                            .max_w_full()
                            .h(px(input_height))
                            .py(px(padding_y))
                            .capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                                dispatch(this, TerminalSearchAction::Focus, window, cx);
                            }))
                            .child(editor),
                    )
                    .child({
                        let mut row = search_mode_group();
                        for (index, text, key, selected) in [
                            (0usize, "Aa", "search.match_case", options.case_sensitive),
                            (1, ".*", "search.use_regex", options.regex),
                        ] {
                            let tokens = *tokens;
                            let label = i18n.t(key);
                            row = row.child(
                                search_mode_button(&tokens, text, selected)
                                    .id(("terminal-search-mode", index))
                                    .aria_label(label.clone())
                                    .tooltip(move |_, cx| {
                                        oxideterm_gpui_ui::tooltip::tooltip_view(
                                            tokens,
                                            label.clone(),
                                            None,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            let toggle: fn(&mut TerminalSearchOptions) =
                                                if index == 0 {
                                                    |o| o.case_sensitive = !o.case_sensitive
                                                } else {
                                                    |o| o.regex = !o.regex
                                                };
                                            dispatch(
                                                this,
                                                TerminalSearchAction::Toggle(toggle),
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }),
                                    ),
                            );
                        }
                        row
                    })
                    .when(has_query, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .max_w_full()
                                .min_w(px(48.0))
                                .text_size(px(12.0))
                                .text_color(rgb(theme.text_muted))
                                .child(result_label),
                        )
                    })
                    .child(
                        search_action_button(
                            tokens,
                            ("terminal-search-arrow-up", id),
                            "lucide/arrow-up.svg",
                            i18n.t("ide.find_previous"),
                            navigation_disabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                dispatch(this, TerminalSearchAction::Navigate(false), window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        search_action_button(
                            tokens,
                            ("terminal-search-arrow-down", id),
                            "lucide/arrow-down.svg",
                            i18n.t("ide.find_next"),
                            navigation_disabled,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                dispatch(this, TerminalSearchAction::Navigate(true), window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        search_action_button(
                            tokens,
                            ("terminal-search-x", id),
                            "lucide/x.svg",
                            i18n.t("ide.close_search"),
                            false,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, window, cx| {
                                dispatch(this, TerminalSearchAction::Close, window, cx);
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        div()
            .absolute()
            .top(px(12.0))
            .right(px(12.0))
            .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                tokens,
                ("terminal-search-bar", id),
                div().child(panel),
                -8.0,
                0.96,
                gpui::point(1.0, 0.0),
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
                visible,
            ))
            .into_any_element()
    }
}
