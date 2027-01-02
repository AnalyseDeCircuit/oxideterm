use std::sync::OnceLock;

use gpui::{AnyElement, App, MouseButton, div, prelude::*, px, relative, rgb};
#[cfg(not(target_family = "wasm"))]
use oxideterm_gpui_markdown::markdown_virtual_with_code_actions;
use oxideterm_gpui_markdown::{
    MarkdownCodeBlockActions, MarkdownDocument, MarkdownOptions, MarkdownVirtualListScrollHandle,
    parser, render::render_document_virtual_with_code_actions,
};
use oxideterm_gpui_ui::{
    ConfirmDialogAction,
    button::{ButtonRadius, IconButtonOptions, icon_button},
    chrome_seam_color,
    icons::LucideIcon,
    modal::{
        dialog_content, dialog_description, dialog_title, dismissible_dialog_backdrop,
        overlay_content_boundary, rounded_shell_child_radius,
    },
    motion::ExitPhase,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

use crate::dialog::settings_dialog_transition;
#[cfg(not(target_family = "wasm"))]
use crate::{entity::SettingsWorkspaceEntity, update_view::release_notes_dialog};

const HELP_LEGAL_MARKDOWN: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../LEGAL.md"));
const HELP_THIRD_PARTY_MARKDOWN: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../THIRD_PARTY_NOTICES.md"
));

fn cached_legal_document(third_party: bool) -> &'static MarkdownDocument {
    if third_party {
        static DOC: OnceLock<MarkdownDocument> = OnceLock::new();
        DOC.get_or_init(|| parser::parse_with_smart_punctuation(HELP_THIRD_PARTY_MARKDOWN, true))
    } else {
        static DOC: OnceLock<MarkdownDocument> = OnceLock::new();
        DOC.get_or_init(|| parser::parse_with_smart_punctuation(HELP_LEGAL_MARKDOWN, true))
    }
}

pub struct SettingsMarkdownDialog<'a> {
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub phase: ExitPhase,
    pub focus: Option<ConfirmDialogAction>,
    pub options: MarkdownOptions,
    pub actions: MarkdownCodeBlockActions,
}

impl SettingsMarkdownDialog<'_> {
    #[cfg(not(target_family = "wasm"))]
    pub fn release_notes(
        mut self,
        settings: &SettingsWorkspaceEntity,
        scroll: &MarkdownVirtualListScrollHandle,
        finish: impl Fn(&mut App) + Clone + 'static,
    ) -> AnyElement {
        self.options.base_font_size = self.tokens.metrics.ui_text_sm;
        self.options.block_gap = 8.0;
        let (body, description) = settings
            .native_update_release_notes()
            .map(|notes| (notes.body, notes.description))
            .unwrap_or_else(|| (self.i18n.t("settings_view.help.no_changelog"), None));
        let body = markdown_virtual_with_code_actions(
            "native-update-release-notes-markdown",
            self.tokens,
            &body,
            &self.options,
            scroll,
            &self.actions,
        )
        .into_any_element();
        release_notes_dialog(
            self.tokens,
            self.i18n,
            self.phase,
            self.focus,
            description,
            body,
            move |_, _, cx| {
                finish(cx);
                cx.stop_propagation();
            },
        )
    }

    pub fn legal_notice(
        mut self,
        third_party: bool,
        scroll: &MarkdownVirtualListScrollHandle,
        finish: impl Fn(bool, &mut App) + Clone + 'static,
    ) -> AnyElement {
        self.options.base_font_size = self.tokens.metrics.ui_text_sm;
        self.options.block_gap = 12.0;
        // Scale down headings slightly inside the modal sheet so H1/H2 feel balanced.
        self.options.heading_font_scales = [1.5, 1.28, 1.12, 1.0, 0.92, 0.88];
        self.options.viewport_padding_x = 28.0;
        self.options.viewport_padding_y = 20.0;
        let options = self.options;
        let backdrop = dismissible_dialog_backdrop().on_mouse_down(MouseButton::Left, {
            let finish = finish.clone();
            move |_, _, cx| {
                finish(false, cx);
                cx.stop_propagation();
            }
        });
        let close_button = icon_button(
            self.tokens,
            gpui::svg()
                .path(LucideIcon::X.path())
                .size(px(15.0))
                .text_color(rgb(self.tokens.ui.text_muted))
                .into_any_element(),
            IconButtonOptions {
                radius: ButtonRadius::Md,
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                focus_visible: self.focus == Some(ConfirmDialogAction::Cancel),
                ..IconButtonOptions::compact(28.0)
            },
        )
        .id("help-legal-notice-close")
        .aria_label(self.i18n.t("settings_view.help.legal_notice_close"))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            finish(true, cx);
            cx.stop_propagation();
        });
        let modern = self.tokens.is_modern_shell();
        let document = cached_legal_document(third_party);
        let form = overlay_content_boundary(
            dialog_content(self.tokens)
                .flex()
                .flex_col()
                .w(px(760.0))
                .max_w(relative(0.92))
                .h(px(720.0))
                .max_h(relative(0.90))
                .child(
                    div()
                        .flex_none()
                        .w_full()
                        // Modern `dialog_content` clips via `.clip_rounded()`; keep manual
                        // top rounding only for classic mode.
                        .when(!modern, |header| {
                            header.rounded_t(px(rounded_shell_child_radius(self.tokens.radii.lg)))
                        })
                        .px(px(24.0))
                        .py(px(16.0))
                        .bg(rgb(self.tokens.ui.bg_panel))
                        .border_b_1()
                        .border_color(chrome_seam_color(self.tokens, false))
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(dialog_title(
                                    self.tokens,
                                    self.i18n.t(if third_party {
                                        "settings_view.help.third_party_notices"
                                    } else {
                                        "settings_view.help.disclaimer"
                                    }),
                                ))
                                .child(dialog_description(
                                    self.tokens,
                                    self.i18n.t(if third_party {
                                        "settings_view.help.third_party_notices_description"
                                    } else {
                                        "settings_view.help.legal_notice_description"
                                    }),
                                )),
                        )
                        .child(close_button),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .when(!modern, |body| {
                            body.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.lg)))
                        })
                        .bg(rgb(self.tokens.ui.bg_card))
                        .text_color(rgb(self.tokens.ui.text))
                        .child(render_document_virtual_with_code_actions(
                            "settings-help-legal-notice-markdown",
                            document,
                            self.tokens,
                            &options,
                            scroll,
                            Some(&self.actions),
                        )),
                ),
        );
        settings_dialog_transition(
            self.tokens,
            "help-legal-notice-form",
            backdrop,
            form,
            self.phase,
        )
    }
}
