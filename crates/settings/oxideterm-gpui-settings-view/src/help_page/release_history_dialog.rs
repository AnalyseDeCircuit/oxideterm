use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Div, Entity, FontWeight, MouseButton, ScrollHandle, Window, div,
    prelude::*, px, relative, rgb, rgba,
};
use oxideterm_gpui_markdown::{
    MarkdownCodeBlockActions, MarkdownOptions, MarkdownVirtualListScrollHandle,
    markdown_virtual_with_code_actions,
};
use oxideterm_gpui_ui::{
    Scrollbar,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions,
        toolbar_button,
    },
    modal::{
        dialog_content, dialog_footer, dialog_header, dialog_title, dismissible_dialog_backdrop,
        overlay_content_boundary,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_settings::UpdateSource;
use oxideterm_theme::ThemeTokens;
use oxideterm_update::ReleaseHistoryEntry;

use crate::{
    dialog::settings_dialog_transition,
    entity::{ReleaseHistoryRequest, SettingsWorkspaceEntity},
    surface::nav::render_icon,
};

pub struct ReleaseHistoryDialogFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub markdown_options: MarkdownOptions,
    pub markdown_actions: MarkdownCodeBlockActions,
    pub current_version: &'static str,
}

pub type ReleaseHistoryDispatch = Rc<dyn Fn(ReleaseHistoryRequest, &mut App)>;

pub struct ReleaseHistoryDialog {
    settings: Entity<SettingsWorkspaceEntity>,
    frame: Rc<dyn Fn(&App) -> Option<ReleaseHistoryDialogFrame>>,
    dispatch: ReleaseHistoryDispatch,
    list_scroll: ScrollHandle,
    markdown_scroll: MarkdownVirtualListScrollHandle,
    last_selection_revision: u64,
    was_open: bool,
}

impl ReleaseHistoryDialog {
    pub(crate) fn new(
        settings: &Entity<SettingsWorkspaceEntity>,
        frame: Rc<dyn Fn(&App) -> Option<ReleaseHistoryDialogFrame>>,
        dispatch: ReleaseHistoryDispatch,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(settings, |dialog, settings, cx| {
            let open = settings.read(cx).release_history_phase().is_some();
            // Chrome can unmount this view without another render.
            let was_open = std::mem::replace(&mut dialog.was_open, open);
            if open || was_open {
                cx.notify();
            }
        })
        .detach();
        Self {
            settings: settings.clone(),
            frame,
            dispatch,
            list_scroll: ScrollHandle::new(),
            markdown_scroll: MarkdownVirtualListScrollHandle::new(),
            last_selection_revision: 0,
            was_open: false,
        }
    }
}

