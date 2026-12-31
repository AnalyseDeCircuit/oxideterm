// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::jobs::failure;
use super::*;
use oxideterm_sqlite::{
    self as sql, ChartAggregation, ChartConfig, ChartSeriesData, SqliteResultSet,
};

impl SqliteWorkbenchEntity {
    fn idle(&mut self, id: TabId) -> Option<&mut SqliteTabSession> {
        self.sessions.get_mut(&id).filter(|s| s.busy.is_none())
    }

    pub fn toggle_tools_menu(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            let open = !s.tools_menu_open;
            s.close_popovers();
            s.tools_menu_open = open;
            cx.notify();
        }
    }

    fn open_tool_tab(
        &mut self,
        id: TabId,
        title: String,
        kind: InnerTabKind,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = self.idle(id) else { return false };
        let existing = s
            .tabs
            .iter()
            .find(|t| std::mem::discriminant(&t.kind) == std::mem::discriminant(&kind))
            .map(|t| t.id);
        let inner = existing.unwrap_or_else(|| {
            let inner = s.next_inner_tab_id;
            s.next_inner_tab_id += 1;
            s.tabs.push(InnerTab {
                id: inner,
                title,
                kind,
            });
            inner
        });
        self.select_inner_tab(id, inner, cx);
        existing.is_none()
    }

    pub fn open_er_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self
            .session(id)
            .and_then(SqliteTabSession::capabilities)
            .is_some_and(|c| !c.er_diagram)
        {
            return;
        }
        let er = ErTabState {
            graph: None,
            viewport: Default::default(),
            viewport_origin: Default::default(),
            manual_camera: None,
            selected_table: None,
            loading: false,
            error: None,
        };
        if self.open_tool_tab(
            id,
            self.env.i18n.t("sqlite.er.title"),
            InnerTabKind::ErDiagram(er),
            cx,
        ) {
            self.refresh_er_tab(id, cx);
        }
    }

    fn er_mut(&mut self, id: TabId) -> Option<&mut ErTabState> {
        match &mut self.sessions.get_mut(&id)?.active_tab_mut()?.kind {
            InnerTabKind::ErDiagram(er) => Some(er),
            _ => None,
        }
    }

    pub fn refresh_er_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(tab) = self.idle(id).and_then(SqliteTabSession::active_tab_mut) else {
            return;
        };
        let InnerTabKind::ErDiagram(er) = &mut tab.kind else {
            return;
        };
        let inner = tab.id;
        er.loading = true;
        er.error = None;
        let done =
            move |this: &mut Self, id, result: Result<ErScene, String>, _: &mut Context<Self>| {
                let Some(InnerTab {
                    kind: InnerTabKind::ErDiagram(er),
                    ..
                }) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner))
                else {
                    return;
                };
                er.loading = false;
                match result {
                    Ok(graph) => {
                        er.selected_table = er
                            .selected_table
                            .take()
                            .filter(|name| graph.by_name.contains_key(name));
                        er.graph = Some(graph);
                    }
                    Err(e) => er.error = Some(e),
                }
            };
        let s = &self.sessions[&id];
        if let Some(b) = s.backend() {
            let driver = b.driver.clone();
            let paths = s
                .schema
                .tables
                .iter()
                .filter_map(|t| b.paths.get(&t.name).cloned())
                .collect();
            self.submit_backend(id, backend::er_graph(driver, paths), done, cx);
        } else {
            self.submit_result(id, |db| db.build_er_graph().map(ErScene::new), done, cx);
        }
    }

    pub fn move_er_node(&mut self, id: TabId, table: &str, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(er) = self.er_mut(id) else { return };
        let camera = er.camera();
        if let Some(graph) = er.graph.as_mut()
            && let Some(&i) = graph.by_name.get(table)
        {
            er.manual_camera = Some(camera);
            graph.move_card(i, (x, y));
            cx.notify();
        }
    }

    pub fn select_er_node(&mut self, id: TabId, table: Option<String>, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            er.selected_table = table;
            cx.notify();
        }
    }

    pub fn pan_er_canvas(&mut self, id: TabId, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            let mut camera = er.camera();
            camera.pan.0 += dx;
            camera.pan.1 += dy;
            er.manual_camera = Some(camera);
            cx.notify();
        }
    }

    pub fn zoom_er_canvas(&mut self, id: TabId, factor: f32, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            let mut camera = er.camera();
            let zoom = (camera.zoom * factor).clamp(ErTabState::MIN_ZOOM, 4.);
            let ratio = zoom / camera.zoom;
            let (w, h) = er.viewport.get();
            camera.pan.0 = w * 0.5 - (w * 0.5 - camera.pan.0) * ratio;
            camera.pan.1 = h * 0.5 - (h * 0.5 - camera.pan.1) * ratio;
            camera.zoom = zoom;
            er.manual_camera = Some(camera);
            cx.notify();
        }
    }

    pub fn zoom_er_canvas_at(
        &mut self,
        id: TabId,
        window_position: gpui::Point<gpui::Pixels>,
        factor: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(er) = self.er_mut(id) else {
            return false;
        };
        let old = er.camera();
        let next_zoom = (old.zoom * factor).clamp(ErTabState::MIN_ZOOM, 4.0);
        if (next_zoom - old.zoom).abs() < f32::EPSILON {
            return false;
        }
        let (origin_x, origin_y) = er.viewport_origin.get();
        let cursor_x = f32::from(window_position.x) - origin_x;
        let cursor_y = f32::from(window_position.y) - origin_y;
        let graph_x = (cursor_x - old.pan.0) / old.zoom;
        let graph_y = (cursor_y - old.pan.1) / old.zoom;
        let mut next = ErCamera {
            pan: (
                cursor_x - graph_x * next_zoom,
                cursor_y - graph_y * next_zoom,
            ),
            zoom: next_zoom,
        };

        // Match topology canvas: when zooming out and the entire diagram fits inside
        // the viewport, gently pull toward center so nodes never drift into a corner.
        let (vp_w, vp_h) = er.viewport.get();
        if factor < 1.0
            && vp_w > 1.0
            && vp_h > 1.0
            && let Some((min_x, min_y, max_x, max_y)) = er.graph.as_ref().and_then(|g| g.bounds)
            && (max_x - min_x) * next_zoom <= vp_w * 0.92
            && (max_y - min_y) * next_zoom <= vp_h * 0.92
        {
            let target_x = vp_w * 0.5 - ((min_x + max_x) * 0.5) * next_zoom;
            let target_y = vp_h * 0.5 - ((min_y + max_y) * 0.5) * next_zoom;
            next.pan.0 += (target_x - next.pan.0) * 0.28;
            next.pan.1 += (target_y - next.pan.1) * 0.28;
        }

        er.manual_camera = Some(next);
        cx.notify();
        true
    }

    pub fn handle_er_scroll(
        &mut self,
        id: TabId,
        event: &gpui::ScrollEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let should_zoom = event.modifiers.platform
            || event.modifiers.control
            || event.modifiers.alt
            || matches!(
                event.delta,
                gpui::ScrollDelta::Lines(_) | gpui::ScrollDelta::Pages(_)
            );

        if should_zoom {
            let delta = event.delta.pixel_delta(gpui::px(24.0));
            let vertical = f32::from(delta.y);
            if vertical == 0.0 {
                return false;
            }
            let factor = (1.0 + vertical * 0.004).clamp(0.82, 1.22);
            return self.zoom_er_canvas_at(id, event.position, factor, cx);
        }

        // Trackpad two-finger scroll pans smoothly in 2D like the topology canvas.
        let delta = event.delta.pixel_delta(gpui::px(16.0));
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        self.pan_er_canvas(id, dx, dy, cx);
        true
    }

    pub fn handle_er_pinch(
        &mut self,
        id: TabId,
        event: &gpui::PinchEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.delta == 0.0 {
            return false;
        }
        let factor = (1.0 + event.delta).clamp(0.75, 1.35);
        self.zoom_er_canvas_at(id, event.position, factor, cx)
    }

    pub fn center_er_on_world(
        &mut self,
        id: TabId,
        world_x: f32,
        world_y: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(er) = self.er_mut(id) {
            let (vp_w, vp_h) = er.viewport.get();
            if vp_w <= 1.0 || vp_h <= 1.0 {
                return;
            }
            let mut camera = er.camera();
            camera.pan.0 = vp_w * 0.5 - world_x * camera.zoom;
            camera.pan.1 = vp_h * 0.5 - world_y * camera.zoom;
            er.manual_camera = Some(camera);
            cx.notify();
        }
    }

    pub fn reset_er_view(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            if let Some(scene) = &mut er.graph {
                scene.measure_bounds();
            }
            er.manual_camera = None;
            cx.notify();
        }
    }

    pub fn auto_layout_er(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id)
            && let Some(scene) = &er.graph
        {
            let mut graph = (*scene.graph).clone();
            sql::auto_layout_er_graph(&mut graph);
            er.graph = Some(ErScene::new(graph));
            er.manual_camera = None;
            cx.notify();
        }
    }

    pub fn export_er_svg(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(graph) = self.er_mut(id).and_then(|er| er.graph.as_ref()) {
            let mut output = (*graph.graph).clone();
            for (node, &(x, y)) in output.nodes.iter_mut().zip(graph.positions.iter()) {
                node.x = x;
                node.y = y;
            }
            cx.emit(SqliteHostRequest::SaveTextFile {
                tab_id: id,
                suggested_name: "schema.svg".into(),
                content: sql::export_er_svg(&output),
            });
        }
    }
}

