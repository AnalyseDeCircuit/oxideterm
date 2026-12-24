// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::state as ai_state;
use gpui::{App, Context, Entity};
use oxideterm_ai::{
    AiProviderView, apply_provider_model_refresh as ai_apply_provider_model_refresh,
    provider_id as ai_provider_id, provider_key_display_state as ai_provider_key_display_state,
    provider_view as ai_provider_view,
};
use oxideterm_gpui_settings_view::{
    SettingsInput,
    ai::{
        confirm::AiSettingsConfirmIntent,
        providers::{AiProviderBindings, AiProviderRequest},
    },
    surface::SettingsSurfaceHost,
};
use oxideterm_gpui_terminal::TerminalNoticeVariant;
use oxideterm_settings::PersistedSettings;
use std::rc::Rc;

pub trait ProviderSettingsHost: SettingsSurfaceHost {
    fn ai_state(&self) -> &Entity<ai_state::AiWorkspaceEntity>;
    fn preferences(&self) -> &PersistedSettings;
    fn locale(&self) -> &oxideterm_i18n::I18n;
    fn edit_preferences(
        &mut self,
        edit: impl FnOnce(&mut PersistedSettings),
        cx: &mut Context<Self>,
    );
    fn clear_model_selection(&mut self);
    fn confirm_provider_edit(
        &mut self,
        intent: AiSettingsConfirmIntent,
        name: Option<String>,
        cx: &mut Context<Self>,
    );
    fn provider_notice(
        &mut self,
        message: String,
        variant: TerminalNoticeVariant,
        cx: &mut Context<Self>,
    );
    fn provider_error(&self, key: &str, error: &str) -> String {
        self.locale().t(key).replace("{{error}}", error)
    }
    fn provider_bindings(cx: &Context<Self>) -> AiProviderBindings {
        let owner = cx.weak_entity();
        AiProviderBindings {
            controls: oxideterm_gpui_settings_view::surface::settings_controls_source(
                owner.clone(),
            ),
            status: Rc::new({
                let owner = owner.clone();
                move |id, cx| {
                    owner.upgrade().map_or((false, false), |owner| {
                        let ai = owner.read(cx).ai_state().read(cx);
                        (ai.provider_has_key(id), ai.model_is_refreshing(id))
                    })
                }
            }),
            request: Rc::new(move |request, cx| {
                let _ = owner.update(cx, |app, cx| match request {
                    AiProviderRequest::Edit(edit) => app.edit_preferences(edit, cx),
                    AiProviderRequest::LoadKeyStatus(ids) => app
                        .ai_state()
                        .update(cx, |ai, _| ai.request_provider_key_statuses(ids)),
                    AiProviderRequest::RefreshModels(id) => {
                        if let Some((index, provider)) = app
                            .preferences()
                            .ai
                            .providers
                            .iter()
                            .enumerate()
                            .filter_map(|(index, provider)| {
                                Some((index, ai_provider_view(provider)?))
                            })
                            .find(|(_, provider)| provider.id == id)
                        {
                            app.refresh_models(index, provider, cx);
                        }
                    }
                    AiProviderRequest::SaveProxyPassword { index, provider_id } => {
                        app.save_proxy_password(index, provider_id, cx);
                    }
                    AiProviderRequest::SaveKey { index, provider_id } => {
                        if app
                            .preferences()
                            .ai
                            .providers
                            .get(index)
                            .and_then(ai_provider_id)
                            .as_deref()
                            == Some(provider_id.as_str())
                        {
                            app.save_ai_provider_api_key(index, cx);
                        }
                    }
                    AiProviderRequest::SaveHeader { index, provider_id } => {
                        app.save_ai_provider_header(index, provider_id, cx);
                    }
                    AiProviderRequest::RemoveHeader {
                        index,
                        provider_id,
                        name,
                    } => {
                        app.remove_ai_provider_header(index, provider_id, name, cx);
                    }
                    AiProviderRequest::Confirm(intent, name) => {
                        app.confirm_provider_edit(intent, name, cx)
                    }
                    AiProviderRequest::ClearModelDraft(input) => {
                        app.settings_state().update(cx, |settings, cx| {
                            settings.clear_provider_model_draft(input, cx)
                        });
                        app.clear_model_selection();
                    }
                });
            }),
        }
    }

    fn ensure_ai_provider_key_statuses_for_views(
        &mut self,
        provider_views: &[AiProviderView],
        cx: &mut Context<Self>,
    ) {
        // Rendering OxideSens already derives provider views, so reuse that
        // snapshot when available instead of parsing the same JSON again.
        let provider_jobs: Vec<_> = provider_views
            .iter()
            .filter(|provider| {
                ai_provider_key_display_state(&provider.provider_type, false).shows_key_control()
            })
            .map(|provider| provider.id.clone())
            .collect();

        self.ai_state().update(cx, |ai, _cx| {
            ai.request_provider_key_statuses(provider_jobs);
        });
    }

