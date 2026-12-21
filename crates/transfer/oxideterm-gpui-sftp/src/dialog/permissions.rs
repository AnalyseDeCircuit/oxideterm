// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_ui::{CheckboxOptions, CheckboxState, checkbox_with_state};
use oxideterm_sftp::{
    GROUP_EXEC, GROUP_READ, GROUP_WRITE, OTHER_EXEC, OTHER_READ, OTHER_WRITE, OWNER_EXEC,
    OWNER_READ, OWNER_WRITE, PermissionBitState, PermissionModeDraft, SETGID, SETUID, STICKY,
};

fn checkbox_state_for(state: PermissionBitState) -> CheckboxState {
    match state {
        PermissionBitState::Unchecked => CheckboxState::Unchecked,
        PermissionBitState::Checked => CheckboxState::Checked,
        PermissionBitState::Indeterminate => CheckboxState::Indeterminate,
    }
}

/// Format an exact 12-bit POSIX mode as a 9-character symbolic string (e.g. `rwsr-xr-t`).
fn format_symbolic_mode(mode: u32) -> String {
    let mut out = String::with_capacity(9);
    let triplets = [
        (OWNER_READ, OWNER_WRITE, OWNER_EXEC, SETUID, 's', 'S'),
        (GROUP_READ, GROUP_WRITE, GROUP_EXEC, SETGID, 's', 'S'),
        (OTHER_READ, OTHER_WRITE, OTHER_EXEC, STICKY, 't', 'T'),
    ];
    for (r, w, x, special, special_exec, special_only) in triplets {
        out.push(if mode & r != 0 { 'r' } else { '-' });
        out.push(if mode & w != 0 { 'w' } else { '-' });
        let has_x = mode & x != 0;
        let has_s = mode & special != 0;
        out.push(match (has_x, has_s) {
            (true, true) => special_exec,
            (false, true) => special_only,
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    out
}

impl SftpDialogView {
    pub(super) fn render_sftp_permissions_body(
        &self,
        draft: PermissionModeDraft,
        special_expanded: bool,
        octal_invalid: bool,
        has_unknown_target: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (focused, dialog_value) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view.focused_input == Some(SftpInput::DialogValue),
                sftp_view.dialog_value.clone(),
            )
        };
        let symbolic = draft.exact_mode().map(format_symbolic_mode);
        let placeholder_key = if draft.exact_mode().is_some() {
            "sftp.permissions.octal_placeholder"
        } else {
            "sftp.permissions.octal_mixed"
        };

        let render_bit_cell = |id: &'static str, bit: u32, cx: &mut Context<Self>| {
            let state = checkbox_state_for(draft.bit_state(bit));
            div()
                .flex_1()
                .h(px(ui.size(32.0)))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|cell| cell.bg(rgb(theme.bg_hover)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.sftp_view().update(cx, |sftp_view, cx| {
                            sftp_view.toggle_permissions_bit(bit, cx);
                        });
                        cx.stop_propagation();
                    }),
                )
                .child(checkbox_with_state(
                    &self.tokens,
                    id,
                    String::new(),
                    state,
                    CheckboxOptions::default(),
                ))
        };

        let rows = [
            (
                "sftp.permissions.owner",
                ("perm-owner-r", OWNER_READ),
                ("perm-owner-w", OWNER_WRITE),
                ("perm-owner-x", OWNER_EXEC),
            ),
            (
                "sftp.permissions.group",
                ("perm-group-r", GROUP_READ),
                ("perm-group-w", GROUP_WRITE),
                ("perm-group-x", GROUP_EXEC),
            ),
            (
                "sftp.permissions.other",
                ("perm-other-r", OTHER_READ),
                ("perm-other-w", OTHER_WRITE),
                ("perm-other-x", OTHER_EXEC),
            ),
        ];

        let matrix = div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((theme.border << 8) | SFTP_DIALOG_BORDER_HALF_ALPHA))
            .bg(rgb(theme.bg_panel))
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .h(px(ui.size(28.0)))
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .bg(rgb(theme.bg_sunken))
                    .border_b_1()
                    .border_color(rgba((theme.border << 8) | SFTP_DIALOG_DIVIDER_ALPHA))
                    .child(div().w(px(ui.size(96.0))))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .justify_center()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("sftp.permissions.read")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .justify_center()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("sftp.permissions.write")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .justify_center()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("sftp.permissions.execute")),
                    ),
            )
            .children(rows.into_iter().enumerate().map(
                |(index, (label_key, (rid, rbit), (wid, wbit), (xid, xbit)))| {
                    div()
                        .w_full()
                        .px(px(12.0))
                        .flex()
                        .items_center()
                        .when(index > 0, |row| {
                            row.border_t_1()
                                .border_color(rgba((theme.border << 8) | SFTP_DIALOG_DIVIDER_ALPHA))
                        })
                        .child(
                            div()
                                .w(px(ui.size(96.0)))
                                .text_size(px(ui.text_xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(theme.text))
                                .child(self.i18n.t(label_key)),
                        )
                        .child(render_bit_cell(rid, rbit, cx))
                        .child(render_bit_cell(wid, wbit, cx))
                        .child(render_bit_cell(xid, xbit, cx))
                },
            ));

        let octal_row = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("sftp.permissions.octal")),
                    )
                    .when_some(symbolic, |row, sym| {
                        row.child(
                            div()
                                .font_family(self.mono_font.clone())
                                .text_size(px(ui.text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(sym),
                        )
                    }),
            )
            .child(
                div()
                    .w(px(ui.size(104.0)))
                    .h(px(ui.size(32.0)))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(if octal_invalid {
                        rgb(theme.error)
                    } else if focused {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(rgb(theme.bg))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .font_family(self.mono_font.clone())
                    .child(self.render_sftp_inline_text(
                        SftpInput::DialogValue,
                        None,
                        &dialog_value,
                        placeholder_key,
                        focused,
                        cx,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp_view, cx| {
                                if sftp_view.set_input_focus(Some(SftpInput::DialogValue), cx) {
                                    cx.notify();
                                }
                            });
                            cx.stop_propagation();
                        }),
                    ),
            );

        let special_items = [
            ("perm-special-setuid", "sftp.permissions.setuid", SETUID),
            ("perm-special-setgid", "sftp.permissions.setgid", SETGID),
            ("perm-special-sticky", "sftp.permissions.sticky", STICKY),
        ];

        let special_section = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .id("sftp-permissions-special-toggle")
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .py(px(2.0))
                    .cursor_pointer()
                    .text_size(px(ui.text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .hover(|row| row.text_color(rgb(theme.text)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp_view, cx| {
                                sftp_view.toggle_permissions_special_expanded(cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(render_lucide_icon(
                        if special_expanded {
                            LucideIcon::ChevronDown
                        } else {
                            LucideIcon::ChevronRight
                        },
                        ui.size(SFTP_ICON_SM),
                        rgb(theme.text_muted),
                    ))
                    .child(self.i18n.t("sftp.permissions.special")),
            )
            .when(special_expanded, |section| {
                section.child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((theme.border << 8) | SFTP_DIALOG_DIVIDER_ALPHA))
                        .bg(rgb(theme.bg_sunken))
                        .px(px(12.0))
                        .py(px(9.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .children(special_items.into_iter().map(|(id, label_key, bit)| {
                            let state = checkbox_state_for(draft.bit_state(bit));
                            let label = self.i18n.t(label_key);
                            div()
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.sftp_view().update(cx, |sftp_view, cx| {
                                            sftp_view.toggle_permissions_bit(bit, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(checkbox_with_state(
                                    &self.tokens,
                                    id,
                                    label,
                                    state,
                                    CheckboxOptions::default(),
                                ))
                        })),
                )
            });

        div()
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(has_unknown_target && draft.exact_mode().is_none(), |body| {
                body.child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((theme.warning << 8) | 0x55))
                        .bg(rgba((theme.warning << 8) | 0x14))
                        .px(px(10.0))
                        .py(px(7.0))
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text))
                        .child(self.i18n.t("sftp.permissions.unknown_hint")),
                )
            })
            .child(matrix)
            .child(octal_row)
            .child(special_section)
            .into_any_element()
    }
}