// Keep the complete statement result in results. The inspector and snapshot export
// must see exactly the same rows as the grid, even after an environment change.
pub(super) fn recompute_query_chart(
    q: &mut QueryTabState,
    id: TabId,
    inner: u64,
    cx: &mut Context<SqliteWorkbenchEntity>,
) {
    q.chart_task = None;
    q.chart_data = None;
    q.chart_error = None;
    let Some(full) = q.results.get(q.result_index).cloned() else {
        return;
    };
    if q.chart_config.as_ref().is_some_and(|cfg| {
        !full.columns.contains(&cfg.dimension_col)
            || (cfg.aggregation != ChartAggregation::Count
                && !full.columns.contains(&cfg.measure_col))
    }) {
        q.chart_config = None;
    }
    let config = q.chart_config.clone();
    let backend = !q.backend_pages.is_empty();
    let filter = q.chart_filter.clone();
    let reuse = if filter == q.applied_chart_filter {
        q.result.clone()
    } else {
        None
    };
    let ticket = Arc::new(());
    let current = Arc::downgrade(&ticket);
    let worker = current.clone();
    let task = cx.spawn(async move |owner, cx| {
        let job = cx
            .background_executor()
            .spawn(async move {
                let cancelled = || worker.strong_count() == 0;
                if cancelled() {
                    return None;
                }
                let config = config.or_else(|| sql::infer_chart_config_until(&full, cancelled))?;
                let mut filtered_rows = None;
                let page = if let Some(page) = reuse {
                    page
                } else if let Some((column, value)) = &filter
                    && let Some(index) = full.columns.iter().position(|name| name == column)
                {
                    let mut page = SqliteResultSet {
                        rerun_sql: full.rerun_sql.clone(),
                        columns: full.columns.clone(),
                        column_types: full.column_types.clone(),
                        rows: Vec::new(),
                        identities: Vec::new(),
                        total_rows: full.total_rows,
                        duration_ms: full.duration_ms,
                        truncated: full.truncated,
                    };
                    let mut indices = Vec::new();
                    for (i, row) in full.rows.iter().enumerate() {
                        if cancelled() {
                            return None;
                        }
                        let matches = row.get(index).is_some_and(|cell| match cell {
                            SqliteValue::Text(text) => text == value,
                            other => other.display_raw() == *value,
                        });
                        if matches {
                            if backend {
                                indices.push(i);
                            }
                            page.rows.push(row.clone());
                            page.identities
                                .push(full.identities.get(i).cloned().flatten());
                        }
                    }
                    if backend {
                        filtered_rows = Some(Arc::new(indices));
                    }
                    Arc::new(page)
                } else {
                    full
                };
                let result = sql::compute_chart_data_until(&page, &config, None, cancelled);
                Some((config, page, result, filtered_rows))
            })
            .await;
        let _ = owner.update(cx, |this, cx| {
            let Some(s) = this.sessions.get_mut(&id) else {
                return;
            };
            let Some(InnerTab {
                kind: InnerTabKind::Query(q),
                ..
            }) = s.tabs.iter_mut().find(|t| t.id == inner)
            else {
                return;
            };
            if !q
                .chart_task
                .as_ref()
                .is_some_and(|(ticket, _)| current.ptr_eq(&Arc::downgrade(ticket)))
            {
                return;
            }
            q.chart_task = None;
            let Some((config, page, result, filtered_rows)) = job else {
                q.chart_error = Some(this.env.i18n.t("sqlite.chart.no_numeric"));
                cx.notify();
                return;
            };
            // Publish the page and its filter together. During computation a
            // rerun, clipboard request or export must still use the displayed rows.
            let changed = q.result.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &page));
            q.chart_config = Some(config);
            q.applied_chart_filter = q.chart_filter.clone();
            match result {
                Ok(data) if data.points.is_empty() && !page.rows.is_empty() => {
                    q.chart_error = Some(this.env.i18n.t("sqlite.chart.no_numeric"))
                }
                Ok(data) => q.chart_data = Some(data),
                Err(error) => q.chart_error = Some(failure(error, &this.env.i18n)),
            }
            if changed {
                q.result = Some(page);
                q.filtered_rows = filtered_rows;
                if s.selected_cell
                    .as_ref()
                    .is_some_and(|cell| cell.inner_tab_id == inner)
                {
                    s.selected_cell = None;
                }
                this.update_query_grid(id, inner, cx);
            } else {
                cx.notify();
            }
        });
    });
    q.chart_task = Some((ticket, task));
}

fn next_option<T: Copy + PartialEq>(current: T, options: &[T]) -> T {
    let next = options
        .iter()
        .position(|v| *v == current)
        .map_or(0, |i| i + 1);
    options[next % options.len()]
}

fn export_chart(
    id: TabId,
    data: &ChartSeriesData,
    config: &ChartConfig,
    png: bool,
    cx: &mut Context<SqliteWorkbenchEntity>,
) {
    if png {
        cx.emit(SqliteHostRequest::ExportChartPng {
            tab_id: id,
            suggested_name: "chart.png".into(),
            data: data.clone(),
            config: config.clone(),
        });
    } else {
        cx.emit(SqliteHostRequest::SaveTextFile {
            tab_id: id,
            suggested_name: "chart.svg".into(),
            content: sql::export_chart_svg(data, config, 960, 560),
        });
    }
}

impl SqliteWorkbenchEntity {
    fn query(&self, id: TabId, inner_id: u64) -> Option<&QueryTabState> {
        match &self
            .session(id)?
            .tabs
            .iter()
            .find(|t| t.id == inner_id)?
            .kind
        {
            InnerTabKind::Query(q) => Some(q),
            _ => None,
        }
    }

    fn change_chart(
        &mut self,
        id: TabId,
        inner_id: u64,
        change: impl FnOnce(&mut ChartConfig, &[String], &mut Option<(String, String)>),
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner_id)
        else {
            return;
        };
        let (Some(cfg), Some(result)) = (&mut q.chart_config, &q.result) else {
            return;
        };
        let old_filter = q.chart_filter.clone();
        let old_dim = cfg.dimension_col.clone();
        let old_measure = cfg.measure_col.clone();
        let old_agg = cfg.aggregation;
        let old_type = cfg.chart_type;
        change(cfg, &result.columns, &mut q.chart_filter);
        if cfg.dimension_col != old_dim {
            q.chart_filter = None;
        }
        if cfg.dimension_col != old_dim
            || cfg.measure_col != old_measure
            || cfg.aggregation != old_agg
        {
            let measure = if cfg.aggregation == ChartAggregation::Count {
                "*"
            } else {
                &cfg.measure_col
            };
            cfg.title = format!(
                "{}({measure}) / {}",
                cfg.aggregation.label().to_ascii_uppercase(),
                cfg.dimension_col
            );
        }
        let update_grid = old_filter != q.chart_filter;
        if update_grid
            || q.chart_task.is_some()
            || cfg.dimension_col != old_dim
            || cfg.measure_col != old_measure
            || cfg.aggregation != old_agg
            || (cfg.chart_type == sql::ChartType::Funnel) != (old_type == sql::ChartType::Funnel)
        {
            recompute_query_chart(q, id, inner_id, cx);
        }
        cx.notify();
    }

    pub fn set_query_chart_type(
        &mut self,
        id: TabId,
        inner_id: u64,
        chart_type: sql::ChartType,
        cx: &mut Context<Self>,
    ) {
        self.change_chart(id, inner_id, |cfg, _, _| cfg.chart_type = chart_type, cx);
    }

    pub fn cycle_query_chart_dimension(
        &mut self,
        id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        self.change_chart(
            id,
            inner_id,
            |cfg, columns, _| {
                cycle_name(&mut cfg.dimension_col, columns.iter().map(String::as_str))
            },
            cx,
        );
    }

    pub fn cycle_query_chart_measure(&mut self, id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        self.change_chart(
            id,
            inner_id,
            |cfg, columns, _| {
                cycle_name(&mut cfg.measure_col, columns.iter().map(String::as_str));
                if cfg.aggregation == ChartAggregation::Count {
                    cfg.aggregation = ChartAggregation::Sum;
                }
            },
            cx,
        );
    }

    pub fn cycle_query_chart_aggregation(
        &mut self,
        id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        self.change_chart(
            id,
            inner_id,
            |cfg, columns, _| {
                cfg.aggregation = next_option(cfg.aggregation, ChartAggregation::ALL);
                if !columns.contains(&cfg.measure_col) {
                    cfg.measure_col = cfg.dimension_col.clone();
                }
            },
            cx,
        );
    }

    pub fn toggle_query_chart_filter(
        &mut self,
        id: TabId,
        inner_id: u64,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.change_chart(
            id,
            inner_id,
            |cfg, _, filter| {
                let next = (cfg.dimension_col.clone(), value);
                *filter = (filter.as_ref() != Some(&next)).then_some(next);
            },
            cx,
        );
    }

    pub fn clear_query_chart_filter(&mut self, id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        self.change_chart(id, inner_id, |_, _, filter| *filter = None, cx);
    }

    pub fn export_query_chart_svg(&mut self, id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        self.export_query_chart(id, inner_id, false, cx);
    }

    pub fn export_query_chart_png(&mut self, id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        self.export_query_chart(id, inner_id, true, cx);
    }

    fn export_query_chart(&self, id: TabId, inner_id: u64, png: bool, cx: &mut Context<Self>) {
        if let Some(q) = self.query(id, inner_id)
            && let (Some(data), Some(cfg)) = (&q.chart_data, &q.chart_config)
        {
            export_chart(id, data, cfg, png, cx);
        }
    }
}