    fn save_proxy_password(&mut self, index: usize, id: String, cx: &mut Context<Self>) {
        use oxideterm_ai::provider_proxy::{self, ProviderProxy};
        let Some(provider) = self
            .preferences()
            .ai
            .providers
            .get(index)
            .filter(|p| ai_provider_id(p).as_ref() == Some(&id))
        else {
            return;
        };
        let config = ProviderProxy::read(provider);
        let input = SettingsInput::AiProxyPassword(index);
        let Some(secret) = self
            .settings_state()
            .update(cx, |state, cx| state.take_provider_key(input, cx))
        else {
            return;
        };
        self.clear_model_selection();
        let task = cx.background_executor().spawn({
            let id = id.clone();
            let config = config.clone();
            async move { provider_proxy::save_password(&id, &config, secret) }
        });
        cx.spawn(async move |owner, cx| {
            let Ok(reference) = task.await else {
                let _ = owner.update(cx, |app, cx| {
                    app.provider_notice(
                        app.locale().t("settings_view.ai.proxy_save_failed"),
                        TerminalNoticeVariant::Error,
                        cx,
                    )
                });
                return;
            };
            let saved = owner
                .update(cx, |app, cx| {
                    if !app.preferences().ai.providers.get(index).is_some_and(|p| {
                        ai_provider_id(p).as_ref() == Some(&id) && ProviderProxy::read(p) == config
                    }) {
                        return false;
                    }
                    app.edit_preferences(
                        |settings| {
                            ProviderProxy::edit(&mut settings.ai.providers[index], |p| {
                                p.password_ref = Some(reference)
                            });
                        },
                        cx,
                    );
                    app.preferences().ai.providers.get(index).is_some_and(|p| {
                        ai_provider_id(p).as_ref() == Some(&id)
                            && ProviderProxy::read(p).password_ref == Some(reference)
                    })
                })
                .unwrap_or(false);
            // A concurrent edit, closed window or failed settings write must not leave an orphan.
            if !saved {
                let mut stale = config;
                stale.password_ref = Some(reference);
                cx.background_executor()
                    .spawn(async move {
                        if provider_proxy::delete_password(&id, &stale).is_err() {
                            tracing::warn!("failed to remove unused AI proxy credential");
                        }
                    })
                    .detach();
            }
        })
        .detach();
    }

    fn save_ai_provider_api_key(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(provider_id) = self
            .preferences()
            .ai
            .providers
            .get(index)
            .and_then(ai_provider_id)
        else {
            return;
        };
        // Match Tauri ProviderKeyInput: the visible UI draft is moved into a
        // zeroizing owner before crossing into the keychain boundary, and it is
        // never written into persisted settings.
        let input = SettingsInput::AiProviderApiKey(index);
        let Some(secret) = self
            .settings_state()
            .update(cx, |settings, cx| settings.take_provider_key(input, cx))
        else {
            return;
        };
        self.ai_state().update(cx, |ai, cx| {
            ai.store_provider_key(index, provider_id, secret, cx);
        });
    }

