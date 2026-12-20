use std::rc::Rc;

use gpui::{AnyElement, App, MouseButton, div, prelude::*, px, rgb};
use oxideterm_gpui_ui::{
    button::{ButtonOptions, ButtonVariant, ToolbarButtonOptions, toolbar_button},
    checkbox::{CheckboxOptions, checkbox_with},
};

use crate::{
    app_lock_page::render_app_lock_error,
    components::SettingsComponents,
    entity::{SettingsWorkspaceEntity, VaultPasswordDialogMode, VaultSettingsRequest},
    surface::nav::render_icon,
};

mod dialog;
pub use dialog::VaultPasswordDialog;
pub type VaultDispatch = Rc<dyn Fn(VaultSettingsRequest, &mut App)>;

fn action_button(
    components: SettingsComponents<'_>,
    label: &str,
    variant: ButtonVariant,
    pending: bool,
    request: VaultSettingsRequest,
    dispatch: &VaultDispatch,
) -> AnyElement {
    let dispatch = dispatch.clone();
    toolbar_button(
        components.tokens,
        components.i18n.t(label),
        None,
        ToolbarButtonOptions {
            button: ButtonOptions {
                variant,
                size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                disabled: pending,
                ..Default::default()
            },
            loading: pending && matches!(request, VaultSettingsRequest::Submit),
            ..Default::default()
        },
    )
    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
        if !pending {
            dispatch(request, cx);
        }
        cx.stop_propagation();
    })
    .into_any_element()
}

pub(crate) fn vault_card(
    components: SettingsComponents<'_>,
    state: &SettingsWorkspaceEntity,
    dispatch: VaultDispatch,
) -> Option<AnyElement> {
    let status = state.vault_status.as_ref()?;
    let tokens = components.tokens;
    let i18n = components.i18n;
    let pending = state.vault_action_pending.is_some();
    let mode = if !status.has_password_slot {
        "settings_view.vault.os_keychain"
    } else if status.has_os_managed_slot {
        "settings_view.vault.password_with_os"
    } else {
        "settings_view.vault.master_password"
    };
    let title = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(render_icon("lucide/lock.svg", 16.0, rgb(tokens.ui.text)))
        .child(
            div()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_size(px(tokens.metrics.ui_text_sm))
                .child(i18n.t("settings_view.vault.title")),
        )
        .child(components.text_badge(i18n.t(mode), tokens.ui.text_muted));

    let button = |label, variant, request| {
        action_button(components, label, variant, pending, request, &dispatch)
    };
    let password_mode = if status.has_password_slot {
        VaultPasswordDialogMode::ChangeMasterPassword
    } else {
        VaultPasswordDialogMode::EnableMasterPassword
    };
    let mut actions = div().flex().flex_wrap().gap(px(8.0)).child(button(
        password_mode.title(),
        if status.has_password_slot {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Default
        },
        VaultSettingsRequest::Open(password_mode),
    ));
    if status.has_password_slot {
        actions = actions.child(button(
            "settings_view.vault.remove_password",
            ButtonVariant::Destructive,
            VaultSettingsRequest::RemoveMasterPassword,
        ));
    }
    let mut rows = vec![crate::settings_row(
        tokens,
        title.into_any_element(),
        None,
        actions.into_any_element(),
    )];
    if status.has_password_slot {
        let enabled = status.has_os_managed_slot;
        let toggle = dispatch.clone();
        rows.push(
            checkbox_with(
                tokens,
                "vault-os-auto-unlock",
                i18n.t("settings_view.vault.auto_unlock"),
                enabled,
                CheckboxOptions {
                    disabled: pending,
                    ..Default::default()
                },
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                if !pending {
                    toggle(VaultSettingsRequest::SetOsAutoUnlock(!enabled), cx);
                }
                cx.stop_propagation();
            })
            .into_any_element(),
        );
    }
    if status.legacy_os_fallback {
        rows.push(
            div()
                .flex()
                .child(button(
                    "settings_view.vault.stop_legacy_lookup",
                    ButtonVariant::Outline,
                    VaultSettingsRequest::DisableLegacyOsFallback,
                ))
                .into_any_element(),
        );
    }
    if let Some(error) = &state.vault_action_error {
        rows.push(render_app_lock_error(tokens, i18n, error.clone()));
    }
    Some(components.plain_settings_card(components.separated_settings_rows(rows)))
}
