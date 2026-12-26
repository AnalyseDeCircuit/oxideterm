// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Pane-local chip state, one shared overlay, and localized toolbar presentation.
use super::{PluginWorkspaceEntity, plugin_host, plugin_ui};
use gpui::{AnyWindowHandle, Context, SharedString};
use oxideterm_gpui_terminal::TerminalToolbarActionSpec;
use oxideterm_i18n::Locale;
use oxideterm_workspace::PaneId;
use std::{collections::HashMap, fs, path::Path};

/// `toolbar.overlayClosed` reason: the pane keeps its overlay membership and
/// the host opens the card again in this same event batch (focus handover),
/// so the plugin may keep per-pane card state instead of tearing it down.
const OVERLAY_CLOSED_REASON_REBOUND: &str = "rebound";
/// `toolbar.overlayClosed` reason: the pane genuinely left the overlay
/// (released the state, closed the card, or the pane closed), so the plugin
/// should drop any per-pane card state it kept.
const OVERLAY_CLOSED_REASON_RELEASED: &str = "released";

/// Overlay membership registered by the pane whose toolbar state declares
/// `overlay`. Several panes may hold membership at once; the single physical
/// card binds to whichever member is the active pane. The host owns the
/// binding transitions, the render gate, the card chrome, and the visibility
/// events; the plugin owns the card content and every semantic attached to
/// the state id.
#[derive(Clone)]
pub struct PluginOverlayAnchor {
    pub plugin_id: String,
    pub action_id: String,
    pub pane_id: PaneId,
    pub window: Option<gpui::AnyWindowHandle>,
    /// Whether `toolbar.overlayOpened` is outstanding for this member, i.e.
    /// it currently holds the card. Only the bound member can hold the card,
    /// so at most one member is opened at a time; focus changes rebind the
    /// card through a closed/opened pair while losing focus to a non-member
    /// pane only hides the holder.
    pub opened: bool,
    /// Last visibility delivered to the plugin, independent of open/close.
    pub visible: bool,
}

pub struct ToolbarChanged;
impl gpui::EventEmitter<ToolbarChanged> for PluginWorkspaceEntity {}

pub enum ToolbarEffect {
    Runtime(String),
    Event {
        plugin_id: String,
        name: &'static str,
        payload: serde_json::Value,
    },
}

#[derive(Clone, Copy)]
pub struct OverlayFocus {
    pub pane: Option<PaneId>,
    pub visible_window: Option<AnyWindowHandle>,
}

impl PluginOverlayAnchor {
    fn close(&mut self, reason: &str) -> ToolbarEffect {
        self.opened = false;
        self.visible = false;
        ToolbarEffect::Event {
            plugin_id: self.plugin_id.clone(),
            name: plugin_host::NATIVE_PLUGIN_TOOLBAR_OVERLAY_CLOSED_EVENT,
            payload: serde_json::json!({"actionId":self.action_id,"paneId":self.pane_id.0,"reason":reason}),
        }
    }
}

#[derive(Default)]
struct ActionState {
    by_pane: HashMap<PaneId, String>,
    engaged: usize,
}

impl ActionState {
    fn set(&mut self, pane: PaneId, state: &str, default: &str) -> bool {
        if self.by_pane.get(&pane).is_some_and(|old| old == state) {
            return false;
        }
        if self
            .by_pane
            .insert(pane, state.to_owned())
            .is_some_and(|old| old != default)
        {
            self.engaged -= 1;
        }
        self.engaged += usize::from(state != default);
        true
    }
}

#[derive(Default)]
pub(super) struct Toolbar {
    members: HashMap<PaneId, PluginOverlayAnchor>,
    holder: Option<PaneId>,
    states: HashMap<String, HashMap<String, ActionState>>,
    labels: Vec<ChipLabels>,
    locale: Option<Locale>,
    pending_refresh: bool,
}

