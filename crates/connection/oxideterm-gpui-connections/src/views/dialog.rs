use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, IntoElement, MouseDownEvent, Rgba, Styled, Window, div, rgb, rgba,
};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
    toolbar_action_button,
};
use oxideterm_gpui_ui::{
    modal::{backdrop_blur_allowed, dialog_backdrop_color, in_app_frosted_glass_enabled},
    surface::{MaterialRole, material_surface},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

fn use_glass() -> bool {
    in_app_frosted_glass_enabled() && backdrop_blur_allowed()
}

/// Keep the shared modal material and its header/footer styling only when usable.
pub(super) fn solid_fallback(color: u32) -> impl FnOnce(Div) -> Div {
    move |section: Div| {
        if use_glass() {
            section
        } else {
            section.bg(rgb(color))
        }
    }
}

/// Batch add supplies its own dimensions, border and shadow instead of a modal container.
pub(crate) fn batch_dialog_card(tokens: &ThemeTokens) -> Div {
    if use_glass() {
        material_surface(tokens, div(), MaterialRole::Dialog)
    } else {
        div().bg(rgb(tokens.ui.bg_elevated))
    }
}

pub(super) fn appearance_popover(tokens: &ThemeTokens, card: Div) -> (Div, Rgba) {
    if use_glass() {
        // This popup sits inside a modal. Blur only its card, not the whole window again.
        (
            material_surface(tokens, card, MaterialRole::Popover),
            dialog_backdrop_color(),
        )
    } else {
        (card.bg(rgb(tokens.ui.bg_elevated)), rgba(0x00000033))
    }
}

pub(super) struct DialogRenderer<'a, A> {
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub dispatch: Rc<dyn Fn(A, &mut Window, &mut App)>,
}

impl<A: Copy + 'static> DialogRenderer<'_, A> {
    pub(super) fn on_action(
        &self,
        action: A,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static + use<A> {
        let dispatch = self.dispatch.clone();
        move |_, window, cx| {
            dispatch(action, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn button(
        &self,
        label: String,
        variant: ButtonVariant,
        disabled: bool,
        action: A,
    ) -> AnyElement {
        toolbar_action_button(
            self.tokens,
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                height: Some(self.tokens.metrics.form_button_height),
                padding_x: Some(self.tokens.metrics.form_button_padding_x),
                font_size: Some(self.tokens.metrics.form_text_font_size),
                ..ToolbarButtonOptions::default()
            },
            self.on_action(action),
        )
        .into_any_element()
    }
}
