use super::*;
use oxideterm_gpui_settings_view::keybinding_page::{
    KeybindingPage, KeybindingRequest, KeybindingTextRole,
};

impl WorkspaceApp {
    pub(in crate::workspace) fn keybinding_definitions(
        &self,
        cx: &App,
    ) -> Vec<crate::keybindings::ActionDefinition> {
        let mut definitions = crate::keybindings::ACTION_DEFINITIONS.to_vec();
        let entries = &self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_keybindings;
        if entries.is_empty() {
            return definitions;
        }
        let mut ids = definitions
            .iter()
            .map(|action| action.id.clone())
            .collect::<std::collections::HashSet<_>>();
        for entry in entries {
            if let Some(definition) = crate::keybindings::plugin_action_definition(entry)
                && ids.insert(definition.id.clone())
            {
                definitions.push(definition);
            }
        }
        definitions
    }

    pub(in crate::workspace) fn keybinding_definition(
        &self,
        id: &str,
        cx: &App,
    ) -> Option<crate::keybindings::ActionDefinition> {
        self.keybinding_definitions(cx)
            .into_iter()
            .find(|definition| definition.id == id)
    }

    pub(in crate::workspace) fn keybinding_label(
        &self,
        definition: &crate::keybindings::ActionDefinition,
    ) -> String {
        definition
            .label
            .clone()
            .unwrap_or_else(|| self.i18n.t(&definition.label_key()))
    }

    pub(in crate::workspace::settings) fn set_windows_ctrl_v_paste(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::keybindings::{self, KeybindingSide, WINDOWS_PASTE};
        if enabled {
            let definitions = self.keybinding_definitions(cx);
            let combo = keybindings::KeyCombo::ctrl("v");
            if let Some(conflict) = keybindings::conflicts_in_definitions(
                WINDOWS_PASTE,
                &combo,
                &self.settings_store.settings().keybindings.overrides,
                KeybindingSide::Other,
                &definitions,
            )
            .first()
            {
                // Only the shortcut recorder can explicitly override another action.
                let message = self
                    .i18n
                    .t("settings_view.keybindings.conflict_warning")
                    .replace("{{scope}}", &self.i18n.t(conflict.scope.label_key()))
                    .replace("{{action}}", &self.keybinding_label(conflict));
                self.send_settings_notice(message, TerminalNoticeVariant::Warning, cx);
                return;
            }
        }
        self.edit_settings(
            |settings| {
                keybindings::set_windows_ctrl_v_paste(&mut settings.keybindings.overrides, enabled)
            },
            cx,
        );
    }

    fn with_keybinding_page<R>(
        &self,
        cx: &Context<Self>,
        render: impl FnOnce(KeybindingPage<'_>, &App) -> R,
    ) -> R {
        let catalog = self.keybinding_definitions(cx);
        let owner = cx.entity().downgrade();
        let dispatch = Rc::new(move |request, cx: &mut App| {
            let _ = owner.update(cx, |app, cx| app.handle_keybinding_request(request, cx));
        });
        let input_dispatch = Self::settings_window_dispatch(cx);
        let search = |cx: &App| {
            let state = self.settings_workspace.read(cx);
            let input = SettingsInput::KeybindingSearch;
            self.settings_components().keybinding_search_field(
                self.settings_ime_frame(
                    input,
                    state.keybinding_search_query(),
                    state.settings_entity_focused_input() == Some(input),
                    cx,
                ),
                input_dispatch.clone(),
            )
        };
        let text = self.selectable_text_render_state_for_entity(cx.entity(), cx);
        let label = |role, id, value, color| {
            let role = match role {
                KeybindingTextRole::PlainDocument => SelectableTextRole::PlainDocument,
                KeybindingTextRole::NonSelectable => SelectableTextRole::NonSelectable,
            };
            text.render_display_text_with_id_in_group(
                role,
                selectable_text::selectable_document_group_id(),
                id,
                0,
                value,
                color,
            )
        };
        render(
            KeybindingPage {
                components: self.settings_components(),
                state: &self.settings_workspace,
                catalog: &catalog,
                search: &search,
                label: &label,
                edit: input_dispatch.clone(),
                dispatch,
            },
            cx,
        )
    }

    pub(in crate::workspace::settings) fn handle_keybinding_request(
        &mut self,
        request: KeybindingRequest,
        cx: &mut Context<Self>,
    ) {
        match request {
            KeybindingRequest::Import => self.import_keybindings(cx),
            KeybindingRequest::Export => self.export_keybindings(cx),
            KeybindingRequest::Reset(id) => self.reset_keybinding(&id, cx),
            KeybindingRequest::Unbind(id) => self.unbind_keybinding(&id, cx),
            KeybindingRequest::CommitRecording => self.confirm_keybinding_recording(cx),
            KeybindingRequest::CloseReset { apply } => {
                if self.begin_keybinding_reset_all_confirm_exit(cx) && apply {
                    self.reset_all_keybindings(cx);
                }
            }
        }
    }

    pub(in crate::workspace) fn render_keybinding_reset_all_confirm_dialog(
        &self,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.with_keybinding_page(cx, |page, cx| {
            page.render_keybinding_reset_all_confirm_dialog(cx)
        })
    }
}