// Keep only strings referenced by actions, never a whole translation file.
#[derive(PartialEq)]
struct ChipLabels {
    id: SharedString,
    labels: Vec<String>,
    fallback: String,
    disabled_hint: Option<String>,
    enabled: bool,
}
impl PluginWorkspaceEntity {
    pub fn toolbar_definition(
        &self,
        plugin_id: &str,
        action_id: &str,
    ) -> Option<&plugin_host::NativePluginTerminalToolbarActionDef> {
        self.registry
            .contributions()
            .terminal_toolbar_actions
            .iter()
            .find(|a| a.plugin_id == plugin_id && a.definition.id == action_id)
            .map(|a| &a.definition)
    }
    pub fn toolbar_state(&self, plugin: &str, action: &str, pane: PaneId) -> Option<&String> {
        self.toolbar
            .states
            .get(plugin)?
            .get(action)?
            .by_pane
            .get(&pane)
    }
    pub fn overlay_members(&self) -> &HashMap<PaneId, PluginOverlayAnchor> {
        &self.toolbar.members
    }

    pub fn toolbar_engaged(&self, plugin: &str) -> bool {
        self.toolbar
            .states
            .get(plugin)
            .is_some_and(|actions| actions.values().any(|action| action.engaged > 0))
    }
    /// Check the live declaration before touching state. A second report
    /// still participates in overlay handoff even if its chip did not change.
    pub fn report_toolbar_state(
        &mut self,
        plugin: &str,
        action: &str,
        pane: PaneId,
        state: &str,
    ) -> Option<(bool, bool)> {
        let def = self.toolbar_definition(plugin, action)?;
        let overlay = def.states.iter().any(|s| s.id == state && s.overlay);
        let displaced = overlay
            && self
                .toolbar
                .members
                .get(&pane)
                .is_some_and(|member| member.plugin_id != plugin || member.action_id != action);
        if self
            .toolbar_state(plugin, action, pane)
            .is_some_and(|old| old == state)
        {
            return Some((displaced, overlay));
        }
        let default = def.default_state.clone();
        self.record_toolbar_state(plugin, action, pane, state, &default);
        Some((true, overlay))
    }

    pub fn record_toolbar_state(
        &mut self,
        plugin: &str,
        action: &str,
        pane: PaneId,
        state: &str,
        default: &str,
    ) -> bool {
        self.toolbar
            .states
            .entry(plugin.to_owned())
            .or_default()
            .entry(action.to_owned())
            .or_default()
            .set(pane, state, default)
    }
    pub(super) fn invalidate_toolbar(&mut self, cx: &mut Context<Self>) {
        let entries = &self.registry.contributions().terminal_toolbar_actions;
        let mut definitions = HashMap::new();
        if !self.toolbar.states.is_empty() {
            for entry in entries {
                definitions
                    .entry((entry.plugin_id.as_str(), entry.definition.id.as_str()))
                    .or_insert(&entry.definition);
            }
        }
        self.toolbar.members.retain(|pane, member| {
            let state = self
                .toolbar
                .states
                .get(&member.plugin_id)
                .and_then(|actions| actions.get(&member.action_id))
                .and_then(|states| states.by_pane.get(pane));
            definitions
                .get(&(member.plugin_id.as_str(), member.action_id.as_str()))
                .is_some_and(|def| def.states.iter().any(|s| s.overlay && Some(&s.id) == state))
        });
        self.toolbar.holder = self
            .toolbar
            .holder
            .filter(|pane| self.toolbar.members.contains_key(pane));
        self.toolbar.states.retain(|plugin, actions| {
            actions.retain(|id, state| {
                let Some(definition) = definitions.get(&(plugin.as_str(), id.as_str())) else {
                    return false;
                };
                state.engaged = state
                    .by_pane
                    .values()
                    .filter(|value| **value != definition.default_state)
                    .count();
                true
            });
            !actions.is_empty()
        });
        // Even an in-place reinstall of the same version may change its labels.
        self.toolbar.pending_refresh |= !self.toolbar.labels.is_empty() || !entries.is_empty();
        self.toolbar.locale = None;
        if self.toolbar.pending_refresh {
            cx.emit(ToolbarChanged);
        }
    }

