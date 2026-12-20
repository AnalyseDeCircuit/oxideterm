// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::form_state::{NewConnectionSubmitAction, NewConnectionTransport};
pub fn authorize_discovery_form(
    discovery: &oxideterm_discovery::DiscoveryService,
    form: &mut crate::NewConnectionForm,
    action: NewConnectionSubmitAction,
) -> bool {
    let Some(origin) = form.discovery_origin.as_mut() else {
        return true;
    };
    if action != NewConnectionSubmitAction::Connect
        || form.transport != NewConnectionTransport::Ssh
        || !origin.can_handshake()
        || !form.port.parse().ok().is_some_and(|port| {
            origin.matches_endpoint(form.host.trim(), port, form.username.trim())
                && origin.permits_ssh_login(
                    form.shared_credential_id.as_deref(),
                    form.host.trim(),
                    port,
                    form.username.trim(),
                )
        })
        || form
            .proxy_hops
            .iter()
            .any(|hop| hop.shared_credential_id.is_some())
        || discovery.target_revision(&origin.source_id, &origin.target_id)
            != Some(origin.target_revision.clone())
    {
        return false;
    }
    let Some((authority, lease)) = discovery
        .authority(&origin.source_id, origin.epoch)
        .zip(discovery.acquire(&origin.source_id, origin.epoch))
    else {
        return false;
    };
    if origin.is_asset_session() {
        // Only channels on the confirmed transport belong to this instance.
        form.ssh_channel_strategy = Default::default();
        form.dedicated_new_terminal_connection = false;
    }
    origin.host_authorized(lease, authority);
    true
}
