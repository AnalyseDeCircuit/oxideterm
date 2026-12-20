// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Pure connection topology model shared by SSH backends and native UI surfaces.
//!
//! Tauri treats the topology view as a SessionTree projection, not as a connection
//! monitor sub-feature. This crate owns that projection: wire snapshot types,
//! matrix visibility/status rules, and deterministic graph layout. GPUI only
//! renders the returned layout.

mod canvas;
mod layout;
mod model;
mod status;

pub use canvas::{
    CANVAS_COLUMN_GAP_X, CANVAS_HOP_GAP_X, CANVAS_HOST_BOTTOM_PAD,
    CANVAS_HOST_FORWARD_ANCHOR_IN_ROW, CANVAS_HOST_FORWARD_ROW_HEIGHT, CANVAS_HOST_HEADER_HEIGHT,
    CANVAS_HOST_NO_FORWARDS_FOOTER_HEIGHT, CANVAS_HOST_SECTION_LABEL_HEIGHT, CANVAS_HOST_WIDTH,
    CANVAS_LOCAL_HEADER_HEIGHT, CANVAS_LOCAL_MIN_HEIGHT, CANVAS_LOCAL_NODE_ID,
    CANVAS_LOCAL_PORT_SLOT_HEIGHT, CANVAS_LOCAL_PORT_TOP_PAD, CANVAS_LOCAL_WIDTH, CANVAS_MARGIN,
    CANVAS_ROW_GAP_Y, CanvasForwardInput, CanvasForwardKind, CanvasForwardRule, CanvasForwardState,
    CanvasHostMeta, CanvasHostNode, CanvasLocalHub, CanvasLocalPortHandle, CanvasSide, CanvasWire,
    CanvasWireKind, ConnectionCanvasLayout, host_card_height, runtime_canvas_visible,
};

pub use layout::{
    ConnectionTopologyLayout, TOPOLOGY_CANVAS_MIN_HEIGHT, TOPOLOGY_CANVAS_MIN_WIDTH,
    TOPOLOGY_DEPTH_GAP, TOPOLOGY_LEAF_GAP, TOPOLOGY_NODE_HEIGHT, TOPOLOGY_NODE_WIDTH,
    TOPOLOGY_PADDING_X, TOPOLOGY_ROOT_Y, TopologyLayoutEdge, TopologyLayoutNode,
};
pub use model::{
    ConnectionTopologyConsumerSummary, ConnectionTopologyEdge, ConnectionTopologyNode,
    ConnectionTopologySnapshot, ConnectionTopologyStatus, NodeId,
};
pub use status::{TopologyViewStatus, matrix_view_status, matrix_visible};
