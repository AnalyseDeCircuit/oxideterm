use gpui::{Context, Entity, Render, Window, relative};
use oxideterm_gpui_ui::{
    modal::{
        dialog_content, dialog_footer, dialog_header, dialog_title, dismissible_dialog_backdrop,
        modal_body,
    },
    text_input::TextInputContentAlign,
};

use super::*;
use crate::{
    SettingsInput, components::SettingsControlsSource, dialog::settings_dialog_transition,
};

pub struct VaultPasswordDialog {
    settings: Entity<SettingsWorkspaceEntity>,
    controls: SettingsControlsSource,
    dispatch: VaultDispatch,
}

impl VaultPasswordDialog {
    pub(crate) fn new(
        settings: &Entity<SettingsWorkspaceEntity>,
        controls: SettingsControlsSource,
        dispatch: VaultDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(settings, |_, settings, cx| {
            if settings.read(cx).vault_dialog.is_some() {
                cx.notify();
            }
        })
        .detach();
        Self {
            settings: settings.clone(),
            controls,
            dispatch,
        }
    }
}

impl Render for VaultPasswordDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings.read(cx);
        let Some(mode) = settings.vault_dialog else {
            return div().into_any_element();
        };
        let Some(controls) = (self.controls)(cx) else {
            return div().into_any_element();
        };
        let tokens = controls.tokens;
        let pending = settings.vault_action_pending.is_some();
        let field = |input, label| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(controls.i18n.t(label)),
                )
                .child(controls.field(
                    input,
                    "",
                    String::new(),
                    None,
                    TextInputContentAlign::Start,
                    true,
                    cx,
                ))
        };
        let body = modal_body(tokens)
            .when(
                mode == VaultPasswordDialogMode::ChangeMasterPassword,
                |body| {
                    body.child(field(
                        SettingsInput::VaultCurrentPassword,
                        "settings_view.general.app_lock_current_password",
                    ))
                },
            )
            .child(field(
                SettingsInput::VaultNewPassword,
                "settings_view.general.app_lock_new_password",
            ))
            .child(field(
                SettingsInput::VaultConfirmPassword,
                "settings_view.general.app_lock_confirm_password",
            ))
            .when_some(settings.vault_action_error.clone(), |body, error| {
                body.child(render_app_lock_error(tokens, controls.i18n, error))
            });
        let form = dialog_content(tokens)
            .w(px(460.0))
            .max_w(relative(0.92))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(dialog_header(tokens).child(dialog_title(tokens, controls.i18n.t(mode.title()))))
            .child(body)
            .child(
                dialog_footer(tokens)
                    .child(action_button(
                        controls.components,
                        "common.actions.cancel",
                        ButtonVariant::Outline,
                        pending,
                        VaultSettingsRequest::Cancel,
                        &self.dispatch,
                    ))
                    .child(action_button(
                        controls.components,
                        mode.title(),
                        ButtonVariant::Default,
                        pending,
                        VaultSettingsRequest::Submit,
                        &self.dispatch,
                    )),
            );
        let dispatch = self.dispatch.clone();
        let backdrop =
            dismissible_dialog_backdrop().on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !pending {
                    dispatch(VaultSettingsRequest::Cancel, cx);
                }
                cx.stop_propagation();
            });
        settings_dialog_transition(
            tokens,
            "vault-password-dialog",
            backdrop,
            form,
            settings.vault_dialog_presence.phase(),
        )
    }
}
