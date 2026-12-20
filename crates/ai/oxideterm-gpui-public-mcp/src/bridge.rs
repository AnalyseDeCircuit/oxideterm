// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    ops::{Deref, DerefMut},
    path::Path,
    sync::Arc,
};

use gpui::{App, AsyncApp, Task};
use oxideterm_public_mcp::ClientRef;
use oxideterm_public_mcp_host::{
    PublicMcpBackground, PublicMcpHost, PublicMcpHostEffect, PublicMcpWindowDelivery,
};
pub enum Delivery {
    Window(PublicMcpWindowDelivery),
    Effect(PublicMcpHostEffect),
}
pub struct PublicMcpWorkspaceBridge {
    host: PublicMcpHost,
    // Entries outlive client revocation until the actual UI session closes.
    pub(super) terminal_creators: std::collections::HashMap<
        oxideterm_workspace::TerminalSessionId,
        (Option<ClientRef>, String),
    >,
    delivery_task: Option<Task<()>>,
    background_pump: Option<tokio::task::JoinHandle<()>>,
    background: PublicMcpBackground,
    pending_delivery: Option<(
        oxideterm_public_mcp::DomainRequestReceiver,
        tokio::sync::mpsc::UnboundedReceiver<PublicMcpHostEffect>,
    )>,
}

impl PublicMcpWorkspaceBridge {
    pub fn start(
        settings_path: &Path,
        runtime: &tokio::runtime::Handle,
        node_router: oxideterm_ssh::NodeRouter,
        transfers: Arc<oxideterm_sftp::SftpTransferManager>,
        forwards: Arc<dyn oxideterm_public_mcp_host::PublicMcpForwardPort>,
    ) -> Self {
        let mut host = PublicMcpHost::start(settings_path, runtime);
        let (effects, effect_rx) = tokio::sync::mpsc::unbounded_channel();
        let background = PublicMcpBackground::new(
            &host,
            node_router,
            transfers,
            runtime.clone(),
            forwards,
            effects,
        );
        let pending_delivery = host.take_receiver().map(|receiver| (receiver, effect_rx));
        Self {
            host,
            terminal_creators: Default::default(),
            delivery_task: None,
            background_pump: None,
            background,
            pending_delivery,
        }
    }

    pub fn background(&self) -> &PublicMcpBackground {
        &self.background
    }

    pub fn rebind_node_leases(&self, node: &oxideterm_ssh::NodeId, connection_id: &str) {
        if self.is_running() {
            self.background.rebind_node_leases(node, connection_id);
        }
    }

    pub fn invalidate_disconnected_nodes(&self, nodes: &[oxideterm_ssh::NodeId]) -> usize {
        if self.is_running() {
            self.background.invalidate_disconnected_nodes(nodes)
        } else {
            0
        }
    }
}

impl Deref for PublicMcpWorkspaceBridge {
    type Target = PublicMcpHost;
    fn deref(&self) -> &Self::Target {
        &self.host
    }
}

impl DerefMut for PublicMcpWorkspaceBridge {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.host
    }
}

impl Drop for PublicMcpWorkspaceBridge {
    fn drop(&mut self) {
        if let Some(pump) = self.background_pump.take() {
            pump.abort();
        }
        self.delivery_task.take();
    }
}
impl PublicMcpWorkspaceBridge {
    pub fn start_delivery(
        &mut self,
        locked: bool,
        cx: &App,
        mut deliver: impl FnMut(Delivery, &mut AsyncApp) -> bool + 'static,
    ) {
        let Some((receiver, mut effect_rx)) = self.pending_delivery.take() else {
            return;
        };
        self.set_suspended(locked);
        let (task, mut window_rx) = self.background().start_delivery(receiver);
        self.background_pump = Some(task);
        self.delivery_task = Some(cx.spawn(async move |cx| {
            loop {
                tokio::select! {
                                    message = window_rx.recv() => {
                                        let Some(message) = message else { break; };
                if !deliver(Delivery::Window(message),cx){break;}
                                    }
                                    Some(effect) = effect_rx.recv() => {
                if !deliver(Delivery::Effect(effect),cx){break;}
                                    }
                                }
            }
        }));
    }
}
