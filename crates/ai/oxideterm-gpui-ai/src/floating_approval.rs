use std::{collections::HashSet, fmt, rc::Rc, sync::Arc};

use gpui::{App, Context, Entity, Render, SharedString, Window, div, prelude::*, px, rgb, svg};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonSize, ButtonVariant, IconButtonOptions, button_with, icon_button,
    },
    icons::LucideIcon,
    scroll::ScrollableElement,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use serde_json::Value;
use zeroize::{Zeroize, Zeroizing};

use super::AiWorkspaceEntity;

const MAX_FLOATING_PREVIEW_CHARS: usize = 4096;

#[derive(Clone, Eq, PartialEq)]
pub struct FloatingApprovalItem {
    pub generation: u64,
    pub tool_call_id: String,
    pub conversation_id: String,
    pub conversation_title: String,
    pub agent_run_id: Option<String>,
    pub target_label: Option<String>,
    pub tool_name: String,
    pub preview_text: String,
    pub preview_truncated: bool,
    pub terminal_enter: Option<bool>,
    /// Boolean live approvals can be decided inline; multi-choice selectors still use the AI panel.
    pub can_approve_inline: bool,
}

impl Drop for FloatingApprovalItem {
    fn drop(&mut self) {
        self.preview_text.zeroize();
    }
}

impl fmt::Debug for FloatingApprovalItem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FloatingApprovalItem")
            .field("generation", &self.generation)
            .field("preview_truncated", &self.preview_truncated)
            .field("can_approve_inline", &self.can_approve_inline)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct ExternalFloatingApproval {
    pub id: String,
    pub title: String,
    pub source_badge: String,
    pub target_label: Option<String>,
    pub tool_name: String,
    pub preview_text: Option<Arc<Zeroizing<String>>>,
    pub detail_lines: Vec<Zeroizing<String>>,
    pub approve_label: String,
    pub reject_label: String,
}

impl fmt::Debug for ExternalFloatingApproval {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExternalFloatingApproval")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("source_badge", &self.source_badge)
            .field("target_label", &self.target_label)
            .field("tool_name", &self.tool_name)
            .field(
                "preview_text",
                &self.preview_text.as_ref().map(|_| "[REDACTED]"),
            )
            .field("detail_lines_count", &self.detail_lines.len())
            .finish()
    }
}

type ApprovalKey = (u64, String);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum FloatingKey {
    Ai(ApprovalKey),
    External(String),
}

enum FloatingEntry {
    Ai(FloatingApprovalItem),
    External(ExternalFloatingApproval),
}

impl FloatingEntry {
    fn key(&self) -> FloatingKey {
        match self {
            Self::Ai(item) => FloatingKey::Ai((item.generation, item.tool_call_id.clone())),
            Self::External(item) => FloatingKey::External(item.id.clone()),
        }
    }
}

impl AiWorkspaceEntity {
    fn approval_keys(&self) -> impl Iterator<Item = &ApprovalKey> {
        self.pending_tool_approvals
            .keys()
            .chain(self.pending_acp_permission_choices.keys())
            .chain(self.pending_tool_candidate_selections.keys())
    }

    pub fn pending_background_approvals(
        &self,
        ai_sidebar_visible: bool,
    ) -> Vec<FloatingApprovalItem> {
        let mut keys: Vec<_> = self.approval_keys().collect();
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter()
            .filter_map(|key| self.background_approval(key, ai_sidebar_visible))
            .collect()
    }

