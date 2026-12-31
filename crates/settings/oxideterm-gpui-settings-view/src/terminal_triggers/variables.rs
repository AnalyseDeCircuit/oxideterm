use super::*;
use oxideterm_gpui_ui::select::{select_label, select_option, select_option_action, select_popup};
use oxideterm_terminal_triggers::{
    PreviousMatch, TerminalTriggerMatch, TerminalTriggerMatchMode, login_previous_variable_names,
    variable_names,
};

pub fn uses_regex(current: &TerminalTriggerMatch, previous: Option<&PreviousMatch>) -> bool {
    current.mode == TerminalTriggerMatchMode::Regex
        || previous.is_some_and(|p| p.matcher.mode == TerminalTriggerMatchMode::Regex)
}

/// Both editors append the open menu below their own input in this same column.
pub fn variable_input_field(
    tokens: &oxideterm_theme::ThemeTokens,
    i18n: &oxideterm_i18n::I18n,
    label: String,
    control: AnyElement,
    toggle: Option<impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>,
) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(tokens.ui.text_secondary))
                        .child(label),
                )
                .when_some(toggle, |row, toggle| {
                    let mut options = ToolbarButtonOptions::default();
                    options.button.variant = ButtonVariant::Ghost;
                    row.child(oxideterm_gpui_ui::button::toolbar_action_button(
                        tokens,
                        i18n.t("settings_view.terminal.triggers.insert_variable"),
                        None,
                        options,
                        toggle,
                    ))
                }),
        )
        .child(control)
}

/// Both editors list syntax only. The terminal's output never enters the editor.
pub fn variable_options(
    tokens: &oxideterm_theme::ThemeTokens,
    i18n: &oxideterm_i18n::I18n,
    current: &TerminalTriggerMatch,
    previous: Option<&PreviousMatch>,
    allow_advanced_previous: bool,
    choices: &[String],
    insert: impl Fn(String, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let insert = Rc::new(insert);
    let option = |label: String, value: String| {
        let insert = insert.clone();
        select_option_action(
            select_option(tokens, label, false),
            false,
            false,
            move |_, window, cx| {
                insert(value.clone(), window, cx);
                cx.stop_propagation();
            },
        )
    };
    let mut menu = select_popup(tokens, 260.);
    if !choices.is_empty() {
        menu = menu.child(option(
            i18n.t("settings_view.terminal.triggers.unbound"),
            String::new(),
        ));
        for choice in choices {
            menu = menu.child(option(choice.clone(), choice.clone()));
        }
    }
    if !uses_regex(current, previous) {
        return menu.into_any_element();
    }
    for (rule, prefix, title, allow_advanced) in [
        (
            Some(current),
            "",
            "settings_view.terminal.triggers.current_match",
            false,
        ),
        (
            previous.map(|p| &p.matcher),
            "prev.",
            "settings_view.terminal.triggers.previous_match",
            allow_advanced_previous,
        ),
    ] {
        let Some(rule) = rule else { continue };
        menu = menu.child(select_label(tokens, i18n.t(title)));
        let names = if allow_advanced {
            login_previous_variable_names(rule)
        } else {
            variable_names(rule)
        };
        let Ok(names) = names else {
            menu = menu.child(select_label(
                tokens,
                i18n.t("settings_view.terminal.triggers.invalid_pattern"),
            ));
            continue;
        };
        for (index, name) in names.iter().enumerate() {
            let syntax = format!("${{{prefix}{name}}}");
            let description = if index == 0 {
                let mut label = i18n.t("settings_view.terminal.triggers.full_match");
                if !prefix.is_empty() && rule.mode == TerminalTriggerMatchMode::Regex {
                    label.push_str(" · ");
                    label.push_str(&i18n.t("settings_view.terminal.triggers.multiline"));
                }
                label
            } else {
                i18n.t("settings_view.terminal.triggers.capture_group")
                    .replace("{{index}}", &index.to_string())
            };
            menu = menu.child(option(format!("{syntax}    {description}"), syntax));
        }
        if names.len() == 1 && rule.mode == TerminalTriggerMatchMode::Regex {
            menu = menu.child(select_label(tokens, "([0-9]+)    (?P<id>[0-9]+)"));
        }
    }
    menu.into_any_element()
}