impl SqliteWorkbenchEntity {
    pub fn open_overview_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.open_tool_tab(
            id,
            self.env.i18n.t("sqlite.overview.title"),
            InnerTabKind::Overview(Default::default()),
            cx,
        ) && self.sessions[&id].is_sqlite()
        {
            self.refresh_overview_tab(id, cx);
        }
    }

    pub fn refresh_overview_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.session(id).is_some_and(|s| !s.is_sqlite()) {
            self.refresh_backend(id, cx);
            return;
        }
        self.overview_job(id, false, cx);
    }

    pub fn run_overview_checkpoint(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.write_allowed(id, cx) {
            self.overview_job(id, true, cx);
        }
    }

    pub fn clear_overview_feedback(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            for tab in &mut s.tabs {
                if let InnerTabKind::Overview(ov) = &mut tab.kind {
                    ov.feedback = None;
                }
            }
            cx.notify();
        }
    }

    pub(crate) fn set_overview_feedback(
        &mut self,
        id: TabId,
        feedback: (String, bool),
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = self.sessions.get_mut(&id) {
            for tab in &mut s.tabs {
                if let InnerTabKind::Overview(ov) = &mut tab.kind {
                    ov.feedback = Some(feedback.clone());
                }
            }
            cx.notify();
        }
    }

    fn overview_job(&mut self, id: TabId, checkpoint: bool, cx: &mut Context<Self>) {
        let Some(s) = self.idle(id) else {
            return;
        };
        let Some(inner_id) = s.tabs.iter_mut().find_map(|t| match &mut t.kind {
            InnerTabKind::Overview(ov) => {
                ov.loading = true;
                ov.error = None;
                if checkpoint {
                    ov.feedback = None;
                }
                Some(t.id)
            }
            _ => None,
        }) else {
            return;
        };
        self.submit_result(
            id,
            move |db| {
                let status = checkpoint.then(|| db.wal_checkpoint()).transpose()?;
                let mut info = db.load_diagnostics()?;
                info.table_stats.sort_unstable_by(|a, b| {
                    b.row_count
                        .cmp(&a.row_count)
                        .then_with(|| a.name.cmp(&b.name))
                });
                let rows = info.table_stats.iter().map(|t| t.row_count).sum::<u64>();
                Ok((Arc::new(info), rows, status))
            },
            move |this, id, result, _| {
                let Some(s) = this.sessions.get_mut(&id) else {
                    return;
                };
                let Some(ov) =
                    s.tabs
                        .iter_mut()
                        .find(|t| t.id == inner_id)
                        .and_then(|t| match &mut t.kind {
                            InnerTabKind::Overview(ov) => Some(ov),
                            _ => None,
                        })
                else {
                    return;
                };
                ov.loading = false;
                match result {
                    Ok((info, rows, status)) => {
                        s.pragma = Some(info.pragma.clone());
                        ov.info = Some(info);
                        ov.total_rows = rows;
                        if let Some((busy, log, checkpointed)) = status {
                            let msg = this
                                .env
                                .i18n
                                .t("sqlite.diagnostics.checkpoint_done")
                                .replace("{{busy}}", &busy.to_string())
                                .replace("{{log}}", &log.to_string())
                                .replace("{{checkpointed}}", &checkpointed.to_string());
                            ov.feedback = Some((msg, busy != 0));
                        }
                    }
                    Err(e) => ov.error = Some(e),
                }
            },
            cx,
        );
    }
}

impl SqliteWorkbenchEntity {
    pub fn open_global_search(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.session(id).is_some_and(SqliteTabSession::is_sqlite) {
            return;
        }
        let query_field = self.new_field("sqlite.search.placeholder", "", cx);
        let sub = cx.subscribe(&query_field, move |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.run_global_search(id, cx);
            } else if matches!(event, FieldEvent::Changed)
                && let Some(m) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.global_search_modal.as_mut())
            {
                m.hits.clear();
                m.error = None;
                cx.notify();
            }
        });
        if let Some(s) = self.idle(id) {
            s.close_popovers();
            s.global_search_modal = Some(GlobalSearchModalState {
                mode: GlobalSearchMode::Objects,
                query_field,
                _query_sub: sub,
                hits: vec![],
                searching: false,
                error: None,
            });
            cx.notify();
        }
    }

    pub fn close_global_search(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            if s.global_search_modal.take().is_some_and(|m| m.searching) {
                self.stop(id, cx);
            }
            cx.notify();
        }
    }

    pub fn set_global_search_mode(
        &mut self,
        id: TabId,
        mode: GlobalSearchMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(m) = self.idle(id).and_then(|s| s.global_search_modal.as_mut()) {
            m.mode = mode;
            m.hits.clear();
            m.error = None;
            cx.notify();
        }
    }

    pub fn run_global_search(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(m) = self.idle(id).and_then(|s| s.global_search_modal.as_mut()) else {
            return;
        };
        let query = m.query_field.read(cx).text().to_owned();
        let mode = m.mode;
        m.error = None;
        m.hits.clear();
        if query.is_empty() {
            cx.notify();
            return;
        }
        m.searching = true;
        let needle = query.clone();
        self.submit_result(
            id,
            move |db| match mode {
                GlobalSearchMode::Objects => Ok(sql::search_schema_objects(
                    db.schema_snapshot()?.as_ref(),
                    &needle,
                )),
                GlobalSearchMode::Data => db.search_database_data(&needle, 200),
            },
            move |this, id, result, cx| {
                if let Some(m) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.global_search_modal.as_mut())
                {
                    m.searching = false;
                    if m.query_field.read(cx).text() != query {
                        return;
                    }
                    match result {
                        Ok(hits) => m.hits = hits,
                        Err(e) => m.error = Some(e),
                    }
                }
            },
            cx,
        );
    }

    pub fn activate_global_search_hit(
        &mut self,
        id: TabId,
        hit: sql::GlobalSearchHit,
        cx: &mut Context<Self>,
    ) {
        use sql::GlobalSearchMatchKind::*;
        let Some(s) = self.idle(id) else { return };
        s.global_search_modal = None;
        let structure = matches!(hit.kind, Index | Trigger);
        if structure && hit.table_name.is_none() {
            let ddl = s
                .schema
                .indexes
                .iter()
                .chain(&s.schema.triggers)
                .find(|e| e.name == hit.object_name)
                .and_then(|e| e.ddl.clone());
            self.open_query_tab(id, ddl, cx);
            return;
        }
        let name = hit.table_name.unwrap_or(hit.object_name);
        let is_view = hit.kind == View || s.schema.views.iter().any(|e| e.name == name);
        if hit.kind == RowValue {
            self.open_table_filtered(
                id,
                name,
                is_view,
                Some(hit.row_where_clause.unwrap_or_default()),
                cx,
            );
            return;
        }
        self.open_table_tab(id, name, is_view, cx);
        // Opening a new tab has already submitted its page load.
        if structure
            && let Some(InnerTab {
                kind: InnerTabKind::Table(t),
                ..
            }) = self
                .sessions
                .get_mut(&id)
                .and_then(SqliteTabSession::active_tab_mut)
        {
            t.mode = TableViewMode::Structure;
            t.structure_detail_tab = if hit.kind == Index {
                StructureDetailTab::Indexes
            } else {
                StructureDetailTab::Ddl
            };
            cx.notify();
        }
    }
}

fn default_table(s: &SqliteTabSession) -> String {
    if let Some(InnerTab {
        kind: InnerTabKind::Table(t),
        ..
    }) = s.active_tab()
        && !t.is_view
    {
        return t.table_name.clone();
    }
    s.schema
        .tables
        .first()
        .map(|e| e.name.clone())
        .unwrap_or_default()
}

impl CompareModalState {
    fn clear_reports(&mut self) {
        self.schema_report = None;
        self.data_report = None;
        self.transfer_summary = None;
        self.error = None;
    }

    pub(crate) fn has_sql(&self) -> bool {
        match self.mode {
            CompareModalMode::SchemaDiff => self
                .schema_report
                .as_ref()
                .is_some_and(|report| report.items.iter().any(|item| item.migration_sql.is_some())),
            CompareModalMode::DataCompare => self
                .data_report
                .as_ref()
                .is_some_and(|report| !report.entries.is_empty()),
            CompareModalMode::Transfer => false,
        }
    }

    pub(crate) fn sql(&self) -> Option<String> {
        let statements: Vec<_> = match self.mode {
            CompareModalMode::SchemaDiff => self
                .schema_report
                .as_ref()?
                .items
                .iter()
                .filter_map(|item| item.migration_sql.as_deref())
                .collect(),
            CompareModalMode::DataCompare => self
                .data_report
                .as_ref()?
                .entries
                .iter()
                .map(|e| e.sync_sql.as_str())
                .collect(),
            CompareModalMode::Transfer => return None,
        };
        (!statements.is_empty()).then(|| statements.join("\n"))
    }
}

enum CompareResult {
    Schema(sql::SchemaDiffReport),
    Data(sql::DataCompareReport),
    Transfer(sql::TransferSummary),
    Applied,
}

impl SqliteWorkbenchEntity {
    pub fn open_compare_modal(
        &mut self,
        id: TabId,
        mode: CompareModalMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = self.idle(id).filter(|s| s.is_sqlite()) {
            s.close_popovers();
            s.compare_modal = Some(CompareModalState {
                mode,
                target_path: None,
                selected_table: default_table(s),
                create_if_missing: true,
                schema_report: None,
                data_report: None,
                report_list: gpui::ListState::new(0, gpui::ListAlignment::Top, gpui::px(200.)),
                transfer_summary: None,
                running: false,
                error: None,
            });
            cx.notify();
        }
    }

