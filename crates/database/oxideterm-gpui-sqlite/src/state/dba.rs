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
            pan: (0., 0.),
            zoom: 1.,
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
        if let Some(graph) = self.er_mut(id).and_then(|er| er.graph.as_mut())
            && let Some(&i) = graph.by_name.get(table)
        {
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
            er.pan.0 += dx;
            er.pan.1 += dy;
            cx.notify();
        }
    }

    pub fn zoom_er_canvas(&mut self, id: TabId, factor: f32, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            er.zoom = (er.zoom * factor).clamp(0.2, 4.);
            cx.notify();
        }
    }

    pub fn reset_er_view(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(er) = self.er_mut(id) {
            er.pan = (0., 0.);
            er.zoom = 1.;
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

fn dashboard_key(session: &SqliteTabSession) -> String {
    session.path.to_string_lossy().into_owned()
}

fn validate_card_query(card: &sql::BiDashboardCard) -> Result<()> {
    // Reuse the engine's single SELECT/WITH/VALUES check, including its
    // handling of comments and quoted delimiters. No view is executed.
    sql::build_create_view_sql(&sql::CreateViewSpec {
        name: card.id.clone(),
        select_sql: card.sql.clone(),
        replace: false,
    })?;
    Ok(())
}

fn dashboard_query(
    db: &SqliteDatabase,
    card: &sql::BiDashboardCard,
) -> Result<Arc<SqliteResultSet>> {
    validate_card_query(card)?;
    // SQLite also checks each prepared statement for writes (including WITH … RETURNING).
    let mut outcome = db.execute_script(&card.sql, true)?;
    outcome
        .results
        .pop()
        .map(Arc::new)
        .ok_or_else(|| anyhow::anyhow!("sqlite.work.empty"))
}

fn chart_bytes(result: &SqliteResultSet) -> usize {
    result
        .rows
        .iter()
        .map(|row| {
            row.len() * std::mem::size_of::<SqliteValue>()
                + row
                    .iter()
                    .map(|v| match v {
                        SqliteValue::Blob(b) => b.capacity(),
                        SqliteValue::Text(s) => s.capacity(),
                        _ => 0,
                    })
                    .sum::<usize>()
        })
        .sum()
}

impl DashboardTabState {
    fn bound_cache(&mut self) {
        // Keep rendered series independently of the bounded raw results.
        let mut room = 64 * 1024 * 1024;
        for card in &mut self.cards {
            if card.cache_bytes > room {
                card.result = None;
                card.cache_bytes = 0;
            } else {
                room -= card.cache_bytes;
            }
        }
    }
}

impl SqliteWorkbenchEntity {
    pub fn pin_query_chart_to_dashboard(
        &mut self,
        id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        if self.idle(id).is_none() {
            return;
        }
        let Some(q) = self.query(id, inner_id) else {
            return;
        };
        let (Some(config), Some(result), Some(_)) = (
            &q.chart_config,
            q.results.get(q.result_index),
            &q.chart_data,
        ) else {
            return;
        };
        // The replay SQL contains expanded parameter values. Keep those out of the JSON store.
        let Some(statement) = result.rerun_sql.as_ref().filter(|_| !q.result_has_params) else {
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.chart.pin_query_only"),
                is_error: true,
            });
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let card = sql::BiDashboardCard {
            id: now.as_nanos().to_string(),
            db_key: dashboard_key(&self.sessions[&id]),
            title: config.title.clone(),
            sql: statement.clone(),
            config: config.clone(),
            created_at: now.as_millis() as i64,
        };
        if validate_card_query(&card).is_err() {
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.chart.pin_query_only"),
                is_error: true,
            });
            return;
        }
        let result = result.clone();
        if let Err(e) = self.dashboard_store.upsert(card.clone()) {
            cx.emit(SqliteHostRequest::Notify {
                message: failure(e, &self.env.i18n),
                is_error: true,
            });
            return;
        }
        if let Some((inner, dash)) = self.sessions.get_mut(&id).and_then(|s| {
            s.tabs.iter_mut().find_map(|t| match &mut t.kind {
                InnerTabKind::Dashboard(dash) => Some((t.id, dash)),
                _ => None,
            })
        }) {
            dash.cards.insert(
                0,
                DashboardCardRuntime {
                    card,
                    columns: result.columns.clone(),
                    cache_bytes: 0,
                    result: Some(result),
                    data: None,
                    error: None,
                    loading: true,
                },
            );
            self.next_dashboard_card(id, inner, cx);
        }
        cx.emit(SqliteHostRequest::Notify {
            message: self.env.i18n.t("sqlite.chart.pinned"),
            is_error: false,
        });
        cx.notify();
    }

    pub fn open_dashboard_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.open_tool_tab(
            id,
            self.env.i18n.t("sqlite.dashboard.title"),
            InnerTabKind::Dashboard(Default::default()),
            cx,
        ) {
            self.refresh_dashboard_tab(id, cx);
        }
    }

    pub fn refresh_dashboard_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let key = dashboard_key(s);
        let Some(InnerTab {
            id: inner,
            kind: InnerTabKind::Dashboard(dash),
            ..
        }) = s.active_tab_mut()
        else {
            return;
        };
        let inner = *inner;
        dash.cards = self
            .dashboard_store
            .cards_for_db(&key)
            .into_iter()
            .map(|card| DashboardCardRuntime {
                card: card.clone(),
                columns: Vec::new(),
                cache_bytes: 0,
                result: None,
                data: None,
                error: None,
                loading: true,
            })
            .collect();
        if dash.cards.is_empty() {
            dash.cross_filter = None;
            cx.notify();
            return;
        }
        self.next_dashboard_card(id, inner, cx);
    }

    fn next_dashboard_card(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let Some(InnerTab {
            kind: InnerTabKind::Dashboard(dash),
            ..
        }) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner))
        else {
            return;
        };
        let Some(index) = dash.cards.iter().position(|c| c.loading) else {
            dash.loading = false;
            return;
        };
        dash.loading = true;
        let card = dash.cards[index].card.clone();
        let cached = dash.cards[index].result.clone();
        let filter = dash.cross_filter.clone();
        let requested = filter.clone();
        let i18n = self.env.i18n.clone();
        self.submit_result(
            id,
            move |db| {
                let result = match cached {
                    Some(result) => Ok(result),
                    None => dashboard_query(db, &card),
                };
                Ok(result
                    .map(|page| {
                        let active = filter
                            .as_ref()
                            .filter(|(col, _)| page.columns.contains(col))
                            .map(|(c, v)| (c.as_str(), v.as_str()));
                        let series = sql::compute_chart_data(&page, &card.config, active)
                            .map_err(|e| failure(e, &i18n));
                        (chart_bytes(&page), page, series)
                    })
                    .map_err(|e| failure(e, &i18n)))
            },
            move |this, id, response, cx| {
                let Some(s) = this.sessions.get_mut(&id) else {
                    return;
                };
                let stopped = s.stopped;
                let Some(InnerTab {
                    kind: InnerTabKind::Dashboard(dash),
                    ..
                }) = s.tabs.iter_mut().find(|t| t.id == inner)
                else {
                    return;
                };
                if stopped || response.is_err() {
                    let message = response
                        .err()
                        .unwrap_or_else(|| this.env.i18n.t("sqlite.work.stopped"));
                    for c in dash.cards.iter_mut().filter(|c| c.loading) {
                        c.error = Some(message.clone());
                        c.loading = false;
                        c.data = None;
                    }
                    dash.loading = false;
                    return;
                }
                let runtime = &mut dash.cards[index];
                runtime.loading = false;
                match response.flatten() {
                    Ok((bytes, page, series)) => {
                        runtime.columns = page.columns.clone();
                        runtime.cache_bytes = bytes;
                        runtime.result = Some(page);
                        let relevant = |f: &Option<(String, String)>| {
                            f.as_ref()
                                .is_some_and(|(col, _)| runtime.columns.contains(col))
                        };
                        runtime.loading = requested != dash.cross_filter
                            && (relevant(&requested) || relevant(&dash.cross_filter));
                        match series {
                            Ok(series) => {
                                runtime.error = None;
                                runtime.data = Some(series);
                            }
                            Err(message) => {
                                runtime.error = Some(message);
                                runtime.data = None;
                            }
                        }
                    }
                    Err(message) => {
                        runtime.error = Some(message);
                        runtime.data = None;
                    }
                }
                dash.bound_cache();
                this.next_dashboard_card(id, inner, cx);
            },
            cx,
        );
    }

    pub fn delete_dashboard_card(&mut self, id: TabId, card_id: &str, cx: &mut Context<Self>) {
        let Some(InnerTab {
            kind: InnerTabKind::Dashboard(dash),
            ..
        }) = self
            .sessions
            .get_mut(&id)
            .filter(|s| s.busy.is_none())
            .and_then(SqliteTabSession::active_tab_mut)
        else {
            return;
        };
        if !dash.cards.iter().any(|c| c.card.id == card_id) {
            return;
        }
        match self.dashboard_store.delete(card_id) {
            Ok(_) => {
                dash.cards.retain(|c| c.card.id != card_id);
                if dash.cards.is_empty() {
                    dash.cross_filter = None;
                }
                cx.notify();
            }
            Err(e) => cx.emit(SqliteHostRequest::Notify {
                message: failure(e, &self.env.i18n),
                is_error: true,
            }),
        }
    }

    pub fn toggle_dashboard_cross_filter(
        &mut self,
        id: TabId,
        dimension_col: String,
        value: String,
        cx: &mut Context<Self>,
    ) {
        self.change_cross_filter(id, Some((dimension_col, value)), cx);
    }

    pub fn clear_dashboard_cross_filter(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.change_cross_filter(id, None, cx);
    }

    fn change_cross_filter(
        &mut self,
        id: TabId,
        filter: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let busy = s.busy.is_some();
        if let Some(InnerTab {
            id: inner,
            kind: InnerTabKind::Dashboard(dash),
            ..
        }) = s.active_tab_mut()
        {
            if busy && !dash.loading {
                return;
            }
            let inner = *inner;
            let old = dash.cross_filter.take();
            dash.cross_filter = if old == filter { None } else { filter };
            for card in &mut dash.cards {
                card.loading |= old
                    .iter()
                    .chain(&dash.cross_filter)
                    .any(|(name, _)| card.columns.contains(name));
            }
            if !dash.loading {
                self.next_dashboard_card(id, inner, cx);
            }
            cx.notify();
        }
    }

    pub fn export_dashboard_card_svg(&mut self, id: TabId, card_id: &str, cx: &mut Context<Self>) {
        self.export_dashboard_card(id, card_id, false, cx);
    }

    pub fn export_dashboard_card_png(&mut self, id: TabId, card_id: &str, cx: &mut Context<Self>) {
        self.export_dashboard_card(id, card_id, true, cx);
    }

    fn export_dashboard_card(&self, id: TabId, card_id: &str, png: bool, cx: &mut Context<Self>) {
        if let Some(InnerTab {
            kind: InnerTabKind::Dashboard(dash),
            ..
        }) = self.session(id).and_then(SqliteTabSession::active_tab)
            && let Some(card) = dash.cards.iter().find(|c| c.card.id == card_id)
            && let Some(data) = &card.data
        {
            export_chart(id, data, &card.card.config, png, cx);
        }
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

    pub fn open_diagnostics_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.idle(id) else { return };
        s.close_popovers();
        s.diagnostics_modal = Some(DiagnosticsModalState {
            info: None,
            checkpoint_msg: None,
            loading: false,
            error: None,
        });
        self.refresh_diagnostics(id, cx);
    }

    pub fn close_diagnostics_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.idle(id) {
            s.diagnostics_modal = None;
            cx.notify();
        }
    }

    pub fn refresh_diagnostics(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.diagnostics_job(id, false, cx);
    }

    pub fn run_wal_checkpoint(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.write_allowed(id, cx) {
            self.diagnostics_job(id, true, cx);
        }
    }

    fn diagnostics_job(&mut self, id: TabId, checkpoint: bool, cx: &mut Context<Self>) {
        let Some(m) = self.idle(id).and_then(|s| s.diagnostics_modal.as_mut()) else {
            return;
        };
        m.loading = true;
        m.error = None;
        m.checkpoint_msg = None;
        self.submit_result(
            id,
            move |db| {
                let status = checkpoint.then(|| db.wal_checkpoint()).transpose()?;
                Ok((db.load_diagnostics()?, status))
            },
            |this, id, result, _| {
                let Some(s) = this.sessions.get_mut(&id) else {
                    return;
                };
                let Some(m) = &mut s.diagnostics_modal else {
                    return;
                };
                m.loading = false;
                match result {
                    Ok((info, status)) => {
                        s.pragma = Some(info.pragma.clone());
                        m.info = Some(info);
                        m.checkpoint_msg = status.map(|(busy, log, checkpointed)| {
                            this.env
                                .i18n
                                .t("sqlite.diagnostics.checkpoint_done")
                                .replace("{{busy}}", &busy.to_string())
                                .replace("{{log}}", &log.to_string())
                                .replace("{{checkpointed}}", &checkpointed.to_string())
                        });
                    }
                    Err(e) => m.error = Some(e),
                }
            },
            cx,
        );
    }
}