impl Render for ReleaseHistoryDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.settings.read(cx);
        let phase = settings.release_history_phase();
        self.was_open = phase.is_some();
        let (Some(phase), Some(mut frame)) = (phase, (self.frame)(cx)) else {
            return div().into_any_element();
        };
        let history = &settings.release_history;
        let selected = history.selected_index();
        if self.last_selection_revision != history.selection_revision {
            self.last_selection_revision = history.selection_revision;
            self.markdown_scroll = MarkdownVirtualListScrollHandle::new();
            self.list_scroll.scroll_to_item(selected.unwrap_or(0));
        }
        frame.markdown_options.base_font_size = frame.tokens.metrics.ui_text_sm;
        frame.markdown_options.block_gap = 8.0;
        // Remote release notes must not read local images or open local files.
        frame.markdown_options.allowed_link_schemes = vec!["https", "http", "mailto"];
        frame.markdown_options.allowed_image_schemes = vec!["https", "http"];

        let tokens = &frame.tokens;
        let i18n = &frame.i18n;
        let busy = history.loading || history.loading_more;
        let source_specs = [
            (
                UpdateSource::Github,
                i18n.t("settings_view.help.source_github"),
            ),
            (
                UpdateSource::Atomgit,
                i18n.t("settings_view.help.release_history_source_atomgit"),
            ),
        ];
        let active_source = source_specs
            .iter()
            .position(|(source, _)| history.source == *source);
        let source_width = oxideterm_gpui_ui::tabs::spring_tabs_width(
            tokens,
            144.0,
            240.0,
            source_specs.iter().map(|(_, label)| label.as_str()),
        );
        let source_switcher = oxideterm_gpui_ui::tabs::spring_tabs_list(
            tokens,
            "release-history-source-tabs",
            active_source,
            source_width,
            source_specs
                .into_iter()
                .map(|(source, label)| {
                    let active = history.source == source;
                    let dispatch = self.dispatch.clone();
                    oxideterm_gpui_ui::tabs::spring_tabs_trigger(tokens, label, active)
                        .h_full()
                        .px(px(10.0))
                        .py(px(0.0))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            dispatch(ReleaseHistoryRequest::SwitchSource(source), cx);
                            cx.stop_propagation();
                        })
                        .into_any_element()
                })
                .collect(),
        )
        .h(px(28.0))
        .p(px(2.0));

        let header = dialog_header(tokens).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(tokens.spacing.three))
                .child(dialog_title(
                    tokens,
                    i18n.t("settings_view.help.version_history"),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(tokens.spacing.two))
                        .child(source_switcher)
                        .child(history_button(
                            tokens,
                            i18n.t("settings_view.help.release_history_refresh"),
                            Some(if history.loading {
                                "lucide/loader-circle.svg"
                            } else {
                                "lucide/refresh-cw.svg"
                            }),
                            ButtonVariant::Outline,
                            busy,
                            ReleaseHistoryRequest::Refresh,
                            &self.dispatch,
                        )),
                ),
        );

        let content: AnyElement = if history.entries.is_empty() {
            // Avoid rendering an empty left rail during initial load, error, or empty states.
            let state_body = if busy {
                centered_status(tokens).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(tokens.spacing.two))
                        .child(render_icon(
                            "lucide/loader-circle.svg",
                            16.0,
                            rgb(tokens.ui.text_muted),
                        ))
                        .child(i18n.t("settings_view.help.release_history_loading")),
                )
            } else if let Some(error) = &history.error {
                centered_status(tokens)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(tokens.spacing.two))
                            .text_color(rgb(tokens.ui.error))
                            .child(render_icon(
                                "lucide/alert-circle.svg",
                                16.0,
                                rgb(tokens.ui.error),
                            ))
                            .child(i18n.t(error)),
                    )
                    .child(history_button(
                        tokens,
                        i18n.t("settings_view.help.retry"),
                        Some("lucide/refresh-cw.svg"),
                        ButtonVariant::Outline,
                        false,
                        ReleaseHistoryRequest::Refresh,
                        &self.dispatch,
                    ))
            } else {
                centered_status(tokens)
                    .child(render_icon(
                        "lucide/history.svg",
                        20.0,
                        rgb(tokens.ui.text_muted),
                    ))
                    .child(i18n.t("settings_view.help.release_history_empty"))
            };
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .bg(rgb(tokens.ui.bg))
                .child(state_body)
                .into_any_element()
        } else {
            let sidebar = div()
                .relative()
                .w(px(228.0))
                .max_w(relative(0.36))
                .flex_shrink_0()
                .bg(rgba((tokens.ui.bg_panel << 8) | 0x66))
                .border_r_1()
                .border_color(rgba((tokens.ui.border << 8) | 0x80))
                .child(
                    div()
                        .id("help-release-history-list")
                        .size_full()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .p(px(10.0))
                        .pr(px(12.0))
                        .overflow_y_scroll()
                        .track_scroll(&self.list_scroll)
                        .children(history.entries.iter().enumerate().map(|(index, release)| {
                            release_row(&frame, release, selected == Some(index), &self.dispatch)
                        }))
                        .when(history.has_more, |list| {
                            list.child(
                                div().pt(px(6.0)).flex_shrink_0().child(
                                    history_button(
                                        tokens,
                                        i18n.t("settings_view.help.release_history_load_more"),
                                        history.loading_more.then_some("lucide/loader-circle.svg"),
                                        ButtonVariant::Outline,
                                        busy,
                                        ReleaseHistoryRequest::LoadMore,
                                        &self.dispatch,
                                    )
                                    .w_full(),
                                ),
                            )
                        }),
                )
                .child(Scrollbar::new(&self.list_scroll));

            let detail = selected
                .and_then(|index| history.entries.get(index))
                .map(|release| self.release_detail(&frame, release, history.error.as_deref()))
                .unwrap_or_else(|| {
                    centered_status(tokens)
                        .child(i18n.t("settings_view.help.release_history_empty"))
                });

            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(sidebar)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .bg(rgb(tokens.ui.bg))
                        .text_color(rgb(tokens.ui.text))
                        .child(detail),
                )
                .into_any_element()
        };

        let form = overlay_content_boundary(
            dialog_content(tokens)
                .flex()
                .flex_col()
                .w(px(900.0))
                .max_w(relative(0.92))
                .h(px(720.0))
                .max_h(relative(0.90))
                .child(header)
                .child(content)
                .child(dialog_footer(tokens).flex_shrink_0().child(history_button(
                    tokens,
                    i18n.t("settings_view.help.legal_notice_close"),
                    None,
                    ButtonVariant::Secondary,
                    false,
                    ReleaseHistoryRequest::Close,
                    &self.dispatch,
                ))),
        );
        let dispatch = self.dispatch.clone();
        let backdrop =
            dismissible_dialog_backdrop().on_mouse_down(MouseButton::Left, move |_, _, cx| {
                dispatch(ReleaseHistoryRequest::Close, cx);
                cx.stop_propagation();
            });
        settings_dialog_transition(tokens, "help-release-history-dialog", backdrop, form, phase)
    }
}