    fn save_ai_provider_header(&mut self, index: usize, id: String, cx: &mut Context<Self>) {
        if self
            .preferences()
            .ai
            .providers
            .get(index)
            .and_then(ai_provider_id)
            .as_ref()
            != Some(&id)
        {
            return;
        }
        let Some((name, value)) = self
            .settings_state()
            .update(cx, |state, cx| state.take_provider_header_draft(index, cx))
        else {
            return;
        };
        self.clear_model_selection();
        let task = cx.background_executor().spawn({
            let id = id.clone();
            let name = name.clone();
            async move { oxideterm_ai::provider_headers::save_header(&id, &name, value) }
        });
        cx.spawn(async move |owner, cx| {
            if task.await.is_err() {
                let _ = owner.update(cx, |app, cx| {
                    let safe_error = app.locale().t("settings_view.ai.acp_agent_error_unknown");
                    app.provider_notice(
                        app.provider_error("settings_view.ai.save_failed", &safe_error),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                });
                return;
            }
            let saved = owner
                .update(cx, |app, cx| {
                    let Some(target_index) = app
                        .preferences()
                        .ai
                        .providers
                        .iter()
                        .position(|p| ai_provider_id(p).as_ref() == Some(&id))
                    else {
                        return false;
                    };
                    let edit_id = id.clone();
                    let header_name = name.clone();
                    app.edit_preferences(
                        move |settings| {
                            if let Some(provider) = settings.ai.providers.get_mut(target_index)
                                && ai_provider_id(provider).as_ref() == Some(&edit_id)
                            {
                                oxideterm_ai::provider_headers::add_provider_header_name(
                                    provider,
                                    &header_name,
                                );
                            }
                        },
                        cx,
                    );
                    app.preferences().ai.providers.iter().any(|p| {
                        ai_provider_id(p).as_ref() == Some(&id)
                            && oxideterm_ai::provider_headers::read_provider_header_names(p)
                                .iter()
                                .any(|existing| existing.eq_ignore_ascii_case(&name))
                    })
                })
                .unwrap_or(false);
            // Roll back if the provider disappeared or settings persistence rejected the edit.
            if !saved {
                cx.background_executor()
                    .spawn(async move {
                        if oxideterm_ai::provider_headers::delete_header(&id, &name).is_err() {
                            tracing::warn!("failed to remove unused AI provider header");
                        }
                    })
                    .detach();
            }
        })
        .detach();
    }

    fn remove_ai_provider_header(
        &mut self,
        index: usize,
        id: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .preferences()
            .ai
            .providers
            .get(index)
            .and_then(ai_provider_id)
            .as_ref()
            != Some(&id)
        {
            return;
        }
        let header_name = name.clone();
        let provider_id = id.clone();
        self.edit_preferences(
            move |settings| {
                if let Some(provider) = settings.ai.providers.get_mut(index)
                    && ai_provider_id(provider).as_ref() == Some(&provider_id)
                {
                    oxideterm_ai::provider_headers::remove_provider_header_name(
                        provider,
                        &header_name,
                    );
                }
            },
            cx,
        );
        cx.background_executor()
            .spawn(async move {
                if oxideterm_ai::provider_headers::delete_header(&id, &name).is_err() {
                    tracing::warn!("failed to remove AI provider header from keystore");
                }
            })
            .detach();
    }

    fn refresh_models(&mut self, index: usize, provider: AiProviderView, cx: &mut Context<Self>) {
        self.ai_state().update(cx, |ai, _cx| {
            ai.request_model_refresh(index, provider);
        });
        // The refresh button's listener already holds the provider view.
        App::notify(cx, self.ai_providers().entity_id());
    }

    fn deliver_credentials(&mut self, cx: &mut Context<Self>) {
        let intents = self
            .ai_state()
            .update(cx, |ai, _cx| ai.take_credential_intents());
        for intent in intents {
            match intent {
                ai_state::AiCredentialIntent::ProviderKeyStored { index, provider_id } => {
                    if let Some(provider) = self
                        .preferences()
                        .ai
                        .providers
                        .get(index)
                        .and_then(ai_provider_view)
                        .filter(|provider| provider.id == provider_id)
                    {
                        self.refresh_models(index, provider, cx);
                    }
                }
                ai_state::AiCredentialIntent::ProviderKeyRemoved => {}
                ai_state::AiCredentialIntent::McpServerReady { config } => {
                    self.settings_state()
                        .update(cx, |state, cx| state.complete_ai_mcp_submission(None, cx));
                    self.edit_preferences(move |settings| settings.ai.mcp_servers.push(config), cx);
                }
                ai_state::AiCredentialIntent::McpServerSaveFailed { draft } => {
                    self.settings_state().update(cx, |state, cx| {
                        state.complete_ai_mcp_submission(Some(draft), cx)
                    });
                    let safe_error = self.locale().t("settings_view.ai.acp_agent_error_unknown");
                    self.provider_notice(
                        self.provider_error("settings_view.ai.save_failed", &safe_error),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
                ai_state::AiCredentialIntent::McpServerRemoved { server_id } => {
                    self.edit_preferences(
                        move |settings| {
                            settings.ai.mcp_servers.retain(|value| {
                                value.get("id").and_then(serde_json::Value::as_str)
                                    != Some(server_id.as_str())
                            });
                        },
                        cx,
                    );
                }
                ai_state::AiCredentialIntent::Failed(failure) => {
                    let message_key = match failure {
                        ai_state::AiCredentialFailure::SaveProviderKey => {
                            "settings_view.ai.save_failed"
                        }
                        ai_state::AiCredentialFailure::RemoveProviderKey => {
                            "settings_view.ai.remove_failed"
                        }
                    };
                    // Keychain errors can include local account details.
                    // Only a localized stable category reaches the toast.
                    let safe_error = self.locale().t("settings_view.ai.acp_agent_error_unknown");
                    self.provider_notice(
                        self.provider_error(message_key, &safe_error),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
        }
        cx.notify();
    }
    fn deliver_model_refreshes(&mut self, cx: &mut Context<Self>) {
        let intents = self
            .ai_state()
            .update(cx, |ai, _cx| ai.take_model_refresh_intents());
        for intent in intents {
            match intent {
                ai_state::AiModelRefreshIntent::Updated {
                    index,
                    provider_id,
                    refresh,
                } => {
                    self.edit_preferences(
                        |settings| {
                            ai_apply_provider_model_refresh(
                                &mut settings.ai.providers,
                                &mut settings.ai.model_context_windows,
                                index,
                                &provider_id,
                                refresh,
                            );
                        },
                        cx,
                    );
                }
                ai_state::AiModelRefreshIntent::MissingApiKey { provider_id } => {
                    self.ai_state().update(cx, |ai, _cx| {
                        ai.set_provider_key_status(provider_id, false);
                    });
                    self.provider_notice(
                        self.locale().t("settings_view.ai.api_key_missing"),
                        TerminalNoticeVariant::Warning,
                        cx,
                    );
                }
                ai_state::AiModelRefreshIntent::Failed { message } => {
                    self.provider_notice(
                        self.provider_error("settings_view.ai.refresh_failed", &message),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
        }
        self.ai_providers().update(cx, |_, cx| cx.notify());
    }
}