    pub fn close_compare_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id) {
            s.compare_modal = None;
            cx.notify();
        }
    }

    pub fn set_compare_mode(&mut self, id: TabId, mode: CompareModalMode, cx: &mut Context<Self>) {
        if let Some(m) = self.idle(id).and_then(|s| s.compare_modal.as_mut()) {
            m.mode = mode;
            m.clear_reports();
            cx.notify();
        }
    }

    pub fn request_compare_target_db(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.idle(id).is_some_and(|s| s.compare_modal.is_some()) {
            cx.emit(SqliteHostRequest::PickCompareDbFile { tab_id: id });
        }
    }

    pub fn set_compare_target_db(&mut self, id: TabId, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(m) = self.idle(id).and_then(|s| s.compare_modal.as_mut()) {
            m.target_path = Some(path);
            m.clear_reports();
            cx.notify();
        }
    }

    pub fn cycle_compare_table(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id)
            && let Some(m) = &mut s.compare_modal
        {
            cycle_name(
                &mut m.selected_table,
                s.schema.tables.iter().map(|t| t.name.as_str()),
            );
            m.clear_reports();
            cx.notify();
        }
    }

    pub fn toggle_compare_create_table(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(m) = self.idle(id).and_then(|s| s.compare_modal.as_mut()) {
            m.create_if_missing = !m.create_if_missing;
            m.clear_reports();
            cx.notify();
        }
    }

    pub fn run_compare_or_transfer(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.compare_job(id, None, cx);
    }

    pub fn copy_compare_sql(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(sql) = self
            .session(id)
            .and_then(|s| s.compare_modal.as_ref())
            .and_then(CompareModalState::sql)
        {
            oxideterm_gpui_datagrid::GridCopyTicket::begin(cx);
            cx.write_to_clipboard(ClipboardItem::new_string(sql));
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.notify.copied"),
                is_error: false,
            });
        }
    }

    pub fn apply_compare_sql_to_target(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(sql) = self
            .session(id)
            .and_then(|s| s.compare_modal.as_ref())
            .and_then(CompareModalState::sql)
        {
            self.compare_job(id, Some(sql), cx);
        }
    }

    fn compare_job(&mut self, id: TabId, apply: Option<String>, cx: &mut Context<Self>) {
        let Some(m) = self
            .sessions
            .get_mut(&id)
            .filter(|s| s.busy.is_none())
            .and_then(|s| s.compare_modal.as_mut())
        else {
            return;
        };
        let Some(path) = m.target_path.clone() else {
            m.error = Some(self.env.i18n.t("sqlite.compare.no_target"));
            cx.notify();
            return;
        };
        let mode = m.mode;
        let table = m.selected_table.clone();
        let create = m.create_if_missing;
        if mode != CompareModalMode::SchemaDiff && table.is_empty() {
            m.error = Some(self.env.i18n.t("sqlite.mock.empty"));
            cx.notify();
            return;
        }
        if apply.is_none() {
            m.clear_reports();
        }
        m.running = true;
        m.error = None;
        self.submit_result(
            id,
            move |db| {
                let path = path.canonicalize()?;
                anyhow::ensure!(
                    db.path().canonicalize()? != path,
                    "sqlite.compare.same_db_error"
                );
                let target_mode = if apply.is_some() || mode == CompareModalMode::Transfer {
                    SqliteOpenMode::ReadWrite
                } else {
                    SqliteOpenMode::ReadOnly
                };
                let mut target = SqliteDatabase::open(path, target_mode)?;
                if let Some(sql) = apply {
                    target.execute_ddl_script(&sql)?;
                    return Ok(CompareResult::Applied);
                }
                match mode {
                    CompareModalMode::SchemaDiff => {
                        sql::compare_sqlite_schemas(db, &target).map(CompareResult::Schema)
                    }
                    CompareModalMode::DataCompare => {
                        sql::compare_table_data(db, &target, &table, 5000).map(CompareResult::Data)
                    }
                    CompareModalMode::Transfer => {
                        sql::transfer_table_data(db, &mut target, &table, create, 500, |_, _| {})
                            .map(CompareResult::Transfer)
                    }
                }
            },
            |this, id, result, cx| {
                let Some(m) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.compare_modal.as_mut())
                else {
                    return;
                };
                m.running = false;
                match result {
                    Ok(CompareResult::Schema(report)) => {
                        m.report_list.reset(report.items.len());
                        m.schema_report = Some(Arc::new(report));
                    }
                    Ok(CompareResult::Data(report)) => {
                        m.report_list.reset(report.entries.len() + 1);
                        m.data_report = Some(Arc::new(report));
                    }
                    Ok(CompareResult::Transfer(summary)) => m.transfer_summary = Some(summary),
                    Ok(CompareResult::Applied) => {
                        m.clear_reports();
                        cx.emit(SqliteHostRequest::Notify {
                            message: this.env.i18n.t("sqlite.compare.applied"),
                            is_error: false,
                        });
                    }
                    Err(e) => m.error = Some(e),
                }
            },
            cx,
        );
    }
}

impl MockModalState {
    fn spec(&self, cx: &gpui::App) -> Result<sql::MockGenerationSpec> {
        anyhow::ensure!(
            !self.table.is_empty() && !self.rules.is_empty(),
            "sqlite.mock.empty"
        );
        let row_count = self
            .row_count_field
            .read(cx)
            .text()
            .trim()
            .parse::<usize>()
            .map_err(|_| anyhow::anyhow!("sqlite.work.limit"))?;
        anyhow::ensure!(row_count > 0, "sqlite.work.limit");
        let seed = self
            .seed_field
            .read(cx)
            .text()
            .trim()
            .parse::<u64>()
            .map_err(|_| anyhow::anyhow!("sqlite.work.conflict"))?;
        Ok(sql::MockGenerationSpec {
            table: self.table.clone(),
            row_count,
            seed,
            rules: self.rules.clone(),
        })
    }
}

impl SqliteWorkbenchEntity {
    pub fn open_mock_modal(&mut self, id: TabId, table: Option<String>, cx: &mut Context<Self>) {
        if !self.session(id).is_some_and(SqliteTabSession::is_sqlite) {
            return;
        }
        let row_count_field = self.new_field("sqlite.mock.rows", "100", cx);
        let seed_field = self.new_field("sqlite.mock.seed", "42", cx);
        let on_edit = move |this: &mut Self,
                            _field: Entity<LineField>,
                            event: &FieldEvent,
                            cx: &mut Context<Self>| {
            if matches!(event, FieldEvent::Changed | FieldEvent::Submit) {
                this.refresh_mock_preview(id, cx);
            }
        };
        let row_count_sub = cx.subscribe(&row_count_field, on_edit);
        let seed_sub = cx.subscribe(&seed_field, on_edit);
        let Some(s) = self.idle(id) else { return };
        s.close_popovers();
        s.mock_modal = Some(MockModalState {
            table: table.unwrap_or_else(|| default_table(s)),
            row_count_field,
            _row_count_sub: row_count_sub,
            seed_field,
            _seed_sub: seed_sub,
            rules: vec![],
            preview_sql: Ok(String::new()),
            running: false,
            error: None,
        });
        self.load_mock_rules(id, cx);
    }

