use gpui::{ListAlignment, ListState};
pub(crate) use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, VirtualListSignatureCache, sync_tauri_variable_list_state_by_signatures,
    sync_virtual_list_state_by_signatures, tauri_virtual_list, tauri_virtual_list_state,
};

pub(crate) use oxideterm_gpui_ui::virtual_list::tauri_virtual_uniform_list;

#[allow(dead_code)]
pub(super) fn sync_tauri_virtual_list_state_by_signatures(
    state: &mut ListState,
    cache: &mut VirtualListSignatureCache,
    identity: &str,
    signatures: &[u64],
    alignment: ListAlignment,
    spec: TauriVirtualListSpec,
) -> bool {
    sync_virtual_list_state_by_signatures(
        state,
        cache,
        identity,
        signatures,
        alignment,
        spec.overdraw(),
    )
}
