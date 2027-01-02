// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{plugin_entity, plugin_host, plugin_runtime};
use base64::Engine;
use gpui::{
    AnyElement, App, BoxShadow, Context, CursorStyle, DispatchPhase, Entity, Focusable, FontWeight,
    ListAlignment, MouseButton, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Render,
    RenderImage, Rgba, ScrollEvent, ScrollHandle, Window, div, point, prelude::*, px, rgb, rgba,
    svg,
};
use oxideterm_gpui_editor::TextEditorView;
use oxideterm_gpui_editor::line_edit::{FieldEvent, LineField};
use oxideterm_gpui_ui::badge::{StatusPillOptions, StatusTone, status_pill, status_pill_element};
use oxideterm_gpui_ui::button::{
    ActionChipOptions, ActionChipTextTone, ButtonRadius, ButtonVariant, IconButtonOptions,
    ToolbarButtonOptions, action_chip, icon_button, icon_button_with_tooltip,
    toolbar_action_button,
};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_gpui_ui::scroll::ScrollableElement;
use oxideterm_gpui_ui::slider::{SliderView, slider, slider_pointer_percent, slider_thumb_width};
use oxideterm_gpui_ui::state::{empty_state, error_state, loading_state};
use oxideterm_gpui_ui::surface::{
    color_with_alpha, control_border_color, control_field_fill_color, control_soft_fill_color,
    control_soft_hover_color, hairline_divider_color, modern_control_shadow,
};
use oxideterm_gpui_ui::typography::tabular_nums_features;
use oxideterm_gpui_ui::virtual_list::{
    TauriVirtualListSpec, tauri_virtual_list, tauri_virtual_list_state,
};
use oxideterm_i18n::I18n;
use oxideterm_plugin_host_api::runtime::{NativeProcessPluginRuntime, PluginRuntimeBridge};
use oxideterm_preview::PreviewAssetOwner;
use oxideterm_preview::plugin::{InspectionField, InspectionPage, TablePage};
use oxideterm_theme::ThemeTokens;
use std::sync::Arc;
use std::{io::Cursor, time::Duration};
mod inspection;
mod table;

const PDF_MIN_ZOOM: f32 = 0.25;
const PDF_MAX_ZOOM: f32 = 4.0;
const PDF_ZOOM_STEP_PERCENT: f32 = 25.0;

fn parse_pdf_zoom_percent(raw: &str) -> Option<f32> {
    let trimmed = raw.trim().trim_end_matches('%').trim();
    if trimmed.is_empty() {
        return None;
    }
    let percent = trimmed.parse::<f32>().ok()?;
    if !percent.is_finite() || percent <= 0.0 {
        return None;
    }
    Some((percent / 100.0).clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM))
}

fn step_pdf_zoom(current: f32, delta_percent: f32) -> f32 {
    let next_percent = ((current * 100.0).round() + delta_percent)
        .clamp(PDF_MIN_ZOOM * 100.0, PDF_MAX_ZOOM * 100.0);
    next_percent / 100.0
}

enum RenderedPage {
    Image(Arc<RenderImage>, u32, f32),
    Table(TablePage),
    Inspection(InspectionPage),
}

type PreviewProvider = (plugin_host::NativePluginInfo, String);
#[derive(Default)]
struct PageSession {
    process: Option<NativeProcessPluginRuntime>,
    // Keep only the current and previous decoded PDF page, never live database results.
    images: std::collections::VecDeque<(
        (u32, u32, std::time::SystemTime, u64),
        Arc<RenderImage>,
        u32,
        f32,
    )>,
}

/// The preview owns both its source lease and its cancellable renderer job.
pub struct PluginFilePreview {
    source: Option<PreviewAssetOwner>,
    plugins: Entity<plugin_entity::PluginWorkspaceEntity>,
    runtime: Arc<tokio::runtime::Runtime>,
    tokens: ThemeTokens,
    i18n: I18n,
    page: u32,
    page_count: u32,
    zoom: f32,
    zoom_field: Entity<LineField>,
    editing_zoom: bool,
    width: f32,
    stage_scroll: ScrollHandle,
    page_slider_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<Pixels>>>,
    dragging_page_slider: Option<u32>,
    page_scrub_job: Option<gpui::Task<()>>,
    image: Option<Arc<RenderImage>>,
    table: Option<Arc<TablePage>>,
    selected_table: Option<String>,
    table_scroll: Option<gpui::ListState>,
    inspection: Option<Arc<InspectionPage>>,
    inspection_tab: usize,
    hex_editor: Option<Entity<TextEditorView>>,
    offset_editor: Option<Entity<TextEditorView>>,
    hex_offset: u64,
    offset_error: bool,
    copied_field: Option<String>,
    copy_feedback_job: Option<gpui::Task<()>>,
    aspect: f32,
    error_key: Option<&'static str>,
    loading: bool,
    session: Arc<std::sync::Mutex<PageSession>>,
    active_provider: Option<PreviewProvider>,
    width_job: Option<gpui::Task<()>>,
    requested_width: u32,
    job: Option<tokio::task::AbortHandle>,
    delivery: Option<gpui::Task<()>>,
    _registry_subscription: gpui::Subscription,
    _zoom_field_sub: gpui::Subscription,
    _zoom_blur_sub: Option<gpui::Subscription>,
}