    fn background_approval(
        &self,
        key: &ApprovalKey,
        ai_sidebar_visible: bool,
    ) -> Option<FloatingApprovalItem> {
        let (generation, id) = key;
        let run = self.chat_stream_runs.get(generation)?;
        let chat = self.conversation_state();
        let agent_id = run.agent.as_ref().map(|agent| &agent.run_id);
        if ai_sidebar_visible
            && chat.active_conversation_id.as_ref() == Some(&run.conversation_id)
            && agent_id.is_none_or(|id| self.agents.detail.as_ref() == Some(id))
        {
            return None;
        }

        let conversation = chat
            .conversations
            .iter()
            .find(|c| c.id == run.conversation_id);
        let record = agent_id.and_then(|id| self.agents.records.get(id));
        let call = record
            .into_iter()
            .flat_map(|r| r.messages.iter().rev())
            .chain(
                conversation
                    .into_iter()
                    .flat_map(|c| c.messages.iter().rev()),
            )
            .filter(|message| message.id == run.assistant_id)
            .flat_map(|message| message.tool_calls.iter().rev())
            .find(|call| {
                call["id"].as_str() == Some(id.as_str())
                    && call["approvalGeneration"]
                        .as_u64()
                        .is_none_or(|g| g == *generation)
            });
        let field = |name: &str| {
            let call = call?;
            call.get(name).or_else(|| call.get("function")?.get(name))
        };
        let runtime = self.tool_approval_previews.get(key);
        let arguments = runtime
            .map(|preview| preview.as_str())
            .or_else(|| field("arguments").and_then(Value::as_str));
        let parsed = arguments.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let value = parsed
            .as_ref()
            .or_else(|| field("arguments").filter(|v| arguments.is_none() && !v.is_null()));
        let target_label = value
            .and_then(target)
            .or_else(|| call.and_then(target))
            .map(oxideterm_ai::sanitize_for_persistence)
            .or_else(|| {
                let labels = &record?.target_labels;
                (!labels.is_empty()).then(|| {
                    labels
                        .iter()
                        .map(|label| label.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
            });
        let tool_name = field("name").and_then(Value::as_str).unwrap_or(id);
        let (payload, terminal_enter) = value
            .and_then(|v| terminal_input_preview(tool_name, v))
            .unwrap_or_else(|| {
                let text = match value {
                    Some(Value::Null) => String::new(),
                    Some(Value::String(text)) => text.clone(),
                    Some(Value::Array(values)) if values.is_empty() => String::new(),
                    Some(value) => execution_payload(value, target_label.as_deref()),
                    None => arguments.unwrap_or_default().to_owned(),
                };
                (Zeroizing::new(text), None)
            });
        let (preview_text, preview_truncated) = if runtime.is_some() {
            bounded_preview(&payload)
        } else {
            bounded_preview(&oxideterm_ai::sanitize_for_persistence(&payload))
        };
        // Persisted calls can omit the command or file contents even when a path remains.
        let history_only = runtime.is_none() && field("approvalGeneration").is_some();
        Some(FloatingApprovalItem {
            generation: *generation,
            tool_call_id: id.clone(),
            conversation_id: run.conversation_id.clone(),
            conversation_title: conversation.map(|c| c.title.clone()).unwrap_or_default(),
            agent_run_id: agent_id.map(ToString::to_string),
            target_label,
            tool_name: tool_name.to_owned(),
            terminal_enter,
            preview_text,
            preview_truncated,
            can_approve_inline: !history_only
                && self.pending_tool_approvals.contains_key(key)
                && !self.pending_acp_permission_choices.contains_key(key)
                && !self.pending_tool_candidate_selections.contains_key(key),
        })
    }
}

pub(crate) fn terminal_input_preview(
    tool_name: &str,
    args: &Value,
) -> Option<(Zeroizing<String>, Option<bool>)> {
    if tool_name != "send_terminal_input" {
        return None;
    }
    if let Some(key) = args.get("key").and_then(Value::as_str) {
        let bytes = oxideterm_ai::terminal_observation::ai_terminal_input_payload(args);
        return Some((Zeroizing::new(format!("{key} ({bytes:02X?})")), None));
    }
    let enter = args
        .get("append_enter")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = args.get("text").and_then(Value::as_str).unwrap_or_default();
    if text.is_empty() && !enter {
        return None;
    }
    Some((Zeroizing::new(format!("{text:?}")), Some(enter)))
}

pub(crate) fn enter_label(enter: bool) -> &'static str {
    if enter {
        "ai.floating_approval.append_enter"
    } else {
        "ai.floating_approval.no_enter"
    }
}

fn target(value: &Value) -> Option<&str> {
    ["target_label", "targetLabel", "host", "hostname", "target"]
        .into_iter()
        .find_map(|key| value.get(key)?.as_str().filter(|s| !s.trim().is_empty()))
}

fn is_internal_runtime_handle_field(key: &str, value: &Value) -> bool {
    matches!(
        key,
        "handle_id"
            | "handleId"
            | "session_id"
            | "sessionId"
            | "node_id"
            | "nodeId"
            | "tab_id"
            | "tabId"
            | "pane_id"
            | "paneId"
            | "connection_id"
            | "connectionId"
    ) || value
        .as_str()
        .is_some_and(|text| text.trim() == "[REDACTED_RUNTIME_HANDLE]")
}

fn format_object_fields(fields: &serde_json::Map<String, Value>) -> Vec<String> {
    fields
        .iter()
        .filter(|(key, value)| !is_internal_runtime_handle_field(key, value))
        .map(|(key, value)| match value {
            Value::String(text) if !text.contains('\n') => format!("{key}: {text}"),
            _ => format!("{key}: {value}"),
        })
        .collect()
}

fn execution_payload(value: &Value, shown_target: Option<&str>) -> String {
    let Some(object) = value.as_object() else {
        return value.to_string();
    };
    let mut rest = object.clone();
    rest.retain(|key, value| !is_internal_runtime_handle_field(key, value));
    // Avoid duplicating display-only target labels already shown in the card badge.
    if let Some(shown) = shown_target {
        for key in ["target_label", "targetLabel"] {
            if rest.get(key).and_then(Value::as_str) == Some(shown) {
                rest.remove(key);
            }
        }
    }
    for key in [
        "command",
        "path",
        "remote_path",
        "local_path",
        "url",
        "query",
    ] {
        if let Some(text) = rest.get(key).and_then(Value::as_str).map(str::to_owned) {
            rest.remove(key);
            let extra = format_object_fields(&rest);
            if extra.is_empty() {
                return text;
            }
            let mut lines = vec![text];
            lines.extend(extra);
            return lines.join("\n");
        }
    }
    if rest.is_empty() {
        return String::new();
    }
    format_object_fields(&rest).join("\n")
}

fn bounded_preview(payload: &str) -> (String, bool) {
    let mut chars = payload.chars();
    let visible: String = chars.by_ref().take(MAX_FLOATING_PREVIEW_CHARS).collect();
    let truncated = chars.next().is_some();
    if truncated {
        (format!("{visible}…"), true)
    } else {
        (visible, false)
    }
}

pub struct FloatingApprovalFrame {
    pub ai_sidebar_visible: bool,
    pub remote_desktop_fullscreen: bool,
    pub right_offset: f32,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub external_approvals: Vec<ExternalFloatingApproval>,
}

impl FloatingApprovalFrame {
    fn visual_signature(&self) -> (bool, bool, u32, u32, u32, u32, oxideterm_i18n::Locale) {
        (
            self.ai_sidebar_visible,
            self.remote_desktop_fullscreen,
            self.right_offset.to_bits(),
            self.tokens.ui.bg_elevated,
            self.tokens.ui.accent,
            self.tokens.ui.text,
            self.i18n.locale(),
        )
    }
}

pub struct FloatingApprovalOverlay {
    ai: Entity<AiWorkspaceEntity>,
    collapsed: bool,
    active_index: usize,
    known_keys: HashSet<FloatingKey>,
    frame: FloatingApprovalFrame,
    on_inspect: Rc<dyn Fn(String, Option<String>, &mut App)>,
    expanded_external: Option<String>,
    on_resolve_external: Rc<dyn Fn(String, bool, &mut App)>,
}

impl FloatingApprovalOverlay {
    pub fn new(
        ai: Entity<AiWorkspaceEntity>,
        frame: FloatingApprovalFrame,
        on_inspect: Rc<dyn Fn(String, Option<String>, &mut App)>,
        on_resolve_external: Rc<dyn Fn(String, bool, &mut App)>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&ai, |this, _, cx| {
            this.sync_known_keys(cx);
            cx.notify();
        })
        .detach();
        let mut known_keys: HashSet<FloatingKey> = ai
            .read(cx)
            .approval_keys()
            .cloned()
            .map(FloatingKey::Ai)
            .collect();
        known_keys.extend(
            frame
                .external_approvals
                .iter()
                .map(|item| FloatingKey::External(item.id.clone())),
        );
        Self {
            ai,
            collapsed: false,
            active_index: 0,
            known_keys,
            frame,
            on_inspect,
            expanded_external: None,
            on_resolve_external,
        }
    }

    pub fn configure(&mut self, frame: FloatingApprovalFrame, cx: &mut Context<Self>) {
        let changed = self.frame.visual_signature() != frame.visual_signature()
            || self.frame.external_approvals != frame.external_approvals;
        self.frame = frame;
        if changed {
            self.sync_known_keys(cx);
            cx.notify();
        }
    }

    fn entries(&self, cx: &App) -> Vec<FloatingEntry> {
        let mut entries: Vec<FloatingEntry> = self
            .ai
            .read(cx)
            .pending_background_approvals(self.frame.ai_sidebar_visible)
            .into_iter()
            .map(FloatingEntry::Ai)
            .collect();
        entries.extend(
            self.frame
                .external_approvals
                .iter()
                .cloned()
                .map(FloatingEntry::External),
        );
        entries
    }

    fn sync_known_keys(&mut self, cx: &App) {
        let mut keys: HashSet<FloatingKey> = self
            .ai
            .read(cx)
            .approval_keys()
            .cloned()
            .map(FloatingKey::Ai)
            .collect();
        keys.extend(
            self.frame
                .external_approvals
                .iter()
                .map(|item| FloatingKey::External(item.id.clone())),
        );
        if self.collapsed && !keys.is_subset(&self.known_keys) {
            if !self.frame.remote_desktop_fullscreen {
                let entries = self.entries(cx);
                if let Some(index) = entries
                    .iter()
                    .position(|entry| !self.known_keys.contains(&entry.key()))
                {
                    self.active_index = index;
                    self.collapsed = false;
                }
            }
        }
        self.known_keys = keys;
        if self.expanded_external.as_ref().is_some_and(|id| {
            !self
                .frame
                .external_approvals
                .iter()
                .any(|item| &item.id == id)
        }) {
            self.expanded_external = None;
        }
    }
}

impl Render for FloatingApprovalOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.entries(cx);
        let count = entries.len();
        if count == 0 {
            self.active_index = 0;
            return div().into_any_element();
        }
        self.active_index = self.active_index.min(count - 1);
        let has_external = entries
            .iter()
            .any(|entry| matches!(entry, FloatingEntry::External(_)));
        let entry = &entries[self.active_index];
        let frame = &self.frame;
        let remote_desktop_fullscreen = frame.remote_desktop_fullscreen;
        let tokens = &frame.tokens;
        let theme = tokens.ui;
        let i18n = &frame.i18n;