    fn prepare_toolbar(&mut self, locale: Locale) {
        let entries = &self.registry.contributions().terminal_toolbar_actions;
        let mut plugins = HashMap::new();
        for entry in entries {
            plugins
                .entry(entry.plugin_id.as_str())
                .or_insert((None, false));
        }
        if !plugins.is_empty() {
            for plugin in self.registry.plugins() {
                if let Some((first, enabled)) = plugins.get_mut(plugin.manifest.id.as_str()) {
                    first.get_or_insert(plugin);
                    *enabled = *enabled || plugin_host::native_plugin_process_activatable(plugin);
                }
            }
        }
        if self.toolbar.locale == Some(locale) {
            for (labels, entry) in self.toolbar.labels.iter_mut().zip(entries) {
                let enabled = plugins[entry.plugin_id.as_str()].1;
                self.toolbar.pending_refresh |= labels.enabled != enabled;
                labels.enabled = enabled;
            }
            return;
        }
        let tag = plugin_ui::native_plugin_locale_tag(locale);
        let mut bundles = HashMap::new();
        let labels = entries
            .iter()
            .map(|entry| {
                let (plugin, enabled) = plugins[entry.plugin_id.as_str()];
                let bundle = bundles.entry(entry.plugin_id.as_str()).or_insert_with(|| {
                    plugin
                        .and_then(|p| {
                            Some(load_plugin_locale_bundle(
                                &p.install_dir,
                                p.manifest.locales.as_deref()?,
                                tag,
                            ))
                        })
                        .unwrap_or_default()
                });
                let label = |key: &str| bundle.get(key).cloned().unwrap_or_else(|| key.to_owned());
                let def = &entry.definition;
                let prefix = label(&def.label_key);
                ChipLabels {
                    id: format!("{}:{}", entry.plugin_id, def.id).into(),
                    labels: def
                        .states
                        .iter()
                        .map(|state| format!("{} {}", prefix, label(&state.label_key)))
                        .collect(),
                    fallback: format!(
                        "{} {}",
                        prefix,
                        label(
                            def.states
                                .iter()
                                .find(|s| s.id == def.default_state)
                                .map_or(def.label_key.as_str(), |s| s.label_key.as_str())
                        )
                    ),
                    disabled_hint: def.disabled_hint_key.as_deref().map(label),
                    enabled,
                }
            })
            .collect::<Vec<_>>();
        // Initial pane registration already receives the new labels directly.
        self.toolbar.pending_refresh |=
            self.toolbar.locale.is_some() && self.toolbar.labels != labels;
        self.toolbar.labels = labels;
        self.toolbar.locale = Some(locale);
    }

    pub fn take_toolbar_refresh(&mut self, locale: Locale) -> bool {
        self.prepare_toolbar(locale);
        std::mem::take(&mut self.toolbar.pending_refresh)
    }

    pub fn pane_toolbar_specs(
        &mut self,
        pane: PaneId,
        locale: Locale,
    ) -> Vec<TerminalToolbarActionSpec> {
        if self.toolbar.locale != Some(locale) {
            self.prepare_toolbar(locale);
        }
        self.toolbar_specs(pane)
    }

    pub fn toolbar_specs(&self, pane: PaneId) -> Vec<TerminalToolbarActionSpec> {
        self.registry
            .contributions()
            .terminal_toolbar_actions
            .iter()
            .zip(&self.toolbar.labels)
            .map(|(entry, labels)| {
                let def = &entry.definition;
                let state = self.toolbar_state(&entry.plugin_id, &def.id, pane);
                let label = state
                    .and_then(|id| def.states.iter().position(|s| s.id == *id))
                    .and_then(|index| labels.labels.get(index))
                    .unwrap_or(&labels.fallback);
                TerminalToolbarActionSpec {
                    id: labels.id.clone(),
                    label: label.clone(),
                    enabled: labels.enabled,
                    active: state.is_some_and(|id| id != &def.default_state),
                    disabled_hint: if labels.enabled {
                        None
                    } else {
                        labels.disabled_hint.clone()
                    },
                }
            })
            .collect()
    }
}

impl Toolbar {
    fn release(
        &mut self,
        pane: PaneId,
        effects: &mut Vec<ToolbarEffect>,
    ) -> Option<PluginOverlayAnchor> {
        let mut member = self.members.remove(&pane)?;
        if member.opened {
            self.holder = None;
            effects.push(member.close(OVERLAY_CLOSED_REASON_RELEASED));
        }
        Some(member)
    }

