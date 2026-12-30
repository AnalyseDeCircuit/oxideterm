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
        let er = ErTabState {
            graph: None,
            viewport: Default::default(),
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
        self.submit_result(
            id,
            |db| db.build_er_graph().map(ErScene::new),
            move |this, id, result, _| {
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
            },
            cx,
        );
    }

    pub fn move_er_node(&mut self, id: TabId, table: &str, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(er) = self.er_mut(id) else { return };
        let camera = er.camera();
        if let Some(graph) = er.graph.as_mut()
            && let Some(&i) = graph.by_name.get(table)
        {
            er.manual_camera = Some(camera);
            Arc::make_mut(&mut graph.positions)[i] = (x, y);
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
            let zoom = (camera.zoom * factor).clamp(0.2, 4.);
            let ratio = zoom / camera.zoom;
            let (w, h) = er.viewport.get();
            camera.pan.0 = w * 0.5 - (w * 0.5 - camera.pan.0) * ratio;
            camera.pan.1 = h * 0.5 - (h * 0.5 - camera.pan.1) * ratio;
            camera.zoom = zoom;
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
pub(super) fn recompute_query_chart(q: &mut QueryTabState, i18n: &I18n) {
    q.chart_data = None;
    q.chart_error = None;
    let Some(full) = q.results.get(q.result_index) else {
        return;
    };
    q.result = Some(full.clone());
    if !q.chart_config.as_ref().is_some_and(|cfg| {
        full.columns.contains(&cfg.dimension_col)
            && (cfg.aggregation == ChartAggregation::Count
                || full.columns.contains(&cfg.measure_col))
    }) {
        q.chart_config = sql::infer_default_chart_config(full);
    }
    let Some(config) = &q.chart_config else {
        q.chart_error = Some(i18n.t("sqlite.chart.no_numeric"));
        return;
    };
    if let Some((column, value)) = &q.chart_filter
        && let Some(index) = full.columns.iter().position(|c| c == column)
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
        for (i, row) in full.rows.iter().enumerate() {
            if row.get(index).is_some_and(|v| v.display_raw() == *value) {
                page.rows.push(row.clone());
                page.identities
                    .push(full.identities.get(i).cloned().flatten());
            }
        }
        q.result = Some(Arc::new(page));
    }
    let Some(result) = &q.result else { return };
    match sql::compute_chart_data(result, config, None) {
        Ok(data) if data.points.is_empty() && !result.rows.is_empty() => {
            q.chart_error = Some(i18n.t("sqlite.chart.no_numeric"))
        }
        Ok(data) => q.chart_data = Some(data),
        Err(e) => q.chart_error = Some(failure(e, i18n)),
    }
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
            || cfg.dimension_col != old_dim
            || cfg.measure_col != old_measure
            || cfg.aggregation != old_agg
            || (cfg.chart_type == sql::ChartType::Funnel) != (old_type == sql::ChartType::Funnel)
        {
            recompute_query_chart(q, &self.env.i18n);
        }
        if update_grid {
            s.selected_cell = None;
            self.update_query_grid(id, inner_id, cx);
        } else {
            cx.notify();
        }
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
        ) {
            self.refresh_overview_tab(id, cx);
        }
    }

    pub fn refresh_overview_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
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
                Ok((db.load_diagnostics()?, status))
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
                    Ok((info, status)) => {
                        s.pragma = Some(info.pragma.clone());
                        ov.info = Some(info);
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
                GlobalSearchMode::Objects => {
                    Ok(sql::search_schema_objects(&db.load_schema()?, &needle))
                }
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
        if let Some(s) = self.idle(id) {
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
        let Some(s) = self.idle(id) else { return };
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
        if self.session(id).is_some() {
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

    pub fn dismiss_active_overlay(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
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
            && (t.column_picker_open || t.filter_builder_open)
        {
            t.column_picker_open = false;
            t.filter_builder_open = false;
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
        if s.busy.is_some() {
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
            match raw_val {
                SqliteValue::Null => {
                    if exclude {
                        format!("{qcol} IS NOT NULL")
                    } else {
                        format!("{qcol} IS NULL")
                    }
                }
                val => {
                    let op = if exclude { "!=" } else { "=" };
                    format!("{qcol} {op} {}", val.sql_literal())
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
        self.stage_inline_cell_edit(id, inner_id, row, col, None, cx);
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
}
