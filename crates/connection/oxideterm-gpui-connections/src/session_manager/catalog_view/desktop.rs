// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::views::{ConnectionsDispatch, ConnectionsWindowRequest};

mod directory;
pub(in crate::session_manager) use directory::NativeDirectory;

impl From<oxideterm_forwarding::ForwardStatus> for TunnelDisplayStatus {
    fn from(status: oxideterm_forwarding::ForwardStatus) -> Self {
        use oxideterm_forwarding::ForwardStatus as Native;
        match status {
            Native::Active => Self::Active,
            Native::Starting => Self::Starting,
            Native::Suspended => Self::Suspended,
            Native::Stopped => Self::Stopped,
            Native::Error => Self::Error,
        }
    }
}

impl From<CatalogRequest> for ConnectionsWindowRequest {
    fn from(request: CatalogRequest) -> Self {
        match request {
            Request::Catalog(action) => Self::Catalog(action),
            Request::FocusSessionInput(field, event) => Self::FocusSessionInput(field, event),
            Request::DragInputSelection(event) => Self::DragInputSelection(event),
            Request::ClearComposition => Self::ClearComposition,
            Request::ToggleCatalogSidebarSearch => Self::ToggleCatalogSidebarSearch,
            Request::QueueTooltip { id, label, x, y } => Self::QueueTooltip { id, label, x, y },
            Request::ClearTooltip(id) => Self::ClearTooltip(id),
        }
    }
}
impl CatalogView {
    pub(crate) fn new(
        mount: CatalogMount,
        manager: Entity<SessionManagerState>,
        theme: ConnectionsEnvironmentSource,
        bindings: &SessionManagerViewBindings,
        dispatch: ConnectionsDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::mount(
            mount,
            manager,
            theme,
            bindings.catalog.clone(),
            bindings.ime.clone(),
            Rc::new(move |request, window, cx| dispatch(request.into(), window, cx)),
            cx,
        )
    }
}
