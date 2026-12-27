use gpui::{
    Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, ScrollEvent,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement, Styled, div, prelude::*, px,
    rgb,
};
use oxideterm_theme::ThemeTokens;

use super::tokens::*;

pub fn ai_tool_block(tokens: &ThemeTokens) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(tokens.spacing.one / 2.0))
}

pub fn ai_tool_heading(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    div()
        .px(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(muted_text(tokens, AI_MUTED_TEXT_40_ALPHA))
        .child(label.into())
}

pub fn ai_tool_condensed_toggle(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    icon: impl IntoElement,
    expanded: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    let hover_bg = if modern {
        crate::surface::control_soft_hover_color(tokens)
    } else {
        bg_alpha(tokens, tokens.ui.bg_hover, AI_CHAT_INPUT_BORDER_ALPHA)
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .rounded(px(if modern {
            tokens.radii.md
        } else {
            tokens.radii.md
        }))
        .px(px(if modern { 10.0 } else { tokens.spacing.two }))
        .py(px(if modern { 5.0 } else { tokens.spacing.one }))
        .bg(if modern {
            crate::surface::control_soft_fill_color(tokens)
        } else {
            bg_alpha(tokens, tokens.ui.bg_hover, 0x33)
        })
        .text_size(px(ai_text_2xs(tokens)))
        .text_color(muted_text(tokens, AI_MUTED_TEXT_40_ALPHA))
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .child(icon)
        .child(label.into())
        .when(expanded, |toggle| {
            toggle.border_b_1().border_color(if modern {
                crate::surface::hairline_divider_color(tokens, false)
            } else {
                bg_alpha(tokens, tokens.ui.border, AI_CHAT_INPUT_FOOTER_BORDER_ALPHA)
            })
        })
}

pub fn ai_tool_item(tokens: &ThemeTokens, call: &AiToolCallView) -> Div {
    let modern = tokens.is_modern_shell();
    let pending = call.status == AiToolStatus::PendingApproval;
    let pending_tone = if call.pending_denied_command {
        AiTone::Red
    } else {
        AiTone::Amber
    };
    div()
        .min_w_0()
        .overflow_hidden()
        .rounded(px(if modern {
            if pending {
                tokens.radii.modern_toast()
            } else {
                tokens.radii.lg
            }
        } else {
            tokens.radii.sm
        }))
        .when(modern && pending, |item| item.clip_rounded())
        // Approval remains distinct; ordinary calls share the message surface.
        .when(pending && modern, |item| {
            item.border_1()
                .border_color(if call.pending_denied_command {
                    tone_border(tokens, AiTone::Red, 0x66)
                } else {
                    crate::surface::control_border_color(tokens)
                })
                .bg(rgb(tokens.ui.bg_elevated))
                .shadow(crate::surface::modern_pill_shadow(tokens))
        })
        .when(pending && !modern, |item| {
            item.border_1()
                .border_color(tone_border(tokens, pending_tone, 0x66))
                .bg(tone_bg(tokens, pending_tone, AI_TOOL_BG_ALPHA))
        })
}

pub fn ai_tool_item_header(
    tokens: &ThemeTokens,
    call: &AiToolCallView,
    expanded: bool,
    status_icon: impl IntoElement,
    chevron_icon: impl IntoElement,
) -> Div {
    let modern = tokens.is_modern_shell();
    let pending = call.status == AiToolStatus::PendingApproval;
    let hover_bg = if modern {
        crate::surface::control_soft_hover_color(tokens)
    } else {
        bg_alpha(tokens, tokens.ui.bg_hover, AI_HOVER_BG_ALPHA)
    };
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .px(px(if modern {
            if pending { 10.0 } else { 8.0 }
        } else {
            tokens.spacing.one
        }))
        .py(px(if modern {
            if pending { 8.0 } else { 5.0 }
        } else {
            tokens.spacing.one
        }))
        .rounded(px(if modern {
            if pending { 0.0 } else { tokens.radii.md }
        } else {
            tokens.radii.sm
        }))
        .when(expanded, |header| {
            header.bg(if modern {
                crate::surface::control_soft_fill_color(tokens)
            } else {
                bg_alpha(tokens, tokens.ui.bg_hover, AI_CHIP_BG_ALPHA)
            })
        })
        .text_size(px(ai_text_xs(tokens)))
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .child(chevron_icon)
        .when(call.status != AiToolStatus::Completed, |header| {
            header.child(status_icon)
        })
        .child(
            div()
                .min_w_0()
                .flex_1()
                .max_w_full()
                .truncate()
                .font_weight(if call.status == AiToolStatus::Completed {
                    FontWeight::NORMAL
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(if modern && pending {
                    tokens.ui.text_heading
                } else {
                    tokens.ui.text_muted
                }))
                .child(call.name.clone()),
        )
        .when(call.status != AiToolStatus::Completed, |header| {
            header.child(ai_tool_badge(
                tokens,
                risk_tone(call.risk),
                call.risk_label.clone(),
            ))
        })
        .when(call.bypass_approval, |header| {
            header.child(ai_tool_badge(
                tokens,
                AiTone::Amber,
                call.bypass_label.clone(),
            ))
        })
        .when_some(
            call.duration.clone().filter(|_| expanded),
            |header, duration| {
                header.child(
                    div()
                        .flex_none()
                        .text_size(px(ai_text_2xs(tokens)))
                        .text_color(rgb(tokens.ui.text_muted))
                        .child(duration),
                )
            },
        )
}

pub fn ai_tool_badge(tokens: &ThemeTokens, tone: AiTone, label: impl Into<String>) -> Div {
    div()
        .flex()
        .items_center()
        .flex_none()
        .min_w_0()
        .max_w_full()
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(tone_color(tokens, tone)))
        .child(label.into())
}

pub fn ai_tool_approval_bar(
    tokens: &ThemeTokens,
    warning: impl IntoElement,
    approve: impl IntoElement,
    reject: impl IntoElement,
) -> Div {
    let modern = tokens.is_modern_shell();
    div()
        .flex()
        .items_center()
        .gap(px(if modern { 6.0 } else { tokens.spacing.two }))
        .px(px(if modern { 10.0 } else { tokens.spacing.two }))
        .py(px(if modern {
            8.0
        } else {
            tokens.spacing.one + tokens.spacing.one / 2.0
        }))
        .border_t_1()
        .border_color(if modern {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            bg_alpha(tokens, tokens.ui.border, 0x26)
        })
        .child(warning)
        .child(approve)
        .child(reject)
}

pub fn ai_tool_approval_button(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    approve: bool,
    icon: impl IntoElement,
) -> Div {
    let modern = tokens.is_modern_shell();
    if modern {
        let control_radius = tokens.radii.modern_scaled(7.0, 12.0);
        if approve {
            let hover_bg = bg_alpha(tokens, tokens.ui.text, 0xd9);
            return div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .rounded(px(control_radius))
                .px(px(10.0))
                .py(px(4.0))
                .bg(rgb(tokens.ui.text))
                .text_color(rgb(tokens.ui.bg))
                .text_size(px(ai_text_2xs(tokens)))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .child(icon)
                .child(label.into());
        }
        let hover_bg = crate::surface::control_soft_hover_color(tokens);
        return div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(control_radius))
            .border_1()
            .border_color(crate::surface::control_border_color(tokens))
            .px(px(10.0))
            .py(px(4.0))
            .bg(crate::surface::control_soft_fill_color(tokens))
            .text_color(rgb(tokens.ui.text))
            .text_size(px(ai_text_2xs(tokens)))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .child(icon)
            .child(label.into());
    }
    let tone = if approve { AiTone::Green } else { AiTone::Red };
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one))
        .rounded(px(tokens.radii.md))
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one / 2.0))
        .bg(tone_bg(tokens, tone, AI_TOOL_APPROVAL_BG_ALPHA))
        .text_color(rgb(tone_color(tokens, tone)))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.bg(tone_bg(tokens, tone, AI_TOOL_APPROVAL_HOVER_ALPHA)))
        .child(icon)
        .child(label.into())
}

