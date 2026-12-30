// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::SqliteWorkbenchView;
use crate::session::{InnerTabKind, InspectorFormat, SqliteTabSession};
use crate::state::MAX_INLINE_HEX_EDIT_BYTES;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    icons::LucideIcon,
    segmented_control, status_pill, surface,
    typography::tabular_nums_features,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::SqliteValue;
use oxideterm_theme::ThemeTokens;
use std::sync::Arc;

const SQLITE_INSPECTOR_FMT_SELECTOR_ID: &str = "sqlite-inspector-format-selector";
const MAX_HEX_DUMP_ROWS: usize = 256;
const MAX_JSON_HIGHLIGHT_LINES: usize = 400;
const MAX_INLINE_IMAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
enum DetectedBlobKind {
    Image(gpui::ImageFormat, &'static str),
    Gzip,
    Zstd,
    Zip,
    Pdf,
    Sqlite,
    Utf8,
    Binary,
}

fn detect_blob_kind(bytes: &[u8]) -> DetectedBlobKind {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return DetectedBlobKind::Image(gpui::ImageFormat::Png, "PNG");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return DetectedBlobKind::Image(gpui::ImageFormat::Jpeg, "JPEG");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return DetectedBlobKind::Image(gpui::ImageFormat::Gif, "GIF");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return DetectedBlobKind::Image(gpui::ImageFormat::Webp, "WebP");
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return DetectedBlobKind::Gzip;
    }
    if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return DetectedBlobKind::Zstd;
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return DetectedBlobKind::Zip;
    }
    if bytes.starts_with(b"%PDF-") {
        return DetectedBlobKind::Pdf;
    }
    if bytes.starts_with(b"SQLite format 3\0") {
        return DetectedBlobKind::Sqlite;
    }
    if !bytes.is_empty()
        && let Ok(text) = std::str::from_utf8(bytes)
        && text
            .chars()
            .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'))
    {
        return DetectedBlobKind::Utf8;
    }
    DetectedBlobKind::Binary
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Formats a plausible Unix epoch (seconds or milliseconds, 2001..2100) as UTC ISO-8601.
fn detect_unix_timestamp(value: i64) -> Option<(&'static str, String)> {
    let (unit, secs, millis) = if (1_000_000_000..=4_102_444_800).contains(&value) {
        ("Unix s", value, None)
    } else if (1_000_000_000_000..=4_102_444_800_000).contains(&value) {
        (
            "Unix ms",
            value.div_euclid(1_000),
            Some(value.rem_euclid(1_000)),
        )
    } else {
        return None;
    };

    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant civil-from-days conversion (proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    let iso = match millis {
        Some(ms) => {
            format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}.{ms:03} UTC")
        }
        None => format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02} UTC"),
    };
    Some((unit, iso))
}

fn try_pretty_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) {
        return None;
    }
    let parsed: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    serde_json::to_string_pretty(&parsed).ok()
}