    fn sync_focus(&mut self, focus: OverlayFocus, effects: &mut Vec<ToolbarEffect>) {
        // Moving to a non-member hides the card without relinquishing ownership.
        if let Some(pane) = focus.pane.filter(|id| self.members.contains_key(id))
            && self.holder != Some(pane)
        {
            if let Some(old) = self.holder.and_then(|id| self.members.get_mut(&id)) {
                effects.push(old.close(OVERLAY_CLOSED_REASON_REBOUND));
            }
            self.holder = Some(pane);
            if let Some(member) = self.members.get_mut(&pane) {
                member.opened = true;
                effects.push(ToolbarEffect::Event {
                    plugin_id: member.plugin_id.clone(),
                    name: plugin_host::NATIVE_PLUGIN_TOOLBAR_OVERLAY_OPENED_EVENT,
                    payload: serde_json::json!({"actionId":member.action_id,"paneId":pane.0}),
                });
            }
        }
        let Some(member) = self.holder.and_then(|id| self.members.get_mut(&id)) else {
            return;
        };
        let visible = focus.pane == Some(member.pane_id)
            && member.window.is_some()
            && member.window == focus.visible_window;
        if member.visible != visible {
            member.visible = visible;
            effects.push(ToolbarEffect::Event {
                plugin_id: member.plugin_id.clone(),
                name: plugin_host::NATIVE_PLUGIN_TOOLBAR_OVERLAY_VISIBILITY_CHANGED_EVENT,
                payload: serde_json::json!({
                    "actionId": member.action_id,
                    "paneId": member.pane_id.0,
                    "visible": visible,
                }),
            });
        }
    }
}

impl PluginWorkspaceEntity {
    pub fn sync_overlay_focus(&mut self, focus: OverlayFocus) -> Vec<ToolbarEffect> {
        let mut effects = Vec::new();
        self.toolbar.sync_focus(focus, &mut effects);
        effects
    }
    pub fn update_overlay(
        &mut self,
        plugin: &str,
        action: &str,
        overlay: bool,
        pane: PaneId,
        window: Option<AnyWindowHandle>,
        focus: OverlayFocus,
    ) -> Vec<ToolbarEffect> {
        let mut effects = Vec::new();
        let owns = self
            .toolbar
            .members
            .get(&pane)
            .is_some_and(|m| m.plugin_id == plugin && m.action_id == action);
        if !overlay {
            if owns {
                self.toolbar.release(pane, &mut effects);
            }
            effects.push(ToolbarEffect::Runtime(plugin.to_owned()));
            return effects;
        }
        let mut displaced = None;
        if !owns {
            if let Some(old) = self.toolbar.release(pane, &mut effects) {
                if let Some(def) = self.toolbar_definition(&old.plugin_id, &old.action_id) {
                    let default = def.default_state.clone();
                    self.record_toolbar_state(
                        &old.plugin_id,
                        &old.action_id,
                        pane,
                        &default,
                        &default,
                    );
                }
                if old.plugin_id != plugin {
                    displaced = Some(old.plugin_id);
                }
            }
            self.toolbar.members.insert(
                pane,
                PluginOverlayAnchor {
                    plugin_id: plugin.into(),
                    action_id: action.into(),
                    pane_id: pane,
                    window,
                    opened: false,
                    visible: false,
                },
            );
        }
        // The old owner must receive close before stopping; start the new owner before open.
        effects.push(ToolbarEffect::Runtime(plugin.into()));
        self.toolbar.sync_focus(focus, &mut effects);
        if let Some(previous) = displaced {
            effects.push(ToolbarEffect::Runtime(previous));
        }
        effects
    }
    pub fn close_toolbar_pane(&mut self, pane: PaneId, focus: OverlayFocus) -> Vec<ToolbarEffect> {
        let mut effects = Vec::new();
        self.toolbar.release(pane, &mut effects);
        let entries = &self.registry.contributions().terminal_toolbar_actions;
        self.toolbar.states.retain(|plugin, actions| {
            let mut affected = false;
            actions.retain(|id, state| {
                if let Some(value) = state.by_pane.remove(&pane) {
                    affected = true;
                    if entries.iter().any(|e| {
                        e.plugin_id == *plugin
                            && e.definition.id == *id
                            && e.definition.default_state != value
                    }) {
                        state.engaged -= 1;
                    }
                }
                !state.by_pane.is_empty()
            });
            if affected {
                effects.push(ToolbarEffect::Runtime(plugin.clone()));
            }
            !actions.is_empty()
        });
        self.toolbar.sync_focus(focus, &mut effects);
        effects
    }
}

