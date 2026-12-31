// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::ops::ControlFlow;
pub enum ConsoleProfile {
    Telnet,
    Serial,
    Mosh,
    Et,
}
pub enum StoreEffect {
    Unchanged,
    Changed,
    RefreshSsh,
}
impl PublicMcpHost {
    pub fn dispatch_store_request(
        &mut self,
        request: DomainRequest,
        store: &mut ConnectionStore,
        remove: impl FnOnce(&mut ConnectionStore, ConsoleProfile, &str) -> Result<bool, String>,
    ) -> ControlFlow<StoreEffect, DomainRequest> {
        let mut changed = false;
        let mut refresh = matches!(&request.call, PublicToolCall::SaveConnection(_));
        match &request.call {
            PublicToolCall::SaveConnection(_) => {
                self.handle_public_mcp_save_connection(request, store, || changed = true)
            }
            PublicToolCall::RemoveConnection(_) => self.handle_public_mcp_remove_connection(
                request,
                store,
                || changed = true,
                |store, key| {
                    if let Some(id) = key.strip_prefix(CONNECTION_KEY_SSH_PREFIX) {
                        // Live nodes retain their tool preferences without the deleted owner.
                        refresh = true;
                        return store.delete(id).map_err(public_store_error);
                    }
                    if let Some(id) = key.strip_prefix(CONNECTION_KEY_DESKTOP_PREFIX) {
                        return store
                            .delete_remote_desktop_profile(id)
                            .map_err(public_store_error);
                    }
                    for (prefix, kind) in [
                        (CONNECTION_KEY_SERIAL_PREFIX, ConsoleProfile::Serial),
                        (CONNECTION_KEY_TELNET_PREFIX, ConsoleProfile::Telnet),
                        (CONNECTION_KEY_MOSH_PREFIX, ConsoleProfile::Mosh),
                        (CONNECTION_KEY_ET_PREFIX, ConsoleProfile::Et),
                    ] {
                        if let Some(id) = key.strip_prefix(prefix) {
                            return remove(store, kind, id);
                        }
                    }
                    Err("The saved connection type is unsupported".to_owned())
                },
            ),
            PublicToolCall::CredentialStatus(_) => {
                self.handle_public_mcp_credential_status(request, store)
            }
            PublicToolCall::StoreCredential(_) => {
                self.handle_public_mcp_store_credential(request, store, || changed = true)
            }
            PublicToolCall::ForgetCredential(_) => {
                self.handle_public_mcp_forget_credential(request, store, || changed = true)
            }
            _ => return ControlFlow::Continue(request),
        }
        ControlFlow::Break(if !changed {
            StoreEffect::Unchanged
        } else if refresh {
            StoreEffect::RefreshSsh
        } else {
            StoreEffect::Changed
        })
    }
}