fn render_hex_viewer(
    bytes: &[u8],
    inspector_width: f32,
    tokens: &ThemeTokens,
    mono_font: &SharedString,
) -> AnyElement {
    let theme = tokens.ui;
    let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
    // Switch between 8 and 16 bytes/row based on actual panel width so offset,
    // hex, and ASCII columns stay rigidly aligned without awkward wrapping.
    let bytes_per_row: usize = if inspector_width >= 470.0 { 16 } else { 8 };
    let max_bytes = bytes_per_row * MAX_HEX_DUMP_ROWS;
    let shown = &bytes[..bytes.len().min(max_bytes)];
    let truncated = bytes.len().saturating_sub(shown.len());

    let mut rows = div()
        .min_w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .font_family(mono_font.clone())
        .font_features(tabular_nums_features())
        .text_size(px(11.0))
        .line_height(px(16.0));

    for (row_idx, chunk) in shown.chunks(bytes_per_row).enumerate() {
        let offset = row_idx * bytes_per_row;
        let mut hex_cells = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .whitespace_nowrap();

        for i in 0..bytes_per_row {
            let extra_gap = bytes_per_row == 16 && i == 8;
            if let Some(&b) = chunk.get(i) {
                hex_cells = hex_cells.child(
                    div()
                        .when(extra_gap, |d| d.ml(px(5.0)))
                        .text_color(if b == 0 {
                            rgb(theme.text_muted)
                        } else {
                            rgb(theme.text)
                        })
                        .child(format!("{b:02X}")),
                );
            } else {
                hex_cells = hex_cells.child(
                    div()
                        .when(extra_gap, |d| d.ml(px(5.0)))
                        .text_color(rgba(0x00000000))
                        .child("00"),
                );
            }
        }

        let ascii: String = chunk
            .iter()
            .map(|&b| {
                if (0x20..=0x7e).contains(&b) {
                    b as char
                } else {
                    '·'
                }
            })
            .collect();

        rows = rows.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .whitespace_nowrap()
                .child(
                    div()
                        .flex_none()
                        .pr(px(8.0))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("{offset:06X}")),
                )
                .child(hex_cells)
                .child(
                    div()
                        .flex_none()
                        .ml(px(8.0))
                        .pl(px(8.0))
                        .border_l_1()
                        .border_color(seam)
                        .text_color(rgb(theme.text_secondary))
                        .child(ascii),
                ),
        );
    }

    if truncated > 0 {
        rows = rows.child(
            div()
                .pt(px(6.0))
                .text_size(px(tokens.metrics.ui_text_2xs))
                .text_color(rgb(theme.text_muted))
                .child(format!("… +{truncated} B")),
        );
    }

    div()
        .id("sqlite-insp-hex-x")
        .w_full()
        .overflow_x_scrollbar()
        .child(rows)
        .into_any_element()
}

fn render_json_viewer(
    pretty_json: &str,
    tokens: &ThemeTokens,
    mono_font: &SharedString,
) -> AnyElement {
    let theme = tokens.ui;
    let term = tokens.terminal;
    let lines: Vec<&str> = pretty_json.lines().collect();
    if lines.len() > MAX_JSON_HIGHLIGHT_LINES {
        return div()
            .w_full()
            .font_family(mono_font.clone())
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(theme.text))
            .child(pretty_json.to_owned())
            .into_any_element();
    }

    let line_num_w = if lines.len() >= 100 { 26.0 } else { 20.0 };
    let mut container = div()
        .min_w_full()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .font_family(mono_font.clone())
        .font_features(tabular_nums_features())
        .text_size(px(11.5))
        .line_height(px(17.0));

    for (idx, line) in lines.into_iter().enumerate() {
        let indent_len = line.len() - line.trim_start_matches(' ').len();
        let trimmed = &line[indent_len..];
        let indent = " ".repeat(indent_len);

        let mut content = div().flex().flex_row().items_center().whitespace_nowrap();
        if !indent.is_empty() {
            content = content.child(div().child(indent));
        }

        if let Some(colon_pos) = trimmed.find("\": ")
            && trimmed.starts_with('"')
        {
            let key = &trimmed[..=colon_pos];
            let rest = &trimmed[colon_pos + 3..];
            content = content
                .child(div().text_color(rgb(theme.accent)).child(key.to_owned()))
                .child(div().text_color(rgb(theme.text_muted)).child(": "))
                .child(render_json_value_token(rest, tokens, term));
        } else {
            content = content.child(render_json_value_token(trimmed, tokens, term));
        }

        container = container.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .child(
                    div()
                        .w(px(line_num_w))
                        .flex_none()
                        .pr(px(8.0))
                        .flex()
                        .justify_end()
                        .text_size(px(10.0))
                        .text_color(rgb(theme.text_muted))
                        .child((idx + 1).to_string()),
                )
                .child(content),
        );
    }

    div()
        .id("sqlite-insp-json-x")
        .w_full()
        .overflow_x_scrollbar()
        .child(container)
        .into_any_element()
}

fn render_json_value_token(
    raw: &str,
    tokens: &ThemeTokens,
    term: oxideterm_theme::TerminalTheme,
) -> AnyElement {
    let theme = tokens.ui;
    let (val, trailing_comma) = match raw.strip_suffix(',') {
        Some(stripped) => (stripped, true),
        None => (raw, false),
    };
    let color = if val.starts_with('"') {
        rgb(term.green)
    } else if matches!(val, "true" | "false" | "null") {
        rgb(term.magenta)
    } else if matches!(val, "{" | "}" | "[" | "]" | "{}" | "[]") {
        rgb(theme.text_muted)
    } else if val
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '-')
    {
        rgb(term.yellow)
    } else {
        rgb(theme.text)
    };

    div()
        .flex()
        .flex_row()
        .whitespace_nowrap()
        .child(div().text_color(color).child(val.to_owned()))
        .when(trailing_comma, |d| {
            d.child(div().text_color(rgb(theme.text_muted)).child(","))
        })
        .into_any_element()
}

