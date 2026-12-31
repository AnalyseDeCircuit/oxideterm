// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{rc::Rc, sync::Arc};

use gpui::{
    AnyElement, Context, Rgba, ScrollHandle, SharedString, UniformListScrollHandle, Window, div,
    prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list},
};
use oxideterm_i18n::I18n;
use oxideterm_sftp::{
    TextDiffLine as SftpDiffLine, TextDiffLineKind as SftpDiffLineKind, TextDiffStats,
    compute_text_diff, text_diff_stats,
};
use oxideterm_theme::ThemeTokens;

use crate::style::SftpUiMetrics;

const SFTP_ICON_SM: f32 = 12.0; // Tauri h-3 w-3
const SFTP_DIFF_ROW_HEIGHT: f32 = 21.0; // Tauri FileDiffDialog text-xs py-0.5 border row
const SFTP_DIFF_VIRTUAL_OVERSCAN: usize = 15; // Diff dialog keeps the same file-list overdraw budget.
const SFTP_DIFF_LINE_NUMBER_COL: f32 = 48.0; // Tauri w-12
const SFTP_DIFF_WRAP_COLUMNS: usize = 64; // max-w-5xl split diff leaves roughly this many mono chars per side.
const SFTP_DIALOG_BORDER_HALF_ALPHA: u32 = 0x80; // Tauri border-theme-border/50
const SFTP_DIFF_HEADER_BG_ALPHA: u32 = 0x1a;
const SFTP_DIFF_LINE_BG_ALPHA: u32 = 0x1c;

pub struct SftpDiffFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub selectable_text: Rc<dyn Fn(&str, Option<&str>, String, u32) -> AnyElement>,
}

pub struct SftpDiffView {
    local_path: String,
    remote_path: String,
    lines: Arc<PreparedDiff>,
    stats: TextDiffStats,
    scroll: UniformListScrollHandle,
    document_scroll: ScrollHandle,
    frame: Option<SftpDiffFrame>,
}

impl SftpDiffView {
    pub fn new(local_path: String, local: &str, remote_path: String, remote: &str) -> Self {
        Self::from_prepared(local_path, remote_path, PreparedDiff::new(local, remote))
    }

    pub(crate) fn from_prepared(
        local_path: String,
        remote_path: String,
        lines: PreparedDiff,
    ) -> Self {
        Self {
            local_path,
            remote_path,
            stats: lines.stats,
            lines: Arc::new(lines),
            scroll: UniformListScrollHandle::new(),
            document_scroll: ScrollHandle::new(),
            frame: None,
        }
    }

    pub fn stats(&self) -> TextDiffStats {
        self.stats
    }

    pub fn document_scroll(&self) -> ScrollHandle {
        self.document_scroll.clone()
    }

    pub fn configure(&mut self, frame: SftpDiffFrame, cx: &mut Context<Self>) {
        self.frame = Some(frame);
        cx.notify();
    }
}