/// Reads one plugin's locale bundle for the current app locale. The chip must
/// render while the plugin runtime is stopped, so the host reads the package
/// files directly instead of asking the plugin process; a missing tag file
/// falls back to English and an absent bundle leaves raw keys visible.
fn load_plugin_locale_bundle(
    install_dir: &Path,
    locales_dir: &str,
    tag: &str,
) -> HashMap<String, String> {
    let dir = install_dir.join(locales_dir);
    for candidate in [tag, "en"] {
        let Ok(text) = fs::read_to_string(dir.join(format!("{candidate}.json"))) else {
            continue;
        };
        return parse_plugin_locale_bundle(&text);
    }
    HashMap::new()
}

fn parse_plugin_locale_bundle(text: &str) -> HashMap<String, String> {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| match value {
            serde_json::Value::Object(map) => Some(map),
            _ => None,
        })
        .map(|object| {
            object
                .into_iter()
                .filter_map(|(key, value)| match value {
                    serde_json::Value::String(text) => Some((key, text)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn load_plugin_locale_bundle_prefers_current_tag_and_falls_back_to_english(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::AppContext;
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let id = "com.example.demo";
        let root = plugin_host::native_plugins_dir(&settings).join(id);
        let locales = root.join("locales");
        std::fs::create_dir_all(&locales).unwrap();
        std::fs::write(
            locales.join("zh-CN.json"),
            r#"{"toolbarButton":"演示模式","toolbarModeOff":"关闭"}"#,
        )
        .unwrap();
        std::fs::write(
            locales.join("en.json"),
            r#"{"toolbarButton":"Demo Mode","toolbarModeOff":"Off"}"#,
        )
        .unwrap();

        let zh = load_plugin_locale_bundle(&root, "locales", "zh-CN");
        assert_eq!(
            zh.get("toolbarButton").map(String::as_str),
            Some("演示模式")
        );
        assert_eq!(zh.get("toolbarModeOff").map(String::as_str), Some("关闭"));

        let missing_tag = load_plugin_locale_bundle(&root, "locales", "fr-FR");
        assert_eq!(
            missing_tag.get("toolbarButton").map(String::as_str),
            Some("Demo Mode")
        );

        assert!(load_plugin_locale_bundle(&root, "absent", "zh-CN").is_empty());

        let manifest = serde_json::json!({
            "id":id, "name":"Demo", "version":"1.0.0", "locales":"locales",
            "contributes":{"terminalToolbar":[{"id":"mode","labelKey":"toolbarButton",
                "defaultState":"off","states":[{"id":"off","labelKey":"toolbarModeOff"},
                                                {"id":"on","labelKey":"On"}]}]}
        });
        fs::write(root.join("plugin.json"), manifest.to_string()).unwrap();
        let mut registry = plugin_host::NativePluginRegistry::discover(&settings);
        registry.set_plugin_enabled(id, true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let entity = cx.new(|cx| PluginWorkspaceEntity::new(runtime.into(), registry, cx));
        entity.update(cx, |plugins, cx| {
            let first = PaneId(1);
            let second = PaneId(2);
            assert_eq!(
                plugins.pane_toolbar_specs(first, Locale::ZhCn)[0].label,
                "演示模式 关闭"
            );
            // A warm pane must not re-read a file changed behind the registry's back.
            fs::write(
                locales.join("zh-CN.json"),
                r#"{"toolbarButton":"新版","toolbarModeOff":"关"}"#,
            )
            .unwrap();
            plugins
                .report_toolbar_state(id, "mode", first, "on")
                .unwrap();
            assert_eq!(
                plugins.pane_toolbar_specs(first, Locale::ZhCn)[0].label,
                "演示模式 On"
            );
            assert_eq!(
                plugins.pane_toolbar_specs(second, Locale::ZhCn)[0].label,
                "演示模式 关闭"
            );
            assert!(!plugins.take_toolbar_refresh(Locale::ZhCn));
            plugins.replace_registry(plugin_host::NativePluginRegistry::discover(&settings), cx);
            assert!(plugins.take_toolbar_refresh(Locale::ZhCn));
            assert_eq!(plugins.toolbar_specs(first)[0].label, "新版 On");
            assert_eq!(plugins.toolbar_specs(second)[0].label, "新版 关");
            assert!(plugins.take_toolbar_refresh(Locale::FrFr));
            assert_eq!(plugins.toolbar_specs(second)[0].label, "Demo Mode Off");
        });
    }
}
