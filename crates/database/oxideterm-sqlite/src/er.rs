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
            nodes: Vec::with_capacity(tables.len()),
        };
        let across = (tables.len() as f32).sqrt().ceil() as usize;
        let mut y = 40.;
        for row in tables.chunks(across.max(1)) {
            let mut tallest = 0_f32;
            for (i, table) in row.iter().enumerate() {
                let height = HEADER + ROW * table.columns.len() as f32;
                tallest = tallest.max(height);
                graph.nodes.push(ErTableNode {
                    name: table.name.clone(),
                    x: 40. + i as f32 * (WIDTH + 96.),
                    y,
                    width: WIDTH,
                    height,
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
                });
            }
            y += tallest + 56.;
        }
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
    for edge in &graph.edges {
        let (Some(a), Some(b)) = (nodes.get(&edge.from_table), nodes.get(&edge.to_table)) else {
            continue;
        };
        let (y, v) = (anchor(a, &edge.from_column), anchor(b, &edge.to_column));
        let (x, u, dx, du) = if a.x + a.width <= b.x {
            (a.x + a.width, b.x, 48., -48.)
        } else if b.x + b.width <= a.x {
            (a.x, b.x + b.width, -48., 48.)
        } else {
            (a.x + a.width, b.x + b.width, 62., 62.)
        };
        let bend = if y == v && x == u { 36. } else { 0. };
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