        let expanded = matches!(entry, FloatingEntry::External(item)
            if self.expanded_external.as_ref() == Some(&item.id));
        let inspect_target = match entry {
            FloatingEntry::Ai(item) => Ok((
                item.conversation_id.clone(),
                item.agent_run_id.clone(),
                item.generation,
                item.tool_call_id.clone(),
            )),
            FloatingEntry::External(item) => Err(item.id.clone()),
        };
        let inspect = move |this: &mut Self, cx: &mut Context<Self>| match &inspect_target {
            Ok((conversation, agent, generation, id)) => {
                (this.on_inspect)(conversation.clone(), agent.clone(), cx);
                this.ai.update(cx, |ai, cx| {
                    if let Some(run) = ai.chat_stream_runs.get(generation) {
                        ai.chat_ui
                            .tool_call_expansion_state
                            .insert(format!("{}:{id}", run.assistant_id));
                        cx.notify();
                    }
                });
            }
            Err(id) => {
                this.expanded_external = (!expanded).then(|| id.clone());
                this.collapsed = false;
                cx.notify();
            }
        };

        let alert = svg()
            .path(LucideIcon::ShieldAlert.path())
            .size(px(16.0))
            .flex_none()
            .text_color(rgb(theme.accent));
        let modern = tokens.is_modern_shell();
        let shell = oxideterm_gpui_ui::material_surface(
            &tokens,
            div(),
            oxideterm_gpui_ui::MaterialRole::Popover,
        )
        .absolute()
        .bottom(px(20.0))
        .right(px(20.0 + frame.right_offset))
        .occlude()
        .flex()
        .when(!modern, |el| el.bg(rgb(theme.bg_elevated)))
        .border_1()
        .border_color(if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
        } else {
            rgb(theme.border)
        })
        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(theme.text));

        if self.collapsed || (remote_desktop_fullscreen && !expanded) {
            let pill_label = if has_external {
                format!(
                    "{} ({count})",
                    i18n.t("settings_view.network.pending_approvals")
                )
            } else {
                i18n.t("ai.floating_approval.pill_count")
                    .replace("{{count}}", &count.to_string())
            };
            return shell
                .id("ai-approval-pill")
                .rounded(px(if modern {
                    tokens.radii.modern_toast_pill()
                } else {
                    999.0
                }))
                .when(modern, |el| el.clip_rounded())
                .items_center()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(7.0))
                .cursor_pointer()
                .hover(|style| style.border_color(rgb(theme.accent)))
                .child(alert)
                .child(pill_label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if remote_desktop_fullscreen {
                        inspect(this, cx);
                    } else {
                        this.collapsed = false;
                        cx.notify();
                    }
                }))
                .into_any_element();
        }

        let icon = |name: LucideIcon| {
            icon_button(
                tokens,
                svg()
                    .path(name.path())
                    .size(px(14.0))
                    .text_color(rgb(theme.text_muted))
                    .into_any_element(),
                IconButtonOptions::compact(24.0),
            )
        };
        let header_title = match entry {
            FloatingEntry::Ai(_) => i18n.t("ai.floating_approval.title"),
            FloatingEntry::External(item) => item.title.clone(),
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(alert)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(header_title),
            )
            .when(count > 1, |row| {
                row.child(
                    icon(LucideIcon::ChevronLeft)
                        .id("ai-approval-prev")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_index = (this.active_index + count - 1) % count;
                            this.expanded_external = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{} / {count}", self.active_index + 1)),
                )
                .child(
                    icon(LucideIcon::ChevronRight)
                        .id("ai-approval-next")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_index = (this.active_index + 1) % count;
                            this.expanded_external = None;
                            cx.notify();
                        })),
                )
            })
            .child(
                icon(LucideIcon::X)
                    .id("ai-approval-collapse")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.collapsed = true;
                        this.expanded_external = None;
                        cx.notify();
                    })),
            );

        let action = |label: String, variant| {
            button_with(
                tokens,
                label,
                ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    ..Default::default()
                },
            )
            .px(px(8.0))
            .hover(|style| style.border_color(rgb(theme.accent)))
        };

        let (
            primary_badge,
            secondary_target,
            tool_name,
            preview_id,
            preview_text,
            preview_truncated,
            detail_lines,
            inspect_label,
            footer_actions,
        ) = match entry {
            FloatingEntry::Ai(item) => {
                let badge = item
                    .target_label
                    .clone()
                    .unwrap_or_else(|| item.conversation_title.clone());
                let inspect_key = if item.can_approve_inline {
                    "ai.floating_approval.inspect"
                } else {
                    "ai.floating_approval.inspect_and_confirm"
                };
                let mut buttons = Vec::new();
                if item.can_approve_inline {
                    for (approved, label, variant) in [
                        (
                            false,
                            i18n.t("ai.floating_approval.deny"),
                            ButtonVariant::Outline,
                        ),
                        (
                            true,
                            i18n.t("ai.floating_approval.allow_once"),
                            ButtonVariant::Default,
                        ),
                    ] {
                        let generation = item.generation;
                        let id = item.tool_call_id.clone();
                        buttons.push(
                            action(label, variant)
                                .id(SharedString::from(format!(
                                    "ai-approval-{generation}-{id}-{approved}"
                                )))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ai.update(cx, |state, cx| {
                                        state.resolve_tool_approval(generation, &id, approved);
                                        cx.notify();
                                    });
                                }))
                                .into_any_element(),
                        );
                    }
                }
                (
                    badge,
                    None,
                    crate::sidebar::transcript::tool_display_name(&i18n, &item.tool_name),
                    format!("ai-{}-{}", item.generation, item.tool_call_id),
                    item.preview_text.clone(),
                    item.preview_truncated,
                    item.terminal_enter
                        .map(|enter| i18n.t(enter_label(enter)))
                        .into_iter()
                        .collect(),
                    i18n.t(inspect_key),
                    buttons,
                )
            }
            FloatingEntry::External(item) => {
                let (preview_text, preview_truncated) = item
                    .preview_text
                    .as_deref()
                    .map(|text| {
                        if expanded {
                            (text.as_str().to_owned(), false)
                        } else {
                            bounded_preview(text)
                        }
                    })
                    .unwrap_or_else(|| (String::new(), false));
                let detail_lines: Vec<String> = item
                    .detail_lines
                    .iter()
                    .map(|line| line.as_str().to_owned())
                    .collect();
                let mut buttons = Vec::new();
                for (approved, label, variant) in [
                    (false, item.reject_label.clone(), ButtonVariant::Outline),
                    (true, item.approve_label.clone(), ButtonVariant::Default),
                ] {
                    let id = item.id.clone();
                    buttons.push(
                        action(label, variant)
                            .id(SharedString::from(format!(
                                "external-approval-{id}-{approved}"
                            )))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                (this.on_resolve_external)(id.clone(), approved, cx);
                            }))
                            .into_any_element(),
                    );
                }
                (
                    item.source_badge.clone(),
                    item.target_label.clone(),
                    crate::sidebar::transcript::tool_display_name(&i18n, &item.tool_name),
                    format!("external-{}", item.id),
                    preview_text,
                    preview_truncated,
                    detail_lines,
                    i18n.t(if expanded {
                        "ai.floating_approval.collapse"
                    } else {
                        "ai.floating_approval.inspect"
                    }),
                    buttons,
                )
            }
        };

        let (primary_badge, secondary_target, preview_text, detail_lines) =
            if oxideterm_gpui_ui::privacy_mode_enabled() {
                (
                    oxideterm_gpui_ui::mask_text_endpoints(&primary_badge),
                    secondary_target.map(|t| oxideterm_gpui_ui::mask_text_endpoints(&t)),
                    oxideterm_gpui_ui::redact_sensitive_text(&preview_text, true, true),
                    detail_lines
                        .into_iter()
                        .map(|line| oxideterm_gpui_ui::redact_sensitive_text(&line, true, true))
                        .collect(),
                )
            } else {
                (primary_badge, secondary_target, preview_text, detail_lines)
            };

        let mut footer = div().flex().flex_wrap().items_center().gap(px(6.0)).child(
            action(inspect_label, ButtonVariant::Ghost)
                .id("ai-approval-inspect")
                .on_click(cx.listener(move |this, _, _, cx| inspect(this, cx))),
        );
        if !footer_actions.is_empty() {
            footer = footer.child(div().flex_1()).children(footer_actions);
        }

        let viewport = window.viewport_size();
        let width = (viewport.width - px(40.0 + frame.right_offset)).max(px(1.0));
        let preview_height = (viewport.height - px(240.0)).max(px(60.0));
        let card_radius = if modern {
            if expanded {
                tokens.radii.modern_modal()
            } else {
                tokens.radii.modern_toast()
            }
        } else {
            tokens.radii.lg
        };
        let preview_radius = if modern {
            oxideterm_theme::UiRadii::modern_concentric(card_radius, 12.0)
        } else {
            tokens.radii.md
        };
        shell
            // Let the preview scroll first, then keep the wheel event off the terminal.
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .w(width.min(px(if expanded { 680.0 } else { 380.0 })))
            .rounded(px(card_radius))
            .when(modern, |el| el.clip_rounded())
            .flex_col()
            .p(px(12.0))
            .gap(px(10.0))
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .when(!primary_badge.is_empty(), |row| {
                        row.child(
                            div()
                                .min_w_0()
                                .when(!expanded, |label| label.truncate())
                                .bg(if modern {
                                    oxideterm_gpui_ui::control_soft_fill_color(&tokens)
                                } else {
                                    rgb(theme.bg_panel)
                                })
                                .rounded(px(if modern {
                                    tokens.radii.modern_row()
                                } else {
                                    tokens.radii.sm
                                }))
                                .px(px(7.0))
                                .py(px(2.0))
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(primary_badge),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_normal()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tool_name),
                    ),
            )
            .when_some(
                secondary_target.filter(|target| !target.is_empty()),
                |card, target| {
                    card.child(
                        div()
                            .min_w_0()
                            .when(!expanded, |label| label.truncate())
                            .text_color(rgb(theme.text_muted))
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .child(target),
                    )
                },
            )
            .when(!preview_text.is_empty(), |card| {
                card.child(
                    div()
                        .id(SharedString::from(format!(
                            "floating-approval-preview-{preview_id}"
                        )))
                        .w_full()
                        .min_w_0()
                        .max_h(preview_height.min(px(if expanded { 480.0 } else { 180.0 })))
                        .overflow_y_scrollbar()
                        .whitespace_normal()
                        .bg(if modern {
                            rgb(theme.bg_secondary)
                        } else {
                            rgb(theme.bg)
                        })
                        .when(modern, |el| {
                            el.border_1()
                                .border_color(oxideterm_gpui_ui::hairline_divider_color(
                                    &tokens, false,
                                ))
                        })
                        .rounded(px(preview_radius))
                        .px(px(10.0))
                        .py(px(8.0))
                        .font_family("monospace")
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(preview_text),
                )
            })
            .children(detail_lines.into_iter().map(|line| {
                div()
                    .min_w_0()
                    .whitespace_normal()
                    .text_color(rgb(theme.text_muted))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .child(line)
            }))
            .when(preview_truncated, |card| {
                card.child(
                    div()
                        .text_color(rgb(theme.text_muted))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(i18n.t("ai.floating_approval.truncated_hint")),
                )
            })
            .child(footer)
            .into_any_element()
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use oxideterm_ai::{AiChatRole, AiProviderKeyStore, agent_chat_message};
    use serde_json::json;
    use std::sync::Arc;

    #[gpui::test]
    fn background_approvals_follow_visibility_and_live_decisions(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let entity =
            cx.new(|cx| AiWorkspaceEntity::new(Arc::new(runtime), AiProviderKeyStore::new(), cx));
        entity.update(cx, |ai, _| {
            let chat = ai.conversation_state_mut();
            chat.create_conversation("active".into(), Some("Deploy".into()), 0, None);
            let mut message = agent_chat_message(AiChatRole::Assistant, String::new());
            message.id = "reply".into();
            message.tool_calls.push(json!({
                "id": "call", "function": {"name": "shell", "arguments": "{}"}, "host": "dev"
            }));
            message.tool_calls.push(json!({
                "id": "input", "name": "send_terminal_input", "arguments": "{}"
            }));
            chat.add_message("active", message);
            let generation = ai.begin_chat_stream("active".into(), "reply".into()).0;
            let (tx, mut rx) = tokio::sync::oneshot::channel();
            assert!(ai.register_tool_approval(generation, "call".into(), tx));
            ai.update_tool_approval_preview(
                generation,
                "reply",
                "call",
                r#"{"command":"pwd"}"#,
                "pending_user_approval",
            );
            assert!(ai.pending_background_approvals(true).is_empty());
            let expected = FloatingApprovalItem {
                generation,
                tool_call_id: "call".into(),
                conversation_id: "active".into(),
                conversation_title: "Deploy".into(),
                agent_run_id: None,
                target_label: Some("dev".into()),
                tool_name: "shell".into(),
                preview_text: "pwd".into(),
                terminal_enter: None,
                preview_truncated: false,
                can_approve_inline: true,
            };
            assert_eq!(ai.pending_background_approvals(false), [expected.clone()]);
            ai.conversation_state_mut()
                .create_conversation("other".into(), None, 1, None);
            assert_eq!(ai.pending_background_approvals(true), [expected]);

            for command in [
                "a\nb\nc\nd".to_owned(),
                "界".repeat(121),
                vec!["x".repeat(80); 3].join("\n"),
            ] {
                ai.update_tool_approval_preview(
                    generation,
                    "reply",
                    "call",
                    &json!({"command": command, "target_label": "dev", "timeout": 30}).to_string(),
                    "pending_user_approval",
                );
                let item = &ai.pending_background_approvals(true)[0];
                assert!(item.can_approve_inline, "{command}");
                assert!(!item.preview_truncated, "{command}");
                assert_eq!(item.preview_text, format!("{command}\ntimeout: 30"));
            }

            let oversized = "z".repeat(MAX_FLOATING_PREVIEW_CHARS + 20);
            ai.update_tool_approval_preview(
                generation,
                "reply",
                "call",
                &json!({"command": oversized}).to_string(),
                "pending_user_approval",
            );
            let item = &ai.pending_background_approvals(true)[0];
            assert!(item.can_approve_inline);
            assert!(item.preview_truncated);
            assert_eq!(
                item.preview_text.chars().count(),
                MAX_FLOATING_PREVIEW_CHARS + 1
            );

            assert!(ai.resolve_tool_approval(generation, "call", false));
            assert_eq!(rx.try_recv(), Ok(false));
            assert!(ai.pending_background_approvals(false).is_empty());

            let (tx, mut rx) = tokio::sync::oneshot::channel();
            assert!(ai.register_tool_approval(generation, "input".into(), tx));
            for (args, expected, enter) in [
                (
                    json!({"text": " ls\r\n", "append_enter": true}),
                    r#"" ls\r\n""#,
                    Some(true),
                ),
                (json!({"text":"pwd"}), r#""pwd""#, Some(false)),
                (json!({"key":"ctrl_c"}), "ctrl_c ([03])", None),
            ] {
                ai.update_tool_approval_preview(
                    generation,
                    "reply",
                    "input",
                    &args.to_string(),
                    "pending_user_approval",
                );
                let item = &ai.pending_background_approvals(true)[0];
                assert_eq!(item.preview_text, expected);
                assert_eq!(item.terminal_enter, enter);
                assert!(!format!("{item:?}").contains(expected));
            }
            assert!(ai.resolve_tool_approval(generation, "input", false));
            assert_eq!(rx.try_recv(), Ok(false));

            ai.register_tool_candidate_selection_decision(
                generation,
                "select".into(),
                2,
                Box::new(|_| {}),
            );
            ai.register_acp_permission_decision(generation, "acp".into(), Box::new(|_| {}));
            for id in ["select", "acp"] {
                ai.update_tool_approval_preview(
                    generation,
                    "reply",
                    id,
                    r#"{"command":"pwd"}"#,
                    "pending_user_approval",
                );
            }
            let items = ai.pending_background_approvals(true);
            assert_eq!(
                items
                    .iter()
                    .map(|item| (item.tool_call_id.as_str(), item.can_approve_inline))
                    .collect::<Vec<_>>(),
                [("acp", false), ("select", false)]
            );
        });

        let external = ExternalFloatingApproval {
            id: "approval_1".into(),
            title: "External MCP".into(),
            source_badge: "Claude".into(),
            target_label: Some("prod".into()),
            tool_name: "run_command".into(),
            preview_text: Some(Arc::new(Zeroizing::new("secret-token=hunter2".into()))),
            detail_lines: vec![Zeroizing::new("/srv/secret-dir".into())],
            approve_label: "Approve".into(),
            reject_label: "Reject".into(),
        };
        let debug = format!("{external:?}");
        assert!(!debug.contains("hunter2"));
        assert!(!debug.contains("secret-dir"));
    }
}
