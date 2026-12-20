// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod bridge;
mod desktops;
mod directory;
mod history;
mod recordings;
pub mod routing;
mod terminals;

pub use bridge::{Delivery, PublicMcpWorkspaceBridge};
use gpui::{App, Entity};
use oxideterm_gpui_remote_desktop::RemoteDesktopSessionEntity;
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_workspace::{TabId, TerminalSessionId};

pub trait SessionLookup {
    fn pane(&self, id: TerminalSessionId, cx: &App) -> Option<Entity<TerminalPane>>;
    fn desktop(&self, id: TabId, cx: &App) -> Option<Entity<RemoteDesktopSessionEntity>>;
}

pub struct LiveSessions<'a> {
    pub public_mcp: &'a PublicMcpWorkspaceBridge,
    pub lookup: &'a dyn SessionLookup,
    pub forwarding_runtime: &'a tokio::runtime::Runtime,
}
