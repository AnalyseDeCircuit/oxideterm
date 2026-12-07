// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;

use oxideterm_topology::ConnectionCanvasLayout;

use crate::{Instant, TOPOLOGY_ZOOM_INITIAL, TopologyTransform};

pub const CANVAS_ZOOM_MIN: f32 = 0.45;
pub const CANVAS_ZOOM_MAX: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RuntimeCanvasFilter {
    #[default]
    All,
    ActiveForwards,
    Attention,
}

#[derive(Clone, Debug)]
pub struct CanvasNodeDragState {
    pub target_id: String,
    pub last_x: f32,
    pub last_y: f32,
    pub moved: bool,
}

pub struct RuntimeCanvasState {
    pub node_offsets: HashMap<String, (f32, f32)>,
    pub node_drag: Option<CanvasNodeDragState>,
    pub viewport_origin: (f32, f32),
    pub viewport_size: Option<(f32, f32)>,
    pub last_bounds: Option<(f32, f32, f32, f32)>,
    pub fit_pending: bool,
    pub selected_node_id: Option<String>,
    pub hovered_node_id: Option<String>,
    pub hovered_forward_id: Option<String>,
    pub filter: RuntimeCanvasFilter,
    pub attention_open: bool,
    pub overview_open: bool,
    pub search_open: bool,
    pub search_query: String,
    pub pulse_epoch: Instant,
}

impl Default for RuntimeCanvasState {
    fn default() -> Self {
        Self {
            node_offsets: HashMap::new(),
            node_drag: None,
            viewport_origin: (0.0, 0.0),
            viewport_size: None,
            last_bounds: None,
            fit_pending: true,
            selected_node_id: None,
            hovered_node_id: None,
            hovered_forward_id: None,
            filter: RuntimeCanvasFilter::All,
            attention_open: false,
            overview_open: false,
            search_open: false,
            search_query: String::new(),
            pulse_epoch: Instant::now(),
        }
    }
}

pub fn compute_fit_transform(
    layout: &ConnectionCanvasLayout,
    viewport_w: f32,
    viewport_h: f32,
) -> TopologyTransform {
    let w = viewport_w.max(320.0);
    let h = viewport_h.max(240.0);
    // Reserve space for floating top KPI/toolbar capsules and bottom zoom capsule.
    let usable_w = (w - 80.0).max(200.0);
    let usable_h = (h - 140.0).max(160.0);
    let bounds_w = layout.bounds_width().max(160.0);
    let bounds_h = layout.bounds_height().max(120.0);
    let fit_k = (usable_w / bounds_w)
        .min(usable_h / bounds_h)
        .clamp(CANVAS_ZOOM_MIN, 1.05);
    let k = if layout.hosts.is_empty() {
        TOPOLOGY_ZOOM_INITIAL
    } else {
        fit_k
    };
    let center_x = (layout.min_x + layout.max_x) * 0.5;
    let center_y = (layout.min_y + layout.max_y) * 0.5;
    TopologyTransform {
        x: w * 0.5 - center_x * k,
        y: h * 0.5 - center_y * k + 8.0,
        k,
    }
}

pub fn clamp_zoom(k: f32) -> f32 {
    k.clamp(CANVAS_ZOOM_MIN, CANVAS_ZOOM_MAX)
}

/// Prevents panning or zooming the graph completely outside the visible canvas,
/// keeping at least a handle-sized margin of the topology within reach.
pub fn clamp_transform_to_bounds(
    mut transform: TopologyTransform,
    viewport_size: Option<(f32, f32)>,
    bounds: Option<(f32, f32, f32, f32)>,
) -> TopologyTransform {
    let (Some((vp_w, vp_h)), Some((min_x, min_y, max_x, max_y))) = (viewport_size, bounds) else {
        return transform;
    };
    if vp_w <= 40.0 || vp_h <= 40.0 {
        return transform;
    }
    let k = transform.k;
    let world_w = (max_x - min_x).max(1.0) * k;
    let world_h = (max_y - min_y).max(1.0) * k;
    let keep_x = (world_w * 0.35).clamp(56.0, 140.0);
    let keep_y = (world_h * 0.35).clamp(48.0, 120.0);

    let min_tx = keep_x - max_x * k;
    let max_tx = vp_w - keep_x - min_x * k;
    transform.x = if min_tx <= max_tx {
        transform.x.clamp(min_tx, max_tx)
    } else {
        (min_tx + max_tx) * 0.5
    };

    let min_ty = keep_y - max_y * k;
    let max_ty = vp_h - keep_y - min_y * k;
    transform.y = if min_ty <= max_ty {
        transform.y.clamp(min_ty, max_ty)
    } else {
        (min_ty + max_ty) * 0.5
    };

    transform
}