impl ReleaseHistoryDialog {
    fn release_detail(
        &self,
        frame: &ReleaseHistoryDialogFrame,
        release: &ReleaseHistoryEntry,
        error: Option<&str>,
    ) -> Div {
        let tokens = &frame.tokens;
        let empty_body;
        let body = if release.body.is_empty() {
            empty_body = frame.i18n.t("settings_view.help.no_changelog");
            &empty_body
        } else {
            &release.body
        };

        let mut meta = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(tokens.metrics.ui_text_xs))
            .text_color(rgb(tokens.ui.text_muted))
            .child(
                div()
                    .font_family(frame.markdown_options.code_font_family.clone())
                    .child(release.tag_name.clone()),
            );
        if let Some(date) = release.published_date.as_deref() {
            meta = meta.child("·").child(date.to_owned());
        }

        div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .px(px(24.0))
                    .py(px(14.0))
                    .bg(rgba((tokens.ui.bg_panel << 8) | 0x26))
                    .border_b_1()
                    .border_color(rgba((tokens.ui.border << 8) | 0x80))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .text_size(px(tokens.metrics.ui_text_base))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(tokens.ui.text_heading))
                                            .child(release.name.clone()),
                                    )
                                    .children(release_badges(frame, release)),
                            )
                            .child(meta),
                    )
                    .child(
                        div().flex_shrink_0().child(history_button(
                            tokens,
                            frame
                                .i18n
                                .t("settings_view.help.release_history_open_in_browser"),
                            Some("lucide/external-link.svg"),
                            ButtonVariant::Outline,
                            false,
                            ReleaseHistoryRequest::OpenExternal(release.html_url.clone()),
                            &self.dispatch,
                        )),
                    ),
            )
            .when_some(error, |detail, error| {
                detail.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(24.0))
                        .py(px(8.0))
                        .bg(rgba((tokens.ui.error << 8) | 0x14))
                        .border_b_1()
                        .border_color(rgba((tokens.ui.error << 8) | 0x33))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(tokens.ui.error))
                        .child(render_icon(
                            "lucide/alert-circle.svg",
                            14.0,
                            rgb(tokens.ui.error),
                        ))
                        .child(frame.i18n.t(error)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(24.0))
                    .py(px(16.0))
                    .child(markdown_virtual_with_code_actions(
                        "help-release-history-markdown",
                        tokens,
                        body,
                        &frame.markdown_options,
                        &self.markdown_scroll,
                        &frame.markdown_actions,
                    )),
            )
    }
}