impl Render for SftpDiffView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = &self.frame else {
            return div().into_any_element();
        };
        let ui = SftpUiMetrics::from_tokens(&frame.tokens);
        let theme = frame.tokens.ui;
        let local_path = self.local_path.as_str();
        let remote_path = self.remote_path.as_str();
        let stats = self.stats;
        let diff_lines = self.lines.clone();
        let line_count = diff_lines.rows.len();
        let diff_scroll = self.scroll.clone();
        div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(rgb(theme.bg_sunken))
            .child(
                div()
                    .w_full()
                    .flex()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .text_size(px(ui.text_xs))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .bg(rgba((theme.error << 8) | SFTP_DIFF_HEADER_BG_ALPHA))
                            .child(render_lucide_icon(
                                LucideIcon::File,
                                ui.size(SFTP_ICON_SM),
                                rgb(theme.error),
                            ))
                            .child(
                                div()
                                    .text_color(rgb(theme.error))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child((frame.selectable_text)(
                                        "sftp-diff-local-label",
                                        None,
                                        format!("{}:", frame.i18n.t("sftp.diff.local")),
                                        theme.error,
                                    )),
                            )
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_color(rgb(theme.text_muted))
                                    .child((frame.selectable_text)(
                                        "sftp-diff-local-path",
                                        Some(local_path),
                                        sftp_file_name(local_path),
                                        theme.text_muted,
                                    )),
                            )
                            .child(div().ml_auto().text_color(rgb(theme.error)).child(
                                (frame.selectable_text)(
                                    "sftp-diff-local-removed",
                                    None,
                                    format!("-{}", stats.removed),
                                    theme.error,
                                ),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .bg(rgba((theme.success << 8) | SFTP_DIFF_HEADER_BG_ALPHA))
                            .child(render_lucide_icon(
                                LucideIcon::File,
                                ui.size(SFTP_ICON_SM),
                                rgb(theme.success),
                            ))
                            .child(
                                div()
                                    .text_color(rgb(theme.success))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child((frame.selectable_text)(
                                        "sftp-diff-remote-label",
                                        None,
                                        format!("{}:", frame.i18n.t("sftp.diff.remote")),
                                        theme.success,
                                    )),
                            )
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_color(rgb(theme.text_muted))
                                    .child((frame.selectable_text)(
                                        "sftp-diff-remote-path",
                                        Some(remote_path),
                                        sftp_file_name(remote_path),
                                        theme.text_muted,
                                    )),
                            )
                            .child(div().ml_auto().text_color(rgb(theme.success)).child(
                                (frame.selectable_text)(
                                    "sftp-diff-remote-added",
                                    None,
                                    format!("+{}", stats.added),
                                    theme.success,
                                ),
                            )),
                    ),
            )
            .child(
                div()
                    .id("sftp-diff-scroll")
                    .w_full()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.document_scroll)
                    .font_family(frame.mono_font.clone())
                    .text_size(px(ui.text_xs))
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .when(line_count == 0, |body| {
                        body.child(
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(theme.text_muted))
                                .child(frame.i18n.t("sftp.diff.identical")),
                        )
                    })
                    .when(line_count > 0, |body| {
                        let diff_lines = diff_lines.clone();
                        body.child(
                            tauri_virtual_uniform_list(
                                "sftp-diff-virtual-list",
                                line_count,
                                diff_scroll,
                                TauriVirtualListSpec::new(
                                    px(ui.size(SFTP_DIFF_ROW_HEIGHT)),
                                    SFTP_DIFF_VIRTUAL_OVERSCAN,
                                ),
                                move |range, _window, _cx| {
                                    range
                                        .map(|index| {
                                            let line = &diff_lines.rows[index];
                                            let content = &diff_lines.text[line.range.clone()];
                                            let removed = line.kind == SftpDiffLineKind::Removed;
                                            let added = line.kind == SftpDiffLineKind::Added;
                                            div()
                                                .w_full()
                                                .h(px(ui.size(SFTP_DIFF_ROW_HEIGHT)))
                                                .flex()
                                                .border_b_1()
                                                .border_color(rgba(
                                                    (theme.border << 8)
                                                        | SFTP_DIALOG_BORDER_HALF_ALPHA,
                                                ))
                                                .child(diff_cell(
                                                    line.left_line_num,
                                                    if added { "" } else { content },
                                                    removed,
                                                    theme,
                                                    true,
                                                    ui.size(SFTP_DIFF_LINE_NUMBER_COL),
                                                ))
                                                .child(diff_cell(
                                                    line.right_line_num,
                                                    if removed { "" } else { content },
                                                    added,
                                                    theme,
                                                    false,
                                                    ui.size(SFTP_DIFF_LINE_NUMBER_COL),
                                                ))
                                                .into_any_element()
                                        })
                                        .collect::<Vec<_>>()
                                },
                            )
                            .on_scroll(|_, _, cx| cx.stop_propagation()),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn sftp_file_name(path: &str) -> String {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
        .to_string()
}

pub(crate) struct PreparedDiff {
    text: String,
    rows: Vec<SftpDiffVisualLine>,
    stats: TextDiffStats,
}

struct SftpDiffVisualLine {
    kind: SftpDiffLineKind,
    left_line_num: Option<usize>,
    right_line_num: Option<usize>,
    range: std::ops::Range<usize>,
}

impl PreparedDiff {
    pub(crate) fn new(local: &str, remote: &str) -> Self {
        let lines = compute_text_diff(local, remote);
        let stats = text_diff_stats(&lines);
        let mut text = String::with_capacity(local.len().max(remote.len()));
        let mut rows = Vec::with_capacity(lines.len());
        for SftpDiffLine {
            kind,
            content,
            mut left_line_num,
            mut right_line_num,
        } in lines
        {
            let base = text.len();
            match kind {
                SftpDiffLineKind::Added => text.push_str("+ "),
                SftpDiffLineKind::Removed => text.push_str("- "),
                SftpDiffLineKind::Unchanged => {}
            }
            text.push_str(&content);
            // Prefixes count toward the same character limit as the original side-by-side view.
            let mut start = base;
            for end in text[base..]
                .char_indices()
                .skip(SFTP_DIFF_WRAP_COLUMNS)
                .step_by(SFTP_DIFF_WRAP_COLUMNS)
                .map(|(offset, _)| base + offset)
                .chain(std::iter::once(text.len()))
            {
                rows.push(SftpDiffVisualLine {
                    kind,
                    left_line_num: left_line_num.take(),
                    right_line_num: right_line_num.take(),
                    range: start..end,
                });
                start = end;
            }
        }
        Self { text, rows, stats }
    }
}

fn diff_cell(
    number: Option<usize>,
    content: &str,
    highlighted: bool,
    theme: oxideterm_theme::AppUiColors,
    left: bool,
    number_column_width: f32,
) -> AnyElement {
    let highlight_color = if left { theme.error } else { theme.success };
    div()
        .flex_1()
        .flex()
        .border_r_1()
        .border_color(rgb(theme.border))
        .bg(if highlighted {
            rgba((highlight_color << 8) | SFTP_DIFF_LINE_BG_ALPHA)
        } else {
            rgba(0x00000000)
        })
        .child(
            div()
                .w(px(number_column_width))
                .flex_none()
                .px(px(8.0))
                .py(px(2.0))
                .text_align(gpui::TextAlign::Right)
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_color(if highlighted {
                    rgb(highlight_color)
                } else {
                    rgb(theme.text_muted)
                })
                .border_r_1()
                .border_color(rgb(theme.border))
                .child(number.map(|n| n.to_string()).unwrap_or_default()),
        )
        .child(
            div()
                .flex_1()
                .px(px(8.0))
                .py(px(2.0))
                .child(content.to_string()),
        )
        .into_any_element()
}
