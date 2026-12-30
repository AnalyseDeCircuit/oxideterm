// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH, NATIVE_PLUGIN_UI_TABLE_COLUMN_WIDTH, control_key,
    native_plugin_ui_control_context,
    view::{ControlHost, ControlSurface},
};
use crate::plugin_host::{
    NativePluginDeclarativeUiColumn, NativePluginDeclarativeUiControl,
    NativePluginDeclarativeUiSchema,
};
use gpui::{App, AppContext, Entity, SharedString, Subscription};
use oxideterm_gpui_datagrid::{
    DataGridAlign, DataGridCell, DataGridColumn, DataGridEvent, DataGridLabels, DataGridSnapshot,
    DataGridSort, DataGridSortDirection, DataGridSource, DataGridView,
};
use serde_json::{Value, json};
use std::{
    rc::Rc,
    sync::{Arc, Weak},
};

pub(super) struct NativePluginDataGridEntry {
    view: Entity<DataGridView>,
    _subscription: Subscription,
    host: Rc<dyn ControlHost>,
    source: GridSource,
}

struct GridSource {
    schema: Weak<NativePluginDeclarativeUiSchema>,
    rows_slice: Option<(usize, usize)>,
    snapshot: Arc<DataGridSnapshot>,
    counts: SharedString,
    selectable: bool,
    enabled: bool,
}

fn grid_column(
    key: &str,
    definition: Option<&NativePluginDeclarativeUiColumn>,
    enabled: bool,
) -> DataGridColumn {
    let key = SharedString::from(key.to_owned());
    DataGridColumn {
        label: definition.map_or_else(|| key.clone(), |d| d.label.clone().into()),
        key,
        data_type: definition.and_then(|d| d.data_type.clone()).map(Into::into),
        width: definition
            .and_then(|d| d.width)
            .map_or(NATIVE_PLUGIN_UI_TABLE_COLUMN_WIDTH, |w| w as f32),
        min_width: NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH,
        max_width: 800.,
        align: match definition.and_then(|d| d.align.as_deref()) {
            Some("right") => DataGridAlign::Right,
            Some("center") => DataGridAlign::Center,
            _ => DataGridAlign::Left,
        },
        sortable: enabled && definition.and_then(|d| d.sortable).unwrap_or(true),
        is_primary_key: false,
        is_foreign_key: false,
        is_unique: false,
        not_null: false,
        fk_display: None,
        fk_target: None,
        editable: false,
    }
}

// Keep a path into the immutable schema, not a second JSON tree or a dense
// matrix of formatted cells. Controls can be nested in tabs and groups.
struct PluginCells {
    schema: Arc<NativePluginDeclarativeUiSchema>,
    section: Option<usize>,
    path: Vec<usize>,
    count: usize,
}

impl PluginCells {
    fn locate(
        controls: &[NativePluginDeclarativeUiControl],
        target: &NativePluginDeclarativeUiControl,
        path: &mut Vec<usize>,
    ) -> bool {
        for (i, control) in controls.iter().enumerate() {
            path.push(i);
            if std::ptr::eq(control, target) || Self::locate(&control.children, target, path) {
                return true;
            }
            path.pop();
        }
        false
    }

    fn new(
        schema: &Arc<NativePluginDeclarativeUiSchema>,
        target: &NativePluginDeclarativeUiControl,
        count: usize,
    ) -> Self {
        let mut path = Vec::new();
        let section = if Self::locate(&schema.controls, target, &mut path) {
            None
        } else {
            Some(
                schema
                    .sections
                    .iter()
                    .position(|s| Self::locate(&s.controls, target, &mut path))
                    .expect("the rendered control belongs to this schema"),
            )
        };
        Self {
            schema: schema.clone(),
            section,
            path,
            count,
        }
    }
}

impl DataGridSource for PluginCells {
    fn row_count(&self) -> usize {
        self.count
    }
    fn cell(&self, row: usize, col: usize, column: &DataGridColumn) -> Option<DataGridCell> {
        let roots = self
            .section
            .map_or(&self.schema.controls, |i| &self.schema.sections[i].controls);
        let mut control = &roots[self.path[0]];
        for &index in &self.path[1..] {
            control = &control.children[index];
        }
        let data = control.rows.as_ref()?.get(row)?;
        let value = if data.is_array() {
            data.get(col)
        } else {
            data.get(column.key.as_ref())
        };
        Some(DataGridCell::from_json(value.unwrap_or(&Value::Null)))
    }
}

impl GridSource {
    fn rows_slice(control: &NativePluginDeclarativeUiControl) -> Option<(usize, usize)> {
        control
            .rows
            .as_deref()
            .map(|rows| (rows.as_ptr() as usize, rows.len()))
    }

