// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
// The last owner cleans up after both cancellation and any in-flight publication.
struct TunnelCleanup<C: FnOnce()>(Option<C>);

impl<C: FnOnce()> Drop for TunnelCleanup<C> {
    fn drop(&mut self) {
        if let Some(cleanup) = self.0.take() {
            cleanup();
        }
    }
}

// The window resolves the saved SSH route. This owner binds the desktop audit
// and the lifetime of the hidden listener to the pending connection and lease.
impl PendingRemoteDesktopSshTunnel {
    pub fn start<F, C>(
        profile: &RemoteDesktopConnectionProfile,
        runtime: &tokio::runtime::Runtime,
        prepare: impl FnOnce(RemoteDesktopEndpoint) -> Result<(F, C), String>,
    ) -> Result<Self, String>
    where
        F: std::future::Future<Output = Result<RemoteDesktopEndpoint, String>> + Send + 'static,
        C: FnOnce() + Send + 'static,
    {
        let audit_context = remote_desktop_audit_context(profile);
        let connect_audit =
            desktop_connection_audit(audit_context.as_ref(), "desktop_connect", None);
        let mut target_endpoint = profile.endpoint.clone();
        if profile.protocol == RemoteDesktopProtocol::Spice
            && profile.session_options.spice.proxy.trim().is_empty()
            && let Some(tls_port) = profile.session_options.spice.tls_port.filter(|&p| p > 0)
        {
            target_endpoint.port = tls_port;
        }
        let (open, cleanup) = match prepare(target_endpoint) {
            Ok(prepared) => prepared,
            Err(error) => {
                if let Some(audit) = connect_audit {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Request,
                        None,
                        None,
                    );
                }
                return Err(error);
            }
        };
        let tunnel_context = audit_context.clone().map(|mut context| {
            context.parent_id = connect_audit
                .as_ref()
                .and_then(|audit| audit.id())
                .map(str::to_owned);
            context
        });
        let cleanup = std::sync::Arc::new(std::sync::Mutex::new(TunnelCleanup(Some(cleanup))));
        let opening = cleanup.clone();
        let worker = runtime.spawn(async move {
            let _opening = opening;
            oxideterm_audit::AuditContext::scope_optional(tunnel_context, open).await
        });
        Ok(Self::new(
            move || drop(cleanup),
            worker,
            audit_context,
            connect_audit,
        ))
    }
    pub fn with_readiness(mut self, ready: tokio::sync::watch::Receiver<bool>) -> Self {
        self.ready = Some(ready);
        self
    }
    pub fn new(
        cleanup: impl FnOnce() + Send + 'static,
        worker: tokio::task::JoinHandle<Result<RemoteDesktopEndpoint, String>>,
        audit_context: Option<oxideterm_audit::AuditContext>,
        connect_audit: Option<oxideterm_audit::AuditOperation>,
    ) -> Self {
        Self {
            ready: None,
            audit_context,
            connect_audit,
            cleanup: Some(Box::new(cleanup)),
            worker: Some(worker),
        }
    }

    pub async fn finish(
        mut self,
    ) -> Result<(RemoteDesktopEndpoint, RemoteDesktopSshTunnelLease), String> {
        // Retain the handle while awaiting so cancellation of this future
        // still aborts setup through the pending owner's Drop implementation.
        let worker = self
            .worker
            .as_mut()
            .expect("pending remote desktop tunnel owns one worker");
        let endpoint = match worker
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result)
        {
            Ok(endpoint) => endpoint,
            Err(error) => {
                if let Some(audit) = self.connect_audit.take() {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                return Err(error);
            }
        };
        let lease = RemoteDesktopSshTunnelLease {
            ready: self.ready.take(),
            cleanup: self.cleanup.take(),
            audit_context: self.audit_context.take(),
            connect_audit: self.connect_audit.take(),
        };
        Ok((endpoint, lease))
    }
}

impl Drop for PendingRemoteDesktopSshTunnel {
    fn drop(&mut self) {
        if let Some(audit) = self.connect_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
        // Cancellation may race with listener creation, so the shared lease
        // registry remains the authoritative cleanup boundary.
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

impl Drop for RemoteDesktopSshTunnelLease {
    fn drop(&mut self) {
        if let Some(audit) = self.connect_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Cancelled,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
        // The lease stops only its hidden listener; NodeRouter retains the
        // physical SSH node for every other registered consumer.
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}
