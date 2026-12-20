use crate::{components::SettingsControls, surface::nav::render_icon};
use gpui::{AnyElement, App, Div, div, prelude::*, px, rgb, rgba};
use gpui::{MouseDownEvent, Window};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
    toolbar_action_button,
};
const KNOWLEDGE_ACTION_BUTTON_HEIGHT: f32 = 28.;

impl SettingsControls<'_> {
    pub(crate) fn knowledge_pagination(
        &self,
        page_index: usize,
        page_count: usize,
        total: usize,
        change: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let previous = change.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .child(self.knowledge_text_icon_button(
                "lucide/chevron-left.svg",
                self.i18n.t("settings_view.knowledge.previous_page"),
                page_index == 0,
                move |e, w, cx| previous(page_index.saturating_sub(1), e, w, cx),
            ))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        self.i18n
                            .t("settings_view.knowledge.page_summary")
                            .replace("{{page}}", &(page_index + 1).to_string())
                            .replace("{{pages}}", &page_count.to_string())
                            .replace("{{total}}", &total.to_string()),
                    ),
            )
            .child(self.knowledge_text_icon_button(
                "lucide/chevron-right.svg",
                self.i18n.t("settings_view.knowledge.next_page"),
                page_index + 1 >= page_count,
                move |e, w, cx| change(page_index + 1, e, w, cx),
            ))
            .into_any_element()
    }
    pub fn knowledge_text_icon_button(
        &self,
        icon: &'static str,
        label: String,
        disabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        toolbar_action_button(
            self.tokens,
            label,
            Some(render_icon(icon, 14.0, rgb(self.tokens.ui.text))),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                height: Some(KNOWLEDGE_ACTION_BUTTON_HEIGHT),
                padding_x: Some(10.0),
                font_size: Some(self.tokens.metrics.ui_text_xs),
                background: Some(rgb(self.tokens.ui.bg)),
                border: Some(rgb(self.tokens.ui.border)),
                text_color: Some(rgb(self.tokens.ui.text)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }
    pub(crate) fn collection_list(
        &self,
        mut rows: Vec<AnyElement>,
        has_collections: bool,
        cx: &App,
    ) -> AnyElement {
        if !has_collections {
            rows.push(self.knowledge_empty_row(
                "lucide/book-open.svg",
                self.i18n.t("settings_view.knowledge.no_collections"),
                cx,
            ));
        }
        self.settings_card(
            "settings_view.knowledge.collections",
            "settings_view.knowledge.create_description",
            rows,
        )
    }
    pub(crate) fn collection_row(
        &self,
        name: String,
        detail: Option<String>,
        selected: bool,
        interact: impl FnOnce(Div) -> Div,
        trailing: Option<Div>,
    ) -> AnyElement {
        interact(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(if selected {
                    rgba((self.tokens.ui.accent << 8) | 0x4d)
                } else {
                    rgba(0x00000000)
                })
                .bg(if selected {
                    rgba((self.tokens.ui.accent << 8) | 0x1a)
                } else {
                    rgba(0x00000000)
                })
                .px(px(12.0))
                .py(px(8.0)),
        )
        .child(
            div()
                .min_w(px(0.0))
                .flex_1()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().flex_none().child(render_icon(
                    "lucide/book-open.svg",
                    16.0,
                    rgb(self.tokens.ui.text_muted),
                )))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .text_color(rgb(self.tokens.ui.text))
                                .truncate()
                                .child(name),
                        )
                        .when_some(detail, |column, detail| {
                            column.child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .truncate()
                                    .child(detail),
                            )
                        }),
                ),
        )
        .children(trailing)
        .into_any_element()
    }
    pub(crate) fn knowledge_empty_row(
        &self,
        icon: &'static str,
        label: String,
        _cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .px(px(16.0))
            .py(px(32.0))
            .text_center()
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(render_icon(
                icon,
                32.0,
                rgba((self.tokens.ui.text_muted << 8) | 0x66),
            ))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .child(label),
            )
            .into_any_element()
    }
}

impl SettingsControls<'_> {
    pub(crate) fn document_row(
        &self,
        format: &str,
        title: String,
        metadata: String,
        open_in_workspace: bool,
        options: oxideterm_gpui_ui::EntityListRowOptions,
        trailing: Vec<AnyElement>,
    ) -> Div {
        oxideterm_gpui_ui::entity_list_row(
            &self.tokens,
            options,
            Some(
                oxideterm_gpui_ui::file_icons::file_icon(&format!("note.{}", format))
                    .render(if open_in_workspace { 14.0 } else { 16.0 }, &self.tokens),
            ),
            div()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(if open_in_workspace {
                    self.tokens.metrics.ui_text_xs
                } else {
                    self.tokens.metrics.ui_text_sm
                }))
                .text_color(rgb(self.tokens.ui.text))
                .child(title)
                .into_any_element(),
            (!open_in_workspace).then(|| {
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(metadata)
                    .into_any_element()
            }),
            Vec::new(),
            trailing,
        )
    }
}
