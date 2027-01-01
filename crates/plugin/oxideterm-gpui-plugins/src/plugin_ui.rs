// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::plugin_host;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    select::OverlayAnchor,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_list, tauri_virtual_list_state},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};
use zeroize::Zeroizing;
mod controls;
mod data_grid;
mod interactive;
mod text_area;
mod text_workbench;
pub mod view;
pub use controls::{ControlStyle, LeafLayout, SchemaLayout};
pub use text_area::{PluginTextArea, TextAreaChanged};
pub use text_workbench::PluginTextWorkbench;
#[cfg(test)]
mod tests;

const NATIVE_PLUGIN_UI_LIST_OVERSCAN: usize = 8;
const NATIVE_PLUGIN_UI_MAX_VISIBLE_ROWS: usize = 14;
const NATIVE_PLUGIN_UI_TABLE_COLUMN_WIDTH: f32 = 120.0;
const NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH: f32 = 56.0;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativePluginUiControlContext {
    pub plugin_id: String,
    pub surface_kind: String,
    pub surface_id: String,
    pub section_id: String,
    pub control_id: String,
    pub control_kind: String,
}

enum NativePluginUiControlDraft {
    Text(Zeroizing<String>),
    Value(serde_json::Value),
}

struct NativePluginUiControlState {
    connection_source: Option<serde_json::Value>,
    explicit_assignment: bool,
    mixed_choice: bool,
    context: NativePluginUiControlContext,
    draft: NativePluginUiControlDraft,
    source_signature: u64,
    render_generation: u64,
    select_options: Vec<plugin_host::NativePluginDeclarativeUiOption>,
}

struct NativePluginDataState {
    list: ListState,
    rows: Arc<Vec<serde_json::Value>>,
    focus: FocusHandle,
    source_schema: Option<std::sync::Weak<plugin_host::NativePluginDeclarativeUiSchema>>,
    source_rows_slice: Option<(usize, usize)>,
}

impl NativePluginDataState {
    fn matches_source(
        &self,
        schema: &Arc<plugin_host::NativePluginDeclarativeUiSchema>,
        rows_slice: Option<(usize, usize)>,
    ) -> bool {
        self.source_rows_slice == rows_slice
            && self
                .source_schema
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                .is_some_and(|previous| Arc::ptr_eq(&previous, schema))
    }

    fn update_rows(&mut self, rows: Arc<Vec<serde_json::Value>>, row_key: Option<&str>) {
        if self.rows == rows {
            return;
        }
        let mut anchor = self.list.logical_scroll_top();
        if let Some(key) = row_key
            && let Some(identity) = self.rows.get(anchor.item_ix).and_then(|row| row.get(key))
            && let Some(index) = rows.iter().position(|row| row.get(key) == Some(identity))
        {
            anchor.item_ix = index;
        }
        anchor.item_ix = anchor.item_ix.min(rows.len().saturating_sub(1));
        self.list.splice(0..self.rows.len(), rows.len());
        self.list.scroll_to(anchor);
        self.rows = rows;
    }
}

enum BatchTabStop {
    Input,
    Editor(FocusHandle),
    Action(FocusHandle),
}

#[derive(Clone, Debug)]
pub(crate) struct PluginOpenMenu {
    pub control_key: u64,
    pub context: NativePluginUiControlContext,
    pub event_name: &'static str,
    pub row_key: Option<serde_json::Value>,
    pub position: Point<Pixels>,
    pub items: Vec<plugin_host::NativePluginDeclarativeUiMenuItem>,
}

#[derive(Clone, Debug)]
pub(crate) struct PluginSplitDrag {
    pub control_key: u64,
    pub context: Option<NativePluginUiControlContext>,
    pub vertical: bool,
    pub start_pos: f32,
    pub start_size: f32,
    pub min_size: f32,
    pub max_size: f32,
}

#[derive(Default)]
pub struct NativePluginUiState {
    controls: HashMap<u64, NativePluginUiControlState>,
    // The modal owns Tab traversal; never advance into the workspace behind it.
    batch_tab_order: Vec<(u64, u64, BatchTabStop)>,
    workbenches: HashMap<u64, Entity<PluginTextWorkbench>>,
    text_areas: HashMap<u64, (Entity<PluginTextArea>, Subscription)>,
    data_views: HashMap<u64, NativePluginDataState>,
    data_grids: HashMap<u64, data_grid::NativePluginDataGridEntry>,
    collapsed_sections: HashMap<u64, bool>,
    tree_expanded: HashMap<u64, HashSet<String>>,
    split_sizes: HashMap<u64, f32>,
    active_split_drag: Option<PluginSplitDrag>,
    scroll_handles: HashMap<u64, ScrollHandle>,
    pub(crate) open_menu: Option<PluginOpenMenu>,
    pub focused_input: Option<u64>,
    pub open_select: Option<u64>,
    select_window: Option<gpui::WindowId>,
    select_anchors: HashMap<(gpui::WindowId, u64), OverlayAnchor>,
    render_generation: u64,
}