fn history_button(
    tokens: &ThemeTokens,
    label: String,
    icon: Option<&'static str>,
    variant: ButtonVariant,
    disabled: bool,
    request: ReleaseHistoryRequest,
    dispatch: &ReleaseHistoryDispatch,
) -> Div {
    let dispatch = dispatch.clone();
    toolbar_button(
        tokens,
        label,
        icon.map(|icon| render_icon(icon, 14.0, rgb(tokens.ui.text))),
        ToolbarButtonOptions {
            button: ButtonOptions {
                variant,
                size: ButtonSize::Sm,
                radius: ButtonRadius::Md,
                disabled,
            },
            ..Default::default()
        },
    )
    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
        if !disabled {
            dispatch(request.clone(), cx);
        }
        cx.stop_propagation();
    })
}

fn release_row(
    frame: &ReleaseHistoryDialogFrame,
    release: &ReleaseHistoryEntry,
    selected: bool,
    dispatch: &ReleaseHistoryDispatch,
) -> impl IntoElement {
    let tokens = &frame.tokens;
    let tag = release.tag_name.clone();
    let dispatch = dispatch.clone();
    let badges: Vec<Div> = release_badges(frame, release).collect();
    let has_meta_row = release.published_date.is_some() || !badges.is_empty();
    div()
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pl(px(12.0))
        .pr(px(10.0))
        .py(px(8.0))
        .rounded(px(tokens.radii.md))
        .border_1()
        .cursor_pointer()
        .when(selected, |row| {
            row.bg(rgba((tokens.ui.accent << 8) | 0x18))
                .border_color(rgba((tokens.ui.accent << 8) | 0x40))
                .text_color(rgb(tokens.ui.text_heading))
        })
        .when(!selected, |row| {
            row.border_color(rgba(0x00000000))
                .text_color(rgb(tokens.ui.text))
                .hover(|row| row.bg(rgb(tokens.ui.bg_hover)))
        })
        .when(selected, |row| {
            row.child(
                div()
                    .absolute()
                    .left(px(3.0))
                    .top(px(8.0))
                    .bottom(px(8.0))
                    .w(px(2.5))
                    .rounded_full()
                    .bg(rgb(tokens.ui.accent)),
            )
        })
        .child(
            div()
                .min_w(px(0.0))
                .truncate()
                .font_family(frame.markdown_options.code_font_family.clone())
                .text_size(px(tokens.metrics.ui_text_sm))
                .font_weight(FontWeight::MEDIUM)
                .child(tag.clone()),
        )
        .when(has_meta_row, |row| {
            row.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .min_w(px(0.0))
                    .child(
                        div().min_w(px(0.0)).children(
                            release
                                .published_date
                                .as_deref()
                                .map(|date| date_label(tokens, date)),
                        ),
                    )
                    .when(!badges.is_empty(), |meta| {
                        meta.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .children(badges),
                        )
                    }),
            )
        })
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            dispatch(ReleaseHistoryRequest::Select(tag.clone()), cx);
            cx.stop_propagation();
        })
}

fn release_badges(
    frame: &ReleaseHistoryDialogFrame,
    release: &ReleaseHistoryEntry,
) -> impl Iterator<Item = Div> + use<> {
    [
        (release.version == frame.current_version).then(|| {
            badge(
                frame,
                "settings_view.help.release_history_current",
                frame.tokens.ui.accent,
            )
        }),
        release.prerelease.then(|| {
            badge(
                frame,
                "settings_view.help.release_history_prerelease",
                frame.tokens.ui.warning,
            )
        }),
    ]
    .into_iter()
    .flatten()
}

fn badge(frame: &ReleaseHistoryDialogFrame, key: &str, tint: u32) -> Div {
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.5))
        .rounded_full()
        .bg(rgba((tint << 8) | 0x22))
        .text_size(px(frame.tokens.metrics.ui_text_2xs))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(tint))
        .child(frame.i18n.t(key))
}

fn date_label(tokens: &ThemeTokens, date: &str) -> Div {
    div()
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.text_muted))
        .child(date.to_owned())
}

fn centered_status(tokens: &ThemeTokens) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .gap(px(tokens.spacing.three))
        .text_center()
        .text_size(px(tokens.metrics.ui_text_sm))
        .text_color(rgb(tokens.ui.text_muted))
}