impl SqliteWorkbenchView {
    pub(super) fn render_inspector(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        has_background: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let border = surface::control_border_color(tokens);
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let close_entity = entity.clone();
        let copy_entity = entity.clone();
        let stage_entity = entity.clone();
        let null_entity = entity.clone();

        let mut pane = div()
            .w(px(self.inspector_width))
            .h_full()
            .flex_none()
            .min_h_0()
            .border_l_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .flex()
            .flex_col();

        let Some(sel) = &session.selected_cell else {
            let empty = pane
                .child(
                    div()
                        .h(px(34.0))
                        .px(px(10.0))
                        .border_b_1()
                        .border_color(seam)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(i18n.t("sqlite.inspector.title")),
                        )
                        .child(
                            div()
                                .id(("sqlite-insp-close-empty", tab_id.0))
                                .size(px(20.0))
                                .rounded(px(tokens.radii.xs))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(theme.bg_hover)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        close_entity
                                            .update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::X.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.text_muted)),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(16.0))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(i18n.t("sqlite.inspector.empty")),
                );
            return empty.into_any_element();
        };

        let privacy_on = oxideterm_gpui_ui::privacy_mode_enabled();
        let sensitive_col = privacy_on && {
            let col_lower = sel.column_name.to_lowercase();
            [
                "pass",
                "pwd",
                "token",
                "secret",
                "key",
                "credential",
                "auth",
                "cookie",
                "session",
                "email",
                "mail",
                "phone",
                "mobile",
                "tel",
                "address",
                "card",
                "ssn",
                "密码",
                "密钥",
                "令牌",
                "邮箱",
                "手机",
                "电话",
                "地址",
                "身份证",
            ]
            .iter()
            .any(|part| col_lower.contains(*part))
        };

        let col_constraints = session
            .tabs
            .iter()
            .find(|t| t.id == sel.inner_tab_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => table.structure.as_deref(),
                _ => None,
            })
            .and_then(|structure| {
                let col = structure
                    .columns
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&sel.column_name))?;
                let is_unique = structure.indexes.iter().any(|idx| {
                    idx.unique
                        && idx.columns.len() == 1
                        && idx.columns[0].eq_ignore_ascii_case(&col.name)
                });
                let fk = col
                    .foreign_key
                    .as_deref()
                    .map(|s| s.trim_end_matches('.').to_owned());
                (col.primary_key > 0 || fk.is_some() || is_unique || col.not_null).then_some((
                    col.primary_key > 0,
                    fk,
                    is_unique && col.primary_key == 0,
                    crate::convert::column_requires_value(structure, &sel.column_name),
                ))
            });

        let blob_kind = match sel.value.as_ref() {
            SqliteValue::Blob(bytes) => Some(detect_blob_kind(bytes)),
            _ => None,
        };
        let detected_timestamp = match sel.value.as_ref() {
            SqliteValue::Integer(n) => detect_unix_timestamp(*n),
            _ => None,
        };
        let pretty_json = if !sensitive_col {
            match sel.value.as_ref() {
                SqliteValue::Text(s) => try_pretty_json(s),
                SqliteValue::Blob(bytes) if matches!(blob_kind, Some(DetectedBlobKind::Utf8)) => {
                    std::str::from_utf8(bytes).ok().and_then(try_pretty_json)
                }
                _ => None,
            }
        } else {
            None
        };

        let smart_badge: Option<&'static str> = if sensitive_col {
            None
        } else if pretty_json.is_some() {
            Some("JSON")
        } else if let Some((unit, _)) = &detected_timestamp {
            Some(*unit)
        } else {
            match blob_kind {
                Some(DetectedBlobKind::Image(_, label)) => Some(label),
                Some(DetectedBlobKind::Gzip) => Some("GZIP"),
                Some(DetectedBlobKind::Zstd) => Some("ZSTD"),
                Some(DetectedBlobKind::Zip) => Some("ZIP"),
                Some(DetectedBlobKind::Pdf) => Some("PDF"),
                Some(DetectedBlobKind::Sqlite) => Some("SQLite"),
                Some(DetectedBlobKind::Utf8) => Some("UTF-8"),
                _ => None,
            }
        };

        let nullable = !col_constraints.as_ref().is_some_and(|c| c.3);
        let binary = matches!(sel.value.as_ref(), SqliteValue::Blob(_));

        // Compact header: title + type pill + close button, plus tight inline metadata strip.
        let mut meta_pills = div()
            .px(px(10.0))
            .pb(px(6.0))
            .border_b_1()
            .border_color(seam)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .child(status_pill(
                tokens,
                sel.value.type_name().to_string(),
                StatusPillOptions::new(StatusTone::Info).compact(),
            ))
            .when_some(smart_badge, |row, badge| {
                row.child(status_pill(
                    tokens,
                    badge,
                    StatusPillOptions::new(StatusTone::Success).compact(),
                ))
            });

        if let Some((is_pk, fk, is_unique, not_null)) = col_constraints {
            meta_pills = meta_pills
                .when(is_pk, |row| {
                    row.child(status_pill(
                        tokens,
                        "PK",
                        StatusPillOptions::new(StatusTone::Warning).compact(),
                    ))
                })
                .when_some(fk, |row, target| {
                    row.child(status_pill(
                        tokens,
                        format!("FK → {target}"),
                        StatusPillOptions::new(StatusTone::Info).compact(),
                    ))
                })
                .when(is_unique, |row| {
                    row.child(status_pill(
                        tokens,
                        "UNIQUE",
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    ))
                })
                .when(not_null, |row| {
                    row.child(status_pill(
                        tokens,
                        "NOT NULL",
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    ))
                });
        }

        pane = pane
            .child(
                div()
                    .h(px(32.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(sel.column_name.clone()),
                    )
                    .child(
                        div()
                            .id(("sqlite-insp-close", tab_id.0))
                            .size(px(20.0))
                            .rounded(px(tokens.radii.xs))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme.bg_hover)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    close_entity.update(cx, |s, cx| s.toggle_inspector(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::X.path())
                                    .size(px(12.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    ),
            )
            .child(meta_pills);

        let active_fmt_index = match session.inspector_format {
            InspectorFormat::Pretty => 0usize,
            InspectorFormat::Raw => 1,
            InspectorFormat::Hex => 2,
        };
        let previous_fmt_index = self
            .user_motion
            .previous_index_for(SQLITE_INSPECTOR_FMT_SELECTOR_ID, active_fmt_index)
            .unwrap_or(active_fmt_index)
            .min(2);
        let fmt_transitioning = self
            .user_motion
            .is_active_for(SQLITE_INSPECTOR_FMT_SELECTOR_ID, active_fmt_index);
        let fmt_item_width = 1.0_f32 / 3.0_f32;
        let fmt_indicator = segmented_control::selection_indicator(
            tokens,
            SQLITE_INSPECTOR_FMT_SELECTOR_ID,
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(fmt_item_width))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(theme.bg_card)),
            previous_fmt_index as f32 * fmt_item_width,
            active_fmt_index as f32 * fmt_item_width,
            fmt_transitioning,
        );
        let mut fmt_track = div().relative().grid().grid_cols(3).child(fmt_indicator);
        for (idx, (label, fmt)) in [
            ("Pretty", InspectorFormat::Pretty),
            ("Raw", InspectorFormat::Raw),
            ("Hex", InspectorFormat::Hex),
        ]
        .into_iter()
        .enumerate()
        {
            let active = session.inspector_format == fmt;
            let fmt_entity = entity.clone();
            let tokens_copy = *tokens;
            fmt_track = fmt_track.child(
                div()
                    .id(("sqlite-insp-fmt", (tab_id.0 << 3) | fmt as u64))
                    .relative()
                    .px(px(8.0))
                    .py(px(2.0))
                    .rounded(px(tokens.radii.xs))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active {
                        rgb(theme.text_heading)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.begin_segmented_transition(
                                SQLITE_INSPECTOR_FMT_SELECTOR_ID,
                                active_fmt_index,
                                idx,
                                &tokens_copy,
                                cx,
                            );
                            fmt_entity.update(cx, |s, cx| s.set_inspector_format(tab_id, fmt, cx));
                            cx.stop_propagation();
                        }),
                    )
                    .child(label),
            );
        }
        let format_group = div()
            .p(px(2.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(border)
            .bg(self.canvas_bg(tokens, has_background))
            .overflow_hidden()
            .child(fmt_track);

        let mut toolbar_actions = div().flex().items_center().gap(px(4.0)).child(
            button(tokens, i18n.t("menu.copy"), ButtonTone::Secondary)
                .h(px(22.0))
                .px(px(8.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        copy_entity.update(cx, |s, cx| s.copy_inspector_value(tab_id, cx));
                        cx.stop_propagation();
                    }),
                ),
        );

        if let SqliteValue::Blob(bytes) = sel.value.as_ref()
            && !bytes.is_empty()
            && !sensitive_col
        {
            let b64_bytes = bytes.clone();
            toolbar_actions = toolbar_actions.child(
                button(tokens, "B64".to_string(), ButtonTone::Secondary)
                    .h(px(22.0))
                    .px(px(6.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(encode_base64(
                                &b64_bytes,
                            )));
                            cx.stop_propagation();
                        }),
                    ),
            );
        }

        pane = pane.child(
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(seam)
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(format_group)
                .child(toolbar_actions),
        );

        let body_content: AnyElement = if sensitive_col
            && !matches!(sel.value.as_ref(), SqliteValue::Null)
        {
            div()
                .font_family(mono_font.clone())
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child("••••••••")
                .into_any_element()
        } else if matches!(sel.value.as_ref(), SqliteValue::Null) {
            div()
                .flex()
                .items_center()
                .child(status_pill(
                    tokens,
                    "NULL",
                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                ))
                .into_any_element()
        } else {
            match (session.inspector_format, sel.value.as_ref()) {
                (InspectorFormat::Hex, SqliteValue::Blob(bytes)) => {
                    render_hex_viewer(bytes, self.inspector_width, tokens, mono_font)
                }
                (InspectorFormat::Hex, SqliteValue::Text(text)) => {
                    if privacy_on {
                        let redacted = oxideterm_gpui_ui::redact_sensitive_text(text, true, true);
                        render_hex_viewer(
                            redacted.as_bytes(),
                            self.inspector_width,
                            tokens,
                            mono_font,
                        )
                    } else {
                        render_hex_viewer(text.as_bytes(), self.inspector_width, tokens, mono_font)
                    }
                }
                (InspectorFormat::Pretty, SqliteValue::Blob(bytes)) => {
                    if let Some(json) = &pretty_json {
                        render_json_viewer(json, tokens, mono_font)
                    } else if let Some(DetectedBlobKind::Image(fmt, _)) = blob_kind
                        && bytes.len() <= MAX_INLINE_IMAGE_BYTES
                    {
                        let image = Arc::new(gpui::Image::from_bytes(fmt, bytes.clone()));
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(px(tokens.radii.sm))
                            .bg(self.canvas_bg(tokens, has_background))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(img(image).max_w_full().max_h(px(260.0)))
                            .into_any_element()
                    } else if matches!(blob_kind, Some(DetectedBlobKind::Utf8)) {
                        let text = std::str::from_utf8(bytes).unwrap_or_default();
                        let display = if privacy_on {
                            oxideterm_gpui_ui::redact_sensitive_text(text, true, true)
                        } else {
                            text.to_owned()
                        };
                        div()
                            .w_full()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text))
                            .child(display)
                            .into_any_element()
                    } else {
                        render_hex_viewer(bytes, self.inspector_width, tokens, mono_font)
                    }
                }
                (InspectorFormat::Pretty, SqliteValue::Text(_)) if pretty_json.is_some() => {
                    render_json_viewer(
                        pretty_json.as_deref().unwrap_or_default(),
                        tokens,
                        mono_font,
                    )
                }
                (InspectorFormat::Pretty, SqliteValue::Integer(n)) => {
                    let mut col = div().w_full().flex().flex_col().gap(px(8.0)).child(
                        div()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .child(n.to_string()),
                    );
                    if let Some((unit, iso)) = &detected_timestamp {
                        col = col.child(
                            div()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(tokens.radii.sm))
                                .border_1()
                                .border_color(border)
                                .bg(surface::control_soft_fill_color(tokens))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(*unit),
                                )
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .text_color(rgb(theme.text))
                                        .child(iso.clone()),
                                ),
                        );
                    }
                    col.into_any_element()
                }
                _ => {
                    let formatted = sel.preview(session.inspector_format);
                    let display = if privacy_on {
                        SharedString::from(oxideterm_gpui_ui::redact_sensitive_text(
                            &formatted, true, true,
                        ))
                    } else {
                        formatted
                    };
                    div()
                        .w_full()
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text))
                        .child(display)
                        .into_any_element()
                }
            }
        };

        pane = pane.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(8.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(("sqlite-insp-scroll", tab_id.0))
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .rounded(px(tokens.radii.md))
                        .border_1()
                        .border_color(border)
                        .bg(self.card_bg(tokens, has_background))
                        .overflow_y_scrollbar()
                        .p(px(10.0))
                        .child(body_content),
                ),
        );

        if matches!(sel.value.as_ref(), SqliteValue::Deferred { .. })
            && let Some(active) = session.active_tab()
            && let InnerTabKind::Query(query) = &active.kind
            && query.result.as_ref().is_some_and(|r| r.rerun_sql.is_some())
        {
            let target = self.entity.clone();
            pane = pane.child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(seam)
                    .child(
                        button(
                            tokens,
                            i18n.t("sqlite.work.rerun_cell"),
                            ButtonTone::Secondary,
                        )
                        .h(px(24.0))
                        .px(px(8.0))
                        .w_full()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                target.update(cx, |s, cx| s.rerun_selected_cell(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        }

        let large_blob = binary && sel.value.byte_len() > MAX_INLINE_HEX_EDIT_BYTES;
        if binary
            || (sel.editable
                && sel
                    .column_type
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("blob")))
        {
            let mut actions = div()
                .px(px(10.0))
                .py(px(8.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .gap(px(6.0));
            for (import, key) in [
                (false, "sqlite.work.blob_out"),
                (true, "sqlite.work.blob_in"),
            ] {
                if (import && !sel.editable) || (!import && !binary) {
                    continue;
                }
                let target = self.entity.clone();
                actions = actions.child(
                    button(tokens, i18n.t(key), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex_1()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                target.update(cx, |s, cx| s.binary_file(tab_id, import, cx));
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            if nullable && large_blob && sel.editable {
                let large_null_entity = null_entity.clone();
                actions = actions.child(
                    button(tokens, "NULL".to_string(), ButtonTone::Secondary)
                        .h(px(24.0))
                        .px(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                large_null_entity.update(cx, |s, cx| {
                                    s.stage_inspector_cell_edit(tab_id, true, cx);
                                });
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            pane = pane.child(actions);
        }
        if sel.editable
            && !large_blob
            && !matches!(sel.value.as_ref(), SqliteValue::Deferred { .. })
        {
            pane = pane.child(
                div()
                    .p(px(10.0))
                    .border_t_1()
                    .border_color(seam)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(if binary {
                                "HEX".to_string()
                            } else {
                                i18n.t("sqlite.inspector.edit_value")
                            }),
                    )
                    .child(session.inspector_edit_field.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.inspector.stage_edit"),
                                    ButtonTone::Primary,
                                )
                                .h(px(24.0))
                                .px(px(8.0))
                                .flex_1()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        stage_entity.update(cx, |s, cx| {
                                            s.stage_inspector_cell_edit(tab_id, false, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .when(nullable, |row| {
                                row.child(
                                    button(tokens, "NULL".to_string(), ButtonTone::Secondary)
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                null_entity.update(cx, |s, cx| {
                                                    s.stage_inspector_cell_edit(tab_id, true, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        ),
                                )
                            }),
                    ),
            );
        }

        pane.child(
            div()
                .h(px(28.0))
                .px(px(10.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .justify_between()
                .font_family(mono_font.clone())
                .font_features(tabular_nums_features())
                .text_size(px(tokens.metrics.ui_text_2xs))
                .text_color(rgb(theme.text_muted))
                .child(format!("Row {}", sel.row_index + 1))
                .child(format!("{} B", sel.value.byte_len())),
        )
        .into_any_element()
    }
}
