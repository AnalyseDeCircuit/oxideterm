use std::time::Duration;

use gpui::{AnyElement, Context, FontWeight, MouseButton, div, prelude::*, px, rgb, rgba};
use oxideterm_gpui_ui::{MaterialRole, icons::LucideIcon, material_surface};
use oxideterm_terminal::TermMode;
use oxideterm_terminal_tools::outline::{
    CommandOutlineSnapshot, OutlineBuildOptions, OutlineFilter, OutlineQuery, OutlineStatus,
};

use super::TerminalPane;

const TERMINAL_OUTLINE_MIN_COMMANDS: usize = 2;
const TERMINAL_OUTLINE_MAX_TICKS: usize = 24;
const TERMINAL_OUTLINE_ENTER_DELAY_MS: u64 = 100;
const TERMINAL_OUTLINE_LEAVE_DELAY_MS: u64 = 240;
const TERMINAL_OUTLINE_MIN_VIEWPORT_WIDTH: f32 = 280.0;
const TERMINAL_OUTLINE_MIN_VIEWPORT_HEIGHT: f32 = 140.0;
const TERMINAL_OUTLINE_RIGHT_OFFSET: f32 = 4.0;
const TERMINAL_OUTLINE_TOP_OFFSET: f32 = 14.0;
const TERMINAL_OUTLINE_HUD_TOP_OFFSET: f32 = 52.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TerminalOutlineTickMark {
    relative_line: usize,
    status: OutlineStatus,
    active: bool,
}

fn format_terminal_outline_duration(duration_ms: u64) -> String {
    if duration_ms < 1_000 {
        format!("{duration_ms}ms")
    } else if duration_ms < 60_000 {
        format!("{:.1}s", duration_ms as f64 / 1_000.0)
    } else {
        let total_secs = duration_ms / 1_000;
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        format!("{mins}m {secs}s")
    }
}

fn resolve_terminal_outline_active_index(
    relative_lines: &[usize],
    anchor_line: usize,
) -> Option<usize> {
    if relative_lines.is_empty() {
        return None;
    }
    let next = relative_lines.partition_point(|&line| line <= anchor_line);
    Some(next.saturating_sub(1))
}

/// Samples long terminal command histories down to a compact dash rail while
/// always preserving the endpoints, the active viewport command, and failed/running marks.
fn sample_terminal_outline_ticks(
    marks: &[TerminalOutlineTickMark],
    max_ticks: usize,
) -> Vec<usize> {
    let total = marks.len();
    if total == 0 || max_ticks == 0 {
        return Vec::new();
    }
    if total <= max_ticks {
        return (0..total).collect();
    }

    let mut selected = std::collections::BTreeSet::new();
    for (idx, mark) in marks.iter().enumerate() {
        if mark.active || mark.status.is_failed() || mark.status.is_running() {
            selected.insert(idx);
        }
    }
    if selected.len() < max_ticks {
        selected.insert(0);
    }
    if selected.len() < max_ticks {
        selected.insert(total - 1);
    }
    if selected.len() < max_ticks {
        let step_slots = max_ticks - 1;
        for slot in 0..max_ticks {
            if selected.len() >= max_ticks {
                break;
            }
            selected.insert((slot * (total - 1)) / step_slots);
        }
    }

    if selected.len() > max_ticks {
        let mut prioritized: Vec<usize> = selected.into_iter().collect();
        prioritized.sort_by_key(|&idx| {
            let mark = marks[idx];
            let rank = if mark.active {
                0u8
            } else if mark.status.is_failed() {
                1u8
            } else if mark.status.is_running() {
                2u8
            } else {
                3u8
            };
            (rank, std::cmp::Reverse(idx))
        });
        prioritized.truncate(max_ticks);
        prioritized.sort_unstable();
        return prioritized;
    }

    selected.into_iter().collect()
}