impl PluginFilePreview {
    pub fn new(
        plugins: Entity<plugin_entity::PluginWorkspaceEntity>,
        runtime: Arc<tokio::runtime::Runtime>,
        tokens: ThemeTokens,
        i18n: I18n,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&plugins, |this, _, cx| {
            if this.source.is_none() {
                return;
            }
            let provider = this.provider(cx);
            if provider == this.active_provider {
                return;
            }
            this.session = Default::default();
            this.active_provider = None;
            this.width_job = None;
            if provider.is_none() {
                this.cancel();
                if let Some(image) = this.image.take() {
                    cx.drop_image(image, None);
                }
                this.error_key = Some("file_preview.plugin_required");
                this.table = None;
                this.table_scroll = None;
                this.inspection = None;
                this.hex_editor = None;
                this.offset_editor = None;
                cx.notify();
            } else {
                this.render_page(cx);
            }
        });
        let zoom_field = cx.new(|cx| LineField::new(tokens, "100".into(), true, cx).fill_height());
        let zoom_field_sub = cx.subscribe(&zoom_field, |this, _, event, cx| match event {
            FieldEvent::Submit => this.commit_zoom_input(cx),
            FieldEvent::Cancel => {
                this.editing_zoom = false;
                cx.notify();
            }
            FieldEvent::Changed => {}
        });
        cx.on_release(|this, cx| {
            if let Some(image) = this.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            source: None,
            plugins,
            runtime,
            tokens,
            i18n,
            page: 0,
            page_count: 0,
            zoom: 1.0,
            zoom_field,
            editing_zoom: false,
            width: 800.0,
            stage_scroll: ScrollHandle::new(),
            page_slider_bounds: std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default())),
            dragging_page_slider: None,
            page_scrub_job: None,
            image: None,
            table: None,
            selected_table: None,
            table_scroll: None,
            inspection: None,
            inspection_tab: 0,
            hex_editor: None,
            offset_editor: None,
            hex_offset: 0,
            offset_error: false,
            copied_field: None,
            copy_feedback_job: None,
            aspect: 1.0,
            error_key: None,
            loading: false,
            session: Default::default(),
            active_provider: None,
            width_job: None,
            requested_width: 0,
            job: None,
            delivery: None,
            _registry_subscription: subscription,
            _zoom_field_sub: zoom_field_sub,
            _zoom_blur_sub: None,
        }
    }

    pub fn owns_keyboard(&self, window: &Window, cx: &App) -> bool {
        (self.editing_zoom && self.zoom_field.read(cx).focus_handle(cx).is_focused(window))
            || self
                .offset_editor
                .as_ref()
                .is_some_and(|editor| editor.read(cx).contains_focus(window, cx))
    }

    pub fn set_appearance(&mut self, tokens: ThemeTokens, i18n: I18n, cx: &mut Context<Self>) {
        self.tokens = tokens;
        self.i18n = i18n;
        self.zoom_field
            .update(cx, |field, cx| field.environment(tokens, "100".into(), cx));
        cx.notify();
    }

    pub fn set_source(&mut self, source: PreviewAssetOwner, cx: &mut Context<Self>) {
        self.session = Default::default();
        self.active_provider = None;
        self.width_job = None;
        self.page_count = 0;
        self.source = Some(source);
        self.page = 0;
        self.editing_zoom = false;
        self.dragging_page_slider = None;
        self.page_scrub_job = None;
        self.stage_scroll.set_offset(point(px(0.0), px(0.0)));
        self.selected_table = None;
        self.inspection = None;
        self.hex_editor = None;
        self.offset_editor = None;
        self.hex_offset = 0;
        self.offset_error = false;
        self.copied_field = None;
        self.copy_feedback_job = None;
        self.render_page(cx);
    }

    fn provider(&self, cx: &App) -> Option<(plugin_host::NativePluginInfo, String)> {
        let mime = self.source.as_ref()?.mime_type();
        self.plugins.read(cx).registry().file_preview_provider(mime)
    }

    fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
        self.delivery = None;
        self.page_scrub_job = None;
        self.loading = false;
    }

    fn page_from_slider_x(&self, x: Pixels) -> u32 {
        if self.page_count <= 1 {
            return 0;
        }
        let bounds = self.page_slider_bounds.get();
        let width = f32::from(bounds.size.width).max(1.0);
        let ratio = slider_pointer_percent(
            f32::from(x - bounds.origin.x),
            width,
            slider_thumb_width(&self.tokens),
        );
        (ratio * (self.page_count - 1) as f32).round() as u32
    }

    fn update_page_slider_drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.page_count <= 1 {
            return;
        }
        let target = self.page_from_slider_x(x);
        if self.dragging_page_slider == Some(target) {
            return;
        }
        self.dragging_page_slider = Some(target);
        // Debounce intermediate PDF rasterization while scrubbing so dragging
        // stays fluid at full frame rate yet still previews when pausing.
        self.page_scrub_job = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(140))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.page_scrub_job = None;
                if let Some(pending) = this.dragging_page_slider
                    && pending != this.page
                {
                    this.page = pending;
                    this.stage_scroll.set_offset(point(px(0.0), px(0.0)));
                    this.render_page(cx);
                }
            });
        }));
        cx.notify();
    }

    fn commit_page_slider_drag(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.dragging_page_slider.take() else {
            return;
        };
        self.page_scrub_job = None;
        if target != self.page {
            self.page = target;
            self.stage_scroll.set_offset(point(px(0.0), px(0.0)));
            self.render_page(cx);
        } else {
            cx.notify();
        }
    }

    fn pixel_width(&self) -> u32 {
        (self.width * self.zoom * 2.).clamp(256., 2048.) as u32
    }

    fn apply_pdf_zoom(&mut self, next_zoom: f32, immediate: bool, cx: &mut Context<Self>) {
        let clamped = next_zoom.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);
        let was_editing = self.editing_zoom;
        self.editing_zoom = false;
        if (clamped - self.zoom).abs() < 0.001 {
            if was_editing {
                cx.notify();
            }
            return;
        }
        self.zoom = clamped;
        if immediate {
            // Skip redundant PDF re-rasterization when the target pixel width is unchanged
            // (for example, zooming further above the plugin's 2048px raster cap).
            if self.image.is_some()
                && self.error_key.is_none()
                && self.pixel_width() == self.requested_width
            {
                self.width_job = None;
                cx.notify();
            } else {
                self.render_page(cx);
            }
        } else {
            self.resize_pdf(cx);
            cx.notify();
        }
    }

    fn begin_zoom_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let current = format!("{}", (self.zoom * 100.0).round() as u32);
        self.zoom_field.update(cx, |field, cx| {
            field.environment(self.tokens, "100".into(), cx);
            field.reset(&current, true, cx);
        });
        self.editing_zoom = true;
        let handle = self.zoom_field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn commit_zoom_input(&mut self, cx: &mut Context<Self>) {
        if !self.editing_zoom {
            return;
        }
        let raw = self.zoom_field.read(cx).text().to_owned();
        if let Some(next_zoom) = parse_pdf_zoom_percent(&raw) {
            self.apply_pdf_zoom(next_zoom, true, cx);
        } else {
            self.editing_zoom = false;
            cx.notify();
        }
    }

    fn resize_pdf(&mut self, cx: &mut Context<Self>) {
        self.width_job = None;
        if self.pixel_width() == self.requested_width || self.error_key.is_some() {
            return;
        }
        self.width_job = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = view.update(cx, |this, cx| {
                if !this.loading
                    && this.requested_width != this.pixel_width()
                    && this.error_key.is_none()
                {
                    this.render_page(cx);
                }
            });
        }));
    }

    fn render_page(&mut self, cx: &mut Context<Self>) {
        self.cancel();
        let Some(source) = self.source.clone() else {
            return;
        };
        let Some((plugin, command)) = self.provider(cx) else {
            self.error_key = Some("file_preview.plugin_required");
            cx.notify();
            return;
        };
        self.error_key = None;
        self.loading = true;
        let page = self.page;
        self.width_job = None;
        self.active_provider = Some((plugin.clone(), command.clone()));
        let width = self.pixel_width();
        self.requested_width = width;
        let task = self.runtime.spawn(render_page(
            self.session.clone(),
            plugin,
            command,
            source,
            page,
            width,
            self.selected_table.clone(),
        ));
        self.job = Some(task.abort_handle());
        self.delivery = Some(cx.spawn(async move |view, cx| {
            let result = task.await.unwrap_or(Err("file_preview.failed"));
            let _ = view.update(cx, |this, cx| {
                this.loading = false;
                this.job = None;
                if let Some(image) = this.image.take() {
                    cx.drop_image(image, None);
                }
                this.table = None;
                this.table_scroll = None;
                this.inspection = None;
                match result {
                    Ok(RenderedPage::Image(image, page_count, aspect)) => {
                        this.image = Some(image);
                        this.page_count = page_count;
                        this.aspect = aspect;
                        this.resize_pdf(cx);
                    }
                    Ok(RenderedPage::Table(table)) => {
                        this.selected_table = table.selected_table.clone();
                        this.page_count = table.page_count;
                        let metrics =
                            oxideterm_gpui_ui::TauriTableMetrics::from_tokens(&this.tokens);
                        this.table_scroll = Some(tauri_virtual_list_state(
                            table.rows.len(),
                            ListAlignment::Top,
                            TauriVirtualListSpec::new(px(metrics.row_min_height), 4),
                        ));
                        this.table = Some(Arc::new(table));
                    }
                    Ok(RenderedPage::Inspection(page)) => {
                        this.page_count = page.objects.len() as u32;
                        this.inspection = Some(Arc::new(page));
                        this.inspection_tab = 0;
                        this.hex_editor = None;
                        this.offset_editor = None;
                    }
                    Err(key) => {
                        this.image = None;
                        this.error_key = Some(key);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn preview_card_radius(&self) -> f32 {
        if self.tokens.is_modern_shell() {
            self.tokens.radii.modern_scaled(12.0, 16.0)
        } else {
            self.tokens.radii.md
        }
    }

    pub(super) fn preview_control_radius(&self) -> f32 {
        if self.tokens.is_modern_shell() {
            self.tokens.radii.modern_scaled(8.0, 12.0)
        } else {
            self.tokens.radii.sm
        }
    }

    pub(super) fn preview_row_radius(&self) -> f32 {
        if self.tokens.is_modern_shell() {
            self.tokens.radii.modern_row()
        } else {
            self.tokens.radii.sm
        }
    }

    pub(super) fn preview_border_color(&self) -> Rgba {
        if self.tokens.is_modern_shell() {
            control_border_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.border)
        }
    }

    pub(super) fn preview_hairline_color(&self) -> Rgba {
        hairline_divider_color(&self.tokens, false)
    }

    pub(super) fn preview_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub(super) fn preview_spinner(&self, id: &'static str, size: f32) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(size))
                .text_color(rgb(self.tokens.ui.accent)),
        )
    }

    pub(super) fn preview_toolbar_shell(&self) -> gpui::Div {
        div()
            .flex_none()
            .w_full()
            .min_w_0()
            .px_4()
            .py(px(8.0))
            .bg(rgb(self.tokens.ui.bg_panel))
            .border_b_1()
            .border_color(self.preview_hairline_color())
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
    }

    pub(super) fn preview_control_group(&self) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .p(px(2.0))
            .rounded(px(self.preview_control_radius()))
            .border_1()
            .border_color(control_border_color(&self.tokens))
            .bg(control_soft_fill_color(&self.tokens))
    }

    pub(super) fn preview_card(&self) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        div()
            .w_full()
            .min_w_0()
            .rounded(px(self.preview_card_radius()))
            .border_1()
            .border_color(self.preview_border_color())
            .bg(rgb(self.tokens.ui.bg_panel))
            .overflow_hidden()
            .when(modern, |card| {
                card.shadow(modern_control_shadow(&self.tokens))
            })
    }

    pub(super) fn preview_icon_button(
        &self,
        id: &'static str,
        icon: LucideIcon,
        tooltip: String,
        disabled: bool,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        icon_button_with_tooltip(
            &self.tokens,
            icon.path(),
            14.0,
            rgb(self.tokens.ui.text),
            IconButtonOptions {
                disabled,
                hover_background: Some(control_soft_hover_color(&self.tokens)),
                ..IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Sm)
            },
            tooltip,
            id,
            true,
            cx.listener(move |this, _, _, cx| {
                if !disabled {
                    action(this, cx);
                }
                cx.stop_propagation();
            }),
        )
    }

    pub(super) fn preview_compact_button(
        &self,
        label: String,
        icon: Option<LucideIcon>,
        variant: ButtonVariant,
        disabled: bool,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let icon_el = icon.map(|icon| Self::preview_icon(icon, 13.0, rgb(self.tokens.ui.text)));
        let mut options = ToolbarButtonOptions::compact_text(
            variant,
            ButtonRadius::Sm,
            28.0,
            10.0,
            self.tokens.metrics.ui_text_xs,
        );
        options.button.disabled = disabled;
        options.icon_gap = Some(6.0);
        toolbar_action_button(
            &self.tokens,
            label,
            icon_el,
            options,
            cx.listener(move |this, _, _, cx| {
                if !disabled {
                    action(this, cx);
                }
                cx.stop_propagation();
            }),
        )
    }

    pub(super) fn render_loading_panel(&self, id: &'static str) -> gpui::Div {
        div()
            .w_full()
            .min_h(px(360.0))
            .flex()
            .items_center()
            .justify_center()
            .child(loading_state(
                &self.tokens,
                self.preview_spinner(id, 20.0),
                self.i18n.t("file_preview.loading"),
                None,
            ))
    }

    pub(super) fn render_error_panel(
        &self,
        key: &'static str,
        on_retry: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let retry = self
            .preview_compact_button(
                self.i18n.t("file_preview.retry"),
                Some(LucideIcon::RefreshCw),
                ButtonVariant::Secondary,
                self.loading,
                on_retry,
                cx,
            )
            .mt(px(self.tokens.spacing.three));
        div()
            .w_full()
            .min_h(px(360.0))
            .flex()
            .items_center()
            .justify_center()
            .child(error_state(
                &self.tokens,
                Self::preview_icon(LucideIcon::AlertTriangle, 20.0, rgb(self.tokens.ui.error)),
                self.i18n.t(key),
                None,
                Some(retry.into_any_element()),
            ))
    }

    pub(super) fn render_empty_panel(&self, icon: LucideIcon, title: String) -> gpui::Div {
        div()
            .w_full()
            .min_h(px(360.0))
            .flex()
            .items_center()
            .justify_center()
            .child(empty_state(
                &self.tokens,
                Self::preview_icon(icon, 20.0, rgb(self.tokens.ui.accent)),
                title,
                None,
                None,
            ))
    }

    pub(super) fn mark_field_copied(&mut self, key: String, cx: &mut Context<Self>) {
        self.copied_field = Some(key);
        self.copy_feedback_job = Some(cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1500))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.copied_field = None;
                this.copy_feedback_job = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn format_byte_size(bytes: u64) -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = KB * 1024.0;
        const GB: f64 = MB * 1024.0;
        if bytes < 1024 {
            format!("{bytes} B")
        } else if (bytes as f64) < MB {
            format!("{:.1} KB", bytes as f64 / KB)
        } else if (bytes as f64) < GB {
            format!("{:.2} MB", bytes as f64 / MB)
        } else {
            format!("{:.2} GB", bytes as f64 / GB)
        }
    }
}

impl Drop for PluginFilePreview {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Render for PluginFilePreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self._zoom_blur_sub.is_none() {
            let handle = self.zoom_field.read(cx).focus_handle(cx);
            self._zoom_blur_sub = Some(cx.on_blur(&handle, window, |this, _, cx| {
                if !this.editing_zoom {
                    return;
                }
                // Defer past LineField's own blur handler (which commits any active IME composition)
                // and past toolbar button mouse-down handlers that supersede pending edits.
                let view = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.editing_zoom && !this.zoom_field.read(cx).composing() {
                            this.commit_zoom_input(cx);
                        }
                    });
                });
            }));
        }
        if self.source.as_ref().is_some_and(|source| {
            matches!(
                source.mime_type(),
                "application/pkix-cert" | "application/x-oxideterm-binary"
            )
        }) {
            return self.render_inspection(cx);
        }
        if self
            .source
            .as_ref()
            .is_some_and(|source| source.mime_type() != "application/pdf")
        {
            return self.render_database(cx);
        }
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let view = cx.entity();
        let drag_view = view.downgrade();
        let is_dragging_slider = self.dragging_page_slider.is_some();
        let width_probe = gpui::canvas(
            move |bounds, _, cx| {
                view.update(cx, |this, cx| {
                    // Measure the non-scrolling viewport width and subtract horizontal stage
                    // padding (2 * 20px) + 4px paper border so 100% zoom never triggers
                    // horizontal overflow and zooming > 100% never feeds back into `width`.
                    let width = (f32::from(bounds.size.width) - 44.0).max(100.0);
                    if (this.width - width).abs() > 1.0 {
                        this.width = width;
                        this.resize_pdf(cx);
                        cx.notify();
                    }
                });
            },
            move |_, _, window, _| {
                if !is_dragging_slider {
                    return;
                }
                let move_view = drag_view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                    if phase == DispatchPhase::Capture
                        && let Some(view) = move_view.upgrade()
                        && view.read(cx).dragging_page_slider.is_some()
                    {
                        view.update(cx, |this, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                this.update_page_slider_drag(event.position.x, cx);
                            } else {
                                this.commit_page_slider_drag(cx);
                            }
                        });
                    }
                });
                let up_view = drag_view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _window, cx| {
                    if phase == DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && let Some(view) = up_view.upgrade()
                        && view.read(cx).dragging_page_slider.is_some()
                    {
                        view.update(cx, |this, cx| {
                            this.commit_page_slider_drag(cx);
                        });
                    }
                });
            },
        )
        .flex_none()
        .w_full()
        .h(px(0.0));

        let displayed_page = self.dragging_page_slider.unwrap_or(self.page);
        let current_page = if self.page_count == 0 {
            0
        } else {
            displayed_page + 1
        };
        let page_group = self
            .preview_control_group()
            .child(self.preview_icon_button(
                "pdf-prev-page",
                LucideIcon::ChevronLeft,
                self.i18n.t("file_preview.previous"),
                self.loading || self.page == 0,
                |this, cx| {
                    this.dragging_page_slider = None;
                    this.page -= 1;
                    this.stage_scroll.set_offset(point(px(0.0), px(0.0)));
                    this.render_page(cx);
                },
                cx,
            ))
            .child(
                div()
                    .min_w(px(64.0))
                    .px_2()
                    .text_center()
                    .font_family(self.tokens.metrics.markdown_code_font_family)
                    .font_features(tabular_nums_features())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(format!("{current_page} / {}", self.page_count)),
            )
            .child(self.preview_icon_button(
                "pdf-next-page",
                LucideIcon::ChevronRight,
                self.i18n.t("file_preview.next"),
                self.loading || self.page + 1 >= self.page_count,
                |this, cx| {
                    this.dragging_page_slider = None;
                    this.page += 1;
                    this.stage_scroll.set_offset(point(px(0.0), px(0.0)));
                    this.render_page(cx);
                },
                cx,
            ));

        let mut left_controls = div().flex().items_center().gap(px(10.0)).child(page_group);
        if self.page_count > 1 {
            let view = cx.entity();
            let bounds = self.page_slider_bounds.clone();
            let page_slider = slider(
                &self.tokens,
                SliderView {
                    min: 0.0,
                    max: (self.page_count - 1) as f32,
                    value: displayed_page as f32,
                    disabled: false,
                },
            )
            .w(px(136.0))
            .h(px(26.0))
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                view.update(cx, |this, cx| {
                    this.update_page_slider_drag(event.position.x, cx);
                });
                cx.stop_propagation();
            });
            left_controls = left_controls.child(div().w(px(136.0)).flex_none().child(
                oxideterm_gpui_ui::text_input::text_input_anchor_probe(
                    oxideterm_gpui_ui::text_input::TextInputAnchorId(0),
                    page_slider,
                    move |anchor, _, _| bounds.set(anchor.bounds),
                ),
            ));
        }

        let zoom_pct = (self.zoom * 100.0).round() as u32;
        let is_fit_width = (self.zoom - 1.0).abs() < 0.01;
        let zoom_value_control: AnyElement = if self.editing_zoom {
            div()
                .w(px(64.0))
                .h(px(24.0))
                .px(px(6.0))
                .rounded(px(self.tokens.radii.sm))
                .border_1()
                .border_color(rgb(theme.accent))
                .bg(control_field_fill_color(&self.tokens))
                .overflow_hidden()
                .clip_rounded()
                .flex()
                .items_center()
                .gap(px(2.0))
                .font_family(self.tokens.metrics.markdown_code_font_family)
                .font_features(tabular_nums_features())
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.zoom_field.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(theme.text_muted))
                        .child("%"),
                )
                .into_any_element()
        } else {
            let hover_bg = control_soft_hover_color(&self.tokens);
            div()
                .min_w(px(54.0))
                .h(px(24.0))
                .px(px(6.0))
                .rounded(px(self.tokens.radii.sm))
                .flex()
                .items_center()
                .justify_center()
                .font_family(self.tokens.metrics.markdown_code_font_family)
                .font_features(tabular_nums_features())
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.text))
                .when(!self.loading, |el| {
                    el.cursor_text()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.begin_zoom_edit(window, cx);
                                cx.stop_propagation();
                            }),
                        )
                })
                .child(format!("{zoom_pct}%"))
                .into_any_element()
        };
        let zoom_group = self
            .preview_control_group()
            .child(self.preview_icon_button(
                "pdf-zoom-out",
                LucideIcon::Minus,
                "-25%".into(),
                self.loading || self.zoom <= PDF_MIN_ZOOM + 0.001,
                |this, cx| {
                    this.apply_pdf_zoom(step_pdf_zoom(this.zoom, -PDF_ZOOM_STEP_PERCENT), true, cx);
                },
                cx,
            ))
            .child(zoom_value_control)
            .child(self.preview_icon_button(
                "pdf-zoom-in",
                LucideIcon::Plus,
                "+25%".into(),
                self.loading || self.zoom >= PDF_MAX_ZOOM - 0.001,
                |this, cx| {
                    this.apply_pdf_zoom(step_pdf_zoom(this.zoom, PDF_ZOOM_STEP_PERCENT), true, cx);
                },
                cx,
            ));

        let fit_chip = action_chip(
            &self.tokens,
            self.i18n.t("file_preview.fit_width"),
            None,
            ActionChipOptions::new()
                .active(is_fit_width)
                .disabled(self.loading)
                .height(30.0)
                .padding_x(10.0)
                .font_size(self.tokens.metrics.ui_text_xs)
                .radius(ButtonRadius::Sm)
                .idle_text_tone(ActionChipTextTone::Primary),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !this.loading {
                    this.apply_pdf_zoom(1.0, true, cx);
                }
                cx.stop_propagation();
            }),
        );

        let mut right_controls = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(zoom_group)
            .child(fit_chip);
        if self.loading && self.image.is_some() {
            right_controls = right_controls.child(self.preview_spinner("pdf-inline-loading", 14.0));
        }
        right_controls = right_controls.child(self.preview_icon_button(
            "pdf-reload",
            LucideIcon::RefreshCw,
            self.i18n.t("file_preview.retry"),
            self.loading,
            |this, cx| this.render_page(cx),
            cx,
        ));

        let toolbar = self
            .preview_toolbar_shell()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.editing_zoom {
                        this.commit_zoom_input(cx);
                    }
                }),
            )
            .child(left_controls)
            .child(right_controls);

        let mut stage = div()
            .min_w_full()
            .min_h_full()
            .px_5()
            .py_5()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                let zoom_modifier = (event.modifiers.platform || event.modifiers.control)
                    && !event.modifiers.alt
                    && !event.modifiers.shift;
                if !zoom_modifier || this.image.is_none() || this.error_key.is_some() {
                    return;
                }
                let vertical = f32::from(event.delta.pixel_delta(px(24.0)).y);
                if vertical.abs() < f32::EPSILON {
                    return;
                }
                let factor = (1.0 + vertical * 0.004).clamp(0.82, 1.22);
                this.apply_pdf_zoom(this.zoom * factor, false, cx);
                cx.stop_propagation();
            }));

        if let Some(key) = self.error_key {
            stage = stage.child(self.render_error_panel(key, |this, cx| this.render_page(cx), cx));
        } else if self.loading && self.image.is_none() {
            stage = stage.child(self.render_loading_panel("pdf-stage-loading"));
        } else if let Some(image) = self.image.clone() {
            let width = self.width * self.zoom;
            let paper_radius = if modern {
                self.tokens.radii.modern_scaled(4.0, 6.0)
            } else {
                2.0
            };
            let paper_border = if theme.is_light() {
                color_with_alpha(theme.border_strong, 0x55)
            } else {
                rgba(0xffffff1a)
            };
            let paper_shadow = vec![
                BoxShadow {
                    color: rgba(if theme.is_light() {
                        0x00000012
                    } else {
                        0x00000038
                    })
                    .into(),
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(8.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                BoxShadow {
                    color: rgba(if theme.is_light() {
                        0x00000018
                    } else {
                        0x0000004d
                    })
                    .into(),
                    offset: point(px(0.0), px(10.0)),
                    blur_radius: px(28.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ];
            let page_card = div()
                .flex_none()
                .rounded(px(paper_radius))
                .overflow_hidden()
                .clip_rounded()
                .border_1()
                .border_color(paper_border)
                .bg(rgb(0xffffff))
                .shadow(paper_shadow)
                .child(gpui::img(image).w(px(width)).h(px(width * self.aspect)));
            stage = stage.child(page_card);
        }

        let viewport = div()
            .id("plugin-document-viewport")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .restrict_scroll_to_axis()
            .overflow_scrollbar()
            .track_scroll(&self.stage_scroll)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.editing_zoom {
                        this.commit_zoom_input(cx);
                    }
                }),
            )
            .on_pinch(cx.listener(|this, event: &PinchEvent, _window, cx| {
                if this.image.is_none() || this.error_key.is_some() {
                    return;
                }
                let factor = (1.0 + event.delta).clamp(0.75, 1.35);
                this.apply_pdf_zoom(this.zoom * factor, false, cx);
                cx.stop_propagation();
            }))
            .child(stage);

        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .text_color(rgb(theme.text))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .child(toolbar)
            .child(width_probe)
            .child(viewport)
    }
}