impl crate::plugin_entity::PluginWorkspaceEntity {
    pub(crate) fn sync_choice(
        &mut self,
        context: NativePluginUiControlContext,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
    ) -> (u64, Option<serde_json::Value>) {
        let mixed = context.surface_kind == "connectionForm"
            && self
                .connections
                .form
                .as_ref()
                .filter(|form| {
                    form.profile.id == context.surface_id
                        && form.profile.plugin_id == context.plugin_id
                })
                .and_then(|form| form.batch.as_ref())
                .is_some_and(|batch| {
                    batch
                        .mixed
                        .contains(&format!("{}/{}", context.section_id, context.control_id))
                });
        let ui = self.ui_state_mut();
        let key = ui.sync_control(context, control, generation);
        ui.controls
            .get_mut(&key)
            .expect("synced choice")
            .mixed_choice = mixed;
        (key, ui.value(key))
    }
}

impl NativePluginUiState {
    fn batch_field_stop(&mut self, key: u64, generation: u64, cx: &App) {
        let stop = if let Some(area) = self.text_area(key) {
            BatchTabStop::Editor(area.read(cx).focus_handle(cx))
        } else if self.text(key).is_some() {
            BatchTabStop::Input
        } else {
            return;
        };
        self.batch_tab_order.push((key, generation, stop));
    }

    fn batch_action_handle(&mut self, key: u64, generation: u64, cx: &App) -> FocusHandle {
        let handle = self
            .batch_tab_order
            .iter()
            .find_map(|(id, _, stop)| match stop {
                BatchTabStop::Action(handle) if *id == key => Some(handle.clone()),
                _ => None,
            })
            .unwrap_or_else(|| cx.focus_handle());
        self.batch_tab_order
            .push((key, generation, BatchTabStop::Action(handle.clone())));
        handle
    }

    pub fn advance_batch_focus(
        &mut self,
        reverse: bool,
        window: &Window,
        root: &FocusHandle,
    ) -> FocusHandle {
        let stops = &self.batch_tab_order;
        let current = stops.iter().position(|(key, _, stop)| match stop {
            BatchTabStop::Input => self.focused_input == Some(*key),
            BatchTabStop::Editor(handle) | BatchTabStop::Action(handle) => {
                handle.is_focused(window)
            }
        });
        // Include the modal root as a boundary, even on an action-only form.
        let next = if reverse {
            current.unwrap_or(stops.len()).checked_sub(1)
        } else {
            Some(current.map_or(0, |index| index + 1))
        };
        self.focused_input = None;
        match next.and_then(|index| stops.get(index)) {
            Some((key, _, BatchTabStop::Input)) => {
                self.focused_input = Some(*key);
                root.clone()
            }
            Some((_, _, BatchTabStop::Editor(handle) | BatchTabStop::Action(handle))) => {
                handle.clone()
            }
            None => root.clone(),
        }
    }

    pub fn focused_batch_action(&self, window: &Window) -> Option<u64> {
        self.batch_tab_order
            .iter()
            .find_map(|(key, _, stop)| match stop {
                BatchTabStop::Action(handle) if handle.is_focused(window) => Some(*key),
                _ => None,
            })
    }

    pub fn activate_batch_action(&mut self, key: u64) {
        if !self
            .batch_tab_order
            .iter()
            .any(|(id, _, stop)| *id == key && matches!(stop, BatchTabStop::Action(_)))
        {
            return;
        }
        if self.connection_changed(key) {
            self.controls.remove(&key);
            self.text_areas.remove(&key);
            self.clear_stale_focus();
        } else if let Some(control) = self.controls.get_mut(&key) {
            control.explicit_assignment = true;
        }
    }

