// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_ui::badge::status_pill_colors;

fn is_monospace_inspection_field(key: &str) -> bool {
    matches!(
        key,
        "sha256"
            | "sha1"
            | "serial"
            | "entry_point"
            | "entry_file_offset"
            | "file_size"
            | "bitness"
            | "not_before"
            | "not_after"
            | "domains"
    )
}

impl PluginFilePreview {
    fn inspection_fields(&self, fields: &[InspectionField], cx: &Context<Self>) -> gpui::Div {
        let theme = self.tokens.ui;
        let hairline = self.preview_hairline_color();
        let row_hover = control_soft_fill_color(&self.tokens);
        let button_hover = control_soft_hover_color(&self.tokens);
        let mono_font = self.tokens.metrics.markdown_code_font_family;
        let tooltip_tokens = self.tokens;
        let copy_tooltip = self.i18n.t("menu.copy");
        let total = fields.len();

        let mut card = self.preview_card().flex().flex_col();
        for (index, field) in fields.iter().enumerate() {
            let label = self.i18n.t(&format!("file_preview.{}", field.key));
            let value = if (field.key == "byte_order"
                && matches!(field.value.as_str(), "little_endian" | "big_endian"))
                || (field.key == "format" && field.value == "unknown_format")
            {
                self.i18n.t(&format!("file_preview.{}", field.value))
            } else {
                field.value.clone()
            };
            let copy_value = value.clone();
            let field_id = format!("{}:{index}", field.key);
            let copied = self.copied_field.as_deref() == Some(field_id.as_str());
            let mono = is_monospace_inspection_field(&field.key);
            let tooltip_label = copy_tooltip.clone();

            let copy_btn = icon_button(
                &self.tokens,
                Self::preview_icon(
                    if copied {
                        LucideIcon::Check
                    } else {
                        LucideIcon::Copy
                    },
                    13.0,
                    rgb(if copied {
                        theme.success
                    } else {
                        theme.text_muted
                    }),
                ),
                IconButtonOptions {
                    hover_background: Some(button_hover),
                    ..IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Sm)
                },
            )
            .id(("inspection-field-copy", index))
            .flex_none()
            .tooltip(move |_window, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(
                    tooltip_tokens,
                    tooltip_label.clone(),
                    None,
                    cx,
                )
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy_value.clone()));
                    this.mark_field_copied(field_id.clone(), cx);
                    cx.stop_propagation();
                }),
            );

            card = card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .px_4()
                    .py(px(10.0))
                    .flex()
                    .items_start()
                    .gap_4()
                    .when(index + 1 < total, |row| {
                        row.border_b_1().border_color(hairline)
                    })
                    .hover(move |row| row.bg(row_hover))
                    .child(
                        div()
                            .w(px(156.0))
                            .flex_none()
                            .pt(px(2.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .pt(px(1.0))
                            .text_size(px(if mono {
                                self.tokens.metrics.ui_text_xs
                            } else {
                                self.tokens.metrics.ui_text_sm
                            }))
                            .text_color(rgb(theme.text))
                            .when(mono, |el| {
                                el.font_family(mono_font)
                                    .font_features(tabular_nums_features())
                            })
                            .child(value),
                    )
                    .child(copy_btn),
            );
        }
        card
    }

    pub(super) fn render_inspection(&mut self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let hairline = self.preview_hairline_color();
        let mono_font = self.tokens.metrics.markdown_code_font_family;

        let mut toolbar_left = div().flex().flex_wrap().items_center().gap(px(10.0));
        let mut toolbar_right = div().flex().items_center().gap(px(8.0));

        if let Some(page) = self.inspection.as_ref() {
            let certificate = page.kind == "certificate";
            let tab_keys = if certificate {
                vec!["basic_info", "details"]
            } else {
                vec!["overview", "sections", "hex"]
            };
            let tab_labels: Vec<String> = tab_keys
                .iter()
                .map(|key| self.i18n.t(&format!("file_preview.{key}")))
                .collect();
            let tabs_width = oxideterm_gpui_ui::tabs::spring_tabs_width(
                &self.tokens,
                if certificate { 196.0 } else { 256.0 },
                420.0,
                tab_labels.iter().map(String::as_str),
            );
            let tabs = oxideterm_gpui_ui::tabs::spring_tabs_list(
                &self.tokens,
                if certificate {
                    "plugin-inspection-cert-tabs"
                } else {
                    "plugin-inspection-binary-tabs"
                },
                Some(self.inspection_tab.min(tab_labels.len().saturating_sub(1))),
                tabs_width,
                tab_labels
                    .into_iter()
                    .enumerate()
                    .map(|(index, label)| {
                        oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                            &self.tokens,
                            label,
                            self.inspection_tab == index,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if !this.loading {
                                    this.inspection_tab = index;
                                    if !certificate && index == 2 {
                                        this.load_inspection_hex(this.hex_offset, cx);
                                    }
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                    })
                    .collect(),
            );
            toolbar_left = toolbar_left.child(tabs);

            if page.objects.len() == 1 {
                let raw_label = page.objects[0].as_str();
                let label = if raw_label == "unknown_format" {
                    self.i18n.t("file_preview.unknown_format")
                } else {
                    raw_label.to_string()
                };
                toolbar_left = toolbar_left.child(
                    div()
                        .max_w(px(240.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(self.preview_control_radius()))
                        .border_1()
                        .border_color(hairline)
                        .bg(control_soft_fill_color(&self.tokens))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Self::preview_icon(
                            if certificate {
                                LucideIcon::Shield
                            } else {
                                LucideIcon::FileCode
                            },
                            12.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_muted))
                                .child(label),
                        ),
                );
            }

            if certificate {
                let now = chrono::Utc::now().timestamp();
                let status = page.validity_status(now);
                let (tone, icon) = match status {
                    "within_validity" => (StatusTone::Success, LucideIcon::ShieldCheck),
                    "not_yet_valid" => (StatusTone::Warning, LucideIcon::Clock),
                    _ => (StatusTone::Error, LucideIcon::ShieldAlert),
                };
                let pill_colors = status_pill_colors(&self.tokens, tone, false);
                toolbar_right = toolbar_right.child(status_pill_element(
                    &self.tokens,
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .child(Self::preview_icon(icon, 12.0, pill_colors.text))
                        .child(self.i18n.t(&format!("file_preview.{status}"))),
                    StatusPillOptions::new(tone),
                ));
            } else if let Some(size) = page.size {
                toolbar_right = toolbar_right.child(
                    status_pill(
                        &self.tokens,
                        Self::format_byte_size(size),
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    )
                    .font_family(mono_font)
                    .font_features(tabular_nums_features()),
                );
            }
        }

        if self.loading && self.inspection.is_some() {
            toolbar_right =
                toolbar_right.child(self.preview_spinner("inspection-inline-loading", 14.0));
        }
        toolbar_right = toolbar_right.child(self.preview_icon_button(
            "inspection-reload",
            LucideIcon::RefreshCw,
            self.i18n.t("file_preview.retry"),
            self.loading,
            |this, cx| {
                this.page = 0;
                this.render_page(cx);
            },
            cx,
        ));

        let toolbar = self
            .preview_toolbar_shell()
            .child(toolbar_left)
            .child(toolbar_right);

        let mut root = div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(theme.text))
            .child(toolbar);

        if let Some(error) = self.error_key {
            return root.child(div().w_full().p_4().child(self.render_error_panel(
                error,
                |this, cx| {
                    this.page = 0;
                    this.render_page(cx);
                },
                cx,
            )));
        }
        if self.loading && self.inspection.is_none() {
            return root.child(
                div()
                    .w_full()
                    .p_4()
                    .child(self.render_loading_panel("inspection-stage-loading")),
            );
        }
        let Some(page) = self.inspection.clone() else {
            return root;
        };

        let certificate = page.kind == "certificate";
        let mut content = div().flex_1().min_w_0().flex().flex_col().gap_3();

        if certificate {
            content = content
                .child(
                    div()
                        .w_full()
                        .px_3()
                        .py(px(7.0))
                        .rounded(px(self.preview_control_radius()))
                        .border_1()
                        .border_color(hairline)
                        .bg(control_soft_fill_color(&self.tokens))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Self::preview_icon(
                            LucideIcon::Info,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(self.i18n.t("file_preview.certificate_scope")),
                        ),
                )
                .child(self.inspection_fields(
                    if self.inspection_tab == 0 {
                        &page.fields
                    } else {
                        &page.details
                    },
                    cx,
                ));
        } else if self.inspection_tab == 0 {
            content = content.child(self.inspection_fields(&page.fields, cx));
        } else if self.inspection_tab == 1 {
            let row_hover = control_soft_fill_color(&self.tokens);
            let mut sections = div()
                .id("inspection-sections")
                .w_full()
                .max_h(px(440.0))
                .overflow_y_scroll()
                .flex()
                .flex_col();
            let section_count = page.sections.len();
            for (index, section) in page.sections.iter().enumerate() {
                let offset = section.offset;
                let can_jump = !self.loading && offset.is_some() && section.size > 0;
                let offset_control = if let Some(offset_val) = offset.filter(|_| section.size > 0) {
                    let chip = action_chip(
                        &self.tokens,
                        format!("0x{offset_val:X}"),
                        Some(Self::preview_icon(
                            LucideIcon::ArrowRight,
                            11.0,
                            rgb(if can_jump {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        )),
                        ActionChipOptions::new()
                            .disabled(!can_jump)
                            .height(24.0)
                            .padding_x(8.0)
                            .font_size(self.tokens.metrics.ui_text_xs)
                            .radius(ButtonRadius::Sm)
                            .idle_text_tone(ActionChipTextTone::Primary)
                            .hover_border_accent(true),
                    )
                    .font_family(mono_font)
                    .font_features(tabular_nums_features())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if can_jump {
                                this.inspection_tab = 2;
                                this.load_inspection_hex(offset_val, cx);
                            }
                            cx.stop_propagation();
                        }),
                    );
                    chip.into_any_element()
                } else {
                    div()
                        .px_2()
                        .font_family(mono_font)
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child("—")
                        .into_any_element()
                };

                sections = sections.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px_4()
                        .py(px(9.0))
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(index + 1 < section_count, |row| {
                            row.border_b_1().border_color(hairline)
                        })
                        .hover(move |row| row.bg(row_hover))
                        .child(Self::preview_icon(
                            LucideIcon::Layers,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_font)
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_heading))
                                .child(section.name.clone()),
                        )
                        .child(
                            div()
                                .w(px(108.0))
                                .flex_none()
                                .text_right()
                                .font_family(mono_font)
                                .font_features(tabular_nums_features())
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(format!("0x{:08X}", section.address)),
                        )
                        .child(
                            div()
                                .w(px(84.0))
                                .flex_none()
                                .text_right()
                                .font_family(mono_font)
                                .font_features(tabular_nums_features())
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(Self::format_byte_size(section.size)),
                        )
                        .child(
                            div()
                                .w(px(112.0))
                                .flex_none()
                                .flex()
                                .justify_end()
                                .child(offset_control),
                        ),
                );
            }
            let sections_card = self.preview_card().flex().flex_col().child(sections).child(
                div()
                    .w_full()
                    .px_4()
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(hairline)
                    .bg(control_soft_fill_color(&self.tokens))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Self::preview_icon(
                        LucideIcon::Info,
                        12.0,
                        rgb(theme.text_muted),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("file_preview.sections_hint")),
                    ),
            );
            content = content.child(sections_card);
        } else {
            let total_size = page.size.unwrap_or(0);
            let range_end = self
                .hex_offset
                .saturating_add(511)
                .min(total_size.saturating_sub(1));
            let range_label = if total_size == 0 {
                "0 B".to_string()
            } else {
                format!(
                    "0x{:04X} – 0x{:04X} · {}",
                    self.hex_offset,
                    range_end,
                    Self::format_byte_size(total_size)
                )
            };

            let mut jump_group = div().flex().items_center().gap_2();
            if let Some(editor) = &self.offset_editor {
                jump_group = jump_group.child(
                    div()
                        .w(px(168.0))
                        .h(px(28.0))
                        .px_2()
                        .rounded(px(self.preview_control_radius()))
                        .border_1()
                        .border_color(if self.offset_error {
                            rgb(theme.error)
                        } else {
                            control_border_color(&self.tokens)
                        })
                        .bg(control_field_fill_color(&self.tokens))
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Self::preview_icon(
                            LucideIcon::Hash,
                            12.0,
                            rgb(if self.offset_error {
                                theme.error
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(editor.read(cx).line_height()))
                                .child(editor.clone()),
                        ),
                );
            }
            jump_group = jump_group.child(self.preview_compact_button(
                self.i18n.t("file_preview.jump"),
                Some(LucideIcon::CornerDownLeft),
                ButtonVariant::Secondary,
                self.loading,
                |this, cx| {
                    let text = this
                        .offset_editor
                        .as_ref()
                        .map(|editor| editor.read(cx).buffer().text())
                        .unwrap_or_default();
                    let text = text.trim();
                    let offset = if let Some(value) =
                        text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
                    {
                        u64::from_str_radix(value, 16)
                    } else {
                        text.parse::<u64>()
                    };
                    match offset {
                        Ok(offset) => this.load_inspection_hex(offset, cx),
                        Err(_) => {
                            this.offset_error = true;
                            cx.notify();
                        }
                    }
                },
                cx,
            ));

            let hex_nav = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .font_family(mono_font)
                        .font_features(tabular_nums_features())
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(range_label),
                )
                .child(
                    self.preview_control_group()
                        .child(self.preview_icon_button(
                            "hex-prev-chunk",
                            LucideIcon::ChevronLeft,
                            self.i18n.t("file_preview.previous"),
                            self.loading || self.hex_offset == 0,
                            |this, cx| {
                                this.load_inspection_hex(this.hex_offset.saturating_sub(512), cx)
                            },
                            cx,
                        ))
                        .child(self.preview_icon_button(
                            "hex-next-chunk",
                            LucideIcon::ChevronRight,
                            self.i18n.t("file_preview.next"),
                            self.loading || self.hex_offset + 512 >= total_size,
                            |this, cx| this.load_inspection_hex(this.hex_offset + 512, cx),
                            cx,
                        )),
                );

            let mut hex_card = self.preview_card().flex().flex_col().child(
                div()
                    .w_full()
                    .px_3()
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(jump_group)
                    .child(hex_nav),
            );
            if self.offset_error {
                hex_card = hex_card.child(
                    div()
                        .w_full()
                        .px_3()
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(color_with_alpha(theme.error, 0x38))
                        .bg(color_with_alpha(theme.error, 0x16))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.error))
                        .child(Self::preview_icon(
                            LucideIcon::AlertCircle,
                            13.0,
                            rgb(theme.error),
                        ))
                        .child(self.i18n.t("file_preview.invalid_offset")),
                );
            }
            if let Some(editor) = &self.hex_editor {
                hex_card = hex_card.child(
                    div()
                        .w_full()
                        .h(px(460.0))
                        .bg(rgb(theme.bg_sunken))
                        .px_3()
                        .py_2()
                        .child(editor.clone()),
                );
            }
            content = content.child(hex_card);
        }

        let mut split = div().w_full().min_w_0().p_4().flex().items_start().gap_4();

        if page.objects.len() > 1 {
            let row_radius = self.preview_row_radius();
            let row_hover = control_soft_hover_color(&self.tokens);
            let active_bg = if modern {
                color_with_alpha(theme.accent, if theme.is_light() { 0x18 } else { 0x26 })
            } else {
                rgb(theme.bg_active)
            };
            let active_border = if modern {
                color_with_alpha(theme.accent, 0x55)
            } else {
                rgba(0x00000000)
            };

            let mut objects_list = div()
                .id("inspection-objects")
                .w_full()
                .max_h(px(520.0))
                .overflow_y_scroll()
                .p_2()
                .flex()
                .flex_col()
                .gap(px(2.0));
            for (index, label) in page.objects.iter().enumerate() {
                let selected = self.page as usize == index;
                let label = if label == "unknown_format" {
                    self.i18n.t("file_preview.unknown_format")
                } else {
                    label.clone()
                };
                let disabled = self.loading;
                objects_list = objects_list.child(
                    div()
                        .id(("inspection-object", index))
                        .w_full()
                        .min_w_0()
                        .px_2()
                        .py(px(7.0))
                        .rounded(px(row_radius))
                        .border_1()
                        .border_color(if selected {
                            active_border
                        } else {
                            rgba(0x00000000)
                        })
                        .bg(if selected {
                            active_bg
                        } else {
                            rgba(0x00000000)
                        })
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor(if disabled {
                            CursorStyle::OperationNotAllowed
                        } else {
                            CursorStyle::PointingHand
                        })
                        .when(!selected && !disabled, |row| {
                            row.hover(move |s| s.bg(row_hover))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                if !this.loading && this.page as usize != index {
                                    this.page = index as u32;
                                    this.render_page(cx);
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .min_w(px(20.0))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(self.tokens.radii.sm))
                                .bg(if selected {
                                    color_with_alpha(theme.accent, 0x24)
                                } else {
                                    control_soft_fill_color(&self.tokens)
                                })
                                .text_center()
                                .font_family(mono_font)
                                .font_features(tabular_nums_features())
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(if selected {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }))
                                .child(format!("{}", index + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(rgb(if selected {
                                    theme.text_heading
                                } else {
                                    theme.text
                                }))
                                .child(label),
                        ),
                );
            }
            split = split.child(
                self.preview_card()
                    .w(px(212.0))
                    .flex_none()
                    .child(objects_list),
            );
        }

        root = root.child(
            div()
                .id("plugin-inspection-viewport")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scrollbar()
                .track_scroll(&self.stage_scroll)
                .child(split.child(content)),
        );
        root
    }

    fn load_inspection_hex(&mut self, offset: u64, cx: &mut Context<Self>) {
        let Some(page) = &self.inspection else { return };
        if page.kind != "binary" {
            return;
        }
        let size = page.size.unwrap_or(0);
        if offset >= size && !(size == 0 && offset == 0) {
            self.offset_error = true;
            cx.notify();
            return;
        }
        let Some(source) = self.source.clone() else {
            return;
        };
        self.cancel();
        self.loading = true;
        self.offset_error = false;
        self.hex_offset = offset;
        let tokens = self.tokens;
        let input = format!("0x{offset:X}");
        if let Some(editor) = &self.offset_editor {
            editor.update(cx, |editor, cx| editor.replace_text_external(input, cx));
        } else {
            self.offset_editor = Some(cx.new(|cx| {
                let mut editor = TextEditorView::new(input, &tokens, cx);
                editor.set_presentation(oxideterm_gpui_editor::EditorPresentation::Inline, cx);
                editor
            }));
        }
        let task = self.runtime.spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};
            let mut file = tokio::fs::File::open(source.path()).await.map_err(|_| ())?;
            file.seek(std::io::SeekFrom::Start(offset))
                .await
                .map_err(|_| ())?;
            let mut bytes = zeroize::Zeroizing::new(Vec::new());
            file.take(512)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| ())?;
            Ok::<_, ()>(oxideterm_preview::generate_hex_dump(&bytes, offset))
        });
        self.job = Some(task.abort_handle());
        self.delivery = Some(cx.spawn(async move |view, cx| {
            let result = task.await.unwrap_or(Err(()));
            let _ = view.update(cx, |this, cx| {
                this.job = None;
                this.loading = false;
                match result {
                    Ok(text) => {
                        if let Some(editor) = &this.hex_editor {
                            editor.update(cx, |editor, cx| editor.replace_text_external(text, cx));
                        } else {
                            this.hex_editor = Some(cx.new(|cx| {
                                let mut editor = TextEditorView::new(text, &tokens, cx);
                                editor.set_read_only(true);
                                editor.set_presentation(
                                    oxideterm_gpui_editor::EditorPresentation::Inline,
                                    cx,
                                );
                                editor
                            }));
                        }
                    }
                    Err(()) => this.offset_error = true,
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