async fn render_page(
    session: Arc<std::sync::Mutex<PageSession>>,
    plugin: plugin_host::NativePluginInfo,
    command: String,
    source: PreviewAssetOwner,
    page: u32,
    width: u32,
    table: Option<String>,
) -> Result<RenderedPage, &'static str> {
    let inspection = matches!(
        source.mime_type(),
        "application/pkix-cert" | "application/x-oxideterm-binary"
    );
    let certificate = source.mime_type() == "application/pkix-cert";
    let database = source.mime_type() != "application/pdf";
    let fail = if inspection {
        "file_preview.inspection_failed"
    } else if database {
        "file_preview.database_failed"
    } else {
        "file_preview.failed"
    };
    let plugin_host::NativePluginRuntimePlan::Process { entry } = plugin.runtime_plan else {
        return Err(fail);
    };
    let key = if !database {
        tokio::fs::metadata(source.path())
            .await
            .ok()
            .and_then(|m| Some((page, width, m.modified().ok()?, m.len())))
    } else {
        None
    };
    if let Some(key) = key {
        let guard = session.lock().unwrap();
        if let Some((_, image, count, aspect)) = guard.images.iter().find(|(k, ..)| *k == key) {
            return Ok(RenderedPage::Image(image.clone(), *count, *aspect));
        }
    }
    // Remove the process while a request is in flight: cancelling a partially
    // read response must kill that process, not reuse its protocol stream.
    let previous = session.lock().unwrap().process.take();
    let mut runtime = if let Some(previous) = previous {
        previous
    } else {
        let mut runtime = NativeProcessPluginRuntime::new(
            &plugin.manifest.id,
            plugin.install_dir,
            entry,
            Duration::from_secs(15),
        );
        // A dedicated process avoids blocking other plugins behind a long PDF render.
        // Dropping this future kills that process; the source lease outlives the job.
        let activated = runtime
            .activate(plugin_runtime::PluginActivateRequest {
                request_id: "preview-activate".into(),
                manifest: plugin.manifest,
                permissions: plugin_runtime::PluginPermissionSet::default(),
                timeout_ms: 15_000,
            })
            .await
            .map_err(|_| fail)?;
        if !matches!(
            activated.result,
            plugin_runtime::PluginResponseResult::Ok { .. }
        ) {
            return Err(fail);
        }
        runtime
    };
    let response = runtime
        .call(plugin_runtime::PluginRequest {
            request_id: "preview-render".into(),
            timeout_ms: Some(15_000),
            kind: plugin_runtime::PluginRequestKind::DispatchCommand {
                command,
                args: serde_json::json!({
                    "path": source.path(), "page": page, "width": width, "table": table,
                    "snapshot": source.ownership() == oxideterm_preview::PreviewAssetOwnership::OwnedTemp,
                }),
            },
        })
        .await
        .map_err(|_| fail)?;
    session.lock().unwrap().process = Some(runtime);
    let value = match response.result {
        plugin_runtime::PluginResponseResult::Ok { value } => value,
        plugin_runtime::PluginResponseResult::Error { error }
            if error.code == "database_too_large" =>
        {
            return Err("file_preview.database_limit");
        }
        plugin_runtime::PluginResponseResult::Error { error }
            if error.code == "no_certificates" =>
        {
            return Err("file_preview.no_certificates");
        }
        _ => return Err(fail),
    };
    if inspection {
        return InspectionPage::parse(value, page, certificate)
            .map(RenderedPage::Inspection)
            .map_err(|_| fail);
    }
    if database {
        return TablePage::parse(value, page, table.as_deref())
            .map(RenderedPage::Table)
            .map_err(|_| fail);
    }
    let count = value["pageCount"]
        .as_u64()
        .filter(|count| *count > page as u64 && *count <= 100_000)
        .ok_or(fail)? as u32;
    let png = value["png"]
        .as_str()
        .filter(|data| data.len() <= 16 * 1024 * 1024)
        .ok_or(fail)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(png)
        .map_err(|_| fail)?;
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| fail)?.to_rgba8();
    let (w, h) = image.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 8_000_000 {
        return Err(fail);
    }
    let mut pixels = image.into_raw();
    oxideterm_pixels::Transform::SwapRedBlue.apply(&mut pixels);
    let image = image::RgbaImage::from_raw(w, h, pixels).ok_or(fail)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
    let aspect = h as f32 / w as f32;
    if let Some(key) = key {
        let mut guard = session.lock().unwrap();
        guard.images.push_back((key, image.clone(), count, aspect));
        if guard.images.len() > 2 {
            guard.images.pop_front();
        }
    }
    Ok(RenderedPage::Image(image, count, aspect))
}