pub fn ai_tool_details(tokens: &ThemeTokens) -> Div {
    div()
        .border_t_1()
        .border_color(if tokens.is_modern_shell() {
            crate::surface::hairline_divider_color(tokens, false)
        } else {
            bg_alpha(tokens, tokens.ui.border, 0x26)
        })
        .px(px(tokens.spacing.two))
        .py(px(tokens.spacing.one + tokens.spacing.one / 2.0))
        .flex()
        .flex_col()
        .gap(px(tokens.spacing.one + tokens.spacing.one / 2.0))
}

pub fn ai_tool_section_label(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    tone: Option<AiTone>,
) -> Div {
    div()
        .mb(px(tokens.spacing.one / 2.0))
        .text_size(px(ai_text_2xs(tokens)))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if let Some(tone) = tone {
            bg_alpha(tokens, tone_color(tokens, tone), 0xb3)
        } else {
            muted_text(tokens, AI_MUTED_TEXT_40_ALPHA)
        })
        .child(label.into())
}

pub fn ai_tool_pre(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    max_height: f32,
    mono_font_family: SharedString,
    scroll_handle: &ScrollHandle,
) -> Stateful<Div> {
    let modern = tokens.is_modern_shell();
    div()
        .id(id)
        .max_h(px(max_height))
        .overflow_hidden()
        .track_scroll(scroll_handle)
        .when(modern, |pre| {
            let radius = oxideterm_theme::UiRadii::modern_concentric(
                tokens.radii.modern_toast(),
                10.0,
            );
            pre.rounded(px(radius))
                .border_1()
                .border_color(crate::surface::hairline_divider_color(tokens, false))
        })
        .bg(if modern {
            rgb(tokens.ui.bg_secondary)
        } else {
            bg_alpha(tokens, tokens.ui.bg, 0x80)
        })
        .px(px(if modern {
            10.0
        } else {
            tokens.spacing.one + tokens.spacing.one / 2.0
        }))
        .py(px(if modern { 7.0 } else { tokens.spacing.one }))
        .text_size(px(ai_text_2xs(tokens)))
        // Tauri maps tool argument/output <pre> blocks to var(--terminal-font-family).
        .font_family(mono_font_family)
        .text_color(muted_text(tokens, AI_MUTED_TEXT_60_ALPHA))
        .whitespace_normal()
        .on_scroll({
            let scroll_handle = scroll_handle.clone();
            move |event: &ScrollEvent, window, cx| {
                let old_offset = scroll_handle.offset();
                let max_offset = scroll_handle.max_offset();
                let delta = event
                    .delta
                    .pixel_delta_for_viewport(window.line_height(), scroll_handle.bounds().size);
                let mut next_offset = old_offset;

                if max_offset.x > px(0.0) {
                    next_offset.x = (next_offset.x + delta.x).clamp(-max_offset.x, px(0.0));
                }
                if max_offset.y > px(0.0) {
                    next_offset.y = (next_offset.y + delta.y).clamp(-max_offset.y, px(0.0));
                }

                // Stop chaining only while this payload actually consumes the
                // wheel. At the top/bottom edge, let the AI transcript continue.
                if next_offset != old_offset {
                    scroll_handle.set_offset(next_offset);
                    cx.stop_propagation();
                    window.refresh();
                }
            }
        })
        .child(content)
}

pub fn ai_tool_args_pre(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    mono_font_family: SharedString,
    scroll_handle: &ScrollHandle,
) -> Stateful<Div> {
    ai_tool_pre(
        tokens,
        id,
        content,
        AI_TOOL_ARGS_MAX_HEIGHT,
        mono_font_family,
        scroll_handle,
    )
}

pub fn ai_tool_structured_pre(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    mono_font_family: SharedString,
    scroll_handle: &ScrollHandle,
) -> Stateful<Div> {
    ai_tool_pre(
        tokens,
        id,
        content,
        AI_TOOL_STRUCTURED_MAX_HEIGHT,
        mono_font_family,
        scroll_handle,
    )
}

pub fn ai_tool_output_pre(
    tokens: &ThemeTokens,
    id: impl Into<ElementId>,
    content: impl IntoElement,
    mono_font_family: SharedString,
    scroll_handle: &ScrollHandle,
) -> Stateful<Div> {
    ai_tool_pre(
        tokens,
        id,
        content,
        AI_TOOL_OUTPUT_MAX_HEIGHT,
        mono_font_family,
        scroll_handle,
    )
}