    pub fn focused_text_area_context(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<&NativePluginUiControlContext> {
        self.text_areas
            .iter()
            .find(|(_, (area, _))| area.read(cx).is_focused(window, cx))
            .and_then(|(key, _)| self.context(*key))
    }
    pub fn set_context_value(
        &mut self,
        context: &NativePluginUiControlContext,
        value: serde_json::Value,
    ) {
        let key = native_plugin_ui_control_key(context);
        if let Some(state) = self.controls.get_mut(&key) {
            state.explicit_assignment |= state.mixed_choice;
            state.draft = if matches!(
                context.control_kind.as_str(),
                "text"
                    | "password"
                    | "textarea"
                    | "codeEditor"
                    | "code-editor"
                    | "searchBar"
                    | "search-bar"
            ) {
                NativePluginUiControlDraft::Text(Zeroizing::new(
                    value.as_str().unwrap_or_default().to_string(),
                ))
            } else {
                NativePluginUiControlDraft::Value(value)
            };
        }
    }

    pub(crate) fn connection_changed(&self, key: u64) -> bool {
        self.controls.get(&key).is_some_and(|state| {
            state.explicit_assignment
                || match &state.draft {
                    NativePluginUiControlDraft::Text(text)
                        if state.context.control_kind == "password" =>
                    {
                        !text.is_empty()
                    }
                    NativePluginUiControlDraft::Text(text) => state
                        .connection_source
                        .as_ref()
                        .is_some_and(|source| source.as_str().unwrap_or_default() != text.as_str()),
                    NativePluginUiControlDraft::Value(value) => state
                        .connection_source
                        .as_ref()
                        .is_some_and(|source| source != value),
                }
        })
    }

    pub(crate) fn connection_changes(&self, surface: &str) -> std::collections::BTreeSet<String> {
        self.controls
            .iter()
            .filter_map(|(key, state)| {
                let c = &state.context;
                (c.surface_kind == "connectionForm"
                    && c.surface_id == surface
                    && self.connection_changed(*key))
                .then(|| format!("{}/{}", c.section_id, c.control_id))
            })
            .collect()
    }

    pub fn connection_values(
        &self,
        plugin: &str,
        surface: &str,
    ) -> (
        std::collections::BTreeMap<String, serde_json::Value>,
        std::collections::BTreeMap<String, Zeroizing<String>>,
    ) {
        let mut values = std::collections::BTreeMap::new();
        let mut secrets = std::collections::BTreeMap::new();
        for (key, state) in &self.controls {
            let context = &state.context;
            if context.plugin_id != plugin
                || context.surface_id != surface
                || context.surface_kind != "connectionForm"
            {
                continue;
            }
            let field = format!("{}/{}", context.section_id, context.control_id);
            if context.control_kind == "password" {
                if let Some(text) = self.text(*key) {
                    secrets.insert(field, Zeroizing::new(text.to_string()));
                }
            } else if matches!(
                context.control_kind.as_str(),
                "text"
                    | "textarea"
                    | "codeEditor"
                    | "code-editor"
                    | "searchBar"
                    | "search-bar"
                    | "number"
                    | "checkbox"
                    | "switch"
                    | "select"
                    | "radioGroup"
                    | "radio-group"
                    | "segmentedControl"
                    | "segmented-control"
                    | "slider"
            ) {
                if let Some(mut value) = self.value(*key) {
                    if value.is_null() {
                        match context.control_kind.as_str() {
                            "checkbox" | "switch" => value = serde_json::Value::Bool(false),
                            "textarea" | "codeEditor" | "code-editor" | "searchBar"
                            | "search-bar" => value = serde_json::Value::String(String::new()),
                            _ => {}
                        }
                    }
                    values.insert(field, value);
                }
            }
        }
        (values, secrets)
    }

    pub fn begin_surface_render(&mut self) -> u64 {
        self.render_generation = self.render_generation.wrapping_add(1);
        self.render_generation
    }

    pub fn sync_control(
        &mut self,
        context: NativePluginUiControlContext,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
    ) -> u64 {
        let key = native_plugin_ui_control_key(&context);
        let source_signature = native_plugin_ui_source_signature(control.value.as_ref());
        let connection_source = || {
            (context.surface_kind == "connectionForm" && control.kind != "password").then(|| {
                match control.kind.as_str() {
                    "text" | "number" => {
                        serde_json::Value::String(native_plugin_control_value_label(control))
                    }
                    _ => control.value.clone().unwrap_or_default(),
                }
            })
        };
        let connection_source = connection_source();
        match self.controls.get_mut(&key) {
            Some(state) => {
                if state.context.control_kind != context.control_kind
                    || state.source_signature != source_signature
                {
                    state.connection_source = connection_source;
                    state.explicit_assignment = false;
                    state.mixed_choice = false;
                }
                if state.context.control_kind != context.control_kind {
                    // IDs can be reused after a schema refresh; never reinterpret a password as another control.
                    state.draft = native_plugin_ui_control_source_draft(control);
                    state.source_signature = source_signature;
                    if self.focused_input == Some(key) {
                        self.focused_input = None;
                    }
                    if self.open_select == Some(key) {
                        self.open_select = None;
                    }
                }
                state.context = context;
                state.render_generation = render_generation;
                state.select_options = control.options.clone().unwrap_or_default();
                if state.source_signature != source_signature {
                    state.draft = native_plugin_ui_control_source_draft(control);
                    state.source_signature = source_signature;
                }
            }
            None => {
                self.controls.insert(
                    key,
                    NativePluginUiControlState {
                        connection_source,
                        explicit_assignment: false,
                        mixed_choice: false,
                        context,
                        draft: native_plugin_ui_control_source_draft(control),
                        source_signature,
                        render_generation,
                        select_options: control.options.clone().unwrap_or_default(),
                    },
                );
            }
        }
        key
    }

    pub fn finish_surface_render(
        &mut self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        render_generation: u64,
    ) {
        if surface_kind == "connectionForm" {
            self.batch_tab_order
                .retain(|(_, generation, _)| *generation == render_generation);
        }
        self.controls.retain(|_, state| {
            state.context.plugin_id != plugin_id
                || state.context.surface_kind != surface_kind
                || state.context.surface_id != surface_id
                || state.render_generation == render_generation
        });
        self.clear_stale_focus();
    }

    pub fn remove_surface(&mut self, plugin_id: &str, surface_kind: &str, surface_id: &str) {
        // Destroying a surface drops its zeroizing drafts immediately instead
        // of retaining hidden password text until workspace shutdown.
        self.controls.retain(|_, state| {
            state.context.plugin_id != plugin_id
                || state.context.surface_kind != surface_kind
                || state.context.surface_id != surface_id
        });
        self.clear_stale_focus();
    }

    pub fn remove_plugin(&mut self, plugin_id: &str) {
        // Runtime deactivation invalidates every declarative surface for the plugin.
        self.controls
            .retain(|_, state| state.context.plugin_id != plugin_id);
        self.clear_stale_focus();
    }

    fn clear_stale_focus(&mut self) {
        self.batch_tab_order
            .retain(|(key, _, _)| self.controls.contains_key(key));
        self.text_areas.retain(|key, _| {
            self.controls.get(key).is_some_and(|state| {
                matches!(
                    state.context.control_kind.as_str(),
                    "textarea" | "codeEditor" | "code-editor"
                )
            })
        });
        self.data_views.retain(|key, _| {
            self.controls.get(key).is_some_and(|state| {
                matches!(
                    state.context.control_kind.as_str(),
                    "table" | "list" | "tree"
                )
            })
        });
        self.data_grids.retain(|key, _| {
            self.controls.get(key).is_some_and(|state| {
                matches!(
                    state.context.control_kind.as_str(),
                    "dataGrid" | "data-grid"
                )
            })
        });
        self.collapsed_sections
            .retain(|key, _| self.controls.contains_key(key));
        self.tree_expanded
            .retain(|key, _| self.controls.contains_key(key));
        self.split_sizes
            .retain(|key, _| self.controls.contains_key(key));
        self.scroll_handles
            .retain(|key, _| self.controls.contains_key(key));
        if self
            .active_split_drag
            .as_ref()
            .is_some_and(|drag| !self.controls.contains_key(&drag.control_key))
        {
            self.active_split_drag = None;
        }
        if self
            .open_menu
            .as_ref()
            .is_some_and(|menu| !self.controls.contains_key(&menu.control_key))
        {
            self.open_menu = None;
        }
        self.workbenches
            .retain(|key, _| self.controls.contains_key(key));
        self.select_anchors
            .retain(|(_, key), _| self.controls.contains_key(key));
        if self
            .focused_input
            .is_some_and(|key| !self.controls.contains_key(&key))
        {
            self.focused_input = None;
        }
        if self
            .open_select
            .is_some_and(|key| !self.controls.contains_key(&key))
        {
            self.open_select = None;
        }
    }

    pub fn context(&self, key: u64) -> Option<&NativePluginUiControlContext> {
        self.controls.get(&key).map(|state| &state.context)
    }

    pub fn text(&self, key: u64) -> Option<&str> {
        match &self.controls.get(&key)?.draft {
            NativePluginUiControlDraft::Text(value) => Some(value.as_str()),
            NativePluginUiControlDraft::Value(_) => None,
        }
    }

    pub fn value(&self, key: u64) -> Option<serde_json::Value> {
        let state = self.controls.get(&key)?;
        // JSON null is a selectable value. Only an untouched mixed choice has no selection.
        if state.mixed_choice && !state.explicit_assignment {
            return None;
        }
        match &state.draft {
            NativePluginUiControlDraft::Text(value) => {
                Some(serde_json::Value::String(value.to_string()))
            }
            NativePluginUiControlDraft::Value(value) => Some(value.clone()),
        }
    }

    pub fn text_mut(&mut self, key: u64) -> Option<&mut String> {
        match &mut self.controls.get_mut(&key)?.draft {
            NativePluginUiControlDraft::Text(value) => Some(value),
            NativePluginUiControlDraft::Value(_) => None,
        }
    }

    // A late slider or select event must not turn a newly mounted text draft
    // into a value event, bypassing the host's password approval path.
    pub fn commit_change(
        &mut self,
        key: u64,
        value: &serde_json::Value,
    ) -> Option<NativePluginUiControlContext> {
        let state = self.controls.get_mut(&key)?;
        let NativePluginUiControlDraft::Value(current) = &mut state.draft else {
            return None;
        };
        *current = value.clone();
        state.explicit_assignment |= state.mixed_choice;
        Some(state.context.clone())
    }

    pub fn set_value(&mut self, key: u64, value: serde_json::Value) -> bool {
        let Some(state) = self.controls.get_mut(&key) else {
            return false;
        };
        state.draft = NativePluginUiControlDraft::Value(value);
        true
    }

    pub(crate) fn split_size(
        &self,
        key: u64,
        default_size: f32,
        min_size: f32,
        max_size: f32,
    ) -> f32 {
        self.split_sizes
            .get(&key)
            .copied()
            .unwrap_or(default_size)
            .clamp(min_size, max_size)
    }

    pub(crate) fn reset_split_size(&mut self, key: u64) {
        self.split_sizes.remove(&key);
    }

    pub(crate) fn begin_split_drag(&mut self, drag: PluginSplitDrag) {
        self.active_split_drag = Some(drag);
    }

    pub(crate) fn is_dragging_split(&self) -> Option<bool> {
        self.active_split_drag.as_ref().map(|drag| drag.vertical)
    }

    pub(crate) fn update_split_drag(&mut self, position: Point<Pixels>) -> Option<f32> {
        let drag = self.active_split_drag.as_ref()?;
        let cursor = if drag.vertical {
            f32::from(position.y)
        } else {
            f32::from(position.x)
        };
        let next =
            (drag.start_size + (cursor - drag.start_pos)).clamp(drag.min_size, drag.max_size);
        let prev = self.split_sizes.insert(drag.control_key, next);
        (prev != Some(next)).then_some(next)
    }

    pub(crate) fn finish_split_drag(
        &mut self,
    ) -> Option<(Option<NativePluginUiControlContext>, f32)> {
        let drag = self.active_split_drag.take()?;
        let final_size = self
            .split_sizes
            .get(&drag.control_key)
            .copied()
            .unwrap_or(drag.start_size)
            .clamp(drag.min_size, drag.max_size);
        Some((drag.context, final_size))
    }

    pub(crate) fn scroll_handle(&mut self, key: u64) -> ScrollHandle {
        self.scroll_handles.entry(key).or_default().clone()
    }

    pub(crate) fn open_menu_overlay(&mut self, menu: PluginOpenMenu) {
        self.open_select = None;
        self.open_menu = Some(menu);
    }

    pub(crate) fn close_menu_overlay(&mut self) -> bool {
        self.open_menu.take().is_some()
    }
}

pub fn native_plugin_ui_control_key(context: &NativePluginUiControlContext) -> u64 {
    control_key(
        &context.plugin_id,
        &context.surface_kind,
        &context.surface_id,
        &context.section_id,
        &context.control_id,
    )
}

fn control_key(
    plugin_id: &str,
    surface_kind: &str,
    surface_id: &str,
    section_id: &str,
    control_id: &str,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    plugin_id.hash(&mut hasher);
    surface_kind.hash(&mut hasher);
    surface_id.hash(&mut hasher);
    section_id.hash(&mut hasher);
    control_id.hash(&mut hasher);
    hasher.finish()
}

fn native_plugin_ui_source_signature(value: Option<&serde_json::Value>) -> u64 {
    let mut hasher = DefaultHasher::new();
    serde_json::to_string(value.unwrap_or(&serde_json::Value::Null))
        .unwrap_or_default()
        .hash(&mut hasher);
    hasher.finish()
}

fn native_plugin_ui_control_source_draft(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> NativePluginUiControlDraft {
    if matches!(
        control.kind.as_str(),
        "text" | "password" | "number" | "searchBar" | "search-bar"
    ) {
        NativePluginUiControlDraft::Text(Zeroizing::new(native_plugin_control_value_label(control)))
    } else {
        NativePluginUiControlDraft::Value(control.value.clone().unwrap_or(serde_json::Value::Null))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativePluginSidebarPanelSelection {
    // Native keeps the selected plugin panel as data instead of encoding it in
    // a string key, but it represents Tauri's `plugin:<pluginId>:<panelId>`.
    pub plugin_id: String,
    pub panel_id: String,
}

/// Locale tag shared by plugin-facing surfaces: schema translation keys and
/// locale bundle file names inside plugin packages use the same tags.
pub fn native_plugin_locale_tag(locale: oxideterm_i18n::Locale) -> &'static str {
    use oxideterm_i18n::Locale;
    match locale {
        Locale::De => "de",
        Locale::En => "en",
        Locale::EsEs => "es-ES",
        Locale::FrFr => "fr-FR",
        Locale::Id => "id",
        Locale::It => "it",
        Locale::Ja => "ja",
        Locale::Ko => "ko",
        Locale::Pl => "pl",
        Locale::PtBr => "pt-BR",
        Locale::Ru => "ru",
        Locale::Tr => "tr",
        Locale::Uk => "uk",
        Locale::Vi => "vi",
        Locale::ZhCn => "zh-CN",
        Locale::ZhTw => "zh-TW",
    }
}

pub fn localize_native_plugin_schema(
    schema: &mut plugin_host::NativePluginDeclarativeUiSchema,
    locale: oxideterm_i18n::Locale,
) {
    let locale = native_plugin_locale_tag(locale);
    let Some(messages) = schema
        .translations
        .remove(locale)
        .or_else(|| schema.translations.remove("en"))
    else {
        return;
    };
    schema.translations.clear();

    fn text(value: &mut String, messages: &HashMap<String, String>) {
        if let Some(translated) = value.strip_prefix('@').and_then(|key| messages.get(key)) {
            value.clone_from(translated);
        }
    }

    fn dynamic(value: &mut serde_json::Value, messages: &HashMap<String, String>) {
        match value {
            serde_json::Value::String(s) => text(s, messages),
            serde_json::Value::Array(items) => {
                for item in items {
                    dynamic(item, messages);
                }
            }
            serde_json::Value::Object(items) => {
                for item in items.values_mut() {
                    dynamic(item, messages);
                }
            }
            _ => {}
        }
    }

    // Legacy controls allow translation tokens in nested data. Grid values
    // and lookup keys are literal, including strings that start with '@'.
    fn controls(
        items: &mut [plugin_host::NativePluginDeclarativeUiControl],
        messages: &HashMap<String, String>,
    ) {
        for c in items {
            text(&mut c.kind, messages);
            let grid = matches!(c.kind.as_str(), "dataGrid" | "data-grid");
            for s in [
                &mut c.discovery_use,
                &mut c.id,
                &mut c.label,
                &mut c.description,
                &mut c.placeholder,
                &mut c.icon,
                &mut c.tooltip,
                &mut c.variant,
                &mut c.tone,
                &mut c.size,
                &mut c.gap,
                &mut c.text,
                &mut c.language,
            ]
            .into_iter()
            .flatten()
            {
                text(s, messages);
            }
            for s in c.secret_scope.iter_mut().flatten() {
                text(s, messages);
            }
            if let Some(items) = &mut c.menu_items {
                for item in items {
                    text(&mut item.label, messages);
                    if let Some(shortcut) = &mut item.shortcut {
                        text(shortcut, messages);
                    }
                }
            }
            if let Some(series) = &mut c.series {
                for item in series {
                    text(&mut item.label, messages);
                }
            }
            if let Some(categories) = &mut c.categories {
                for category in categories {
                    text(category, messages);
                }
            }
            if let Some(unit) = &mut c.unit {
                text(unit, messages);
            }
            if !grid {
                for s in c.row_key.iter_mut().chain(c.columns.iter_mut().flatten()) {
                    text(s, messages);
                }
                for value in c.value.iter_mut().chain(c.rows.iter_mut().flatten()) {
                    dynamic(value, messages);
                }
            }
            for value in c.nodes.iter_mut().flatten() {
                dynamic(value, messages);
            }
            for option in c.options.iter_mut().flatten() {
                text(&mut option.label, messages);
                dynamic(&mut option.value, messages);
            }
            for column in c.column_defs.iter_mut().flatten() {
                if !grid {
                    text(&mut column.key, messages);
                }
                text(&mut column.label, messages);
                if let Some(style) = &mut column.style {
                    text(style, messages);
                }
            }
            controls(&mut c.children, messages);
        }
    }

    text(&mut schema.kind, &messages);
    for s in [&mut schema.title, &mut schema.description]
        .into_iter()
        .flatten()
    {
        text(s, &messages);
    }
    controls(&mut schema.controls, &messages);
    for section in &mut schema.sections {
        text(&mut section.id, &messages);
        for s in [&mut section.title, &mut section.description]
            .into_iter()
            .flatten()
        {
            text(s, &messages);
        }
        controls(&mut section.controls, &messages);
    }
}

pub fn native_plugin_ui_control_context(
    plugin_id: &str,
    surface_kind: &str,
    surface_id: &str,
    section_id: &str,
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> NativePluginUiControlContext {
    NativePluginUiControlContext {
        plugin_id: plugin_id.to_string(),
        surface_kind: surface_kind.to_string(),
        surface_id: surface_id.to_string(),
        section_id: section_id.to_string(),
        control_id: control.id.clone().unwrap_or_else(|| control.kind.clone()),
        control_kind: control.kind.clone(),
    }
}

pub fn native_plugin_button_options(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> oxideterm_gpui_ui::button::ButtonOptions {
    let variant = match control.variant.as_deref() {
        Some("secondary") => oxideterm_gpui_ui::button::ButtonVariant::Secondary,
        Some("outline") => oxideterm_gpui_ui::button::ButtonVariant::Outline,
        Some("ghost") => oxideterm_gpui_ui::button::ButtonVariant::Ghost,
        Some("destructive") => oxideterm_gpui_ui::button::ButtonVariant::Destructive,
        Some("link") => oxideterm_gpui_ui::button::ButtonVariant::Link,
        _ => oxideterm_gpui_ui::button::ButtonVariant::Default,
    };
    let size = match control.size.as_deref() {
        Some("small") => oxideterm_gpui_ui::button::ButtonSize::Sm,
        Some("large") => oxideterm_gpui_ui::button::ButtonSize::Lg,
        Some("icon") => oxideterm_gpui_ui::button::ButtonSize::Icon,
        _ => oxideterm_gpui_ui::button::ButtonSize::Default,
    };
    oxideterm_gpui_ui::button::ButtonOptions {
        variant,
        size,
        radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
        disabled: control.disabled || control.loading,
    }
}

pub fn native_plugin_button_icon_size(tokens: &ThemeTokens, size: Option<&str>) -> f32 {
    match size {
        Some("small") => tokens.metrics.ui_button_sm_height,
        Some("large") => tokens.metrics.ui_button_lg_height,
        _ => tokens.metrics.ui_button_icon_size,
    }
}

pub fn native_plugin_control_label(
    control: &plugin_host::NativePluginDeclarativeUiControl,
    fallback: &str,
) -> String {
    control
        .label
        .clone()
        .or_else(|| control.id.clone())
        .unwrap_or_else(|| fallback.to_string())
}

pub fn native_plugin_control_text(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> String {
    control
        .text
        .clone()
        .or_else(|| control.value.as_ref().map(native_plugin_ui_value_label))
        .unwrap_or_default()
}

fn native_plugin_control_value_label(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> String {
    control
        .value
        .as_ref()
        .map(native_plugin_ui_value_label)
        .unwrap_or_default()
}

fn native_plugin_ui_value_label(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(value) => value.clone(),
        serde_json::Value::Bool(value) => value.to_string(),
        serde_json::Value::Number(value) => value.to_string(),
        _ => serde_json::to_string(value).unwrap_or_default(),
    }
}

pub fn native_plugin_password_event_value(
    password: &str,
    raw_access_approved: bool,
) -> serde_json::Value {
    if raw_access_approved {
        // The owning plugin explicitly requested and received raw-credential
        // approval; this is the single plaintext handoff out of host UI state.
        serde_json::Value::String(password.to_string())
    } else {
        serde_json::json!({
            "present": !password.is_empty(),
            "redacted": true,
        })
    }
}
impl NativePluginUiState {
    pub fn text_area(&self, key: u64) -> Option<Entity<PluginTextArea>> {
        self.text_areas.get(&key).map(|(editor, _)| editor.clone())
    }
    pub fn retain_text_area(
        &mut self,
        key: u64,
        editor: Entity<PluginTextArea>,
        changes: Subscription,
    ) {
        self.text_areas.insert(key, (editor, changes));
    }
    pub fn toggle_select(&mut self, window: WindowId, key: u64) {
        self.select_window = Some(window);
        self.open_select = (self.open_select != Some(key)).then_some(key);
    }
    pub fn set_select_anchor(&mut self, window: WindowId, key: u64, anchor: OverlayAnchor) -> bool {
        let previous = self.select_anchors.insert((window, key), anchor);
        self.open_select == Some(key)
            && self.select_window == Some(window)
            && previous != Some(anchor)
    }
    pub fn select_anchor(&self, window: WindowId, key: u64) -> Option<OverlayAnchor> {
        if self.select_window != Some(window) {
            return None;
        }
        self.select_anchors.get(&(window, key)).copied()
    }
    pub(crate) fn workbench(&self, key: u64) -> Option<Entity<PluginTextWorkbench>> {
        self.workbenches.get(&key).cloned()
    }
    pub(crate) fn retain_workbench(&mut self, key: u64, view: Entity<PluginTextWorkbench>) {
        self.workbenches.insert(key, view);
    }
    pub fn select_options(
        &self,
        key: u64,
    ) -> Option<&[plugin_host::NativePluginDeclarativeUiOption]> {
        Some(&self.controls.get(&key)?.select_options)
    }
    pub fn is_collapsed(&mut self, key: u64, default_collapsed: bool) -> bool {
        *self
            .collapsed_sections
            .entry(key)
            .or_insert(default_collapsed)
    }

    pub fn toggle_collapsed(&mut self, key: u64, default_collapsed: bool) -> bool {
        let entry = self
            .collapsed_sections
            .entry(key)
            .or_insert(default_collapsed);
        *entry = !*entry;
        *entry
    }

    pub fn tree_expanded_nodes(
        &mut self,
        key: u64,
        nodes: Option<&[serde_json::Value]>,
    ) -> HashSet<String> {
        let entry = self.tree_expanded.entry(key).or_insert_with(|| {
            let mut initial = HashSet::new();
            fn collect(items: &[serde_json::Value], out: &mut HashSet<String>) {
                for item in items {
                    if item
                        .get("expanded")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false)
                        && let Some(id) = item.get("id").and_then(serde_json::Value::as_str)
                    {
                        out.insert(id.to_string());
                    }
                    if let Some(children) =
                        item.get("children").and_then(serde_json::Value::as_array)
                    {
                        collect(children, out);
                    }
                }
            }
            if let Some(nodes) = nodes {
                collect(nodes, &mut initial);
            }
            initial
        });
        entry.clone()
    }

    pub fn toggle_tree_node(&mut self, key: u64, node_id: &str) -> bool {
        let expanded = self.tree_expanded.entry(key).or_default();
        if expanded.contains(node_id) {
            expanded.remove(node_id);
            false
        } else {
            expanded.insert(node_id.to_string());
            true
        }
    }

    pub fn data_focus(&self, key: u64) -> Option<FocusHandle> {
        self.data_views.get(&key).map(|data| data.focus.clone())
    }
    pub fn native_plugin_data_view(
        &mut self,
        context: NativePluginUiControlContext,
        schema: &Arc<plugin_host::NativePluginDeclarativeUiSchema>,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
        tokens: &ThemeTokens,
        cx: &mut App,
    ) -> (
        Option<u64>,
        ListState,
        Arc<Vec<serde_json::Value>>,
        serde_json::Value,
    ) {
        let row_height = if control.kind == "table" {
            oxideterm_gpui_ui::TauriTableMetrics::from_tokens(tokens).row_min_height
        } else {
            tokens.metrics.ui_button_sm_height + tokens.spacing.one
        };
        let spec = TauriVirtualListSpec::new(px(row_height), NATIVE_PLUGIN_UI_LIST_OVERSCAN);
        // Existing id-less display tables remain valid; stable state is opt-in by ID.
        if control.id.is_none() {
            let rows = Arc::new(control.rows.clone().unwrap_or_default());
            return (
                None,
                tauri_virtual_list_state(rows.len(), ListAlignment::Top, spec),
                rows,
                serde_json::Value::Null,
            );
        }
        let rows_slice = control
            .rows
            .as_deref()
            .map(|rows| (rows.as_ptr() as usize, rows.len()));
        let existing_key = native_plugin_ui_control_key(&context);
        let focus = self
            .data_focus(existing_key)
            .unwrap_or_else(|| cx.focus_handle());
        let key = self.sync_control(context, control, generation);
        let (list, rows) = if let Some(data) = self.data_views.get_mut(&key) {
            if !data.matches_source(schema, rows_slice) {
                let rows = Arc::new(control.rows.clone().unwrap_or_default());
                data.update_rows(rows, control.row_key.as_deref());
                data.source_schema = Some(Arc::downgrade(schema));
                data.source_rows_slice = rows_slice;
            }
            (data.list.clone(), data.rows.clone())
        } else {
            let rows = Arc::new(control.rows.clone().unwrap_or_default());
            let list = tauri_virtual_list_state(rows.len(), ListAlignment::Top, spec);
            self.data_views.insert(
                key,
                NativePluginDataState {
                    list: list.clone(),
                    rows: rows.clone(),
                    focus,
                    source_schema: Some(Arc::downgrade(schema)),
                    source_rows_slice: rows_slice,
                },
            );
            (list, rows)
        };
        let mut selected = self.value(key).unwrap_or(serde_json::Value::Null);
        if control.selectable
            && !rows.iter().any(|row| {
                control.row_key.as_ref().and_then(|field| row.get(field)) == Some(&selected)
            })
        {
            selected = serde_json::Value::Null;
            self.set_value(key, selected.clone());
        }
        (Some(key), list, rows, selected)
    }
}
