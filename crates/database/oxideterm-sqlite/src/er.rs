// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteDatabase, SqliteTableStructure, xml};
use anyhow::Result;
use std::{collections::HashMap, fmt::Write, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErColumnNode {
    pub name: String,
    pub data_type: String,
    pub primary_key: bool,
    pub foreign_key: bool,
    pub not_null: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ErTableNode {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub columns: Vec<ErColumnNode>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErEdge {
    pub from_table: String,
    pub from_column: String,
    pub to_table: String,
    pub to_column: String,
    pub on_delete: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ErGraph {
    pub nodes: Vec<ErTableNode>,
    pub edges: Vec<ErEdge>,
}

// REFERENCES parent without a column list follows the parent's PK order.
pub(crate) fn relationships(tables: &[Arc<SqliteTableStructure>]) -> Vec<ErEdge> {
    let parents: HashMap<_, _> = tables
        .iter()
        .map(|t| (t.name.to_ascii_lowercase(), t))
        .collect();
    let mut edges = Vec::new();
    for table in tables {
        for group in table.foreign_keys.chunk_by(|a, b| a.id == b.id) {
            for (i, fk) in group.iter().enumerate() {
                let parent = parents.get(&fk.to_table.to_ascii_lowercase());
                let target = if fk.to_column.is_empty() {
                    parent.and_then(|p| p.key_columns.get(i))
                } else {
                    parent
                        .and_then(|p| {
                            p.columns
                                .iter()
                                .find(|c| c.name.eq_ignore_ascii_case(&fk.to_column))
                        })
                        .map(|c| &c.name)
                };
                edges.push(ErEdge {
                    from_table: table.name.clone(),
                    from_column: fk.from_column.clone(),
                    to_table: parent.map_or(&fk.to_table, |p| &p.name).clone(),
                    to_column: target.unwrap_or(&fk.to_column).clone(),
                    on_delete: fk.on_delete.clone(),
                });
            }
        }
    }
    edges
}

const WIDTH: f32 = 230.;
const HEADER: f32 = 36.;
const ROW: f32 = 22.;
const ORIGIN_X: f32 = 40.;
const ORIGIN_Y: f32 = 40.;
const LAYER_GAP_X: f32 = 128.;
const ISOLATED_GAP_X: f32 = 64.;
const CARD_GAP_Y: f32 = 32.;
const COMPONENT_GAP_Y: f32 = 64.;

/// Computes a deterministic Sugiyama-style left-to-right layered layout for an
/// ER diagram: connected components are layered parent-left to child-right with
/// barycenter crossing minimization and vertical compaction, while isolated
/// tables are grouped cleanly in rows underneath.
pub fn auto_layout_er_graph(graph: &mut ErGraph) {
    let n = graph.nodes.len();
    if n == 0 {
        return;
    }

    for node in &mut graph.nodes {
        node.width = WIDTH;
        node.height = HEADER + ROW * node.columns.len().max(1) as f32;
    }

    let by_name: HashMap<String, usize> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.name.to_ascii_lowercase(), i))
        .collect();

    // Parent -> Child directed edges for left-to-right flow (self-loops skipped for layering).
    let mut directed: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut undirected: Vec<Vec<usize>> = vec![Vec::new(); n];
    for edge in &graph.edges {
        let (Some(&child), Some(&parent)) = (
            by_name.get(&edge.from_table.to_ascii_lowercase()),
            by_name.get(&edge.to_table.to_ascii_lowercase()),
        ) else {
            continue;
        };
        if parent == child {
            continue;
        }
        if !directed[parent].contains(&child) {
            directed[parent].push(child);
        }
        if !undirected[parent].contains(&child) {
            undirected[parent].push(child);
        }
        if !undirected[child].contains(&parent) {
            undirected[child].push(parent);
        }
    }

    // Partition into connected components (size >= 2) and isolated tables (size == 1).
    let mut visited = vec![false; n];
    let mut components: Vec<Vec<usize>> = Vec::new();
    let mut isolated: Vec<usize> = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut stack = vec![start];
        visited[start] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for &v in &undirected[u] {
                if !visited[v] {
                    visited[v] = true;
                    stack.push(v);
                }
            }
        }
        comp.sort_by(|&a, &b| graph.nodes[a].name.cmp(&graph.nodes[b].name));
        if comp.len() == 1 {
            isolated.push(comp[0]);
        } else {
            components.push(comp);
        }
    }
    components.sort_by(|a, b| {
        b.len()
            .cmp(&a.len())
            .then_with(|| graph.nodes[a[0]].name.cmp(&graph.nodes[b[0]].name))
    });
    isolated.sort_by(|&a, &b| graph.nodes[a].name.cmp(&graph.nodes[b].name));

    let mut cursor_y = ORIGIN_Y;
    let mut max_connected_width = 0_f32;

    for comp in &components {
        let m = comp.len();
        let mut local_of = HashMap::with_capacity(m);
        for (li, &gi) in comp.iter().enumerate() {
            local_of.insert(gi, li);
        }

        // Build component-local directed adjacency and compute initial degrees.
        let mut raw_out: Vec<Vec<usize>> = vec![Vec::new(); m];
        let mut in_deg = vec![0usize; m];
        for (lu, &gu) in comp.iter().enumerate() {
            for &gv in &directed[gu] {
                if let Some(&lv) = local_of.get(&gv) {
                    raw_out[lu].push(lv);
                    in_deg[lv] += 1;
                }
            }
        }

        // Step 1: Break cycles via DFS starting from roots (lowest in-degree first).
        let mut dfs_order: Vec<usize> = (0..m).collect();
        dfs_order.sort_by(|&a, &b| {
            in_deg[a]
                .cmp(&in_deg[b])
                .then_with(|| raw_out[b].len().cmp(&raw_out[a].len()))
                .then_with(|| graph.nodes[comp[a]].name.cmp(&graph.nodes[comp[b]].name))
        });

        let mut state = vec![0u8; m]; // 0 = unvisited, 1 = visiting, 2 = done
        let mut dag_out: Vec<Vec<usize>> = vec![Vec::new(); m];
        let mut dag_in: Vec<Vec<usize>> = vec![Vec::new(); m];

        fn break_cycles(
            u: usize,
            raw_out: &[Vec<usize>],
            state: &mut [u8],
            dag_out: &mut [Vec<usize>],
            dag_in: &mut [Vec<usize>],
        ) {
            state[u] = 1;
            for &v in &raw_out[u] {
                if state[v] == 1 {
                    // Flip back-edge for acyclic layering without mutating actual FK edges.
                    if !dag_out[v].contains(&u) {
                        dag_out[v].push(u);
                        dag_in[u].push(v);
                    }
                } else {
                    if !dag_out[u].contains(&v) {
                        dag_out[u].push(v);
                        dag_in[v].push(u);
                    }
                    if state[v] == 0 {
                        break_cycles(v, raw_out, state, dag_out, dag_in);
                    }
                }
            }
            state[u] = 2;
        }

        for start in dfs_order {
            if state[start] == 0 {
                break_cycles(start, &raw_out, &mut state, &mut dag_out, &mut dag_in);
            }
        }

        // Step 2: Longest-path layering via Kahn topological sort.
        let mut rem_in: Vec<usize> = dag_in.iter().map(Vec::len).collect();
        let mut queue: Vec<usize> = (0..m).filter(|&i| rem_in[i] == 0).collect();
        let mut layer = vec![0usize; m];
        let mut head = 0;
        while head < queue.len() {
            let u = queue[head];
            head += 1;
            for &v in &dag_out[u] {
                layer[v] = layer[v].max(layer[u] + 1);
                rem_in[v] = rem_in[v].saturating_sub(1);
                if rem_in[v] == 0 {
                    queue.push(v);
                }
            }
        }

        // Pull pure-source tables adjacent to their nearest child so lookup tables
        // aren't stranded several columns away from the tables referencing them.
        for u in 0..m {
            if dag_in[u].is_empty() && !dag_out[u].is_empty() {
                let min_child = dag_out[u].iter().map(|&v| layer[v]).min().unwrap_or(1);
                layer[u] = min_child.saturating_sub(1);
            }
        }
        let min_layer = layer.iter().copied().min().unwrap_or(0);
        for l in &mut layer {
            *l -= min_layer;
        }
        let num_layers = layer.iter().copied().max().unwrap_or(0) + 1;

        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
        for (lu, &l) in layer.iter().enumerate() {
            layers[l].push(lu);
        }
        for col in &mut layers {
            col.sort_by(|&a, &b| graph.nodes[comp[a]].name.cmp(&graph.nodes[comp[b]].name));
        }

        // Step 3: Barycenter crossing minimization (6 forward/backward sweeps).
        let mut pos_in_layer = vec![0_f32; m];
        let update_pos = |layers: &[Vec<usize>], pos: &mut [f32]| {
            for col in layers {
                for (idx, &u) in col.iter().enumerate() {
                    pos[u] = idx as f32;
                }
            }
        };
        update_pos(&layers, &mut pos_in_layer);

        for _ in 0..6 {
            for l in 1..num_layers {
                let keys: Vec<(usize, f32)> = layers[l]
                    .iter()
                    .map(|&u| {
                        let mut sum = 0_f32;
                        let mut cnt = 0usize;
                        for &p in &dag_in[u] {
                            if layer[p] + 1 == l {
                                sum += pos_in_layer[p];
                                cnt += 1;
                            }
                        }
                        let weight = if cnt > 0 {
                            sum / cnt as f32
                        } else {
                            pos_in_layer[u]
                        };
                        (u, weight)
                    })
                    .collect();
                let weight_of: HashMap<usize, f32> = keys.into_iter().collect();
                layers[l].sort_by(|&a, &b| {
                    weight_of[&a]
                        .total_cmp(&weight_of[&b])
                        .then_with(|| graph.nodes[comp[a]].name.cmp(&graph.nodes[comp[b]].name))
                });
                update_pos(&layers, &mut pos_in_layer);
            }
            for l in (0..num_layers.saturating_sub(1)).rev() {
                let keys: Vec<(usize, f32)> = layers[l]
                    .iter()
                    .map(|&u| {
                        let mut sum = 0_f32;
                        let mut cnt = 0usize;
                        for &c in &dag_out[u] {
                            if layer[c] == l + 1 {
                                sum += pos_in_layer[c];
                                cnt += 1;
                            }
                        }
                        let weight = if cnt > 0 {
                            sum / cnt as f32
                        } else {
                            pos_in_layer[u]
                        };
                        (u, weight)
                    })
                    .collect();
                let weight_of: HashMap<usize, f32> = keys.into_iter().collect();
                layers[l].sort_by(|&a, &b| {
                    weight_of[&a]
                        .total_cmp(&weight_of[&b])
                        .then_with(|| graph.nodes[comp[a]].name.cmp(&graph.nodes[comp[b]].name))
                });
                update_pos(&layers, &mut pos_in_layer);
            }
        }

        // Step 4: Compact vertical stacking, column centering, and neighbor-center alignment.
        let mut y_local = vec![0_f32; m];
        let mut col_heights = vec![0_f32; num_layers];
        for (l, col) in layers.iter().enumerate() {
            let mut y = 0_f32;
            for &u in col {
                y_local[u] = y;
                y += graph.nodes[comp[u]].height + CARD_GAP_Y;
            }
            col_heights[l] = (y - CARD_GAP_Y).max(0.0);
        }
        let max_col_h = col_heights.iter().copied().fold(0_f32, f32::max);
        for (l, col) in layers.iter().enumerate() {
            let shift = (max_col_h - col_heights[l]) * 0.5;
            for &u in col {
                y_local[u] += shift;
            }
        }

        // Two gentle neighbor-center passes keeping strict non-overlap within each column.
        for pass in 0..2 {
            let iter_layers: Vec<usize> = if pass == 0 {
                (1..num_layers).collect()
            } else {
                (0..num_layers.saturating_sub(1)).rev().collect()
            };
            for l in iter_layers {
                let col = &layers[l];
                let mut desired: Vec<f32> = Vec::with_capacity(col.len());
                for &u in col {
                    let neighbors = if pass == 0 { &dag_in[u] } else { &dag_out[u] };
                    let mut sum = 0_f32;
                    let mut cnt = 0usize;
                    for &nb in neighbors {
                        sum += y_local[nb] + graph.nodes[comp[nb]].height * 0.5;
                        cnt += 1;
                    }
                    let target = if cnt > 0 {
                        sum / cnt as f32 - graph.nodes[comp[u]].height * 0.5
                    } else {
                        y_local[u]
                    };
                    desired.push(target);
                }
                for i in 1..col.len() {
                    let min_y = desired[i - 1] + graph.nodes[comp[col[i - 1]]].height + CARD_GAP_Y;
                    if desired[i] < min_y {
                        desired[i] = min_y;
                    }
                }
                for (i, &u) in col.iter().enumerate() {
                    y_local[u] = desired[i];
                }
            }
        }

        let comp_min_y = y_local.iter().copied().fold(f32::INFINITY, f32::min);
        let mut comp_max_y = 0_f32;
        for (l, col) in layers.iter().enumerate() {
            let x = ORIGIN_X + l as f32 * (WIDTH + LAYER_GAP_X);
            for &u in col {
                let y = cursor_y + (y_local[u] - comp_min_y);
                let node = &mut graph.nodes[comp[u]];
                node.x = x;
                node.y = y;
                comp_max_y = comp_max_y.max(y + node.height);
            }
        }
        let comp_width =
            num_layers as f32 * WIDTH + num_layers.saturating_sub(1) as f32 * LAYER_GAP_X;
        max_connected_width = max_connected_width.max(comp_width);
        cursor_y = comp_max_y + COMPONENT_GAP_Y;
    }

    // Place isolated tables cleanly in compact rows underneath connected components.
    if !isolated.is_empty() {
        let across = if max_connected_width > 0.0 {
            (((max_connected_width + ISOLATED_GAP_X) / (WIDTH + ISOLATED_GAP_X)).floor() as usize)
                .max(3)
        } else {
            (isolated.len() as f32).sqrt().ceil().max(1.0) as usize
        };
        let mut y = cursor_y;
        for row in isolated.chunks(across.max(1)) {
            let mut tallest = 0_f32;
            for (i, &gi) in row.iter().enumerate() {
                let node = &mut graph.nodes[gi];
                node.x = ORIGIN_X + i as f32 * (WIDTH + ISOLATED_GAP_X);
                node.y = y;
                tallest = tallest.max(node.height);
            }
            y += tallest + CARD_GAP_Y;
        }
    }
}