impl TerminalPane {
    fn set_command_outline_rail_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.command_outline_rail_hovered = hovered;
        self.reconcile_command_outline_hover(cx);
    }

    fn set_command_outline_popover_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.command_outline_popover_hovered = hovered;
        self.reconcile_command_outline_hover(cx);
    }

    fn reconcile_command_outline_hover(&mut self, cx: &mut Context<Self>) {
        let should_open = self.command_outline_rail_hovered || self.command_outline_popover_hovered;
        self.command_outline_hover_generation =
            self.command_outline_hover_generation.wrapping_add(1);
        let generation = self.command_outline_hover_generation;
        if self.command_outline_open == should_open {
            return;
        }
        let delay = Duration::from_millis(if should_open {
            TERMINAL_OUTLINE_ENTER_DELAY_MS
        } else {
            TERMINAL_OUTLINE_LEAVE_DELAY_MS
        });
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |this, cx| {
                let desired =
                    this.command_outline_rail_hovered || this.command_outline_popover_hovered;
                if this.command_outline_hover_generation == generation
                    && this.command_outline_open != desired
                {
                    this.command_outline_open = desired;
                    if !desired {
                        this.command_outline_filter = OutlineFilter::All;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn toggle_command_outline_open(&mut self, cx: &mut Context<Self>) {
        self.command_outline_hover_generation =
            self.command_outline_hover_generation.wrapping_add(1);
        self.command_outline_open = !self.command_outline_open;
        if !self.command_outline_open {
            self.command_outline_popover_hovered = false;
            self.command_outline_filter = OutlineFilter::All;
        }
        cx.notify();
    }

    pub(super) fn close_command_outline(&mut self, cx: &mut Context<Self>) {
        self.command_outline_hover_generation =
            self.command_outline_hover_generation.wrapping_add(1);
        self.command_outline_rail_hovered = false;
        self.command_outline_popover_hovered = false;
        if self.command_outline_open {
            self.command_outline_open = false;
            self.command_outline_filter = OutlineFilter::All;
            cx.notify();
        }
    }

    fn command_outline_anchor_line(&self) -> usize {
        let window_lines = self.physical_mark_window(&self.snapshot);
        if self.snapshot.display_offset == 0 {
            window_lines.end
        } else {
            window_lines
                .start
                .saturating_add(window_lines.end.saturating_sub(window_lines.start) / 3)
        }
    }

    /// Lightweight tick summary used when the outline popover is collapsed so
    /// steady-state terminal repaints avoid command string redaction.
    fn collect_collapsed_outline_ticks(&self) -> Vec<TerminalOutlineTickMark> {
        let origin = self.mark_window.origin;
        let mut retained: Vec<_> = self
            .command_marks
            .iter()
            .enumerate()
            .filter(|(_, mark)| self.mark_retained(mark))
            .collect();
        if retained.len() < TERMINAL_OUTLINE_MIN_COMMANDS {
            return Vec::new();
        }
        retained.sort_unstable_by_key(|(idx, mark)| (mark.start_line, *idx));
        let relative_lines: Vec<usize> = retained
            .iter()
            .map(|(_, mark)| mark.command_line.saturating_sub(origin))
            .collect();
        let active_idx = resolve_terminal_outline_active_index(
            &relative_lines,
            self.command_outline_anchor_line(),
        );

        retained
            .into_iter()
            .enumerate()
            .map(|(idx, (_, mark))| {
                let status = match (mark.is_closed, mark.exit_code) {
                    (false, _) => OutlineStatus::Running,
                    (true, Some(0)) => OutlineStatus::Success,
                    (true, Some(code)) => OutlineStatus::Failed(code),
                    (true, None) => OutlineStatus::Unknown,
                };
                TerminalOutlineTickMark {
                    relative_line: relative_lines[idx],
                    status,
                    active: active_idx == Some(idx),
                }
            })
            .collect()
    }

    pub(super) fn render_command_outline_overlay(
        &self,
        terminal_mode: TermMode,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings.command_marks_show_outline
            || !self.command_actions_available(terminal_mode)
            || self.context_menu.is_some()
            || self.paste_editor.is_some()
            || self.command_marks.len() < TERMINAL_OUTLINE_MIN_COMMANDS
        {
            return None;
        }

        let open = self.command_outline_open;
        let redaction = oxideterm_gpui_ui::privacy_terminal_redaction();
        let (collapsed_ticks, open_snapshot, open_active_index) = if open {
            let snapshot = CommandOutlineSnapshot::from_marks(
                &self.command_marks,
                &OutlineBuildOptions {
                    origin: self.mark_window.origin,
                    // Bare host aliases such as "ssh production" have no address syntax.
                    privacy_mode: redaction.redact_endpoints,
                    cwd: self.cwd.as_deref(),
                    lens_registry: None,
                },
                |id| self.command_fold_state(id) == Some(true),
            );
            if snapshot.items.len() < TERMINAL_OUTLINE_MIN_COMMANDS {
                return None;
            }
            let relative_lines: Vec<usize> = snapshot
                .items
                .iter()
                .map(|item| item.relative_line)
                .collect();
            let active_idx = resolve_terminal_outline_active_index(
                &relative_lines,
                self.command_outline_anchor_line(),
            );
            let ticks: Vec<TerminalOutlineTickMark> = snapshot
                .items
                .iter()
                .enumerate()
                .map(|(idx, item)| TerminalOutlineTickMark {
                    relative_line: item.relative_line,
                    status: item.status,
                    active: active_idx == Some(idx),
                })
                .collect();
            (ticks, Some(snapshot), active_idx)
        } else {
            let ticks = self.collect_collapsed_outline_ticks();
            if ticks.len() < TERMINAL_OUTLINE_MIN_COMMANDS {
                return None;
            }
            (ticks, None, None)
        };

        let entity = cx.entity();
        let sampled_indices =
            sample_terminal_outline_ticks(&collapsed_ticks, TERMINAL_OUTLINE_MAX_TICKS);
        let tokens = self.theme.tokens;
        let modern = tokens.is_modern_shell();
        let i18n = self.preferences.i18n.clone();
        let mono_font = self.metrics.font.family.clone();
        let active_filter = self.command_outline_filter;
        let scroll_handle = self.command_outline_scroll.clone();
        let has_top_right_hud = self.preferences.show_performance_overlay
            || self.line_paste_task.is_some()
            || self.login_notice.is_some()
            || self.encoding_hint.is_some();
        let top_offset = if has_top_right_hud {
            TERMINAL_OUTLINE_HUD_TOP_OFFSET
        } else {
            TERMINAL_OUTLINE_TOP_OFFSET
        };

        Some(
            gpui::canvas(
                move |bounds, window, cx| {
                    let viewport_w = f32::from(bounds.size.width);
                    let viewport_h = f32::from(bounds.size.height);
                    if viewport_w < TERMINAL_OUTLINE_MIN_VIEWPORT_WIDTH
                        || viewport_h < TERMINAL_OUTLINE_MIN_VIEWPORT_HEIGHT
                    {
                        return None;
                    }

                    let rail_pill = div()
                        .id("terminal-command-outline-rail")
                        .w(px(14.0))
                        .py(px(6.0))
                        .px(px(2.0))
                        .rounded_full()
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(px(4.0))
                        .on_hover({
                            let entity = entity.clone();
                            move |hovered: &bool, _, cx| {
                                let hovered = *hovered;
                                entity.update(cx, |this, cx| {
                                    this.set_command_outline_rail_hovered(hovered, cx);
                                });
                            }
                        })
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |this, cx| {
                                    this.toggle_command_outline_open(cx);
                                });
                                cx.stop_propagation();
                            }
                        })
                        .children(sampled_indices.iter().map(|&idx| {
                            let mark = collapsed_ticks[idx];
                            let (width, height, color) = if mark.active {
                                (10.0, 1.5, rgb(tokens.ui.accent))
                            } else {
                                match mark.status {
                                    OutlineStatus::Failed(_) => (8.0, 1.5, rgb(tokens.ui.error)),
                                    OutlineStatus::Running => (8.0, 1.5, rgb(tokens.ui.warning)),
                                    OutlineStatus::Success | OutlineStatus::Unknown => (
                                        5.0,
                                        1.5,
                                        rgba(
                                            (tokens.ui.text_muted << 8)
                                                | if open { 0x85 } else { 0x45 },
                                        ),
                                    ),
                                }
                            };
                            div().w(px(width)).h(px(height)).rounded_full().bg(color)
                        }));

                    let mut content = if !open {
                        rail_pill.into_any_element()
                    } else {
                        let snapshot = open_snapshot.as_ref()?;
                        let popover_width =
                            (viewport_w - TERMINAL_OUTLINE_RIGHT_OFFSET - 30.0).clamp(216.0, 304.0);
                        let list_max_height = (viewport_h - top_offset - 64.0).clamp(112.0, 340.0);
                        let radius = if modern {
                            tokens.radii.modern_menu()
                        } else {
                            tokens.radii.lg
                        };
                        let row_radius = if modern {
                            tokens.radii.modern_row()
                        } else {
                            tokens.radii.md
                        };
                        let border_color = if modern {
                            oxideterm_gpui_ui::surface::modern_popover_border_color(&tokens)
                        } else {
                            rgb(tokens.ui.border)
                        };
                        let divider_color = rgba((tokens.ui.border << 8) | 0x24);

                        let effective_filter = match active_filter {
                            OutlineFilter::FailedOnly if snapshot.failed_count == 0 => {
                                OutlineFilter::All
                            }
                            OutlineFilter::RunningOnly if snapshot.running_count == 0 => {
                                OutlineFilter::All
                            }
                            other => other,
                        };
                        let visible_indices = snapshot.filter_indices(&OutlineQuery {
                            text: "",
                            filter: effective_filter,
                        });

                        let filter_chip =
                            |id: &'static str,
                             label: String,
                             target: OutlineFilter,
                             accent_hex: u32| {
                                let selected = effective_filter == target;
                                let entity = entity.clone();
                                div()
                                    .id(id)
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded_full()
                                    .cursor_pointer()
                                    .text_size(px(10.0))
                                    .font_weight(if selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(if selected {
                                        rgb(accent_hex)
                                    } else {
                                        rgb(tokens.ui.text_muted)
                                    })
                                    .when(selected, |chip| chip.bg(rgba((accent_hex << 8) | 0x1f)))
                                    .hover(move |style| style.bg(rgba((accent_hex << 8) | 0x14)))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |this, cx| {
                                            this.command_outline_filter = target;
                                            cx.notify();
                                        });
                                        cx.stop_propagation();
                                    })
                                    .child(label)
                            };

                        let mut filter_chips = Vec::new();
                        if snapshot.failed_count > 0 || snapshot.running_count > 0 {
                            filter_chips.push(filter_chip(
                                "terminal-outline-filter-all",
                                format!(
                                    "{} {}",
                                    i18n.t("terminal.outline.filter_all"),
                                    snapshot.total_count
                                ),
                                OutlineFilter::All,
                                tokens.ui.accent,
                            ));
                            if snapshot.failed_count > 0 {
                                filter_chips.push(filter_chip(
                                    "terminal-outline-filter-failed",
                                    format!(
                                        "{} {}",
                                        i18n.t("terminal.outline.filter_failed"),
                                        snapshot.failed_count
                                    ),
                                    OutlineFilter::FailedOnly,
                                    tokens.ui.error,
                                ));
                            }
                            if snapshot.running_count > 0 {
                                filter_chips.push(filter_chip(
                                    "terminal-outline-filter-running",
                                    format!(
                                        "{} {}",
                                        i18n.t("terminal.outline.filter_running"),
                                        snapshot.running_count
                                    ),
                                    OutlineFilter::RunningOnly,
                                    tokens.ui.warning,
                                ));
                            }
                        }

                        let header = div()
                            .flex_none()
                            .px(px(10.0))
                            .py(px(7.0))
                            .border_b_1()
                            .border_color(divider_color)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        gpui::svg()
                                            .path(LucideIcon::ListTree.path())
                                            .size(px(12.0))
                                            .text_color(rgb(tokens.ui.text_muted)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(tokens.ui.text_heading))
                                            .child(i18n.t("terminal.outline.title")),
                                    ),
                            )
                            .child(if filter_chips.is_empty() {
                                div()
                                    .flex_none()
                                    .text_size(px(10.0))
                                    .text_color(rgb(tokens.ui.text_muted))
                                    .child(snapshot.total_count.to_string())
                                    .into_any_element()
                            } else {
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .children(filter_chips)
                                    .into_any_element()
                            });

                        let empty_command_label = i18n.t("terminal.outline.empty_command");
                        let rows: Vec<_> = visible_indices
                            .into_iter()
                            .map(|idx| {
                                let item = &snapshot.items[idx];
                                let active = open_active_index == Some(idx);
                                let command_id = item.command_id.clone();
                                let entity = entity.clone();
                                let dot_color = match item.status {
                                    OutlineStatus::Failed(_) => rgb(tokens.ui.error),
                                    OutlineStatus::Running => rgb(tokens.ui.warning),
                                    OutlineStatus::Success => rgb(tokens.ui.success),
                                    OutlineStatus::Unknown => {
                                        rgba((tokens.ui.text_muted << 8) | 0x80)
                                    }
                                };
                                let command_text = if item.display_command.is_empty() {
                                    empty_command_label.clone()
                                } else {
                                    oxideterm_gpui_ui::redact_sensitive_text(
                                        &item.display_command,
                                        redaction.redact_secrets,
                                        redaction.redact_endpoints,
                                    )
                                };
                                let exit_badge = match item.status {
                                    OutlineStatus::Failed(code) => Some(format!("×{code}")),
                                    _ => None,
                                };
                                let duration_text = item
                                    .duration_ms
                                    .filter(|&ms| ms > 0)
                                    .map(format_terminal_outline_duration);

                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "terminal-outline-cmd-{idx}"
                                    )))
                                    .w_full()
                                    .px(px(8.0))
                                    .py(px(5.5))
                                    .rounded(px(row_radius))
                                    .cursor_pointer()
                                    .when(active, |row| {
                                        row.bg(rgba((tokens.ui.accent << 8) | 0x1a))
                                    })
                                    .hover(move |style| {
                                        style.bg(rgba(
                                            (if active {
                                                tokens.ui.accent
                                            } else {
                                                tokens.ui.border
                                            } << 8)
                                                | if active { 0x26 } else { 0x22 },
                                        ))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(move |_, _, cx| {
                                        let id = command_id.clone();
                                        entity.update(cx, |this, cx| {
                                            this.jump_to_command_mark(id, cx);
                                            this.close_command_outline(cx);
                                        });
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        div()
                                            .flex_none()
                                            .w(px(5.5))
                                            .h(px(5.5))
                                            .rounded_full()
                                            .bg(dot_color),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono_font.clone())
                                            .text_size(px(11.0))
                                            .font_weight(if active {
                                                FontWeight::MEDIUM
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if active {
                                                rgb(tokens.ui.text)
                                            } else {
                                                rgb(tokens.ui.text_muted)
                                            })
                                            .child(command_text),
                                    )
                                    .when_some(exit_badge, |row, badge| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .px(px(4.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(rgba((tokens.ui.error << 8) | 0x1c))
                                                .font_family(mono_font.clone())
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(tokens.ui.error))
                                                .child(badge),
                                        )
                                    })
                                    .when_some(duration_text, |row, dur| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .font_family(mono_font.clone())
                                                .text_size(px(9.5))
                                                .text_color(rgb(tokens.ui.text_muted))
                                                .child(dur),
                                        )
                                    })
                            })
                            .collect();

                        let rows_list = div()
                            .id("terminal-command-outline-list")
                            .w_full()
                            .max_h(px(list_max_height))
                            .overflow_y_scroll()
                            .track_scroll(&scroll_handle)
                            .p(px(4.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(rows);

                        let list_scrollbar =
                            oxideterm_gpui_ui::scroll::Scrollbar::new(&scroll_handle)
                                .id("terminal-command-outline-scrollbar");

                        let popover = oxideterm_gpui_ui::opaque_control_surface(
                            material_surface(&tokens, div(), MaterialRole::Popover)
                                .w(px(popover_width))
                                .overflow_hidden()
                                .rounded(px(radius))
                                .when(modern, |card| card.clip_rounded())
                                .border_1()
                                .border_color(border_color)
                                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(&tokens))
                                .flex()
                                .flex_col()
                                .child(header)
                                .child(
                                    div()
                                        .relative()
                                        .w_full()
                                        .child(rows_list)
                                        .child(list_scrollbar),
                                ),
                        );

                        // Attach `.occlude()` and `.on_hover(...)` to the same popover zone
                        // (including the 6px bridge flush against the rail) so child hitboxes
                        // never block hover tracking.
                        let popover_zone = div()
                            .id("terminal-command-outline-popover-zone")
                            .pr(px(6.0))
                            .occlude()
                            .on_hover({
                                let entity = entity.clone();
                                move |hovered: &bool, _, cx| {
                                    let hovered = *hovered;
                                    entity.update(cx, |this, cx| {
                                        this.set_command_outline_popover_hovered(hovered, cx);
                                    });
                                }
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_mouse_down_out({
                                let entity = entity.clone();
                                move |_, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        if !this.command_outline_rail_hovered {
                                            this.close_command_outline(cx);
                                        }
                                    });
                                }
                            })
                            .on_scroll(|_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(popover);

                        div()
                            .id("terminal-command-outline-shell")
                            .flex()
                            .items_start()
                            .child(popover_zone)
                            .child(rail_pill)
                            .into_any_element()
                    };

                    let size = content.layout_as_root(
                        gpui::size(
                            gpui::AvailableSpace::MinContent,
                            gpui::AvailableSpace::MinContent,
                        ),
                        window,
                        cx,
                    );
                    let origin_x =
                        (bounds.right() - size.width - px(TERMINAL_OUTLINE_RIGHT_OFFSET))
                            .max(bounds.left() + px(8.0));
                    let max_top =
                        (bounds.bottom() - size.height - px(10.0)).max(bounds.top() + px(8.0));
                    let origin_y = (bounds.top() + px(top_offset)).min(max_top);
                    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                        content.prepaint_at(gpui::point(origin_x, origin_y), window, cx);
                    });
                    Some(content)
                },
                move |bounds, content, window, cx| {
                    if let Some(mut content) = content {
                        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                            content.paint(window, cx);
                        });
                    }
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_outline_samples_long_history_and_resolves_viewport_anchor() {
        let lines = [2, 18, 45, 90];
        assert_eq!(resolve_terminal_outline_active_index(&lines, 0), Some(0));
        assert_eq!(resolve_terminal_outline_active_index(&lines, 24), Some(1));
        assert_eq!(resolve_terminal_outline_active_index(&lines, 120), Some(3));

        let marks: Vec<TerminalOutlineTickMark> = (0..40)
            .map(|idx| TerminalOutlineTickMark {
                relative_line: idx * 5,
                status: match idx {
                    12 => OutlineStatus::Failed(1),
                    31 => OutlineStatus::Running,
                    _ => OutlineStatus::Success,
                },
                active: idx == 21,
            })
            .collect();
        let sampled = sample_terminal_outline_ticks(&marks, TERMINAL_OUTLINE_MAX_TICKS);
        assert_eq!(sampled.len(), TERMINAL_OUTLINE_MAX_TICKS);
        assert_eq!(sampled.first(), Some(&0));
        assert_eq!(sampled.last(), Some(&39));
        assert!(sampled.contains(&12));
        assert!(sampled.contains(&21));
        assert!(sampled.contains(&31));
        assert!(sampled.windows(2).all(|pair| pair[0] < pair[1]));

        assert_eq!(format_terminal_outline_duration(420), "420ms");
        assert_eq!(format_terminal_outline_duration(1_250), "1.2s");
        assert_eq!(format_terminal_outline_duration(130_000), "2m 10s");
    }
}
