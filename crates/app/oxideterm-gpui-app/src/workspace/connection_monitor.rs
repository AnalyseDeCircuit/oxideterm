use super::*;
use oxideterm_gpui_host_tools::*;

mod canvas_bridge;
mod host_tools_bridge;
mod lifecycle;

pub(in crate::workspace) use host_tools_bridge::HostMuxSudoCredentialsBridge;

pub(in crate::workspace) use oxideterm_gpui_host_tools::LOCAL_HOST_CONNECTION_ID;
pub(super) use oxideterm_gpui_host_tools::{
    ConnectionRuntimeSection, HostToolsEntity, HostToolsEvent, HostToolsKeyRoute,
    HostToolsMessages, HostToolsNotice, HostToolsTextInput, HostToolsWindowIntent,
    HostToolsWindowModalSnapshot, HostToolsWindowRequest,
};

impl WorkspaceApp {
    fn host_tools_text_for_entity(&self, owner: Entity<Self>, cx: &App) -> HostToolsText {
        let state = self.selectable_text_render_state_for_entity(owner, cx);
        let group = selectable_text::selectable_document_group_id();
        HostToolsText::new(move |role, scope, key, text, color, cx| {
            let role = match role {
                HostToolsTextRole::PlainDocument => SelectableTextRole::PlainDocument,
                HostToolsTextRole::NonSelectable => SelectableTextRole::NonSelectable,
            };
            state
                .render_display_text_with_role_in_group(role, group, scope, key, 0, text, color, cx)
        })
    }
}