impl SqliteDatabase {
    pub fn build_er_graph(&self) -> Result<ErGraph> {
        let tables = self
            .load_catalog()?
            .tables
            .into_iter()
            .map(|e| self.table_structure(&e.name))
            .collect::<Result<Vec<_>>>()?;
        let mut graph = ErGraph {
            edges: relationships(&tables),
            nodes: tables
                .iter()
                .map(|table| ErTableNode {
                    name: table.name.clone(),
                    x: 0.0,
                    y: 0.0,
                    width: WIDTH,
                    height: HEADER + ROW * table.columns.len().max(1) as f32,
                    columns: table
                        .columns
                        .iter()
                        .map(|c| ErColumnNode {
                            name: c.name.clone(),
                            data_type: c.data_type.clone(),
                            primary_key: c.primary_key > 0,
                            foreign_key: c.foreign_key.is_some(),
                            not_null: c.not_null,
                        })
                        .collect(),
                })
                .collect(),
        };
        auto_layout_er_graph(&mut graph);
        Ok(graph)
    }
}

fn anchor(node: &ErTableNode, column: &str) -> f32 {
    node.y
        + node
            .columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(column))
            .map_or(HEADER / 2., |i| HEADER + (i as f32 + 0.5) * ROW)
}

pub fn export_er_svg(graph: &ErGraph) -> String {
    let (mut left, mut top, mut right, mut bottom) = (0_f32, 0_f32, 0_f32, 0_f32);
    let mut nodes = HashMap::new();
    for n in &graph.nodes {
        nodes.insert(&n.name, n);
        left = left.min(n.x - 40.);
        top = top.min(n.y - 40.);
        right = right.max(n.x + n.width);
        bottom = bottom.max(n.y + n.height);
    }
    let (w, h) = (right - left + 68., bottom - top + 40.);
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{left} {top} {w} {h}" width="{w}" height="{h}" font-family="system-ui,sans-serif" font-size="12">
<defs><marker id="arrow" orient="auto" markerWidth="7" markerHeight="8" refX="7" refY="4"><path d="M0 0L7 4L0 8Z" fill="#4977aa"/></marker></defs>
<rect x="{left}" y="{top}" width="{w}" height="{h}" fill="#f1f5f9"/>"##
    );
    for (edge_idx, edge) in graph.edges.iter().enumerate() {
        let (Some(a), Some(b)) = (nodes.get(&edge.from_table), nodes.get(&edge.to_table)) else {
            continue;
        };
        let (y, v) = (anchor(a, &edge.from_column), anchor(b, &edge.to_column));
        let stagger = ((edge_idx % 5) as f32 - 2.0) * 8.0;
        let same_table = edge.from_table.eq_ignore_ascii_case(&edge.to_table);
        let (x, u, dx, du) = if same_table {
            let loop_dx = 52.0 + (edge_idx % 3) as f32 * 10.0;
            (a.x + a.width, b.x + b.width, loop_dx, loop_dx)
        } else if a.x + a.width <= b.x {
            let span = ((b.x - (a.x + a.width)) * 0.44).clamp(36.0, 96.0);
            (a.x + a.width, b.x, span + stagger, -(span - stagger))
        } else if b.x + b.width <= a.x {
            let span = ((a.x - (b.x + b.width)) * 0.44).clamp(36.0, 96.0);
            (a.x, b.x + b.width, -(span + stagger), span - stagger)
        } else {
            let bow = 56.0 + (edge_idx % 4) as f32 * 10.0;
            (a.x + a.width, b.x + b.width, bow, bow)
        };
        let bend = if same_table && (y - v).abs() < 4.0 {
            28.
        } else if y == v && x == u {
            36.
        } else {
            0.
        };
        let _ = writeln!(
            out,
            r##"<path d="M{x} {y} C{} {}, {} {}, {u} {v}" stroke="#4977aa" stroke-width="1.7" fill="none" marker-end="url(#arrow)"><title>{}.{} → {}.{} · ON DELETE {}</title></path>"##,
            x + dx,
            y - bend,
            u + du,
            v + bend,
            xml(&edge.from_table),
            xml(&edge.from_column),
            xml(&edge.to_table),
            xml(&edge.to_column),
            xml(&edge.on_delete)
        );
    }
    for (i, n) in graph.nodes.iter().enumerate() {
        let (w, h) = (n.width, n.height);
        let _ = writeln!(
            out,
            r##"<g transform="translate({} {})"><clipPath id="card{i}"><rect width="{w}" height="{h}" rx="9"/></clipPath><g clip-path="url(#card{i})">
<rect width="{w}" height="{h}" fill="white"/><rect width="{w}" height="{HEADER}" fill="#183453"/>
<text x="12" y="23" font-size="14" font-weight="600" fill="white">{}</text>"##,
            n.x,
            n.y,
            xml(&n.name)
        );
        for (j, c) in n.columns.iter().enumerate() {
            let y = HEADER + j as f32 * ROW;
            let _ = write!(
                out,
                r##"<g transform="translate(0 {y})"><path d="M0 0H{w}" stroke="#e2e8f0"/>"##
            );
            for (visible, x, label, color) in [
                (c.primary_key, 6, "PK", "#965509"),
                (c.foreign_key, 30, "FK", "#166a76"),
            ] {
                if visible {
                    let _ = write!(
                        out,
                        r#"<rect x="{x}" y="3" width="22" height="16" rx="4" fill="{color}"/><text x="{}" y="15" font-size="10" fill="white">{label}</text>"#,
                        x + 5
                    );
                }
            }
            let _ = writeln!(
                out,
                r##"<svg x="56" width="{}" height="{ROW}"><text y="15" fill="#172b44" font-weight="{}">{}</text></svg><svg x="{}" width="76" height="{ROW}"><text x="74" y="15" text-anchor="end" font-size="10" fill="#53657e">{}</text></svg></g>"##,
                (w - 144.).max(0.),
                if c.not_null { 600 } else { 400 },
                xml(&c.name),
                w - 84.,
                xml(&c.data_type)
            );
        }
        let _ = writeln!(
            out,
            r##"</g><rect width="{w}" height="{h}" rx="9" fill="none" stroke="#c4d2e1"/></g>"##
        );
    }
    out + "</svg>"
}
