// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl PublicMcpWindowRequest {
    // Revocation and lock transitions may not race a window-side dispatch.
    pub fn with_admission(
        self,
        admission: Arc<Mutex<bool>>,
        locked: bool,
        dispatch: impl FnOnce(Self),
    ) {
        let delivery = self;
        let _dispatch = admission.lock();
        let audit_context = {
            let request = delivery.request();
            if request.is_cancelled() {
                return;
            }
            request.audit_context.clone()
        };
        oxideterm_audit::AuditContext::with_sync_request(audit_context.as_ref(), || {
            if locked {
                delivery
                    .into_request()
                    .finish(ToolEnvelope::failed("The OxideTerm workspace is locked"));
                return;
            }
            dispatch(delivery);
        });
    }
}