#[cfg(test)]
mod tests {
    use super::{PDF_MAX_ZOOM, PDF_MIN_ZOOM, parse_pdf_zoom_percent, step_pdf_zoom};

    #[test]
    fn pdf_zoom_input_parses_clamps_and_rejects_invalid_values() {
        assert_eq!(parse_pdf_zoom_percent("125"), Some(1.25));
        assert_eq!(parse_pdf_zoom_percent(" 75 % "), Some(0.75));
        assert_eq!(parse_pdf_zoom_percent("10"), Some(PDF_MIN_ZOOM));
        assert_eq!(parse_pdf_zoom_percent("999%"), Some(PDF_MAX_ZOOM));
        assert_eq!(parse_pdf_zoom_percent(""), None);
        assert_eq!(parse_pdf_zoom_percent("0"), None);
        assert_eq!(parse_pdf_zoom_percent("-50"), None);
        assert_eq!(parse_pdf_zoom_percent("NaN"), None);
        assert_eq!(parse_pdf_zoom_percent("abc"), None);
    }

    #[test]
    fn pdf_zoom_step_advances_in_25_percent_increments_within_bounds() {
        assert_eq!(step_pdf_zoom(1.0, 25.0), 1.25);
        assert_eq!(step_pdf_zoom(1.0, -25.0), 0.75);
        assert_eq!(step_pdf_zoom(0.3, -25.0), PDF_MIN_ZOOM);
        assert_eq!(step_pdf_zoom(3.9, 25.0), PDF_MAX_ZOOM);
    }
}