    pub fn close_mock_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id) {
            s.mock_modal = None;
            cx.notify();
        }
    }

    pub fn cycle_mock_table(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id)
            && let Some(m) = &mut s.mock_modal
        {
            cycle_name(
                &mut m.table,
                s.schema.tables.iter().map(|e| e.name.as_str()),
            );
            self.load_mock_rules(id, cx);
        }
    }

    fn load_mock_rules(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(m) = self.idle(id).and_then(|s| s.mock_modal.as_mut()) else {
            return;
        };
        m.rules.clear();
        m.preview_sql = Ok(String::new());
        m.error = None;
        let table = m.table.clone();
        if table.is_empty() {
            cx.notify();
            return;
        }
        m.running = true;
        self.submit_result(
            id,
            move |db| {
                let info = db.table_structure(&table)?;
                anyhow::ensure!(!info.is_view, "sqlite.work.readonly");
                Ok(sql::infer_mock_rules(&info))
            },
            |this, id, result, cx| {
                let Some(m) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.mock_modal.as_mut())
                else {
                    return;
                };
                m.running = false;
                match result {
                    Ok(rules) => {
                        m.rules = rules;
                        this.refresh_mock_preview(id, cx);
                    }
                    Err(e) => m.error = Some(e),
                }
            },
            cx,
        );
    }

    pub fn cycle_mock_rule_preset(&mut self, id: TabId, rule_index: usize, cx: &mut Context<Self>) {
        use sql::MockPreset::*;
        if let Some(rule) = self
            .idle(id)
            .and_then(|s| s.mock_modal.as_mut())
            .and_then(|m| m.rules.get_mut(rule_index))
        {
            rule.preset = next_option(
                rule.preset,
                &[
                    Auto,
                    AutoIncrement,
                    FullName,
                    Email,
                    Phone,
                    Url,
                    Uuid,
                    IpAddress,
                    Timestamp,
                    Date,
                    Bool,
                    Integer,
                    Float,
                    Price,
                    LuhnCard,
                    ShortText,
                    JsonObject,
                    Null,
                ],
            );
            self.refresh_mock_preview(id, cx);
        }
    }

    pub fn refresh_mock_preview(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(m) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.mock_modal.as_mut())
        {
            if m.rules.is_empty() {
                return;
            }
            m.error = None;
            m.preview_sql = m
                .spec(cx)
                .and_then(|spec| sql::preview_mock_insert_sql(&spec, 5))
                .map_err(|e| failure(e, &self.env.i18n));
            cx.notify();
        }
    }

    pub fn execute_mock_insert(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        let Some(m) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.mock_modal.as_mut())
        else {
            return;
        };
        let spec = match m.spec(cx) {
            Ok(spec) => spec,
            Err(e) => {
                m.error = Some(failure(e, &self.env.i18n));
                cx.notify();
                return;
            }
        };
        m.running = true;
        m.error = None;
        self.submit_result(
            id,
            move |db| db.insert_mock_rows(&spec),
            |this, id, result, cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                match result {
                    Ok(count) => {
                        s.mock_modal = None;
                        cx.emit(SqliteHostRequest::Notify {
                            message: this
                                .env
                                .i18n
                                .t("sqlite.mock.inserted")
                                .replace("{{count}}", &count.to_string()),
                            is_error: false,
                        });
                        this.refresh_after_write(id, cx);
                    }
                    Err(e) => {
                        if let Some(m) = &mut s.mock_modal {
                            m.running = false;
                            m.error = Some(e);
                        }
                    }
                }
            },
            cx,
        );
    }

    pub fn open_codegen_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.idle(id).filter(|s| s.is_sqlite()) else {
            return;
        };
        s.close_popovers();
        s.codegen_modal = Some(CodegenModalState {
            target: sql::CodegenTarget::Markdown,
            structures: vec![],
            output: String::new(),
            loading: true,
            error: None,
        });
        self.submit_result(
            id,
            |db| {
                db.load_catalog()?
                    .tables
                    .iter()
                    .map(|e| db.table_structure(&e.name))
                    .collect::<Result<Vec<_>>>()
            },
            |this, id, result, cx| {
                let Some(m) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.codegen_modal.as_mut())
                else {
                    return;
                };
                m.loading = false;
                match result {
                    Ok(structures) => {
                        m.structures = structures;
                        let target = m.target;
                        this.set_codegen_target(id, target, cx);
                    }
                    Err(e) => m.error = Some(e),
                }
            },
            cx,
        );
    }

    pub fn close_codegen_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id) {
            s.codegen_modal = None;
            cx.notify();
        }
    }

    pub fn set_codegen_target(
        &mut self,
        id: TabId,
        target: sql::CodegenTarget,
        cx: &mut Context<Self>,
    ) {
        if let Some(m) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.codegen_modal.as_mut())
        {
            m.target = target;
            if !m.structures.is_empty() {
                m.output = sql::generate_schema_code(target, &m.structures);
            }
            cx.notify();
        }
    }

    pub fn copy_codegen_output(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(m) = self
            .session(id)
            .and_then(|s| s.codegen_modal.as_ref())
            .filter(|m| !m.output.is_empty())
        {
            oxideterm_gpui_datagrid::GridCopyTicket::begin(cx);
            cx.write_to_clipboard(ClipboardItem::new_string(m.output.clone()));
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.codegen.copied"),
                is_error: false,
            });
        }
    }

    pub fn export_codegen_output(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(m) = self
            .session(id)
            .and_then(|s| s.codegen_modal.as_ref())
            .filter(|m| !m.output.is_empty())
        {
            cx.emit(SqliteHostRequest::SaveTextFile {
                tab_id: id,
                suggested_name: format!("schema.{}", m.target.extension()),
                content: m.output.clone(),
            });
        }
    }

    pub fn open_create_trigger_dialog(
        &mut self,
        id: TabId,
        table: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.idle(id) else { return };
        s.close_popovers();
        let table = table.unwrap_or_else(|| {
            let name = default_table(s);
            if name.is_empty() {
                s.schema
                    .views
                    .first()
                    .map(|v| v.name.clone())
                    .unwrap_or_default()
            } else {
                name
            }
        });
        let is_view = s.schema.views.iter().any(|e| e.name == table);
        self.open_ddl(id, DdlDialogKind::CreateTrigger { table }, cx);
        if is_view
            && let Some(d) = self.ddl_mut(id)
            && matches!(d.kind, DdlDialogKind::CreateTrigger { .. })
        {
            d.trigger_timing = "INSTEAD OF".into();
        }
    }

    pub fn open_drop_trigger_dialog(&mut self, id: TabId, name: String, cx: &mut Context<Self>) {
        self.open_ddl(id, DdlDialogKind::DropTrigger { name }, cx);
    }

    pub fn cycle_trigger_timing(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id) {
            cycle_name(
                &mut d.trigger_timing,
                ["BEFORE", "AFTER", "INSTEAD OF"].into_iter(),
            );
            cx.notify();
        }
    }

    pub fn cycle_trigger_event(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id) {
            cycle_name(
                &mut d.trigger_event,
                ["INSERT", "UPDATE", "DELETE"].into_iter(),
            );
            cx.notify();
        }
    }

    pub fn cycle_trigger_table(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id)
            && let Some(d) = &mut s.ddl_dialog
            && let DdlDialogKind::CreateTrigger { table } = &mut d.kind
        {
            cycle_name(
                table,
                s.schema
                    .tables
                    .iter()
                    .chain(&s.schema.views)
                    .map(|e| e.name.as_str()),
            );
            if s.schema.views.iter().any(|e| e.name == *table) {
                d.trigger_timing = "INSTEAD OF".into();
            } else if d.trigger_timing == "INSTEAD OF" {
                d.trigger_timing = "AFTER".into();
            }
            cx.notify();
        }
    }

    pub fn save_query(&mut self, id: TabId, inner_id: u64, save_as: bool, cx: &mut Context<Self>) {
        let Some(session) = self.session(id) else {
            return;
        };
        let Some(tab) = session.tabs.iter().find(|t| t.id == inner_id) else {
            return;
        };
        let InnerTabKind::Query(query) = &tab.kind else {
            return;
        };
        let content = query.editor.read(cx).buffer().text_snapshot().to_string();
        let path = if save_as {
            None
        } else {
            query.saved_path.clone()
        };
        let suggested_name = query
            .saved_path
            .as_ref()
            .and_then(|p| p.file_name().and_then(|n| n.to_str()))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let stem = tab
                    .title
                    .trim()
                    .replace(['/', '\\', ':', ' '], "_")
                    .to_ascii_lowercase();
                if stem.ends_with(".sql") {
                    stem
                } else {
                    format!("{stem}.sql")
                }
            });
        cx.emit(SqliteHostRequest::SaveQueryFile {
            tab_id: id,
            inner_id,
            path,
            suggested_name,
            content,
        });
    }

    pub fn mark_query_saved(
        &mut self,
        id: TabId,
        inner_id: u64,
        path: PathBuf,
        saved_text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(tab) = session.tabs.iter_mut().find(|t| t.id == inner_id) else {
            return;
        };
        let InnerTabKind::Query(query) = &mut tab.kind else {
            return;
        };
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            tab.title = name.to_owned();
        }
        query.saved_path = Some(path);
        query.original = Arc::from(saved_text.as_str());
        let current = query.editor.read(cx).buffer().text_snapshot();
        query.dirty = current.as_ref() != query.original.as_ref();
        session.status_notice = Some((self.env.i18n.t("sqlite.notify.query_saved"), false));
        cx.notify();
    }

    pub fn request_open_query_file(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.session(id).is_some_and(SqliteTabSession::can_query) {
            cx.emit(SqliteHostRequest::OpenQueryFile { tab_id: id });
        }
    }

    pub fn open_query_file(
        &mut self,
        id: TabId,
        path: PathBuf,
        sql: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing_id) = self.session(id).and_then(|s| {
            s.tabs.iter().find_map(|t| match &t.kind {
                InnerTabKind::Query(q) if q.saved_path.as_ref() == Some(&path) => Some(t.id),
                _ => None,
            })
        }) {
            self.select_inner_tab(id, existing_id, cx);
            return;
        }
        self.open_query_tab(id, Some(sql), cx);
        if let Some(tab) = self
            .sessions
            .get_mut(&id)
            .and_then(SqliteTabSession::active_tab_mut)
            && let InnerTabKind::Query(query) = &mut tab.kind
        {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                tab.title = name.to_owned();
            }
            query.saved_path = Some(path);
            query.dirty = false;
            cx.notify();
        }
    }

    pub fn step_inner_tab(&mut self, id: TabId, delta: isize, cx: &mut Context<Self>) {
        let Some(s) = self.session(id) else {
            return;
        };
        if s.tabs.len() <= 1 {
            return;
        }
        let cur = s
            .active_inner_tab
            .and_then(|aid| s.tabs.iter().position(|t| t.id == aid))
            .unwrap_or(0);
        let next = (cur as isize + delta).rem_euclid(s.tabs.len() as isize) as usize;
        let next_id = s.tabs[next].id;
        self.select_inner_tab(id, next_id, cx);
    }

    pub fn dismiss_active_overlay(
        &mut self,
        id: TabId,
        grid_first: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(s) = self.sessions.get_mut(&id) else {
            return false;
        };
        if let Some(InnerTab {
            id: inner,
            kind: InnerTabKind::Query(q),
            ..
        }) = s.active_tab()
            && q.completion.is_some()
        {
            let inner = *inner;
            self.dismiss_query_completion(id, inner, cx);
            return true;
        }
        if s.active_dropdown.take().is_some() {
            cx.notify();
            return true;
        }
        if s.pagination_popover.take().is_some() {
            cx.notify();
            return true;
        }
        if s.context_menu.take().is_some() {
            cx.notify();
            return true;
        }
        if s.tools_menu_open || s.export_menu_open || s.pragma_popover_open || s.snippets_open {
            s.close_popovers();
            cx.notify();
            return true;
        }
        if let Some(InnerTab {
            kind: InnerTabKind::Table(t),
            ..
        }) = s.active_tab_mut()
            && (t.column_picker_open || (t.filter_builder_open && !grid_first))
        {
            if t.column_picker_open {
                t.column_picker_open = false;
            } else {
                t.filter_builder_open = false;
            }
            cx.notify();
            return true;
        }
        if let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.active_tab_mut()
            && q.show_history
        {
            q.show_history = false;
            cx.notify();
            return true;
        }
        if s.pending_risk_confirm.take().is_some()
            || s.pending_param_prompt.take().is_some()
            || s.ddl_dialog.take().is_some()
            || s.import_modal.take().is_some()
            || s.compare_modal.take().is_some()
            || s.mock_modal.take().is_some()
            || s.codegen_modal.take().is_some()
        {
            cx.notify();
            return true;
        }
        if s.global_search_modal.is_some() {
            self.close_global_search(id, cx);
            return true;
        }
        if !grid_first && s.busy.is_some() {
            self.stop(id, cx);
            return true;
        }
        false
    }

    pub fn open_context_menu(
        &mut self,
        id: TabId,
        position: gpui::Point<gpui::Pixels>,
        target: SqliteContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.close_popovers();
            s.context_menu = Some(SqliteContextMenu {
                x: f32::from(position.x),
                y: f32::from(position.y),
                target,
            });
            cx.notify();
        }
    }

    pub fn close_context_menu(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id)
            && s.context_menu.take().is_some()
        {
            cx.notify();
        }
    }

    pub fn open_drop_table_dialog(&mut self, id: TabId, name: String, cx: &mut Context<Self>) {
        self.open_ddl(id, DdlDialogKind::DropTable { name }, cx);
    }

    pub fn open_table_structure(
        &mut self,
        id: TabId,
        name: String,
        is_view: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab(id, name, is_view, cx);
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = self
            .sessions
            .get_mut(&id)
            .and_then(SqliteTabSession::active_tab_mut)
        {
            table.mode = TableViewMode::Structure;
            cx.notify();
        }
    }

    pub fn open_select_query_for_table(&mut self, id: TabId, table: &str, cx: &mut Context<Self>) {
        if let Some(b) = self.session(id).and_then(SqliteTabSession::backend) {
            let Some(path) = b.paths.get(table) else {
                return;
            };
            let quote = match b.driver.capabilities().dialect.identifier_quote.as_str() {
                "`" => '`',
                _ => '"',
            };
            let quoted = path
                .catalog
                .iter()
                .chain(&path.schema)
                .chain([&path.name])
                .map(|p| {
                    format!(
                        "{quote}{}{quote}",
                        p.replace(quote, &format!("{quote}{quote}"))
                    )
                })
                .collect::<Vec<_>>()
                .join(".");
            self.open_query_tab(id, Some(format!("SELECT * FROM {quoted};")), cx);
            return;
        }
        let quoted = sql::quote_sqlite_ident(table);
        self.open_query_tab(id, Some(format!("SELECT * FROM {quoted} LIMIT 200;")), cx);
    }

    pub fn copy_plain_text(&mut self, text: String, notice_key: &str, cx: &mut Context<Self>) {
        oxideterm_gpui_datagrid::GridCopyTicket::begin(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.emit(SqliteHostRequest::Notify {
            message: self.env.i18n.t(notice_key),
            is_error: false,
        });
    }

    pub fn copy_object_ddl(&mut self, id: TabId, name: &str, cx: &mut Context<Self>) {
        let ddl = self.session(id).and_then(|s| {
            s.schema
                .tables
                .iter()
                .chain(&s.schema.views)
                .chain(&s.schema.indexes)
                .chain(&s.schema.triggers)
                .find(|e| e.name.eq_ignore_ascii_case(name))
                .and_then(|e| e.ddl.clone())
        });
        if let Some(ddl) = ddl {
            self.copy_plain_text(ddl, "sqlite.notify.ddl_copied", cx);
        }
    }

    pub fn filter_table_by_cell(
        &mut self,
        id: TabId,
        inner_id: u64,
        row: usize,
        col: usize,
        exclude: bool,
        cx: &mut Context<Self>,
    ) {
        let clause = {
            let Some(s) = self.session(id) else { return };
            let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = s.tabs.iter().find(|t| t.id == inner_id)
            else {
                return;
            };
            let Some(result) = &table.result else { return };
            let Some(col_name) = result.columns.get(col) else {
                return;
            };
            let Some(raw_val) = result.rows.get(row).and_then(|r| r.get(col)) else {
                return;
            };
            let qcol = sql::quote_sqlite_ident(col_name);
            let value = result
                .identities
                .get(row)
                .and_then(Option::as_deref)
                .and_then(|key| table.pending_edits.update_for(key, col_name))
                .or_else(|| table.backend_value(row, col_name).map(Arc::as_ref))
                .unwrap_or(raw_val);
            match value {
                SqliteValue::Deferred { .. } => return,
                SqliteValue::Null => {
                    if exclude {
                        format!("{qcol} IS NOT NULL")
                    } else {
                        format!("{qcol} IS NULL")
                    }
                }
                val => {
                    let op = if exclude { "!=" } else { "=" };
                    let literal = val.predicate_literal();
                    format!("{qcol} {op} {literal}")
                }
            }
        };
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner_id))
        {
            table.applied_where = clause.clone();
            table.page_index = 0;
            table
                .where_field
                .update(cx, |field, cx| field.sync_value(&clause, cx));
        }
        self.reload_table_tab(id, inner_id, cx);
    }

    pub fn stage_grid_cell_null(
        &mut self,
        id: TabId,
        inner_id: u64,
        row: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        let focus = self
            .table_mut(id, inner_id)
            .and_then(|table| table.data_grid.read(cx).selection_info())
            .map(|(focus, _, _)| focus);
        if self.stage_inline_cell_edit(id, inner_id, row, col, None, cx)
            && let Some(focus) = focus
            && (focus.row, focus.col) != (row, col)
        {
            self.select_cell_from_table(id, inner_id, focus.row, focus.col, false, cx);
        }
    }

    pub fn start_grid_cell_edit(
        &mut self,
        id: TabId,
        inner_id: u64,
        row: usize,
        col: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let grid = self.session(id).and_then(|s| {
            s.tabs
                .iter()
                .find(|t| t.id == inner_id)
                .and_then(|t| match &t.kind {
                    InnerTabKind::Table(table) => Some(table.data_grid.clone()),
                    _ => None,
                })
        });
        if let Some(grid) = grid {
            grid.update(cx, |g, cx| g.start_editing_cell(row, col, window, cx));
        }
    }

    pub fn close_other_inner_tabs(&mut self, id: TabId, keep_id: u64, cx: &mut Context<Self>) {
        let to_close: Vec<u64> = self
            .session(id)
            .map(|s| {
                s.tabs
                    .iter()
                    .filter(|t| t.id != keep_id && !t.dirty())
                    .map(|t| t.id)
                    .collect()
            })
            .unwrap_or_default();
        for tid in to_close {
            self.close_inner_tab(id, tid, cx);
        }
        self.select_inner_tab(id, keep_id, cx);
    }

    pub fn close_inner_tabs_to_right(&mut self, id: TabId, anchor_id: u64, cx: &mut Context<Self>) {
        let to_close: Vec<u64> = self
            .session(id)
            .and_then(|s| {
                let pos = s.tabs.iter().position(|t| t.id == anchor_id)?;
                Some(
                    s.tabs[pos + 1..]
                        .iter()
                        .filter(|t| !t.dirty())
                        .map(|t| t.id)
                        .collect(),
                )
            })
            .unwrap_or_default();
        for tid in to_close {
            self.close_inner_tab(id, tid, cx);
        }
    }

    pub fn close_dropdown(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id)
            && s.active_dropdown.take().is_some()
        {
            cx.notify();
        }
    }

    pub fn open_dropdown(
        &mut self,
        id: TabId,
        position: gpui::Point<gpui::Pixels>,
        min_width: f32,
        target: DropdownTarget,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        let app: &gpui::App = cx;
        let options: Vec<DropdownOption> = match &target {
            DropdownTarget::DdlFkColumn { fk_index } => {
                let Some(d) = s.ddl_dialog.as_ref() else {
                    return;
                };
                let cur = d
                    .foreign_keys
                    .get(*fk_index)
                    .map(|f| f.column.as_str())
                    .unwrap_or("");
                d.columns
                    .iter()
                    .map(|c| c.name_field.read(app).text().to_owned())
                    .filter(|n| !n.trim().is_empty())
                    .map(|name| DropdownOption {
                        selected: name.eq_ignore_ascii_case(cur),
                        label: name.clone(),
                        value: name,
                    })
                    .collect()
            }
            DropdownTarget::DdlFkRefTable { fk_index } => {
                let Some(d) = s.ddl_dialog.as_ref() else {
                    return;
                };
                let cur = d
                    .foreign_keys
                    .get(*fk_index)
                    .map(|f| f.ref_table.as_str())
                    .unwrap_or("");
                s.schema
                    .tables
                    .iter()
                    .map(|t| DropdownOption {
                        selected: t.name.eq_ignore_ascii_case(cur),
                        label: t.name.clone(),
                        value: t.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::DdlFkRefColumn { fk_index } => {
                let Some(d) = s.ddl_dialog.as_ref() else {
                    return;
                };
                let Some(fk) = d.foreign_keys.get(*fk_index) else {
                    return;
                };
                let Some(t) = s
                    .schema
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(&fk.ref_table))
                else {
                    return;
                };
                if t.columns.is_empty() && s.busy.is_none() {
                    let table = t.name.clone();
                    let fk_index = *fk_index;
                    self.submit(
                        id,
                        move |db| db.table_structure(&table),
                        move |this, id, info, cx| {
                            if !info.columns.is_empty()
                                && let Some(s) = this.sessions.get_mut(&id)
                                && let Some(t) =
                                    s.schema.tables.iter_mut().find(|t| t.name == info.name)
                            {
                                t.columns = info.columns.clone();
                                s.schema_epoch += 1;
                                this.open_dropdown(
                                    id,
                                    position,
                                    min_width,
                                    DropdownTarget::DdlFkRefColumn { fk_index },
                                    cx,
                                );
                            }
                        },
                        cx,
                    );
                    return;
                }
                let cur = fk.ref_column.as_str();
                let mut opts = vec![DropdownOption {
                    value: String::new(),
                    label: "(PK)".to_owned(),
                    selected: cur.is_empty(),
                }];
                opts.extend(t.columns.iter().map(|c| DropdownOption {
                    selected: c.name.eq_ignore_ascii_case(cur),
                    label: c.name.clone(),
                    value: c.name.clone(),
                }));
                opts
            }
            DropdownTarget::DdlFkOnDelete { fk_index }
            | DropdownTarget::DdlFkOnUpdate { fk_index } => {
                let is_delete = matches!(target, DropdownTarget::DdlFkOnDelete { .. });
                let cur = s
                    .ddl_dialog
                    .as_ref()
                    .and_then(|d| d.foreign_keys.get(*fk_index))
                    .and_then(|f| {
                        if is_delete {
                            f.on_delete.as_deref()
                        } else {
                            f.on_update.as_deref()
                        }
                    })
                    .unwrap_or("");
                ["", "CASCADE", "SET NULL", "RESTRICT", "NO ACTION"]
                    .into_iter()
                    .map(|v| DropdownOption {
                        value: v.to_owned(),
                        label: if v.is_empty() {
                            "—".to_owned()
                        } else {
                            v.to_owned()
                        },
                        selected: cur.eq_ignore_ascii_case(v),
                    })
                    .collect()
            }
            DropdownTarget::DdlColumnType { col_index } => {
                let cur = s
                    .ddl_dialog
                    .as_ref()
                    .and_then(|d| d.columns.get(*col_index))
                    .map(|c| c.type_field.read(app).text().to_owned())
                    .unwrap_or_default();
                [
                    "INTEGER", "TEXT", "REAL", "BLOB", "NUMERIC", "BOOLEAN", "DATETIME",
                ]
                .into_iter()
                .map(|v| DropdownOption {
                    value: v.to_owned(),
                    label: v.to_owned(),
                    selected: cur.eq_ignore_ascii_case(v),
                })
                .collect()
            }
            DropdownTarget::DdlTriggerTiming => {
                let cur = s
                    .ddl_dialog
                    .as_ref()
                    .map(|d| d.trigger_timing.as_str())
                    .unwrap_or("");
                ["BEFORE", "AFTER", "INSTEAD OF"]
                    .into_iter()
                    .map(|v| DropdownOption {
                        value: v.to_owned(),
                        label: v.to_owned(),
                        selected: cur.eq_ignore_ascii_case(v),
                    })
                    .collect()
            }
            DropdownTarget::DdlTriggerEvent => {
                let cur = s
                    .ddl_dialog
                    .as_ref()
                    .map(|d| d.trigger_event.as_str())
                    .unwrap_or("");
                ["INSERT", "UPDATE", "DELETE"]
                    .into_iter()
                    .map(|v| DropdownOption {
                        value: v.to_owned(),
                        label: v.to_owned(),
                        selected: cur.eq_ignore_ascii_case(v),
                    })
                    .collect()
            }
            DropdownTarget::DdlTriggerTable => {
                let cur = s
                    .ddl_dialog
                    .as_ref()
                    .and_then(|d| match &d.kind {
                        DdlDialogKind::CreateTrigger { table } => Some(table.as_str()),
                        _ => None,
                    })
                    .unwrap_or("");
                s.schema
                    .tables
                    .iter()
                    .chain(&s.schema.views)
                    .map(|e| DropdownOption {
                        selected: e.name.eq_ignore_ascii_case(cur),
                        label: e.name.clone(),
                        value: e.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::MockTable => {
                let cur = s
                    .mock_modal
                    .as_ref()
                    .map(|m| m.table.as_str())
                    .unwrap_or("");
                s.schema
                    .tables
                    .iter()
                    .map(|t| DropdownOption {
                        selected: t.name.eq_ignore_ascii_case(cur),
                        label: t.name.clone(),
                        value: t.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::MockPreset { rule_index } => {
                let cur = s
                    .mock_modal
                    .as_ref()
                    .and_then(|m| m.rules.get(*rule_index))
                    .map(|r| r.preset);
                use sql::MockPreset::*;
                [
                    (Auto, "AUTO"),
                    (AutoIncrement, "AUTO_INC"),
                    (FullName, "Full Name"),
                    (Email, "Email"),
                    (Phone, "Phone"),
                    (Url, "URL"),
                    (Uuid, "UUID"),
                    (IpAddress, "IP Address"),
                    (Timestamp, "Timestamp"),
                    (Date, "Date"),
                    (Bool, "Boolean"),
                    (Integer, "Integer"),
                    (Float, "Float"),
                    (Price, "Price"),
                    (LuhnCard, "Card No."),
                    (ShortText, "Short Text"),
                    (JsonObject, "JSON"),
                    (Null, "NULL"),
                ]
                .into_iter()
                .map(|(preset, label)| DropdownOption {
                    value: format!("{preset:?}"),
                    label: label.to_owned(),
                    selected: cur == Some(preset),
                })
                .collect()
            }
            DropdownTarget::CompareTable => {
                let cur = s
                    .compare_modal
                    .as_ref()
                    .map(|m| m.selected_table.as_str())
                    .unwrap_or("");
                s.schema
                    .tables
                    .iter()
                    .map(|t| DropdownOption {
                        selected: t.name.eq_ignore_ascii_case(cur),
                        label: t.name.clone(),
                        value: t.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::ImportTable => {
                let cur = s
                    .import_modal
                    .as_ref()
                    .map(|m| m.table_field.read(app).text().to_owned())
                    .unwrap_or_default();
                s.schema
                    .tables
                    .iter()
                    .map(|t| DropdownOption {
                        selected: t.name.eq_ignore_ascii_case(&cur),
                        label: t.name.clone(),
                        value: t.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::FilterColumn {
                inner_id,
                rule_index,
            } => {
                let Some(InnerTab {
                    kind: InnerTabKind::Table(t),
                    ..
                }) = s.tabs.iter().find(|t| t.id == *inner_id)
                else {
                    return;
                };
                let cur = t
                    .filter_rules
                    .get(*rule_index)
                    .map(|r| r.column.as_str())
                    .unwrap_or("");
                let Some(info) = t.structure.as_ref() else {
                    return;
                };
                info.columns
                    .iter()
                    .map(|c| DropdownOption {
                        selected: c.name.eq_ignore_ascii_case(cur),
                        label: c.name.clone(),
                        value: c.name.clone(),
                    })
                    .collect()
            }
            DropdownTarget::FilterOp {
                inner_id,
                rule_index,
            } => {
                let cur = s
                    .tabs
                    .iter()
                    .find(|t| t.id == *inner_id)
                    .and_then(|t| match &t.kind {
                        InnerTabKind::Table(tbl) => tbl.filter_rules.get(*rule_index).map(|r| r.op),
                        _ => None,
                    });
                use FilterOp::*;
                [
                    (Eq, "="),
                    (Ne, "!="),
                    (Gt, ">"),
                    (Gte, ">="),
                    (Lt, "<"),
                    (Lte, "<="),
                    (Like, "LIKE"),
                    (NotLike, "NOT LIKE"),
                    (In, "IN"),
                    (IsNull, "IS NULL"),
                    (IsNotNull, "IS NOT NULL"),
                ]
                .into_iter()
                .map(|(op, label)| DropdownOption {
                    value: format!("{op:?}"),
                    label: label.to_owned(),
                    selected: cur == Some(op),
                })
                .collect()
            }
            DropdownTarget::InsertMode {
                inner_id,
                col_index,
            } => {
                let cur = s
                    .tabs
                    .iter()
                    .find(|t| t.id == *inner_id)
                    .and_then(|t| match &t.kind {
                        InnerTabKind::Table(tbl) => tbl
                            .insert_draft
                            .as_ref()
                            .and_then(|d| d.fields.get(*col_index))
                            .map(|f| f.mode),
                        _ => None,
                    });
                [
                    (InsertMode::Auto, "AUTO"),
                    (InsertMode::Value, "TEXT"),
                    (InsertMode::Null, "NULL"),
                    (InsertMode::Default, "DEFAULT"),
                ]
                .into_iter()
                .map(|(mode, label)| DropdownOption {
                    value: format!("{mode:?}"),
                    label: label.to_owned(),
                    selected: cur == Some(mode),
                })
                .collect()
            }
            DropdownTarget::ChartDimension { inner_id } => {
                let Some(q) = self.query(id, *inner_id) else {
                    return;
                };
                let (Some(cfg), Some(res)) = (&q.chart_config, &q.result) else {
                    return;
                };
                res.columns
                    .iter()
                    .map(|col| DropdownOption {
                        selected: col == &cfg.dimension_col,
                        label: col.clone(),
                        value: col.clone(),
                    })
                    .collect()
            }
            DropdownTarget::ChartMeasure { inner_id } => {
                let Some(q) = self.query(id, *inner_id) else {
                    return;
                };
                let (Some(cfg), Some(res)) = (&q.chart_config, &q.result) else {
                    return;
                };
                res.columns
                    .iter()
                    .map(|col| DropdownOption {
                        selected: col == &cfg.measure_col,
                        label: col.clone(),
                        value: col.clone(),
                    })
                    .collect()
            }
            DropdownTarget::ChartAggregation { inner_id } => {
                let cur = self
                    .query(id, *inner_id)
                    .and_then(|q| q.chart_config.as_ref())
                    .map(|cfg| cfg.aggregation);
                ChartAggregation::ALL
                    .iter()
                    .map(|agg| DropdownOption {
                        value: format!("{agg:?}"),
                        label: agg.label().to_owned(),
                        selected: cur == Some(*agg),
                    })
                    .collect()
            }
            DropdownTarget::ExportActive => [
                ("csv", "CSV (.csv)".to_owned()),
                ("json", "JSON (.json)".to_owned()),
                (
                    "md",
                    format!("{} (.md)", self.env.i18n.t("sqlite.export.markdown")),
                ),
                ("xlsx", self.env.i18n.t("sqlite.export.xlsx")),
                ("sql", "SQL INSERT (.sql)".to_owned()),
            ]
            .into_iter()
            .filter(|(value, _)| s.can_transfer() && (s.is_sqlite() || *value != "sql"))
            .map(|(value, label)| DropdownOption {
                value: value.to_owned(),
                label,
                selected: false,
            })
            .collect(),
        };
        if options.is_empty() {
            return;
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.context_menu = None;
            s.active_dropdown = Some(SqliteDropdown {
                x: f32::from(position.x),
                y: f32::from(position.y),
                min_width,
                target,
                options,
            });
            cx.notify();
        }
    }

    pub fn select_dropdown_option(
        &mut self,
        id: TabId,
        value: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.active_dropdown.take())
            .map(|d| d.target);
        let Some(target) = target else {
            return;
        };
        match target {
            DropdownTarget::DdlFkColumn { fk_index } => {
                if let Some(fk) = self
                    .ddl_mut(id)
                    .and_then(|d| d.foreign_keys.get_mut(fk_index))
                {
                    fk.column = value;
                }
            }
            DropdownTarget::DdlFkRefTable { fk_index } => {
                if let Some(fk) = self
                    .ddl_mut(id)
                    .and_then(|d| d.foreign_keys.get_mut(fk_index))
                {
                    fk.ref_table = value;
                    fk.ref_column.clear();
                }
            }
            DropdownTarget::DdlFkRefColumn { fk_index } => {
                if let Some(fk) = self
                    .ddl_mut(id)
                    .and_then(|d| d.foreign_keys.get_mut(fk_index))
                {
                    fk.ref_column = value;
                }
            }
            DropdownTarget::DdlFkOnDelete { fk_index } => {
                if let Some(fk) = self
                    .ddl_mut(id)
                    .and_then(|d| d.foreign_keys.get_mut(fk_index))
                {
                    fk.on_delete = (!value.is_empty()).then_some(value);
                }
            }
            DropdownTarget::DdlFkOnUpdate { fk_index } => {
                if let Some(fk) = self
                    .ddl_mut(id)
                    .and_then(|d| d.foreign_keys.get_mut(fk_index))
                {
                    fk.on_update = (!value.is_empty()).then_some(value);
                }
            }
            DropdownTarget::DdlColumnType { col_index } => {
                if let Some(field) = self
                    .sessions
                    .get(&id)
                    .and_then(|s| s.ddl_dialog.as_ref())
                    .and_then(|d| d.columns.get(col_index))
                    .map(|c| c.type_field.clone())
                {
                    field.update(cx, |f, cx| f.sync_value(&value, cx));
                }
            }
            DropdownTarget::DdlTriggerTiming => {
                if let Some(d) = self.ddl_mut(id) {
                    d.trigger_timing = value;
                }
            }
            DropdownTarget::DdlTriggerEvent => {
                if let Some(d) = self.ddl_mut(id) {
                    d.trigger_event = value;
                }
            }
            DropdownTarget::DdlTriggerTable => {
                if let Some(s) = self.idle(id)
                    && let Some(d) = &mut s.ddl_dialog
                    && let DdlDialogKind::CreateTrigger { table } = &mut d.kind
                {
                    *table = value;
                    if s.schema.views.iter().any(|e| e.name == *table) {
                        d.trigger_timing = "INSTEAD OF".into();
                    } else if d.trigger_timing == "INSTEAD OF" {
                        d.trigger_timing = "AFTER".into();
                    }
                }
            }
            DropdownTarget::MockTable => {
                if let Some(m) = self.idle(id).and_then(|s| s.mock_modal.as_mut()) {
                    m.table = value;
                    self.load_mock_rules(id, cx);
                    return;
                }
            }
            DropdownTarget::MockPreset { rule_index } => {
                use sql::MockPreset::*;
                let preset = match value.as_str() {
                    "Auto" => Some(Auto),
                    "AutoIncrement" => Some(AutoIncrement),
                    "FullName" => Some(FullName),
                    "Email" => Some(Email),
                    "Phone" => Some(Phone),
                    "Url" => Some(Url),
                    "Uuid" => Some(Uuid),
                    "IpAddress" => Some(IpAddress),
                    "Timestamp" => Some(Timestamp),
                    "Date" => Some(Date),
                    "Bool" => Some(Bool),
                    "Integer" => Some(Integer),
                    "Float" => Some(Float),
                    "Price" => Some(Price),
                    "LuhnCard" => Some(LuhnCard),
                    "ShortText" => Some(ShortText),
                    "JsonObject" => Some(JsonObject),
                    "Null" => Some(Null),
                    _ => None,
                };
                if let Some(preset) = preset
                    && let Some(rule) = self
                        .idle(id)
                        .and_then(|s| s.mock_modal.as_mut())
                        .and_then(|m| m.rules.get_mut(rule_index))
                {
                    rule.preset = preset;
                    self.refresh_mock_preview(id, cx);
                    return;
                }
            }
            DropdownTarget::CompareTable => {
                if let Some(m) = self.idle(id).and_then(|s| s.compare_modal.as_mut()) {
                    m.selected_table = value;
                    m.clear_reports();
                }
            }
            DropdownTarget::ImportTable => {
                if let Some((field, _)) = self
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.import_modal.as_mut())
                    .map(|m| {
                        m.create_table = false;
                        (m.table_field.clone(), ())
                    })
                {
                    field.update(cx, |f, cx| f.sync_value(&value, cx));
                }
            }
            DropdownTarget::FilterColumn {
                inner_id,
                rule_index,
            } => {
                if let Some(rule) = self
                    .table_mut(id, inner_id)
                    .and_then(|t| t.filter_rules.get_mut(rule_index))
                {
                    rule.column = value;
                }
            }
            DropdownTarget::FilterOp {
                inner_id,
                rule_index,
            } => {
                use FilterOp::*;
                let op = match value.as_str() {
                    "Eq" => Some(Eq),
                    "Ne" => Some(Ne),
                    "Gt" => Some(Gt),
                    "Gte" => Some(Gte),
                    "Lt" => Some(Lt),
                    "Lte" => Some(Lte),
                    "Like" => Some(Like),
                    "NotLike" => Some(NotLike),
                    "In" => Some(In),
                    "IsNull" => Some(IsNull),
                    "IsNotNull" => Some(IsNotNull),
                    _ => None,
                };
                if let Some(op) = op
                    && let Some(rule) = self
                        .table_mut(id, inner_id)
                        .and_then(|t| t.filter_rules.get_mut(rule_index))
                {
                    rule.op = op;
                }
            }
            DropdownTarget::InsertMode {
                inner_id,
                col_index,
            } => {
                let mode = match value.as_str() {
                    "Auto" => Some(InsertMode::Auto),
                    "Value" => Some(InsertMode::Value),
                    "Null" => Some(InsertMode::Null),
                    "Default" => Some(InsertMode::Default),
                    _ => None,
                };
                if let Some(mode) = mode
                    && let Some(field) = self
                        .table_mut(id, inner_id)
                        .and_then(|t| t.insert_draft.as_mut())
                        .and_then(|d| d.fields.get_mut(col_index))
                {
                    field.mode = mode;
                }
            }
            DropdownTarget::ChartDimension { inner_id } => {
                self.change_chart(id, inner_id, |cfg, _, _| cfg.dimension_col = value, cx);
                return;
            }
            DropdownTarget::ChartMeasure { inner_id } => {
                self.change_chart(
                    id,
                    inner_id,
                    |cfg, _, _| {
                        cfg.measure_col = value;
                        if cfg.aggregation == ChartAggregation::Count {
                            cfg.aggregation = ChartAggregation::Sum;
                        }
                    },
                    cx,
                );
                return;
            }
            DropdownTarget::ChartAggregation { inner_id } => {
                let agg = match value.as_str() {
                    "Count" => Some(ChartAggregation::Count),
                    "Sum" => Some(ChartAggregation::Sum),
                    "Avg" => Some(ChartAggregation::Avg),
                    "Min" => Some(ChartAggregation::Min),
                    "Max" => Some(ChartAggregation::Max),
                    _ => None,
                };
                if let Some(agg) = agg {
                    self.change_chart(id, inner_id, |cfg, _, _| cfg.aggregation = agg, cx);
                    return;
                }
            }
            DropdownTarget::ExportActive => {
                let fmt = match value.as_str() {
                    "csv" => Some(ExportFormat::Csv),
                    "json" => Some(ExportFormat::Json),
                    "md" => Some(ExportFormat::Markdown),
                    "xlsx" => Some(ExportFormat::Xlsx),
                    "sql" => Some(ExportFormat::SqlInsert),
                    _ => None,
                };
                if let Some(fmt) = fmt {
                    self.export_active_result(id, fmt, window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }
}