    fn matches(
        &self,
        schema: &Arc<NativePluginDeclarativeUiSchema>,
        control: &NativePluginDeclarativeUiControl,
    ) -> bool {
        // Upgrade before pointer comparison so a freed-and-reused allocation at the
        // same address can never masquerade as the previous schema snapshot.
        self.rows_slice == Self::rows_slice(control)
            && self
                .schema
                .upgrade()
                .is_some_and(|previous| Arc::ptr_eq(&previous, schema))
    }

    fn new(
        schema: &Arc<NativePluginDeclarativeUiSchema>,
        control: &NativePluginDeclarativeUiControl,
    ) -> Self {
        let enabled = !control.disabled && !control.loading;
        let columns: Vec<_> = if let Some(defs) = &control.column_defs {
            defs.iter()
                .map(|d| grid_column(&d.key, Some(d), enabled))
                .collect()
        } else {
            control
                .columns
                .iter()
                .flatten()
                .map(|key| grid_column(key, None, enabled))
                .collect()
        };
        let source = control.rows.as_deref().unwrap_or_default();
        let key_index = control.grid_row_key_index();
        let cells = PluginCells::new(schema, control, source.len());
        let mut row_keys = Vec::with_capacity(source.len());
        for row in source {
            let key = control
                .row_key
                .as_ref()
                .and_then(|field| row.get(field))
                .or_else(|| key_index.and_then(|i| row.get(i)));
            row_keys.push(key.cloned());
        }
        let sort = control.sort_by.as_ref().map(|key| DataGridSort {
            column: key.clone().into(),
            direction: match control.sort_dir.as_deref() {
                Some("desc") => DataGridSortDirection::Desc,
                _ => DataGridSortDirection::Asc,
            },
        });
        Self {
            schema: Arc::downgrade(schema),
            rows_slice: Self::rows_slice(control),
            counts: format!("{} × {}", source.len(), columns.len()).into(),
            snapshot: Arc::new(DataGridSnapshot {
                columns,
                rows: Vec::new(),
                source: Some(Arc::new(cells)),
                row_keys,
                sort,
                empty_label: control
                    .placeholder
                    .clone()
                    .map(Into::into)
                    .unwrap_or_else(|| "—".into()),
                show_row_numbers: control.show_row_numbers.unwrap_or(true),
            }),
            selectable: control.selectable,
            enabled,
        }
    }

    fn labels(&self) -> DataGridLabels {
        DataGridLabels {
            counts: self.counts.clone(),
            selected: "{{count}}".into(),
        }
    }

    fn event(&self, event: &DataGridEvent) -> Option<(&'static str, Value)> {
        if !self.enabled {
            return None;
        }
        match event {
            DataGridEvent::SortChanged(sort) => Some((
                "sort",
                json!({
                    "column": sort.as_ref().map(|s| s.column.as_ref()),
                    "direction": sort.as_ref().map(|s| s.direction),
                }),
            )),
            DataGridEvent::CellActivated {
                row,
                col,
                column_key,
                cell,
            } => Some((
                "activate",
                json!({
                    "row": row, "col": col, "column": column_key.as_ref(),
                    "kind": cell.kind, "value": cell.raw.as_deref(),
                }),
            )),
            DataGridEvent::RowSelected { row, key } => self
                .selectable
                .then(|| ("select", key.clone().unwrap_or_else(|| json!(row)))),
            DataGridEvent::CopyRequested { .. }
            | DataGridEvent::SelectionCleared
            | DataGridEvent::CellSelected { .. }
            | DataGridEvent::CellEdited { .. }
            | DataGridEvent::ForeignKeyJump { .. }
            | DataGridEvent::CellContextMenu { .. }
            | DataGridEvent::HeaderContextMenu { .. }
            | DataGridEvent::UndoRequested
            | DataGridEvent::RedoRequested => None,
        }
    }
}

impl ControlSurface {
    fn subscribe_grid(&self, key: u64, view: &Entity<DataGridView>, cx: &mut App) -> Subscription {
        let owner = self.plugin_entity.downgrade();
        cx.subscribe(view, move |sender, event: &DataGridEvent, cx| {
            let Some(owner) = owner.upgrade() else { return };
            let ui = owner.read(cx).ui_state();
            let Some(entry) = ui.data_grids.get(&key).filter(|e| e.view == sender) else {
                return;
            };
            let Some((name, value)) = entry.source.event(event) else {
                return;
            };
            // Resolve the current host after a window handoff, and release the
            // plugin entity before dispatching back through the workspace.
            let host = entry.host.clone();
            let context = if matches!(event, DataGridEvent::RowSelected { .. }) {
                owner.update(cx, |plugins, _| {
                    plugins.ui_state_mut().commit_change(key, &value)
                })
            } else {
                ui.context(key).cloned()
            };
            if let Some(context) = context {
                host.dispatch(context, name, value, cx);
            }
        })
    }

