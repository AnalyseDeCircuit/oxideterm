// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_workspace::PaletteSearchQuery;
use std::collections::HashMap;
pub fn background_items(
    query: &str,
    choices: Vec<(BackgroundTaskTarget, String, String, LucideIcon)>,
) -> Vec<RankedItem> {
    let search = PaletteSearchQuery::new(query);
    choices
        .into_iter()
        .filter_map(|(target, label, detail, icon)| {
            let value = format!("{label} {detail}");
            let matched = search.match_text(&label, &value)?;
            let section = match &target {
                BackgroundTaskTarget::Transfer(_) => PaletteSection::Transfers,
                BackgroundTaskTarget::Reconnect(_) => PaletteSection::Reconnects,
            };
            let id = match &target {
                BackgroundTaskTarget::Transfer(id) => {
                    format!("background-transfer:{id}")
                }
                BackgroundTaskTarget::Reconnect(node) => {
                    format!("background-reconnect:{}", node.0)
                }
            };
            Some(RankedItem {
                score: matched.score,
                highlights: matched.highlights,
                item: PaletteItem {
                    id,
                    label,
                    section,
                    icon,
                    icon_appearance: None,
                    detail: Some(detail),
                    shortcut: None,
                    count: None,
                    active: false,
                    value,
                    action: PaletteAction::BackgroundTask(target),
                    disabled: false,
                },
            })
        })
        .collect()
}
pub fn category_items(
    query: &str,
    active_category: Option<&str>,
    quick_commands: &oxideterm_gpui_quick_commands::QuickCommandsState,
    choices: Vec<(Option<String>, String, LucideIcon)>,
) -> Vec<RankedItem> {
    let counts = quick_commands.category_counts();
    let search = PaletteSearchQuery::new(query);
    choices
        .into_iter()
        .filter_map(|(id, label, icon)| {
            let matched = search.match_text(&label, &label)?;
            let count = match id.as_deref() {
                Some(cat_id) => counts.get(cat_id).copied().unwrap_or_default(),
                None => quick_commands.commands.len(),
            };
            let active = id.as_deref() == active_category;
            Some(RankedItem {
                score: matched.score,
                highlights: matched.highlights,
                item: PaletteItem {
                    id: format!("quick-bar-category:{id:?}"),
                    value: label.clone(),
                    label,
                    icon,
                    icon_appearance: None,
                    detail: None,
                    section: PaletteSection::Commands,
                    shortcut: None,
                    count: Some(count.to_string()),
                    active,
                    action: PaletteAction::SelectQuickBarCategory(id),
                    disabled: false,
                },
            })
        })
        .collect()
}
pub fn scope_items(
    query: &str,
    active_scope: &TabScope,
    (total_tabs, scope_counts): (usize, HashMap<TabAffinity, usize>),
    choices: Vec<(TabScope, String, Option<String>)>,
) -> Vec<RankedItem> {
    let search = PaletteSearchQuery::new(query);
    choices
        .into_iter()
        .enumerate()
        .filter_map(|(index, (scope, label, detail))| {
            let value = format!("{label} {}", detail.as_deref().unwrap_or_default());
            let matched = search.match_text(&label, &value)?;
            let icon = match &scope {
                TabScope::All => LucideIcon::Layers,
                TabScope::Affinity(TabAffinity::Global) => LucideIcon::AppWindow,
                TabScope::Affinity(TabAffinity::LocalTerminal) => LucideIcon::Terminal,
                _ => LucideIcon::Server,
            };
            let count = match &scope {
                TabScope::All => total_tabs,
                TabScope::Affinity(affinity) => scope_counts.get(affinity).copied().unwrap_or(0),
            };
            let active = &scope == active_scope;
            Some(RankedItem {
                score: matched.score,
                highlights: matched.highlights,
                item: PaletteItem {
                    id: format!("tab-scope:{scope:?}"),
                    label,
                    detail,
                    icon,
                    icon_appearance: None,
                    section: if index < 3 {
                        PaletteSection::Commands
                    } else {
                        PaletteSection::Connections
                    },
                    shortcut: None,
                    count: Some(count.to_string()),
                    active,
                    value,
                    action: PaletteAction::SelectTabScope(scope),
                    disabled: false,
                },
            })
        })
        .collect()
}