    pub(super) fn data_grid(
        &self,
        section_id: &str,
        control: &NativePluginDeclarativeUiControl,
        generation: u64,
        cx: &mut App,
    ) -> Entity<DataGridView> {
        let key = control_key(
            &self.plugin_id,
            self.surface_kind,
            &self.surface_id,
            section_id,
            control.id.as_deref().unwrap_or(&control.kind),
        );
        // Workbench grids with size="fill" and no explicit height fill their
        // flex parent edge-to-edge; embedded form grids keep a bounded default.
        let height = if control.size.as_deref() == Some("fill") && control.height.is_none() {
            None
        } else {
            Some(control.height.map_or(340.0, |height| height as f32))
        };
        self.plugin_entity.update(cx, |plugins, cx| {
            let ui = plugins.ui_state_mut();
            // A frame of an unchanged schema needs neither new context strings nor a draft hash.
            let entry = if let Some(entry) = ui.data_grids.get_mut(&key)
                && entry.source.matches(&self.schema, control)
                && let Some(state) = ui.controls.get_mut(&key)
            {
                state.render_generation = generation;
                entry
            } else {
                let context = native_plugin_ui_control_context(
                    &self.plugin_id,
                    self.surface_kind,
                    &self.surface_id,
                    section_id,
                    control,
                );
                ui.sync_control(context, control, generation);
                let source = GridSource::new(&self.schema, control);
                if let Some(entry) = ui.data_grids.get_mut(&key) {
                    entry.source = source;
                    entry
                } else {
                    let view = cx.new(|cx| {
                        DataGridView::new(
                            source.snapshot.clone(),
                            self.tokens,
                            self.mono_font.clone(),
                            height,
                            source.labels(),
                            cx,
                        )
                    });
                    let subscription = self.subscribe_grid(key, &view, cx);
                    ui.data_grids.insert(
                        key,
                        NativePluginDataGridEntry {
                            view: view.clone(),
                            _subscription: subscription,
                            host: self.host.clone(),
                            source,
                        },
                    );
                    return view;
                }
            };
            entry.host = self.host.clone();
            entry.view.update(cx, |grid, cx| {
                grid.update_definition(
                    entry.source.snapshot.clone(),
                    self.tokens,
                    self.mono_font.clone(),
                    height,
                    entry.source.labels(),
                    cx,
                )
            });
            entry.view.clone()
        })
    }
}

#[test]
fn grid_events_keep_literal_row_values_and_keys_after_localization() {
    let mut schema = serde_json::from_value(json!({
        "translations":{"en":{"email":"Email","empty":"No results"}},
        "controls":[{"kind":"data-grid","id":"results","label":"@email","placeholder":"@empty",
            "columnDefs":[{"key":"contact","label":"@email"},{"key":"id","label":"ID"}],
            "rowKey":"id","selectable":true,"sortBy":"contact","sortDir":"desc",
            "rows":[{"id":42,"contact":"@email"},["@email",73]]}]
    }))
    .unwrap();
    super::localize_native_plugin_schema(&mut schema, oxideterm_i18n::Locale::En);
    let schema = Arc::new(schema);
    let grid = GridSource::new(&schema, &schema.controls[0]);
    let data = &grid.snapshot;
    assert_eq!(data.columns[0].label.as_ref(), "Email");
    assert_eq!(data.empty_label.as_ref(), "No results");
    assert_eq!(data.cell(0, 0).unwrap().raw.as_deref(), Some("@email"));
    assert_eq!(data.row_keys, [Some(json!(42)), Some(json!(73))]);
    assert_eq!(
        grid.event(&DataGridEvent::CellActivated {
            row: 1,
            col: 0,
            column_key: data.columns[0].key.clone(),
            cell: data.cell(1, 0).unwrap(),
        }),
        Some((
            "activate",
            json!({"row":1,"col":0,"column":"contact","kind":"text","value":"@email"})
        ))
    );
    assert_eq!(
        grid.event(&DataGridEvent::SortChanged(data.sort.clone())),
        Some(("sort", json!({"column":"contact","direction":"desc"})))
    );
    assert_eq!(
        grid.event(&DataGridEvent::SortChanged(None)),
        Some(("sort", json!({"column":null,"direction":null})))
    );
    let unkeyed: Arc<NativePluginDeclarativeUiSchema> = Arc::new(
        serde_json::from_value(json!({"controls":[{
            "kind":"dataGrid","id":"results","columns":["id"],"selectable":true,"rows":[[73]]
        }]}))
        .unwrap(),
    );
    let grid = GridSource::new(&unkeyed, &unkeyed.controls[0]);
    assert_eq!(
        grid.event(&DataGridEvent::RowSelected {
            row: 0,
            key: grid.snapshot.row_keys[0].clone()
        }),
        Some(("select", json!(0)))
    );
}
