// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Render a [`MarkdownDocument`] into a GPUI element tree.
//!
//! This module converts OxideTerm-owned markdown model nodes into composed
//! GPUI `Div` / `AnyElement` trees using only semantic theme tokens.

use std::{
    hash::{Hash, Hasher},
    ops::Range,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, Font, FontFeatures, FontStyle, FontWeight,
    Hsla, Image, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, StrikethroughStyle, Styled, StyledImage, StyledText,
    Task, TextAlign, TextRun, UnderlineStyle, Window, div, image_cache, img,
    prelude::FluentBuilder, px, relative, retain_recent, svg,
};
use oxideterm_gpui_ui::{ScrollableElement, Scrollbar};
use oxideterm_theme::ThemeTokens;

use crate::MarkdownVirtualListScrollHandle;
use crate::highlight;
use crate::layout::{MarkdownBlockLayout, MarkdownLayoutItem};
use crate::math;
use crate::mermaid;
use crate::model::{
    Block, BlockAlignment, CalloutKind, FootnoteDefinition, ImageDimensions, ImageLength, Inline,
    ListItem, MarkdownDocument, TableAlignment,
};
use crate::options::MarkdownOptions;
use crate::style;

mod text_index;
pub use text_index::visit_selectable_text;

const WINDOWED_MARKDOWN_MIN_ITEMS: usize = 24;
const MARKDOWN_VIRTUAL_OVERDRAW_PX: f32 = 480.0;
const MARKDOWN_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct MarkdownTextFragmentId {
    pub key: String,
    pub join_previous: bool,
}

impl From<String> for MarkdownTextFragmentId {
    fn from(key: String) -> Self {
        Self {
            key,
            join_previous: false,
        }
    }
}

#[derive(Clone)]
pub struct MarkdownTextLink {
    pub range: Range<usize>,
    pub open: Rc<dyn Fn(&mut Window, &mut App)>,
}

pub type MarkdownCodeRunHandler = Arc<dyn Fn(String, &mut Window, &mut App) + 'static>;
pub type MarkdownCodeRunWithKeyHandler =
    Arc<dyn Fn(String, String, &mut Window, &mut App) + 'static>;
pub type MarkdownCodeBlockFooterRenderer = Rc<dyn Fn(&str, &str) -> Option<AnyElement> + 'static>;
pub type MarkdownMermaidZoomHandler =
    Arc<dyn Fn(String, Arc<Image>, f32, f32, &mut Window, &mut App) + 'static>;

#[derive(Clone, Default)]
pub struct MarkdownCodeBlockActions {
    pub on_run: Option<MarkdownCodeRunHandler>,
    pub on_run_block: Option<MarkdownCodeRunWithKeyHandler>,
    pub render_footer: Option<MarkdownCodeBlockFooterRenderer>,
    pub on_mermaid_zoom: Option<MarkdownMermaidZoomHandler>,
}

/// Render a complete markdown document into a vertical GPUI container.
pub fn render_document(
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    render_document_with_code_actions(document, tokens, opts, None)
}

fn render_document_with_code_actions(
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let mut content = div()
        .line_height(relative(style::BODY_LINE_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .child(render_blocks_with_code_actions(
            &document.blocks,
            tokens,
            opts,
            code_actions,
        ));

    if opts.enable_footnotes && !document.footnotes.is_empty() {
        content = content.child(render_footnotes(&document.footnotes, tokens, opts));
    }

    if opts.enable_async_images {
        image_cache(retain_recent(
            opts.image_cache_id,
            MARKDOWN_IMAGE_CACHE_BYTES,
        ))
        .child(content)
        .into_any_element()
    } else {
        content.into_any_element()
    }
}

/// Render a markdown document by keeping its estimated full height while only
/// building GPUI elements for blocks near the visible portion.
pub fn render_document_windowed(
    document: &MarkdownDocument,
    layout: &MarkdownBlockLayout,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    viewport_top: f32,
    viewport_height: f32,
    overdraw: f32,
) -> AnyElement {
    render_document_windowed_with_code_actions(
        document,
        layout,
        tokens,
        opts,
        viewport_top,
        viewport_height,
        overdraw,
        None,
    )
}

fn render_document_windowed_with_code_actions(
    document: &MarkdownDocument,
    layout: &MarkdownBlockLayout,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    viewport_top: f32,
    viewport_height: f32,
    overdraw: f32,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let mut options = opts.clone();
    options.disclosures = layout.disclosures.clone();
    let opts = &options;
    let items = layout.items();
    if layout.rows.is_empty()
        && (items.len() < WINDOWED_MARKDOWN_MIN_ITEMS || viewport_height <= 0.0)
    {
        return render_document_with_code_actions(document, tokens, opts, code_actions);
    }

    // The first layout pass may not have measured the viewport yet.
    let viewport_height = if viewport_height <= 0. {
        MARKDOWN_VIRTUAL_OVERDRAW_PX * 2.
    } else {
        viewport_height
    };
    let heights = layout.heights();
    let total_height = heights.total();
    if total_height <= viewport_height + overdraw * 2.0 {
        return render_document_with_code_actions(document, tokens, opts, code_actions);
    }

    let Some(virtual_window) =
        markdown_virtual_window(&heights, viewport_top, viewport_height, overdraw)
    else {
        return render_document_with_code_actions(document, tokens, opts, code_actions);
    };
    let mut rendered = Vec::new();

    for (index, item) in items
        .enumerate()
        .skip(virtual_window.range.start)
        .take(virtual_window.range.len())
    {
        match item {
            MarkdownLayoutItem::Block(block) => {
                let prev = index
                    .checked_sub(1)
                    .and_then(|prev_index| document.blocks.get(prev_index));
                let mut local;
                let opts = if let Some(rows) = layout.rows.get(&index) {
                    local = opts.clone();
                    let top = viewport_top.min((total_height - viewport_height).max(0.))
                        - heights.top(index)
                        - style::block_spacing_before(prev, block, opts)
                        - rows.header;
                    local.row_window = Some(RowWindow::new(rows, top, viewport_height, overdraw));
                    &local
                } else {
                    opts
                };
                rendered.push(
                    layout.measure(
                        index,
                        div()
                            .id(("markdown-block", index))
                            .w_full()
                            .min_w_0()
                            .pt(px(style::block_spacing_before(prev, block, opts)))
                            .child(render_block_with_code_actions(
                                block,
                                tokens,
                                opts,
                                code_actions,
                            ))
                            .into_any_element(),
                    ),
                );
            }
            MarkdownLayoutItem::Footnotes(footnotes) => {
                rendered.push(layout.measure(index, render_footnotes(footnotes, tokens, opts)));
            }
        }
    }

    if rendered.is_empty() {
        let content = div().w_full().min_w_0().h(px(total_height));
        return if opts.enable_async_images {
            image_cache(retain_recent(
                opts.image_cache_id,
                MARKDOWN_IMAGE_CACHE_BYTES,
            ))
            .child(content)
            .into_any_element()
        } else {
            content.into_any_element()
        };
    }

    let mut content = div()
        .line_height(relative(style::BODY_LINE_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col();
    if virtual_window.top_spacer > 0.0 {
        content = content.child(div().w_full().h(px(virtual_window.top_spacer)));
    }
    content = content.children(rendered);
    if virtual_window.bottom_spacer > 0.0 {
        content = content.child(div().w_full().h(px(virtual_window.bottom_spacer)));
    }

    if opts.enable_async_images {
        image_cache(retain_recent(
            opts.image_cache_id,
            MARKDOWN_IMAGE_CACHE_BYTES,
        ))
        .child(content)
        .into_any_element()
    } else {
        content.into_any_element()
    }
}

pub fn render_document_selectable(
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    render_document_selectable_with_code_actions(document, tokens, opts, None, render_text)
}

pub fn render_document_selectable_with_code_actions(
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let mut content = div()
        .line_height(relative(style::BODY_LINE_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .child(render_selectable_blocks(
            &document.blocks,
            tokens,
            opts,
            code_actions,
            "b",
            render_text,
        ));

    if opts.enable_footnotes && !document.footnotes.is_empty() {
        content = content.child(render_selectable_footnotes(
            &document.footnotes,
            tokens,
            opts,
            render_text,
        ));
    }

    if opts.enable_async_images {
        image_cache(retain_recent(
            opts.image_cache_id,
            MARKDOWN_IMAGE_CACHE_BYTES,
        ))
        .child(content)
        .into_any_element()
    } else {
        content.into_any_element()
    }
}

pub fn render_document_windowed_selectable(
    document: &MarkdownDocument,
    layout: &MarkdownBlockLayout,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    viewport_top: f32,
    viewport_height: f32,
    overdraw: f32,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    render_document_windowed_selectable_with_code_actions(
        document,
        layout,
        tokens,
        opts,
        viewport_top,
        viewport_height,
        overdraw,
        None,
        render_text,
    )
}

pub fn render_document_windowed_selectable_with_code_actions(
    document: &MarkdownDocument,
    layout: &MarkdownBlockLayout,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    viewport_top: f32,
    viewport_height: f32,
    overdraw: f32,
    code_actions: Option<&MarkdownCodeBlockActions>,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let mut options = opts.clone();
    options.disclosures = layout.disclosures.clone();
    let opts = &options;
    let items = layout.items();
    if layout.rows.is_empty()
        && (items.len() < WINDOWED_MARKDOWN_MIN_ITEMS || viewport_height <= 0.0)
    {
        return render_document_selectable_with_code_actions(
            document,
            tokens,
            opts,
            code_actions,
            render_text,
        );
    }

    // The first layout pass may not have measured the viewport yet.
    let viewport_height = if viewport_height <= 0. {
        MARKDOWN_VIRTUAL_OVERDRAW_PX * 2.
    } else {
        viewport_height
    };
    let heights = layout.heights();
    let total_height = heights.total();
    if total_height <= viewport_height + overdraw * 2.0 {
        return render_document_selectable_with_code_actions(
            document,
            tokens,
            opts,
            code_actions,
            render_text,
        );
    }

    let Some(virtual_window) =
        markdown_virtual_window(&heights, viewport_top, viewport_height, overdraw)
    else {
        return render_document_selectable_with_code_actions(
            document,
            tokens,
            opts,
            code_actions,
            render_text,
        );
    };
    let mut rendered = Vec::new();

    for (index, item) in items
        .enumerate()
        .skip(virtual_window.range.start)
        .take(virtual_window.range.len())
    {
        match item {
            MarkdownLayoutItem::Block(block) => {
                let prev = index
                    .checked_sub(1)
                    .and_then(|prev_index| document.blocks.get(prev_index));
                let mut local;
                let opts = if let Some(rows) = layout.rows.get(&index) {
                    local = opts.clone();
                    let top = viewport_top.min((total_height - viewport_height).max(0.))
                        - heights.top(index)
                        - style::block_spacing_before(prev, block, opts)
                        - rows.header;
                    local.row_window = Some(RowWindow::new(rows, top, viewport_height, overdraw));
                    &local
                } else {
                    opts
                };
                rendered.push(
                    layout.measure(
                        index,
                        div()
                            .id(("markdown-block", index))
                            .w_full()
                            .min_w_0()
                            .pt(px(style::block_spacing_before(prev, block, opts)))
                            .child(render_selectable_block(
                                block,
                                tokens,
                                opts,
                                code_actions,
                                &format!("b:{index}"),
                                render_text,
                            ))
                            .into_any_element(),
                    ),
                );
            }
            MarkdownLayoutItem::Footnotes(footnotes) => {
                rendered.push(layout.measure(
                    index,
                    render_selectable_footnotes(footnotes, tokens, opts, render_text),
                ));
            }
        }
    }

    if rendered.is_empty() {
        let content = div().w_full().min_w_0().h(px(total_height));
        return if opts.enable_async_images {
            image_cache(retain_recent(
                opts.image_cache_id,
                MARKDOWN_IMAGE_CACHE_BYTES,
            ))
            .child(content)
            .into_any_element()
        } else {
            content.into_any_element()
        };
    }

    let mut content = div()
        .line_height(relative(style::BODY_LINE_HEIGHT))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col();
    if virtual_window.top_spacer > 0.0 {
        content = content.child(div().w_full().h(px(virtual_window.top_spacer)));
    }
    content = content.children(rendered);
    if virtual_window.bottom_spacer > 0.0 {
        content = content.child(div().w_full().h(px(virtual_window.bottom_spacer)));
    }

    if opts.enable_async_images {
        image_cache(retain_recent(
            opts.image_cache_id,
            MARKDOWN_IMAGE_CACHE_BYTES,
        ))
        .child(content)
        .into_any_element()
    } else {
        content.into_any_element()
    }
}

/// Render a complete markdown document through a block-level virtual list.
pub fn render_document_virtual(
    id: impl Into<ElementId>,
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    scroll_handle: &MarkdownVirtualListScrollHandle,
) -> AnyElement {
    render_document_virtual_with_code_actions(id, document, tokens, opts, scroll_handle, None)
}

fn effective_viewport_width(viewport_width: f32, opts: &MarkdownOptions) -> f32 {
    let available = (viewport_width - opts.viewport_padding_x.max(0.0) * 2.0).max(0.0);
    opts.content_max_width
        .filter(|max_w| *max_w > 0.0)
        .map_or(available, |max_w| available.min(max_w))
}

fn wrap_viewport_content(content: AnyElement, opts: &MarkdownOptions) -> AnyElement {
    let pad_x = opts.viewport_padding_x.max(0.0);
    let pad_y = opts.viewport_padding_y.max(0.0);
    let inner = match opts.content_max_width.filter(|max_w| *max_w > 0.0) {
        Some(max_w) => div()
            .w_full()
            .flex()
            .justify_center()
            .child(div().w_full().max_w(px(max_w)).min_w_0().child(content))
            .into_any_element(),
        None => content,
    };
    if pad_x > 0.0 || pad_y > 0.0 {
        div()
            .w_full()
            .px(px(pad_x))
            .py(px(pad_y))
            .child(inner)
            .into_any_element()
    } else {
        inner
    }
}

pub fn render_document_virtual_with_code_actions(
    id: impl Into<ElementId>,
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    scroll_handle: &MarkdownVirtualListScrollHandle,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let measure_width =
        effective_viewport_width(f32::from(scroll_handle.bounds().size.width), opts);
    let layout = scroll_handle
        .measurements
        .prepare(document, measure_width, opts);
    let mut options = opts.clone();
    options.disclosures = layout.disclosures.clone();
    options
        .navigation
        .get_or_insert_with(|| scroll_handle.navigation.clone());
    let opts = &options;
    let top_padding = opts.viewport_padding_y.max(0.0);
    let viewport_top = opts.scroll_sync.as_ref().map_or_else(
        || markdown_scroll_top_from_gpui_offset(scroll_handle.offset().y),
        |sync| sync.begin(&layout, 0.0, top_padding, scroll_handle),
    );
    if let Some(navigation) = &opts.navigation {
        navigation.prepare(document, &layout, opts);
    }
    let viewport_height = f32::from(scroll_handle.bounds().size.height);
    let content_viewport_top = (viewport_top - top_padding).max(0.0);
    let content = wrap_viewport_content(
        render_document_windowed_with_code_actions(
            document,
            &layout,
            tokens,
            opts,
            content_viewport_top,
            viewport_height,
            MARKDOWN_VIRTUAL_OVERDRAW_PX,
            code_actions,
        ),
        opts,
    );

    // GPUI's built-in ScrollHandle keeps the same owner model without pulling
    // in an external variable-height list for markdown previews.
    div()
        .id(id)
        .relative()
        .size_full()
        .child(
            div()
                .id("markdown-viewport")
                .size_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(scroll_handle)
                .child(content),
        )
        .child(
            Scrollbar::new(scroll_handle).when_some(opts.scroll_sync.as_ref(), |bar, sync| {
                let sync = sync.clone();
                bar.on_vertical_scroll(move || sync.user_input())
            }),
        )
        .when_some(opts.scroll_sync.as_ref(), |root, sync| {
            let input = sync.clone();
            root.on_scroll(move |_, _, _| input.user_input())
                .child(sync.finish_probe(scroll_handle))
        })
        .into_any_element()
}

pub fn render_document_virtual_selectable(
    id: impl Into<ElementId>,
    document: &MarkdownDocument,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    scroll_handle: &MarkdownVirtualListScrollHandle,
    code_actions: Option<&MarkdownCodeBlockActions>,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let measure_width =
        effective_viewport_width(f32::from(scroll_handle.bounds().size.width), opts);
    let layout = scroll_handle
        .measurements
        .prepare(document, measure_width, opts);
    let mut options = opts.clone();
    options.disclosures = layout.disclosures.clone();
    options
        .navigation
        .get_or_insert_with(|| scroll_handle.navigation.clone());
    let opts = &options;
    let top_padding = opts.viewport_padding_y.max(0.0);
    let viewport_top = opts.scroll_sync.as_ref().map_or_else(
        || markdown_scroll_top_from_gpui_offset(scroll_handle.offset().y),
        |sync| sync.begin(&layout, 0.0, top_padding, scroll_handle),
    );
    if let Some(navigation) = &opts.navigation {
        navigation.prepare(document, &layout, opts);
    }
    let content_viewport_top = (viewport_top - top_padding).max(0.0);
    let content = wrap_viewport_content(
        render_document_windowed_selectable_with_code_actions(
            document,
            &layout,
            tokens,
            opts,
            content_viewport_top,
            f32::from(scroll_handle.bounds().size.height),
            MARKDOWN_VIRTUAL_OVERDRAW_PX,
            code_actions,
            render_text,
        ),
        opts,
    );
    div()
        .id(id)
        .relative()
        .size_full()
        .child(
            div()
                .id("markdown-viewport")
                .size_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(scroll_handle)
                .child(content),
        )
        .child(
            Scrollbar::new(scroll_handle).when_some(opts.scroll_sync.as_ref(), |bar, sync| {
                let sync = sync.clone();
                bar.on_vertical_scroll(move || sync.user_input())
            }),
        )
        .when_some(opts.scroll_sync.as_ref(), |root, sync| {
            let input = sync.clone();
            root.on_scroll(move |_, _, _| input.user_input())
                .child(sync.finish_probe(scroll_handle))
        })
        .into_any_element()
}

#[derive(Clone, Debug, PartialEq)]
struct MarkdownVirtualWindow {
    range: Range<usize>,
    top_spacer: f32,
    bottom_spacer: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct RowWindow {
    layout: std::rc::Rc<crate::layout::RowLayout>,
    visible: std::ops::Range<usize>,
    before: f32,
    after: f32,
}

impl RowWindow {
    fn new(
        layout: &std::rc::Rc<crate::layout::RowLayout>,
        top: f32,
        height: f32,
        overdraw: f32,
    ) -> Self {
        let heights = layout.heights.borrow();
        let range =
            heights.visible_range((top - overdraw).max(0.), (top + height + overdraw).max(0.));
        let start = range.start.saturating_sub(1).min(heights.len() - 1);
        let end = (range.end + 1).min(heights.len()).max(start + 1);
        Self {
            layout: layout.clone(),
            visible: start..end,
            before: heights.top(start),
            after: (heights.total() - heights.bottom(end - 1)).max(0.),
        }
    }

    fn measure(&self, index: usize, element: AnyElement) -> AnyElement {
        let rows = self.layout.clone();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .child(element)
            .child(
                gpui::canvas(
                    move |bounds, window, _| {
                        let mut heights = rows.heights.borrow_mut();
                        let delta = f32::from(bounds.size.height)
                            - (heights.bottom(index) - heights.top(index));
                        if delta.is_finite() && delta.abs() > 0.5 {
                            heights.update(index, delta);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .into_any_element()
    }
}

// Row indices and fragment keys remain document-relative. Nested lists and
// table cells do not inherit their parent's viewport.
fn render_rows(
    opts: &MarkdownOptions,
    len: usize,
    mut render: impl FnMut(usize, &MarkdownOptions) -> AnyElement,
) -> Vec<AnyElement> {
    let Some(view) = &opts.row_window else {
        return (0..len).map(|i| render(i, opts)).collect();
    };
    let mut nested = opts.clone();
    nested.row_window = None;
    view.visible
        .clone()
        .map(|i| view.measure(i, render(i, &nested)))
        .collect()
}

fn markdown_virtual_window(
    heights: &crate::layout::BlockHeights,
    viewport_top: f32,
    viewport_height: f32,
    overdraw: f32,
) -> Option<MarkdownVirtualWindow> {
    if heights.len() == 0 {
        return None;
    }
    let total_height = heights.total();
    if total_height <= 0.0 {
        return None;
    }
    let viewport_top = finite_non_negative(viewport_top);
    let viewport_height = finite_non_negative(viewport_height);
    let overdraw = finite_non_negative(overdraw);
    let clamped = viewport_top.min((total_height - viewport_height).max(0.0));
    let top = (clamped - overdraw).max(0.0);
    let bottom = (clamped + viewport_height + overdraw).min(total_height);
    let mut range = heights.visible_range(top, bottom);
    if range.is_empty() {
        let index = heights
            .visible_range(clamped, clamped)
            .start
            .min(heights.len() - 1);
        range = index..index + 1;
    }
    Some(MarkdownVirtualWindow {
        top_spacer: heights.top(range.start),
        bottom_spacer: (total_height - heights.bottom(range.end - 1)).max(0.0),
        range,
    })
}

fn finite_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn markdown_scroll_top_from_gpui_offset(offset_y: gpui::Pixels) -> f32 {
    // GPUI scroll offsets move the child upward, so scrolling down makes the
    // y offset negative. Markdown virtualization needs a positive scroll top.
    finite_non_negative(-f32::from(offset_y))
}

/// Render a list of blocks into a vertical GPUI container.
pub fn render_blocks(blocks: &[Block], tokens: &ThemeTokens, opts: &MarkdownOptions) -> AnyElement {
    render_blocks_with_code_actions(blocks, tokens, opts, None)
}

fn render_blocks_with_code_actions(
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .children(blocks.iter().enumerate().map(|(index, block)| {
            let prev = index.checked_sub(1).and_then(|i| blocks.get(i));
            div()
                .id(("markdown-block", index))
                .w_full()
                .min_w_0()
                .pt(px(style::block_spacing_before(prev, block, opts)))
                .child(render_block_with_code_actions(
                    block,
                    tokens,
                    opts,
                    code_actions,
                ))
        }))
        .into_any_element()
}

fn render_selectable_blocks(
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .children(blocks.iter().enumerate().map(|(index, block)| {
            let prev = index.checked_sub(1).and_then(|i| blocks.get(i));
            div()
                .id(SharedString::from(format!("{path}:{index}")))
                .w_full()
                .min_w_0()
                .pt(px(style::block_spacing_before(prev, block, opts)))
                .child(render_selectable_block(
                    block,
                    tokens,
                    opts,
                    code_actions,
                    &format!("{path}:{index}"),
                    render_text,
                ))
        }))
        .into_any_element()
}

fn wrap_source_block(
    span: crate::model::SourceSpan,
    block: &Block,
    child: AnyElement,
    opts: &MarkdownOptions,
) -> AnyElement {
    let Some(sync) = &opts.scroll_sync else {
        return child;
    };
    if let Block::CodeBlock { language, code } = block
        && !should_render_mermaid_block(language.as_deref(), code)
    {
        // The code body's own probe excludes the action bar and padding.
        return child;
    }
    let collapsed =
        matches!(block, Block::Details { id, open, .. } if !opts.disclosures.is_open(id, *open));
    sync.wrap_visibility(span, child, collapsed)
}

fn render_block_with_code_actions(
    block: &Block,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    match block {
        Block::Located { span, block } => {
            let mut options = opts.clone();
            if matches!(block.as_ref(), Block::CodeBlock { .. }) {
                options.code_source = Some(*span);
            }
            let child = render_block_with_code_actions(block, tokens, &options, code_actions);
            wrap_source_block(*span, block, child, opts)
        }
        Block::Heading { level, id, inlines } => render_heading(*level, id, inlines, tokens, opts),
        Block::Paragraph { inlines } => render_paragraph(inlines, tokens, opts),
        Block::Html(html) => render_html_block(html, tokens, opts),
        Block::HtmlContainer { alignment, blocks } => {
            render_html_container(*alignment, blocks, tokens, opts, code_actions)
        }
        Block::Details {
            id,
            summary,
            blocks,
            open,
        } => crate::disclosure::HtmlDisclosure {
            id: id.clone(),
            summary: render_paragraph(&details_summary(summary, opts), tokens, opts),
            body: render_blocks_with_code_actions(blocks, tokens, opts, code_actions),
            default_open: *open,
            state: opts.disclosures.clone(),
            tokens: *tokens,
        }
        .into_any_element(),
        Block::CodeBlock { language, code } => {
            render_code_block(language.as_deref(), code, tokens, opts, code_actions)
        }
        Block::UnorderedList { items } => render_unordered_list(items, tokens, opts, code_actions),
        Block::OrderedList { start, items } => {
            render_ordered_list(*start, items, tokens, opts, code_actions)
        }
        Block::HorizontalRule => render_hr(tokens),
        Block::Blockquote { kind, blocks } => {
            render_blockquote_with_code_actions(*kind, blocks, tokens, opts, code_actions)
        }
        Block::Table {
            headers,
            alignments,
            rows,
        } => render_table(headers, alignments, rows, tokens, opts),
    }
}

fn render_selectable_block(
    block: &Block,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    match block {
        Block::Located { span, block } => {
            let mut options = opts.clone();
            if matches!(block.as_ref(), Block::CodeBlock { .. }) {
                options.code_source = Some(*span);
            }
            let child =
                render_selectable_block(block, tokens, &options, code_actions, path, render_text);
            wrap_source_block(*span, block, child, opts)
        }
        Block::Heading { level, id, inlines } => {
            render_selectable_heading(*level, id, inlines, tokens, opts, path, render_text)
        }
        Block::Paragraph { inlines } => {
            render_selectable_paragraph(inlines, tokens, opts, path, render_text)
        }
        Block::Html(html) => render_selectable_html_block(html, tokens, opts, path, render_text),
        Block::HtmlContainer { alignment, blocks } => render_selectable_html_container(
            *alignment,
            blocks,
            tokens,
            opts,
            code_actions,
            path,
            render_text,
        ),
        Block::Details {
            id,
            summary,
            blocks,
            open,
        } => crate::disclosure::HtmlDisclosure {
            id: id.clone(),
            summary: render_paragraph(&details_summary(summary, opts), tokens, opts),
            body: render_selectable_blocks(
                blocks,
                tokens,
                opts,
                code_actions,
                &format!("{path}:details"),
                render_text,
            ),
            default_open: *open,
            state: opts.disclosures.clone(),
            tokens: *tokens,
        }
        .into_any_element(),
        Block::CodeBlock { language, code } => render_selectable_code_block(
            language.as_deref(),
            code,
            tokens,
            opts,
            code_actions,
            path,
            render_text,
        ),
        Block::UnorderedList { items } => {
            render_selectable_unordered_list(items, tokens, opts, code_actions, path, render_text)
        }
        Block::OrderedList { start, items } => render_selectable_ordered_list(
            *start,
            items,
            tokens,
            opts,
            code_actions,
            path,
            render_text,
        ),
        Block::HorizontalRule => render_hr(tokens),
        Block::Blockquote { kind, blocks } => render_selectable_blockquote(
            *kind,
            blocks,
            tokens,
            opts,
            code_actions,
            path,
            render_text,
        ),
        Block::Table {
            headers,
            alignments,
            rows,
        } => render_selectable_table(headers, alignments, rows, tokens, opts, path, render_text),
    }
}

// ─── headings ───────────────────────────────────────────────────────────

fn details_summary(summary: &[Inline], opts: &MarkdownOptions) -> Vec<Inline> {
    if summary.is_empty() {
        vec![Inline::Text(opts.html_details_label.clone())]
    } else {
        summary.to_vec()
    }
}

fn heading_text_color(level: u8, tokens: &ThemeTokens) -> Hsla {
    if level >= 5 {
        style::muted_color(tokens)
    } else {
        style::heading_color(tokens)
    }
}

fn render_heading(
    level: u8,
    id: &str,
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    let font_size = style::heading_font_size(level, opts);
    let has_divider = level <= 2;
    div()
        .relative()
        .child(heading_anchor(id, opts))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .when(has_divider, |el| {
            el.pb(px(if level == 1 { 8.0 } else { 6.0 }))
                .border_b_1()
                .border_color(style::heading_divider_color(tokens))
        })
        .child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(font_size)
                .line_height(relative(1.25))
                .text_color(heading_text_color(level, tokens))
                .child(render_styled_inlines_with_style(
                    inlines,
                    tokens,
                    opts,
                    FlatRunStyle {
                        semibold: true,
                        color_override: Some(heading_text_color(level, tokens)),
                        ..Default::default()
                    },
                )),
        )
        .into_any_element()
}

fn render_selectable_heading(
    level: u8,
    id: &str,
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let font_size = style::heading_font_size(level, opts);
    let has_divider = level <= 2;
    div()
        .relative()
        .child(heading_anchor(id, opts))
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .when(has_divider, |el| {
            el.pb(px(if level == 1 { 8.0 } else { 6.0 }))
                .border_b_1()
                .border_color(style::heading_divider_color(tokens))
        })
        .child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(font_size)
                .line_height(relative(1.25))
                .text_color(heading_text_color(level, tokens))
                .child(render_selectable_inlines_with_style(
                    path,
                    inlines,
                    tokens,
                    opts,
                    FlatRunStyle {
                        semibold: true,
                        color_override: Some(heading_text_color(level, tokens)),
                        ..Default::default()
                    },
                    render_text,
                )),
        )
        .into_any_element()
}

// ─── paragraphs ─────────────────────────────────────────────────────────

fn render_paragraph(
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .text_size(style::body_font_size(opts))
        .text_color(style::text_color(tokens))
        .child(render_styled_inlines(inlines, tokens, opts))
        .into_any_element()
}

fn render_selectable_paragraph(
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .text_size(style::body_font_size(opts))
        .text_color(style::text_color(tokens))
        .child(render_selectable_inlines(
            path,
            inlines,
            tokens,
            opts,
            render_text,
        ))
        .into_any_element()
}

fn render_html_block(html: &str, tokens: &ThemeTokens, opts: &MarkdownOptions) -> AnyElement {
    // Raw HTML stays visible as inert text; GPUI native markdown intentionally
    // does not execute or interpret embedded HTML.
    render_paragraph(&[Inline::Html(html.to_string())], tokens, opts)
}

fn render_selectable_html_block(
    html: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    render_selectable_paragraph(
        &[Inline::Html(html.to_string())],
        tokens,
        opts,
        path,
        render_text,
    )
}

fn render_html_container(
    alignment: BlockAlignment,
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_align(block_alignment_text_align(alignment))
        .child(render_blocks_with_code_actions(
            blocks,
            tokens,
            opts,
            code_actions,
        ))
        .into_any_element()
}

fn render_selectable_html_container(
    alignment: BlockAlignment,
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .text_align(block_alignment_text_align(alignment))
        .child(render_selectable_blocks(
            blocks,
            tokens,
            opts,
            code_actions,
            path,
            render_text,
        ))
        .into_any_element()
}

// ─── code blocks ────────────────────────────────────────────────────────

fn code_display_text(code: &str) -> &str {
    // The parser includes the newline before the closing fence; it is not an extra visual row.
    code.strip_suffix("\r\n")
        .or_else(|| code.strip_suffix('\n'))
        .unwrap_or(code)
}

fn code_block_scroll_key(path: Option<&str>, language: Option<&str>, code: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    language.hash(&mut hasher);
    code.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn render_code_block(
    language: Option<&str>,
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    if should_render_mermaid_block(language, code) {
        return render_mermaid_block(code, tokens, opts, code_actions);
    }

    let display_code = code_display_text(code);
    // Attempt theme-aware cached syntax highlighting; fall back to plain monospace text.
    let code_element: AnyElement = if let Some(lang) = language {
        if let Some((text, text_runs)) =
            highlight::highlight_code_for_theme(lang, display_code, tokens, opts)
        {
            StyledText::new(text)
                .with_runs(text_runs)
                .into_any_element()
        } else {
            SharedString::from(display_code.to_string()).into_any_element()
        }
    } else {
        SharedString::from(display_code.to_string()).into_any_element()
    };

    let scroll_key = code_block_scroll_key(None, language, code);
    render_code_block_shell(
        &scroll_key,
        language,
        std::sync::Arc::from(code),
        tokens,
        opts,
        code_actions,
        code_element,
    )
    .into_any_element()
}

fn render_selectable_code_block(
    language: Option<&str>,
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    if should_render_mermaid_block(language, code) {
        return render_mermaid_block(code, tokens, opts, code_actions);
    }

    if let Some(cache) = &opts.code_windows {
        let slice = cache.render(path, language, code, tokens, opts);
        let runs = slice
            .runs
            .unwrap_or_else(|| vec![plain_code_run(&slice.text, tokens, opts)]);
        let text = render_text(format!("{path}:code").into(), slice.text, runs, Vec::new());
        let mut body = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .when(slice.before > 0., |d| {
                d.child(div().h(px(slice.before)).flex_none())
            })
            .child(text)
            .when(slice.after > 0., |d| {
                d.child(div().h(px(slice.after)).flex_none())
            });
        if let Some((origin, _)) = cache.viewport {
            let top = slice.top;
            body = body.child(
                gpui::canvas(
                    move |bounds, window, _| {
                        let local = (origin - f32::from(bounds.origin.y)).max(0.);
                        if (top.replace(local) - local).abs() > 1. {
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        let key = format!("{}:{path}", cache.owner);
        return render_code_block_shell(
            &key,
            language,
            slice.source,
            tokens,
            opts,
            code_actions,
            body.into_any_element(),
        )
        .into_any_element();
    }
    let display_code = code_display_text(code);
    let code_element: AnyElement = if let Some(lang) = language {
        if let Some((text, text_runs)) =
            highlight::highlight_code_for_theme(lang, display_code, tokens, opts)
        {
            render_text(format!("{path}:code").into(), text, text_runs, Vec::new())
        } else {
            render_text(
                format!("{path}:code").into(),
                SharedString::from(display_code.to_string()),
                vec![plain_code_run(display_code, tokens, opts)],
                Vec::new(),
            )
        }
    } else {
        render_text(
            format!("{path}:code").into(),
            SharedString::from(display_code.to_string()),
            vec![plain_code_run(display_code, tokens, opts)],
            Vec::new(),
        )
    };

    let scroll_key = code_block_scroll_key(Some(path), language, code);
    render_code_block_shell(
        &scroll_key,
        language,
        std::sync::Arc::from(code),
        tokens,
        opts,
        code_actions,
        code_element,
    )
    .into_any_element()
}

fn render_mermaid_block(
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    mermaid::MermaidBlock {
        source: code.to_string(),
        tokens: *tokens,
        options: opts.clone(),
        actions: code_actions.cloned(),
    }
    .into_any_element()
}

pub(crate) fn render_mermaid_header(
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    rendered: Option<&mermaid::RenderedMermaidImage>,
) -> AnyElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(opts.code_block_padding))
        .py(px(6.0))
        .border_b_1()
        .border_color(style::code_block_header_border_color(tokens))
        .bg(style::code_block_header_bg_color(tokens, opts))
        // Keep concentric top rounding on the header itself so nested Mermaid
        // blocks still clip cleanly when GPUI's filter depth pool is exhausted.
        .rounded_t(px(oxideterm_gpui_ui::modal::rounded_shell_child_radius(
            tokens.radii.md,
        )))
        .child(
            div()
                .text_size(style::code_label_font_size(opts))
                .text_color(style::muted_color(tokens))
                .font(Font {
                    weight: FontWeight::MEDIUM,
                    ..style::code_font(opts)
                })
                .child(SharedString::from("MERMAID")),
        )
        .child(render_mermaid_actions(
            code,
            tokens,
            opts,
            code_actions,
            rendered,
        ))
        .into_any_element()
}

fn render_mermaid_actions(
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    rendered: Option<&mermaid::RenderedMermaidImage>,
) -> AnyElement {
    let mut actions = div().flex().flex_row().items_center().gap(px(10.0));
    if let (Some(rendered), Some(on_zoom)) = (
        rendered,
        code_actions.and_then(|actions| actions.on_mermaid_zoom.clone()),
    ) {
        actions = actions.child(render_mermaid_zoom_action(
            code, tokens, opts, rendered, on_zoom,
        ));
    }

    actions.into_any_element()
}

fn render_mermaid_zoom_action(
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    rendered: &mermaid::RenderedMermaidImage,
    on_zoom: MarkdownMermaidZoomHandler,
) -> AnyElement {
    let code = code.to_string();
    let image = rendered.image.clone();
    let width = rendered.display_width;
    let height = rendered.display_height;
    let hover_color = style::accent_color(tokens);

    render_code_action_label(opts.mermaid_expand_label.clone(), tokens, opts, hover_color)
        .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
            // The app owns modal state; markdown only passes the already-rendered SVG image.
            on_zoom(code.clone(), image.clone(), width, height, window, cx);
            cx.stop_propagation();
        })
        .into_any_element()
}

pub(crate) fn render_mermaid_body(
    code: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    rendered: Result<mermaid::RenderedMermaidImage, String>,
) -> AnyElement {
    match rendered {
        Ok(rendered) => div()
            .w_full()
            .min_w_0()
            .p(px(opts.code_block_padding))
            .flex()
            .justify_center()
            .child(
                img(rendered.image)
                    .w(px(rendered.display_width))
                    .max_w(relative(1.0)),
            )
            .into_any_element(),
        Err(error) => div()
            .w_full()
            .min_w_0()
            .p(px(opts.code_block_padding))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(style::code_block_border_color(tokens))
                    .bg(style::code_bg_color(tokens, opts))
                    .p(px(8.0))
                    .text_size(style::code_font_size(opts))
                    .text_color(style::muted_color(tokens))
                    .font(style::code_font(opts))
                    .child(SharedString::from(format!(
                        "{}: {error}",
                        opts.mermaid_error_prefix
                    ))),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(style::code_font_size(opts))
                    .text_color(style::text_color(tokens))
                    .font(style::code_font(opts))
                    .child(SharedString::from(code.to_string())),
            )
            .into_any_element(),
    }
}

fn render_code_block_shell(
    scroll_key: &str,
    language: Option<&str>,
    code: std::sync::Arc<str>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    code_element: AnyElement,
) -> gpui::Div {
    let modern = tokens.is_modern_shell();
    let block_radius = if modern {
        tokens.radii.lg
    } else {
        tokens.radii.md
    };
    let footer = code_actions
        .and_then(|actions| actions.render_footer.as_ref())
        .and_then(|render| render(scroll_key, code.as_ref()));
    div()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .border_1()
        .border_color(if modern {
            oxideterm_gpui_ui::control_border_color(tokens).into()
        } else {
            style::code_block_border_color(tokens)
        })
        .bg(style::code_block_bg_color(tokens, opts))
        .rounded(px(block_radius))
        .when(modern, |block| block.clip_rounded())
        .child(render_code_block_header(
            scroll_key,
            language,
            code,
            tokens,
            opts,
            code_actions,
        ))
        .child(
            div()
                .id(SharedString::from(format!(
                    "markdown-code-body:{scroll_key}"
                )))
                .w_full()
                .min_w_0()
                .whitespace_nowrap()
                .restrict_scroll_to_axis()
                .overflow_x_scrollbar()
                .horizontal_scrollbar_inset(if footer.is_none() { block_radius } else { 0.0 })
                .p(px(opts.code_block_padding))
                .text_size(style::code_font_size(opts))
                .line_height(relative(1.5))
                .text_color(style::text_color(tokens))
                .font(style::code_font(opts))
                .child(
                    if let (Some(sync), Some(span)) = (&opts.scroll_sync, opts.code_source) {
                        sync.wrap(span, code_element)
                    } else {
                        code_element
                    },
                ),
        )
        .children(footer)
}

fn render_code_block_header(
    scroll_key: &str,
    language: Option<&str>,
    code: std::sync::Arc<str>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let modern = tokens.is_modern_shell();
    let block_radius = if modern {
        tokens.radii.lg
    } else {
        tokens.radii.md
    };
    div()
        .line_height(relative(1.3))
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(opts.code_block_padding))
        .py(px(6.0))
        .border_b_1()
        .border_color(if modern {
            oxideterm_gpui_ui::hairline_divider_color(tokens, false).into()
        } else {
            style::code_block_header_border_color(tokens)
        })
        .bg(style::code_block_header_bg_color(tokens, opts))
        // Keep concentric top rounding on the header itself so code blocks nested
        // inside tables or callouts stay cleanly rounded past MAX_FILTER_DEPTH.
        .rounded_t(px(oxideterm_gpui_ui::modal::rounded_shell_child_radius(
            block_radius,
        )))
        .child(
            div()
                .text_size(style::code_label_font_size(opts))
                .text_color(style::muted_color(tokens))
                .font(Font {
                    weight: FontWeight::MEDIUM,
                    ..style::code_font(opts)
                })
                .child(SharedString::from(code_block_language_label(language))),
        )
        .child(render_code_actions(
            scroll_key,
            language,
            code,
            tokens,
            opts,
            code_actions,
        ))
        .into_any_element()
}

fn render_code_actions(
    scroll_key: &str,
    language: Option<&str>,
    code: std::sync::Arc<str>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let mut actions = div().flex().flex_row().items_center().gap(px(4.0));

    if is_shell_language(language) {
        if let Some(on_run_block) = code_actions.and_then(|actions| actions.on_run_block.clone()) {
            let block_key = scroll_key.to_string();
            let code_for_run = code.clone();
            let hover_color = style::accent_color(tokens);
            actions = actions.child(
                render_code_action_button(
                    Some("lucide/terminal.svg"),
                    opts.code_action_label.clone(),
                    style::code_action_color(tokens),
                    hover_color,
                    tokens,
                    opts,
                )
                .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    on_run_block(block_key.clone(), code_for_run.to_string(), window, cx);
                    cx.stop_propagation();
                }),
            );
        } else if let Some(on_run) = code_actions.and_then(|actions| actions.on_run.clone()) {
            actions = actions.child(render_code_run_action(code.clone(), tokens, opts, on_run));
        }
    }

    actions
        .child(
            CodeCopyAction {
                key: scroll_key.to_string(),
                code,
                tokens: *tokens,
                opts: opts.clone(),
            }
            .into_any_element(),
        )
        .into_any_element()
}

fn render_code_run_action(
    code: std::sync::Arc<str>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    on_run: MarkdownCodeRunHandler,
) -> AnyElement {
    let hover_color = style::accent_color(tokens);

    render_code_action_button(
        Some("lucide/terminal.svg"),
        opts.code_action_label.clone(),
        style::code_action_color(tokens),
        hover_color,
        tokens,
        opts,
    )
    .on_mouse_down(MouseButton::Left, move |_event, window, cx| {
        // Tauri emits ai-insert-command; the caller maps that to the active terminal surface.
        on_run(code.to_string(), window, cx);
        cx.stop_propagation();
    })
    .into_any_element()
}

#[derive(Default)]
struct CodeCopyState {
    copied: bool,
    // Owning the reset timer guarantees cancellation when the code block unmounts.
    _reset_task: Option<Task<()>>,
}

impl CodeCopyState {
    fn mark_copied(&mut self, cx: &mut Context<Self>) {
        self.copied = true;
        self._reset_task = Some(cx.spawn(async move |state, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1600))
                .await;
            let _ = state.update(cx, |state, cx| {
                state.copied = false;
                state._reset_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[derive(IntoElement)]
struct CodeCopyAction {
    key: String,
    code: std::sync::Arc<str>,
    tokens: ThemeTokens,
    opts: MarkdownOptions,
}

impl RenderOnce for CodeCopyAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            SharedString::from(format!("markdown-code-copy:{}", self.key)),
            cx,
            |_, _| CodeCopyState::default(),
        );
        let copied = state.read(cx).copied;
        let (icon, label, base_color, hover_color) = if copied {
            let success = style::hex_to_hsla(self.tokens.ui.success);
            (
                "lucide/check.svg",
                self.opts.code_copied_label.clone(),
                success,
                success,
            )
        } else {
            (
                "lucide/copy.svg",
                self.opts.code_copy_label.clone(),
                style::code_action_color(&self.tokens),
                style::text_color(&self.tokens),
            )
        };
        let code = self.code;
        render_code_action_button(
            Some(icon),
            label,
            base_color,
            hover_color,
            &self.tokens,
            &self.opts,
        )
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            // Keep COPY local to the markdown renderer; command insertion belongs to the AI workspace.
            cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
            state.update(cx, |state, cx| state.mark_copied(cx));
            cx.stop_propagation();
        })
    }
}

#[derive(IntoElement)]
struct TableCopyAction {
    key: SharedString,
    group: SharedString,
    table_markdown: std::sync::Arc<str>,
    tokens: ThemeTokens,
    opts: MarkdownOptions,
}

impl RenderOnce for TableCopyAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            SharedString::from(format!("markdown-table-copy:{}", self.key)),
            cx,
            |_, _| CodeCopyState::default(),
        );
        let copied = state.read(cx).copied;
        let (icon, label, base_color, hover_color) = if copied {
            let success = style::hex_to_hsla(self.tokens.ui.success);
            (
                "lucide/check.svg",
                self.opts.code_copied_label.clone(),
                success,
                success,
            )
        } else {
            (
                "lucide/copy.svg",
                self.opts.code_copy_label.clone(),
                style::code_action_color(&self.tokens),
                style::text_color(&self.tokens),
            )
        };
        let table_markdown = self.table_markdown;
        let button = render_code_action_button(
            Some(icon),
            label,
            base_color,
            hover_color,
            &self.tokens,
            &self.opts,
        )
        .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(table_markdown.to_string()));
            state.update(cx, |state, cx| state.mark_copied(cx));
            cx.stop_propagation();
        });

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .when(!copied, |wrap| {
                wrap.opacity(0.75)
                    .group_hover(self.group, |style| style.opacity(1.0))
            })
            .child(button)
    }
}

fn format_markdown_table(
    headers: &[Vec<Block>],
    alignments: &[TableAlignment],
    rows: &[Vec<Vec<Block>>],
) -> String {
    let col_count = table_column_count(headers, rows);
    if col_count == 0 {
        return String::new();
    }
    let mut out = String::with_capacity((rows.len() + 2) * col_count * 12);
    let write_row = |out: &mut String, cells: &[Vec<Block>]| {
        out.push('|');
        for ci in 0..col_count {
            out.push(' ');
            if let Some(cell) = cells.get(ci) {
                let raw = table_cell_markdown_text(cell);
                push_escaped_table_cell(out, raw.trim());
            }
            out.push_str(" |");
        }
    };

    write_row(&mut out, headers);
    out.push('\n');
    out.push('|');
    for ci in 0..col_count {
        let sep = match alignment_for_column(alignments, ci) {
            TableAlignment::Left => " :--- |",
            TableAlignment::Center => " :---: |",
            TableAlignment::Right => " ---: |",
            TableAlignment::None => " --- |",
        };
        out.push_str(sep);
    }
    for row in rows {
        out.push('\n');
        write_row(&mut out, row);
    }
    out
}

fn push_escaped_table_cell(out: &mut String, text: &str) {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("<br>");
            }
            '\n' => out.push_str("<br>"),
            '|' => out.push_str("\\|"),
            other => out.push(other),
        }
    }
}

fn table_cell_markdown_text(blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        let text = match block {
            Block::Located { block, .. } => {
                table_cell_markdown_text(std::slice::from_ref(block.as_ref()))
            }
            Block::Heading { inlines, .. } | Block::Paragraph { inlines } => {
                table_inlines_markdown_text(inlines)
            }
            Block::CodeBlock { code, .. } => code.trim().to_string(),
            Block::Html(html) => html.trim().to_string(),
            Block::HtmlContainer { blocks, .. }
            | Block::Blockquote { blocks, .. }
            | Block::Details { blocks, .. } => table_cell_markdown_text(blocks),
            Block::OrderedList { items, .. } | Block::UnorderedList { items } => items
                .iter()
                .map(|item| {
                    let mut text = table_inlines_markdown_text(&item.inlines);
                    let child = table_cell_markdown_text(&item.children);
                    if !child.is_empty() {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(&child);
                    }
                    text
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Table { headers, rows, .. } => headers
                .iter()
                .chain(rows.iter().flatten())
                .map(|cell| table_cell_markdown_text(cell))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            Block::HorizontalRule => "---".to_string(),
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }
    parts.join("\n")
}

fn table_inlines_markdown_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(text) | Inline::Html(text) => out.push_str(text),
            Inline::Code(code) => {
                out.push('`');
                out.push_str(code);
                out.push('`');
            }
            Inline::Bold(children)
            | Inline::Italic(children)
            | Inline::Strikethrough(children)
            | Inline::Kbd(children)
            | Inline::Subscript(children)
            | Inline::Superscript(children)
            | Inline::Underline(children)
            | Inline::Highlight(children)
            | Inline::Link { text: children, .. } => {
                out.push_str(&table_inlines_markdown_text(children));
            }
            Inline::Image { alt, .. } => out.push_str(alt),
            Inline::Math { latex, display } => {
                if *display {
                    out.push_str("$$");
                    out.push_str(latex);
                    out.push_str("$$");
                } else {
                    out.push('$');
                    out.push_str(latex);
                    out.push('$');
                }
            }
            Inline::FootnoteReference { index, .. } => {
                out.push_str(&format!("[^{index}]"));
            }
            Inline::LineBreak => out.push('\n'),
        }
    }
    out
}

fn render_code_action_label(
    label: impl Into<SharedString>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    hover_color: Hsla,
) -> gpui::Div {
    render_code_action_button(
        None,
        label,
        style::code_action_color(tokens),
        hover_color,
        tokens,
        opts,
    )
}

fn render_code_action_button(
    icon_path: Option<&'static str>,
    label: impl Into<SharedString>,
    base_color: Hsla,
    hover_color: Hsla,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> gpui::Div {
    let label = label.into();
    let hover_bg = style::code_action_hover_bg(tokens);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(tokens.radii.sm))
        .cursor_pointer()
        .text_size(style::code_label_font_size(opts))
        .text_color(base_color)
        .font(Font {
            weight: FontWeight::SEMIBOLD,
            ..style::code_font(opts)
        })
        .hover(move |style| style.text_color(hover_color).bg(hover_bg))
        .when_some(icon_path, |button, path| {
            button.child(svg().path(path).size(px(11.0)).text_color(base_color))
        })
        .child(label)
}

fn code_block_language_label(language: Option<&str>) -> String {
    let label = language
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or("text");
    label.to_ascii_uppercase()
}

fn is_shell_language(language: Option<&str>) -> bool {
    let normalized = language
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .unwrap_or("text")
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "bash" | "sh" | "zsh" | "shell" | "console" | "terminal" | "powershell" | "ps1" | "cmd"
    )
}

fn should_render_mermaid_block(language: Option<&str>, code: &str) -> bool {
    if mermaid::is_mermaid_language(language) {
        return true;
    }
    if !is_plain_text_code_language(language) {
        return false;
    }
    mermaid::is_mermaid_source_candidate(code)
}

fn is_plain_text_code_language(language: Option<&str>) -> bool {
    match language.map(str::trim).filter(|label| !label.is_empty()) {
        None => true,
        Some(label) => label.eq_ignore_ascii_case("text"),
    }
}

// ─── blockquote ─────────────────────────────────────────────────────────

fn render_blockquote_shell(
    kind: Option<CalloutKind>,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    body: AnyElement,
) -> AnyElement {
    let accent = callout_color(kind, tokens);
    if let Some(kind) = kind {
        let modern = tokens.is_modern_shell();
        let bg = style::blockquote_bg_color(true, accent, tokens, opts);
        return div()
            .w_full()
            .min_w_0()
            .bg(bg)
            .border_1()
            .border_color(style::callout_outer_border_color(accent))
            .rounded(px(if modern {
                tokens.radii.modern_scaled(10.0, 14.0)
            } else {
                tokens.radii.md
            }))
            .px(px(opts.code_block_padding))
            .py(px(10.0))
            .flex()
            .flex_col()
            .child(render_callout_label(kind, accent, opts))
            .child(body)
            .into_any_element();
    }

    // Plain blockquotes render a lightweight pill-capped vertical rail without
    // an enclosing card or `.clip_rounded()` so nested quotes stay clean and
    // consistent at any depth.
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_stretch()
        .child(
            div()
                .w(px(opts.blockquote_border_width.max(3.0)))
                .flex_shrink_0()
                .my(px(2.0))
                .rounded_full()
                .bg(accent),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(px(14.0))
                .py(px(2.0))
                .opacity(0.88)
                .child(body),
        )
        .into_any_element()
}

fn render_blockquote_with_code_actions(
    kind: Option<CalloutKind>,
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let body = render_blocks_with_code_actions(blocks, tokens, opts, code_actions);
    render_blockquote_shell(kind, tokens, opts, body)
}

fn render_selectable_blockquote(
    kind: Option<CalloutKind>,
    blocks: &[Block],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let body = render_selectable_blocks(
        blocks,
        tokens,
        opts,
        code_actions,
        &format!("{path}:quote"),
        render_text,
    );
    render_blockquote_shell(kind, tokens, opts, body)
}

fn render_callout_label(kind: CalloutKind, accent: Hsla, opts: &MarkdownOptions) -> AnyElement {
    div()
        .mb(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .text_size(style::code_label_font_size(opts))
        .text_color(accent)
        .font(Font {
            weight: FontWeight::SEMIBOLD,
            ..style::body_font(opts)
        })
        .child(
            svg()
                .path(callout_icon_path(kind))
                .size(px(13.0))
                .text_color(accent),
        )
        .child(SharedString::from(callout_label(kind, opts).to_string()))
        .into_any_element()
}

fn callout_label(kind: CalloutKind, opts: &MarkdownOptions) -> &str {
    match kind {
        CalloutKind::Note => opts.callout_labels[0].as_str(),
        CalloutKind::Tip => opts.callout_labels[1].as_str(),
        CalloutKind::Important => opts.callout_labels[2].as_str(),
        CalloutKind::Warning => opts.callout_labels[3].as_str(),
        CalloutKind::Caution => opts.callout_labels[4].as_str(),
    }
}

fn callout_icon_path(kind: CalloutKind) -> &'static str {
    match kind {
        CalloutKind::Note => "lucide/info.svg",
        CalloutKind::Tip => "lucide/sparkles.svg",
        CalloutKind::Important => "lucide/alert-circle.svg",
        CalloutKind::Warning => "lucide/alert-triangle.svg",
        CalloutKind::Caution => "lucide/shield-alert.svg",
    }
}

fn callout_color(kind: Option<CalloutKind>, tokens: &ThemeTokens) -> Hsla {
    match kind {
        Some(CalloutKind::Note) => style::hex_to_hsla(tokens.ui.info),
        Some(CalloutKind::Tip) => style::hex_to_hsla(tokens.ui.success),
        Some(CalloutKind::Important) => style::hex_to_hsla(tokens.ui.accent),
        Some(CalloutKind::Warning) => style::hex_to_hsla(tokens.ui.warning),
        Some(CalloutKind::Caution) => style::hex_to_hsla(tokens.ui.error),
        None => style::blockquote_border_color(tokens),
    }
}

// ─── table ──────────────────────────────────────────────────────────────

fn render_table(
    headers: &[Vec<Block>],
    alignments: &[TableAlignment],
    rows: &[Vec<Vec<Block>>],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    render_selectable_table(
        headers,
        alignments,
        rows,
        tokens,
        opts,
        "table",
        &mut plain_text_element,
    )
}

fn plain_text_element(
    key: MarkdownTextFragmentId,
    text: SharedString,
    runs: Vec<TextRun>,
    links: Vec<MarkdownTextLink>,
) -> AnyElement {
    let styled = StyledText::new(text).with_runs(runs);
    if links.is_empty() {
        styled.into_any_element()
    } else {
        let ranges = links.iter().map(|link| link.range.clone()).collect();
        gpui::InteractiveText::new(SharedString::from(key.key), styled)
            .on_click(ranges, move |index, window, cx| {
                (links[index].open)(window, cx)
            })
            .into_any_element()
    }
}

fn render_table_cell(
    blocks: &[Block],
    header: bool,
    path: &str,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(opts.block_gap * 0.5))
        .children(blocks.iter().enumerate().map(|(index, block)| {
            let key = format!("{path}:{index}");
            div()
                .id(SharedString::from(key.clone()))
                .min_w_0()
                .child(match block.unlocated() {
                    Block::Paragraph { inlines } => render_selectable_inlines_with_style(
                        &key,
                        inlines,
                        tokens,
                        opts,
                        FlatRunStyle {
                            semibold: header,
                            color_override: header.then(|| style::heading_color(tokens)),
                            ..Default::default()
                        },
                        render_text,
                    ),
                    _ => render_selectable_block(block, tokens, opts, None, &key, render_text),
                })
        }))
        .into_any_element()
}

fn render_selectable_table(
    headers: &[Vec<Block>],
    alignments: &[TableAlignment],
    rows: &[Vec<Vec<Block>>],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let calculate = || table_column_widths(headers, rows, table_column_count(headers, rows));
    let uncached;
    let widths = if let Some(view) = &opts.row_window {
        view.layout.widths.get_or_init(calculate)
    } else {
        uncached = calculate();
        &uncached
    };
    let col_count = widths.len();
    let total = widths.iter().map(|w| w.min(32.)).sum::<f32>().max(1.);
    let column_widths = widths
        .iter()
        .map(|w| w.min(32.) / total)
        .collect::<Vec<_>>();
    let min_width = table_min_width(widths, &column_widths, tokens, opts);
    let mut cell_opts = opts.clone();
    cell_opts.row_window = None;

    // Both rendering paths share minimum widths so selection does not alter table layout.
    let modern = tokens.is_modern_shell();
    let compact = opts.compact_tables;
    let has_body_rows = !rows.is_empty();
    let outer_table_radius_px = if modern {
        tokens.radii.lg
    } else {
        tokens.radii.md
    };
    let outer_table_radius = px(outer_table_radius_px);
    let inner_table_radius = px(oxideterm_gpui_ui::modal::rounded_shell_child_radius(
        outer_table_radius_px,
    ));
    let cell_divider = style::table_cell_divider_color(tokens);
    let compact_hairline = oxideterm_gpui_ui::hairline_divider_color(tokens, false);
    let row_border_color = if compact {
        compact_hairline.into()
    } else {
        style::table_border_color(tokens)
    };
    let zebra_bg = style::table_zebra_bg(tokens, opts);
    let hover_bg = style::table_row_hover_bg(tokens);
    let cell_px = if compact { 8.0 } else { 12.0 };
    let cell_py = if compact { 6.0 } else { 7.0 };
    let header_row = div()
        .id("table-header")
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .overflow_hidden()
        .when(!compact, |row| row.bg(style::table_header_bg(tokens)))
        .border_b_1()
        .border_color(style::table_border_color(tokens))
        // Keep concentric row corner radii in both shells so nested tables stay
        // cleanly rounded even when GPUI's filter depth pool is exhausted.
        .when(!compact, |row| {
            row.rounded_t(inner_table_radius)
                .when(!has_body_rows, |row| row.rounded_b(inner_table_radius))
        })
        .children((0..col_count).map(|ci| {
            let cell: &[Block] = headers.get(ci).map(|v| v.as_slice()).unwrap_or(&[]);
            div()
                .id(("table-cell", ci))
                .w(relative(column_widths[ci]))
                .flex_shrink_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .whitespace_normal()
                .when(!compact && ci > 0, |col| {
                    col.border_l_1().border_color(cell_divider)
                })
                .pl(px(if compact && ci == 0 { 0.0 } else { cell_px }))
                .pr(px(if compact && ci + 1 == col_count {
                    0.0
                } else {
                    cell_px
                }))
                .py(px(cell_py))
                .text_align(table_alignment_text_align(alignment_for_column(
                    alignments, ci,
                )))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(style::heading_color(tokens))
                .child(render_table_cell(
                    cell,
                    true,
                    &format!("{path}:th:{ci}"),
                    tokens,
                    &cell_opts,
                    render_text,
                ))
        }));

    let header_row = header_row.into_any_element();
    let header_row = if let (Some(sync), Some(span)) = (
        &opts.scroll_sync,
        headers
            .first()
            .and_then(|cell| cell.first())
            .and_then(Block::source_span),
    ) {
        sync.wrap(span, header_row)
    } else {
        header_row
    };
    let body_rows = render_rows(opts, rows.len(), |ri, opts| {
        let row = &rows[ri];
        let element = div()
            .id(("table-row", ri))
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_row()
            .overflow_hidden()
            .when(!compact && ri % 2 == 1, |row| row.bg(zebra_bg))
            .hover(move |row| row.bg(hover_bg))
            .when(ri + 1 != rows.len(), |row| {
                row.border_b_1().border_color(row_border_color)
            })
            .when(!compact && ri + 1 == rows.len(), |row| {
                row.rounded_b(inner_table_radius)
            })
            .children((0..col_count).map(|ci| {
                let cell: &[Block] = row.get(ci).map(|v| v.as_slice()).unwrap_or(&[]);
                div()
                    .id(("table-cell", ci))
                    .w(relative(column_widths[ci]))
                    .flex_shrink_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .whitespace_normal()
                    .when(!compact && ci > 0, |col| {
                        col.border_l_1().border_color(cell_divider)
                    })
                    .pl(px(if compact && ci == 0 { 0.0 } else { cell_px }))
                    .pr(px(if compact && ci + 1 == col_count {
                        0.0
                    } else {
                        cell_px
                    }))
                    .py(px(cell_py))
                    .text_align(table_alignment_text_align(alignment_for_column(
                        alignments, ci,
                    )))
                    .text_color(style::text_color(tokens))
                    .child(render_table_cell(
                        cell,
                        false,
                        &format!("{path}:td:{ri}:{ci}"),
                        tokens,
                        opts,
                        render_text,
                    ))
            }))
            .into_any_element();
        if let (Some(sync), Some(span)) = (
            &opts.scroll_sync,
            row.first()
                .and_then(|cell| cell.first())
                .and_then(Block::source_span),
        ) {
            sync.wrap(span, element)
        } else {
            element
        }
    });

    let table_markdown: std::sync::Arc<str> = if let Some(view) = &opts.row_window {
        view.layout
            .markdown_table
            .get_or_init(|| format_markdown_table(headers, alignments, rows).into())
            .clone()
    } else {
        format_markdown_table(headers, alignments, rows).into()
    };
    let table_group = SharedString::from(format!("markdown-table-group:{path}"));
    let table_scroller = div()
        .id(SharedString::from(format!("markdown-table:{path}")))
        .text_size(style::body_font_size(opts))
        .font(style::body_font(opts))
        .line_height(relative(style::BODY_LINE_HEIGHT))
        .w_full()
        .min_w_0()
        .restrict_scroll_to_axis()
        .overflow_x_scrollbar()
        .horizontal_scrollbar_inset(if !compact {
            f32::from(outer_table_radius)
        } else {
            0.0
        })
        .child(
            div()
                .w_full()
                .min_w(px(min_width))
                .when(!compact, |table| {
                    table
                        .border_1()
                        .border_color(if modern {
                            oxideterm_gpui_ui::control_border_color(tokens).into()
                        } else {
                            style::table_border_color(tokens)
                        })
                        .rounded(outer_table_radius)
                        .when(modern, |table| table.clip_rounded())
                        .overflow_hidden()
                })
                .child(header_row)
                .when_some(opts.row_window.as_ref(), |table, view| {
                    table.child(div().h(px(view.before)))
                })
                .children(body_rows)
                .when_some(opts.row_window.as_ref(), |table, view| {
                    table.child(div().h(px(view.after)))
                }),
        );

    div()
        .group(table_group.clone())
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .when(!table_markdown.is_empty(), |wrapper| {
            wrapper.child(TableCopyAction {
                key: SharedString::from(path.to_string()),
                group: table_group,
                table_markdown,
                tokens: *tokens,
                opts: opts.clone(),
            })
        })
        .child(table_scroller)
        .into_any_element()
}

fn table_min_width(
    widths: &[f32],
    fractions: &[f32],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> f32 {
    let horizontal_pad = if opts.compact_tables {
        tokens.spacing.two * 1.5
    } else {
        tokens.spacing.two * 2.0
    };
    fractions
        .iter()
        .enumerate()
        .map(|(index, fraction)| {
            let width = widths[index];
            let cell_width = width.clamp(if opts.compact_tables { 6.0 } else { 8.0 }, 40.0)
                * opts.base_font_size
                * 0.55
                + horizontal_pad;
            cell_width / fraction
        })
        .fold(0.0, f32::max)
}

fn table_column_count(headers: &[Vec<Block>], rows: &[Vec<Vec<Block>>]) -> usize {
    headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0))
        .max(1)
}

fn table_column_widths(
    headers: &[Vec<Block>],
    rows: &[Vec<Vec<Block>>],
    col_count: usize,
) -> Vec<f32> {
    let mut weights = vec![6.0_f32; col_count.max(1)];
    for (ci, header) in headers.iter().enumerate().take(col_count) {
        weights[ci] = weights[ci].max(table_cell_text_width(header));
    }
    for row in rows {
        for (ci, cell) in row.iter().enumerate().take(col_count) {
            weights[ci] = weights[ci].max(table_cell_text_width(cell));
        }
    }
    weights
}

fn table_cell_text_width(blocks: &[Block]) -> f32 {
    blocks
        .iter()
        .map(|block| match block {
            Block::Located { block, .. } => {
                table_cell_text_width(std::slice::from_ref(block.as_ref()))
            }
            Block::Heading { inlines, .. } | Block::Paragraph { inlines } => {
                inlines.iter().map(inline_text_width).sum::<usize>() as f32
            }
            Block::Html(text) | Block::CodeBlock { code: text, .. } => {
                text.lines()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(0) as f32
            }
            Block::HtmlContainer { blocks, .. }
            | Block::Blockquote { blocks, .. }
            | Block::Details { blocks, .. } => table_cell_text_width(blocks),
            Block::OrderedList { items, .. } | Block::UnorderedList { items } => items
                .iter()
                .map(|item| {
                    (item.inlines.iter().map(inline_text_width).sum::<usize>() as f32)
                        .max(table_cell_text_width(&item.children))
                })
                .fold(0.0, f32::max),
            Block::Table { headers, rows, .. } => headers
                .iter()
                .chain(rows.iter().flatten())
                .map(|cell| table_cell_text_width(cell))
                .sum(),
            Block::HorizontalRule => 1.0,
        })
        .fold(1.0, f32::max)
}

fn inline_text_width(inline: &Inline) -> usize {
    match inline {
        Inline::Text(text) | Inline::Code(text) | Inline::Html(text) => text.chars().count(),
        Inline::Bold(children)
        | Inline::Italic(children)
        | Inline::Strikethrough(children)
        | Inline::Kbd(children)
        | Inline::Subscript(children)
        | Inline::Superscript(children)
        | Inline::Underline(children)
        | Inline::Highlight(children) => children.iter().map(inline_text_width).sum(),
        Inline::Link { text, .. } => text.iter().map(inline_text_width).sum(),
        Inline::Image { alt, .. } => alt.chars().count().max(2),
        Inline::Math { latex, .. } => latex.chars().count(),
        Inline::FootnoteReference { index, .. } => index.to_string().chars().count() + 2,
        Inline::LineBreak => 1,
    }
}

fn alignment_for_column(alignments: &[TableAlignment], column: usize) -> TableAlignment {
    alignments
        .get(column)
        .copied()
        .unwrap_or(TableAlignment::None)
}

fn table_alignment_text_align(alignment: TableAlignment) -> TextAlign {
    match alignment {
        TableAlignment::None | TableAlignment::Left => TextAlign::Left,
        TableAlignment::Center => TextAlign::Center,
        TableAlignment::Right => TextAlign::Right,
    }
}

fn block_alignment_text_align(alignment: BlockAlignment) -> TextAlign {
    match alignment {
        BlockAlignment::Left => TextAlign::Left,
        BlockAlignment::Center => TextAlign::Center,
        BlockAlignment::Right => TextAlign::Right,
    }
}

// ─── lists ──────────────────────────────────────────────────────────────

fn unordered_bullet_for_depth(depth: usize) -> &'static str {
    match depth % 3 {
        0 => "•",
        1 => "◦",
        _ => "▪",
    }
}

fn ordered_marker_width(start: u64, count: usize, opts: &MarkdownOptions) -> f32 {
    let max_number = start.saturating_add(count.saturating_sub(1) as u64);
    let digits = max_number.to_string().len() + 1; // digits + '.'
    opts.list_indent
        .max(digits as f32 * opts.base_font_size * 0.62)
}

fn render_list_marker(
    marker: &str,
    checked: Option<bool>,
    marker_width: f32,
    ordered: bool,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    if opts.enable_task_lists
        && let Some(is_checked) = checked
    {
        let box_size = 14.0_f32;
        let line_px = opts.base_font_size * style::BODY_LINE_HEIGHT;
        let top_offset = ((line_px - box_size) * 0.5).max(0.0);
        let checkbox = div()
            .size(px(box_size))
            .mt(px(top_offset))
            .rounded(px(3.5))
            .flex()
            .items_center()
            .justify_center()
            .when(is_checked, |el| {
                el.bg(style::accent_color(tokens)).child(
                    svg()
                        .path("lucide/check.svg")
                        .size(px(10.0))
                        .text_color(style::accent_text_color(tokens)),
                )
            })
            .when(!is_checked, |el| {
                el.border_1()
                    .border_color(style::checkbox_border_color(tokens))
            });
        return div()
            .w(px(marker_width))
            .flex_none()
            .flex()
            .justify_center()
            .child(checkbox)
            .into_any_element();
    }

    div()
        .w(px(marker_width))
        .flex_none()
        .flex()
        .when(ordered, |el| el.justify_end())
        .when(!ordered, |el| el.justify_center())
        .text_color(style::muted_color(tokens))
        .child(SharedString::from(marker.to_string()))
        .into_any_element()
}

pub(crate) fn list_item_gap(opts: &MarkdownOptions) -> f32 {
    (opts.base_font_size * 0.42).round().max(4.0)
}

fn render_unordered_list(
    items: &[ListItem],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let bullet = unordered_bullet_for_depth(opts.list_depth);
    let marker_width = opts.list_indent.min(18.0);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(list_item_gap(opts)))
        .when_some(opts.row_window.as_ref(), |list, view| {
            list.pt(px(view.before)).pb(px(view.after))
        })
        .children(render_rows(opts, items.len(), |index, opts| {
            let item = &items[index];
            div()
                .id(("markdown-list-item", index))
                .w_full()
                .min_w_0()
                .child(render_list_item(
                    bullet,
                    marker_width,
                    false,
                    item,
                    tokens,
                    opts,
                    code_actions,
                ))
                .into_any_element()
        }))
        .into_any_element()
}

fn render_ordered_list(
    start: u64,
    items: &[ListItem],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let marker_width = ordered_marker_width(start, items.len(), opts);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(list_item_gap(opts)))
        .when_some(opts.row_window.as_ref(), |list, view| {
            list.pt(px(view.before)).pb(px(view.after))
        })
        .children(render_rows(opts, items.len(), |i, opts| {
            let item = &items[i];
            let marker = format!("{}.", start + i as u64);
            div()
                .id(("markdown-list-item", i))
                .w_full()
                .min_w_0()
                .child(render_list_item(
                    &marker,
                    marker_width,
                    true,
                    item,
                    tokens,
                    opts,
                    code_actions,
                ))
                .into_any_element()
        }))
        .into_any_element()
}

fn render_selectable_unordered_list(
    items: &[ListItem],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let bullet = unordered_bullet_for_depth(opts.list_depth);
    let marker_width = opts.list_indent.min(18.0);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(list_item_gap(opts)))
        .when_some(opts.row_window.as_ref(), |list, view| {
            list.pt(px(view.before)).pb(px(view.after))
        })
        .children(render_rows(opts, items.len(), |index, opts| {
            let item = &items[index];
            render_selectable_list_item(
                bullet,
                marker_width,
                false,
                item,
                tokens,
                opts,
                code_actions,
                &format!("{path}:li:{index}"),
                render_text,
            )
        }))
        .into_any_element()
}

fn render_selectable_ordered_list(
    start: u64,
    items: &[ListItem],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let marker_width = ordered_marker_width(start, items.len(), opts);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(list_item_gap(opts)))
        .when_some(opts.row_window.as_ref(), |list, view| {
            list.pt(px(view.before)).pb(px(view.after))
        })
        .children(render_rows(opts, items.len(), |index, opts| {
            let item = &items[index];
            let marker = format!("{}.", start + index as u64);
            render_selectable_list_item(
                &marker,
                marker_width,
                true,
                item,
                tokens,
                opts,
                code_actions,
                &format!("{path}:li:{index}"),
                render_text,
            )
        }))
        .into_any_element()
}

fn render_list_item(
    marker: &str,
    marker_width: f32,
    ordered: bool,
    item: &ListItem,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
) -> AnyElement {
    let completed_task = opts.enable_task_lists && item.checked == Some(true);
    let item_text_color = if completed_task {
        style::checked_item_text_color(tokens)
    } else {
        style::text_color(tokens)
    };

    let mut col = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .text_size(style::body_font_size(opts))
        .child({
            let header = div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(tokens.spacing.two))
                .child(render_list_marker(
                    marker,
                    item.checked,
                    marker_width,
                    ordered,
                    tokens,
                    opts,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(item_text_color)
                        .child(render_styled_inlines_with_style(
                            &item.inlines,
                            tokens,
                            opts,
                            FlatRunStyle {
                                color_override: completed_task.then_some(item_text_color),
                                ..Default::default()
                            },
                        )),
                )
                .into_any_element();
            if let (Some(sync), Some(span)) = (&opts.scroll_sync, item.source) {
                sync.wrap(span, header)
            } else {
                header
            }
        });

    // Render nested child blocks if present.
    if !item.children.is_empty() {
        let mut child_opts = opts.clone();
        child_opts.list_depth = opts.list_depth.saturating_add(1);
        col = col.child(
            div()
                .mt(px(list_item_gap(opts)))
                .pl(px(marker_width + tokens.spacing.two))
                .child(render_blocks_with_code_actions(
                    &item.children,
                    tokens,
                    &child_opts,
                    code_actions,
                )),
        );
    }

    col.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_selectable_list_item(
    marker: &str,
    marker_width: f32,
    ordered: bool,
    item: &ListItem,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    code_actions: Option<&MarkdownCodeBlockActions>,
    path: &str,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let completed_task = opts.enable_task_lists && item.checked == Some(true);
    let item_text_color = if completed_task {
        style::checked_item_text_color(tokens)
    } else {
        style::text_color(tokens)
    };

    let mut col = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .text_size(style::body_font_size(opts))
        .child({
            let header = div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(tokens.spacing.two))
                .child(render_list_marker(
                    marker,
                    item.checked,
                    marker_width,
                    ordered,
                    tokens,
                    opts,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(item_text_color)
                        .child(render_selectable_inlines_with_style(
                            path,
                            &item.inlines,
                            tokens,
                            opts,
                            FlatRunStyle {
                                color_override: completed_task.then_some(item_text_color),
                                ..Default::default()
                            },
                            render_text,
                        )),
                )
                .into_any_element();
            if let (Some(sync), Some(span)) = (&opts.scroll_sync, item.source) {
                sync.wrap(span, header)
            } else {
                header
            }
        });

    if !item.children.is_empty() {
        let mut child_opts = opts.clone();
        child_opts.list_depth = opts.list_depth.saturating_add(1);
        col = col.child(
            div()
                .mt(px(list_item_gap(opts)))
                .pl(px(marker_width + tokens.spacing.two))
                .child(render_selectable_blocks(
                    &item.children,
                    tokens,
                    &child_opts,
                    code_actions,
                    &format!("{path}:child"),
                    render_text,
                )),
        );
    }

    col.into_any_element()
}

// ─── horizontal rule ────────────────────────────────────────────────────

fn render_hr(tokens: &ThemeTokens) -> AnyElement {
    div()
        .w_full()
        .h(px(1.0))
        .bg(style::divider_color(tokens))
        .my(px(tokens.spacing.two))
        .into_any_element()
}

// ─── footnotes ──────────────────────────────────────────────────────────

fn render_footnotes(
    footnotes: &[FootnoteDefinition],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    render_selectable_footnotes(footnotes, tokens, opts, &mut plain_text_element)
}

fn render_selectable_footnotes(
    footnotes: &[FootnoteDefinition],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(opts.block_gap * 0.75))
        .mt(px(opts.block_gap))
        .pt(px(opts.block_gap))
        .border_t_1()
        .border_color(style::divider_color(tokens))
        .children(footnotes.iter().enumerate().map(|(index, footnote)| {
            div()
                .id(("markdown-footnote", index))
                .relative()
                .child(heading_anchor(&format!("fn:{}", index + 1), opts))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(tokens.spacing.two))
                .text_size(style::footnote_font_size(opts))
                .child(
                    div()
                        .min_w(px(opts.list_indent))
                        .text_color(style::accent_color(tokens))
                        .child(render_selectable_inlines(
                            &format!("footnote:{index}:label"),
                            &[Inline::Link {
                                text: vec![Inline::Text(format!("[{}] ↩", index + 1))],
                                url: format!("#fnback:{}", index + 1),
                            }],
                            tokens,
                            opts,
                            render_text,
                        )),
                )
                .child(div().flex_1().text_color(style::muted_color(tokens)).child(
                    render_selectable_blocks(
                        &footnote.blocks,
                        tokens,
                        opts,
                        None,
                        &format!("footnote:{index}:body"),
                        render_text,
                    ),
                ))
        }))
        .into_any_element()
}

// ─── inline rich-text rendering ─────────────────────────────────────────

/// Build a `StyledText` element from a slice of inlines with per-run `TextRun` styling.
///
/// - Bold: bold font weight
/// - Italic: italic font style
/// - Inline code: code font + `inline_code_bg_color` background
/// - Links: accent color + underline
/// - Strikethrough: `StrikethroughStyle`
/// - Images: rendered via GPUI `img()` and the surrounding async image cache
/// - Normal: default body font + text color
fn render_styled_inlines(
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    render_styled_inlines_with_style(inlines, tokens, opts, FlatRunStyle::default())
}

fn render_styled_inlines_with_style(
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    initial_style: FlatRunStyle,
) -> AnyElement {
    render_selectable_inlines_with_style(
        "inline",
        inlines,
        tokens,
        opts,
        initial_style,
        &mut |key, text, runs, links| {
            let styled = StyledText::new(text).with_runs(runs);
            if links.is_empty() {
                styled.into_any_element()
            } else {
                let ranges = links.iter().map(|link| link.range.clone()).collect();
                gpui::InteractiveText::new(SharedString::from(key.key), styled)
                    .on_click(ranges, move |index, window, cx| {
                        (links[index].open)(window, cx)
                    })
                    .into_any_element()
            }
        },
    )
}

fn render_selectable_inlines(
    key: &str,
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    render_selectable_inlines_with_style(
        key,
        inlines,
        tokens,
        opts,
        FlatRunStyle::default(),
        render_text,
    )
}

fn render_selectable_inlines_with_style(
    key: &str,
    inlines: &[Inline],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
    initial_style: FlatRunStyle,
    render_text: &mut impl FnMut(
        MarkdownTextFragmentId,
        SharedString,
        Vec<TextRun>,
        Vec<MarkdownTextLink>,
    ) -> AnyElement,
) -> AnyElement {
    let mut flat = Vec::new();
    collect_runs(inlines, initial_style, &mut flat);
    let anchors = flat
        .iter()
        .filter_map(|run| run.anchor.clone())
        .collect::<Vec<_>>();
    if !flat
        .iter()
        .any(|run| run.image_url.is_some() || run.math_latex.is_some())
    {
        let (text, runs, links) = flat_text(&flat, tokens, opts);
        return with_inline_anchors(
            render_text(key.to_string().into(), text, runs, links),
            anchors,
            opts,
        );
    }
    let breaks = inline_break_offsets(&flat);
    let mut logical_cursor = 0;
    let mut children = Vec::new();
    let mut text = Vec::new();
    let mut part = 0;
    let previous_hard_break = std::cell::Cell::new(false);
    let mut flush = |text: &mut Vec<FlatRun>,
                     children: &mut Vec<InlineFlowChild>,
                     logical_cursor: &mut usize| {
        if text.is_empty() {
            return;
        }
        let (value, runs, links) = flat_text(text, tokens, opts);
        for range in inline_text_segments(&value, *logical_cursor, &breaks) {
            let start = range.start;
            let end = range.end;
            let segment = &value[start..end];
            let hard_break = segment.ends_with('\n');
            let visible_end = if hard_break { end - 1 } else { end };
            let fragment = MarkdownTextFragmentId {
                key: format!("{key}:text:{part}"),
                join_previous: part > 0 && !previous_hard_break.get(),
            };
            children.push(InlineFlowChild {
                element: render_text(
                    fragment,
                    SharedString::from(&value[start..visible_end]),
                    inline_runs_slice(&runs, start..visible_end),
                    links
                        .iter()
                        .filter_map(|link| {
                            let a = link.range.start.max(start);
                            let b = link.range.end.min(visible_end);
                            (a < b).then(|| MarkdownTextLink {
                                range: a - start..b - start,
                                open: link.open.clone(),
                            })
                        })
                        .collect(),
                ),
                depth: None,
                block: false,
                break_before: breaks.contains(&(*logical_cursor + start)),
                hard_break,
            });
            previous_hard_break.set(hard_break);
            part += 1;
        }
        *logical_cursor += value.len();
        text.clear();
    };
    for (index, run) in flat.into_iter().enumerate() {
        if let Some(url) = &run.image_url {
            flush(&mut text, &mut children, &mut logical_cursor);
            let image = render_image(url, &run.text, run.image_dimensions, opts);
            let image = if let Some(target) = run.link_url {
                let options = opts.clone();
                div()
                    .id(SharedString::from(format!("{key}:image:{index}")))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        open_markdown_link(&target, &options, window, cx);
                        cx.stop_propagation();
                    })
                    .child(image)
                    .into_any_element()
            } else {
                image
            };
            children.push(InlineFlowChild {
                element: image,
                depth: Some(0.0),
                block: false,
                break_before: breaks.contains(&logical_cursor),
                hard_break: false,
            });
            logical_cursor += '\u{fffc}'.len_utf8();
        } else if let Some(latex) = &run.math_latex {
            flush(&mut text, &mut children, &mut logical_cursor);
            let depth = math::render_math_svg(latex, run.math_display, tokens, opts)
                .ok()
                .map(|image| image.baseline_depth);
            let math_key = format!("{key}:math:{index}");
            children.push(InlineFlowChild {
                element: render_math(&math_key, latex, run.math_display, tokens, opts),
                depth,
                block: run.math_display,
                break_before: run.math_display || breaks.contains(&logical_cursor),
                hard_break: run.math_display,
            });
            if run.math_display {
                previous_hard_break.set(true);
            }
            logical_cursor += '\u{fffc}'.len_utf8();
        } else {
            text.push(run);
        }
    }
    flush(&mut text, &mut children, &mut logical_cursor);
    let content = InlineFlow {
        children,
        font: style::body_font(opts),
    }
    .into_any_element();
    with_inline_anchors(content, anchors, opts)
}

fn with_inline_anchors(
    content: AnyElement,
    anchors: Vec<String>,
    opts: &MarkdownOptions,
) -> AnyElement {
    if anchors.is_empty() {
        content
    } else {
        div()
            .relative()
            .children(anchors.iter().map(|id| heading_anchor(id, opts)))
            .child(content)
            .into_any_element()
    }
}

#[derive(IntoElement)]
struct InlineFlow {
    children: Vec<InlineFlowChild>,
    font: Font,
}

impl gpui::RenderOnce for InlineFlow {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let text_style = window.text_style();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(
            text_style
                .line_height
                .to_pixels(font_size.into(), window.rem_size()),
        );
        let font_id = window.text_system().resolve_font(&self.font);
        let text_depth = inline_text_baseline_depth(
            f32::from(line_height),
            f32::from(window.text_system().ascent(font_id, font_size)),
            f32::from(window.text_system().descent(font_id, font_size)),
        );
        let depth = self
            .children
            .iter()
            .filter(|child| !child.block)
            .filter_map(|child| child.depth)
            .fold(text_depth, f32::max);
        let mut groups: Vec<Vec<InlineFlowChild>> = Vec::new();
        for child in self.children {
            let starts_line = groups
                .last()
                .and_then(|group| group.last())
                .is_some_and(|child| child.hard_break);
            if groups.is_empty() || child.block || child.break_before || starts_line {
                groups.push(Vec::new());
            }
            groups.last_mut().unwrap().push(child);
        }
        // Flex cannot infer the TeX baseline from an SVG. Align its measured descent
        // with the surrounding font rather than treating the image bottom as a baseline.
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_end()
            .when(text_style.text_align == TextAlign::Center, |row| {
                row.justify_center()
            })
            .when(text_style.text_align == TextAlign::Right, |row| {
                row.justify_end()
            })
            .children(groups.into_iter().flat_map(|group| {
                let hard_break = group.last().is_some_and(|child| child.hard_break);
                let block = group.first().is_some_and(|child| child.block);
                let element = div()
                    .min_w_0()
                    .max_w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_end()
                    .when(block, |row| row.w_full())
                    .children(group.into_iter().map(|child| {
                        div()
                            .min_w_0()
                            .max_w_full()
                            .when(child.block, |piece| piece.w_full())
                            .pb(px(if child.block {
                                0.0
                            } else {
                                (depth - child.depth.unwrap_or(text_depth)).max(0.0)
                            }))
                            .child(child.element)
                    }))
                    .into_any_element();
                std::iter::once(element)
                    .chain(hard_break.then(|| div().w_full().h(px(0.0)).into_any_element()))
            }))
    }
}

struct InlineFlowChild {
    element: AnyElement,
    depth: Option<f32>,
    hard_break: bool,
    block: bool,
    break_before: bool,
}

fn inline_runs_slice(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut cursor = 0;
    runs.iter()
        .filter_map(|run| {
            let start = cursor;
            cursor += run.len;
            let a = start.max(range.start);
            let b = cursor.min(range.end);
            (a < b).then(|| TextRun {
                len: b - a,
                ..run.clone()
            })
        })
        .collect()
}

fn inline_break_offsets(flat: &[FlatRun]) -> std::collections::BTreeSet<usize> {
    let logical_text = flat
        .iter()
        .map(|run| {
            if run.image_url.is_some() || run.math_latex.is_some() {
                "\u{fffc}"
            } else {
                run.text.as_str()
            }
        })
        .collect::<String>();
    unicode_linebreak::linebreaks(&logical_text)
        .map(|(offset, _)| offset)
        .collect()
}

fn inline_text_segments<'a>(
    text: &'a str,
    logical_cursor: usize,
    breaks: &'a std::collections::BTreeSet<usize>,
) -> impl Iterator<Item = Range<usize>> + 'a {
    // The text index and the renderer must use identical byte ranges around
    // inline images, formulas and hard breaks.
    breaks
        .range((logical_cursor + 1)..(logical_cursor + text.len()).max(logical_cursor + 1))
        .map(move |offset| offset - logical_cursor)
        .chain(std::iter::once(text.len()))
        .scan(0, |start, end| {
            let range = *start..end;
            *start = end;
            Some(range)
        })
}

fn inline_text_baseline_depth(line_height: f32, ascent: f32, descent: f32) -> f32 {
    // Native macOS font metrics have a negative descent, whereas GPUI's shaped
    // lines paint with a positive descent. Match that convention and line leading.
    (line_height - ascent + descent.abs()) / 2.0
}

fn flat_text(
    flat: &[FlatRun],
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> (SharedString, Vec<TextRun>, Vec<MarkdownTextLink>) {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut links = Vec::new();
    for run in flat {
        let start = text.len();
        text.push_str(&run.text);
        if start == text.len() {
            continue;
        }
        runs.push(text_run_for_flat(run, text.len() - start, tokens, opts));
        if let Some(url) = &run.link_url {
            let url = url.clone();
            let opts = opts.clone();
            links.push(MarkdownTextLink {
                range: start..text.len(),
                open: Rc::new(move |window, cx| open_markdown_link(&url, &opts, window, cx)),
            });
        }
    }
    (text.into(), runs, links)
}

fn heading_anchor(id: &str, opts: &MarkdownOptions) -> AnyElement {
    let id = id.to_string();
    let navigation = opts.navigation.clone();
    let scroll_sync = opts.scroll_sync.clone();
    gpui::canvas(
        move |bounds, window, cx| {
            if let Some(navigation) = navigation {
                navigation.measure(
                    &id,
                    f32::from(bounds.origin.y),
                    scroll_sync.as_ref(),
                    window,
                    cx,
                );
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size(px(0.0))
    .into_any_element()
}

fn open_markdown_link(url: &str, opts: &MarkdownOptions, window: &mut Window, cx: &mut App) {
    if url.starts_with('#') {
        if let Some(navigation) = &opts.navigation
            && navigation.open(url, window)
            && let Some(scroll_sync) = &opts.scroll_sync
        {
            scroll_sync.user_input();
        }
    } else if let Some(resolved) = resolved_link_url(url, opts) {
        cx.open_url(&resolved);
    }
}

fn resolved_link_url(url: &str, opts: &MarkdownOptions) -> Option<String> {
    if url.starts_with('#') {
        return None;
    }
    if should_open_link(url, opts) {
        return Some(url.to_string());
    }
    if url_scheme(url).is_some() || url.starts_with("//") {
        return None;
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let base = url::Url::from_directory_path(opts.image_base_dir.as_ref()?).ok()?;
        let resolved = base.join(url).ok()?;
        (resolved.scheme() == "file").then(|| resolved.to_string())
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = (url, opts);
        None
    }
}

fn render_image(
    url: &str,
    alt: &str,
    dimensions: ImageDimensions,
    opts: &MarkdownOptions,
) -> AnyElement {
    if !opts.enable_async_images {
        return SharedString::from(format!("[Image: {}]", url)).into_any_element();
    }
    if !should_load_image(url, opts) {
        return SharedString::from(format!("[Image: {}]", url)).into_any_element();
    }

    let image = if let Some(path) = image_path_from_url(url, opts) {
        img(path)
    } else {
        img(url.to_string())
    };
    let alt = SharedString::from(alt.to_owned());
    let image = image
        .with_fallback(move || alt.clone().into_any_element())
        .max_w_full()
        .when_some(dimensions.width, |image, width| match width {
            ImageLength::Pixels(width) => image.w(px(width)),
            ImageLength::Percent(width) => image.w(relative(width / 100.0)),
        })
        .when_some(dimensions.height, |image, height| image.h(px(height)));
    div()
        .max_w_full()
        .when(dimensions == ImageDimensions::default(), |wrapper| {
            wrapper.max_w(px(opts.max_image_width))
        })
        .child(image)
        .into_any_element()
}

fn image_path_from_url(url: &str, opts: &MarkdownOptions) -> Option<PathBuf> {
    if !should_load_image(url, opts) {
        return None;
    }
    if let Some(scheme) = url_scheme(url) {
        if !image_scheme_allowed(scheme, opts) {
            return None;
        }
        if scheme.eq_ignore_ascii_case("file")
            && let Some(path) = url.strip_prefix("file://")
        {
            return Some(PathBuf::from(path));
        }
        return None;
    }

    if let Some(base_dir) = opts.image_base_dir.as_ref()
        && !PathBuf::from(url).is_absolute()
    {
        Some(base_dir.join(url))
    } else {
        Some(PathBuf::from(url))
    }
}

fn should_load_image(url: &str, opts: &MarkdownOptions) -> bool {
    let Some(scheme) = url_scheme(url) else {
        // Relative and absolute filesystem paths share the file-scheme policy.
        return image_scheme_allowed("file", opts);
    };
    image_scheme_allowed(scheme, opts)
}

fn image_scheme_allowed(scheme: &str, opts: &MarkdownOptions) -> bool {
    opts.allowed_image_schemes
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

fn url_scheme(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    // Treat Windows drive prefixes such as `C:\foo` as local paths instead of
    // URL schemes; markdown image paths often point at local preview assets.
    if scheme.len() <= 1 {
        return None;
    }
    if scheme
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        Some(scheme)
    } else {
        None
    }
}

fn should_open_link(url: &str, opts: &MarkdownOptions) -> bool {
    if url.starts_with('#') {
        return false;
    }
    let Some(scheme) = url_scheme(url) else {
        return false;
    };
    opts.allowed_link_schemes
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

fn render_math(
    math_key: &str,
    latex: &str,
    display: bool,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> AnyElement {
    match math::render_math_svg(latex, display, tokens, opts) {
        Ok(rendered) => {
            let formula = img(rendered.image)
                .w(px(rendered.display_width))
                .h(px(rendered.display_height))
                .flex_shrink_0();
            if display {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                math_key.hash(&mut hasher);
                latex.hash(&mut hasher);
                div()
                    .id(SharedString::from(format!(
                        "markdown-display-math:{:016x}",
                        hasher.finish()
                    )))
                    .w_full()
                    .min_w_0()
                    .restrict_scroll_to_axis()
                    .overflow_x_scrollbar()
                    .child(
                        div()
                            .w_full()
                            .min_w(px(rendered.display_width))
                            .flex()
                            .justify_center()
                            .py(px(opts.math_display_padding))
                            .child(formula),
                    )
                    .into_any_element()
            } else {
                formula.into_any_element()
            }
        }
        Err(error) => {
            let text = if display {
                format!("$$ {latex} $$")
            } else {
                format!("${latex}$")
            };
            div()
                .text_size(style::code_font_size(opts))
                .text_color(style::muted_color(tokens))
                .child(SharedString::from(format!("{text} ({error})")))
                .into_any_element()
        }
    }
}

/// Build a single `TextRun` from a `FlatRun` and its byte length.
fn text_run_for_flat(
    run: &FlatRun,
    len: usize,
    tokens: &ThemeTokens,
    opts: &MarkdownOptions,
) -> TextRun {
    let mut font: Font = if run.code {
        style::code_font(opts)
    } else if run.bold && run.italic {
        Font {
            weight: FontWeight::BOLD,
            style: FontStyle::Italic,
            ..style::body_font(opts)
        }
    } else if run.bold {
        style::bold_font(opts)
    } else if run.italic {
        style::italic_font(opts)
    } else {
        style::body_font(opts)
    };
    if run.semibold && !run.bold {
        font.weight = FontWeight::SEMIBOLD;
    }
    if let Some(feature_tag) = run.script_position.open_type_feature() {
        // OpenType `subs`/`sups` keeps the run inside one selectable text
        // layout while allowing fonts with native glyphs to shift the baseline.
        font.features = FontFeatures(Arc::new(vec![(feature_tag.to_string(), 1)]));
    }

    let color: Hsla = if run.link {
        style::accent_color(tokens)
    } else if let Some(override_color) = run.color_override {
        override_color
    } else if run.code {
        style::inline_code_text_color(tokens)
    } else {
        style::text_color(tokens)
    };

    let background_color: Option<Hsla> = if run.code {
        Some(style::inline_code_bg_color(tokens, opts))
    } else if run.highlight {
        Some(style::highlight_bg_color(tokens))
    } else {
        None
    };

    let underline: Option<UnderlineStyle> = if run.link || run.underline {
        Some(UnderlineStyle {
            thickness: px(1.0),
            color: Some(if run.link {
                style::link_underline_color(tokens)
            } else {
                style::text_color(tokens)
            }),
            wavy: false,
        })
    } else {
        None
    };

    let strikethrough: Option<StrikethroughStyle> = if run.strikethrough {
        Some(StrikethroughStyle {
            thickness: px(1.0),
            color: Some(style::muted_color(tokens)),
        })
    } else {
        None
    };

    TextRun {
        len,
        font,
        color,
        background_color,
        underline,
        strikethrough,
        letter_spacing: None,
    }
}

fn plain_code_run(code: &str, tokens: &ThemeTokens, opts: &MarkdownOptions) -> TextRun {
    TextRun {
        len: code.len(),
        font: style::code_font(opts),
        color: style::text_color(tokens),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: None,
    }
}

// ─── inline → FlatRun conversion ────────────────────────────────────────

struct FlatRun {
    text: String,
    bold: bool,
    semibold: bool,
    italic: bool,
    code: bool,
    link: bool,
    link_url: Option<String>,
    strikethrough: bool,
    underline: bool,
    highlight: bool,
    color_override: Option<Hsla>,
    script_position: ScriptPosition,
    /// If set, this run represents an image and should be rendered via `img()`.
    image_url: Option<String>,
    image_dimensions: ImageDimensions,
    anchor: Option<String>,
    math_latex: Option<String>,
    math_display: bool,
}

#[derive(Clone, Copy, Default)]
enum ScriptPosition {
    #[default]
    Normal,
    Subscript,
    Superscript,
}

impl ScriptPosition {
    fn open_type_feature(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Subscript => Some("subs"),
            Self::Superscript => Some("sups"),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct FlatRunStyle {
    bold: bool,
    semibold: bool,
    italic: bool,
    code: bool,
    link: bool,
    strikethrough: bool,
    underline: bool,
    highlight: bool,
    color_override: Option<Hsla>,
    script_position: ScriptPosition,
}

fn collect_runs(inlines: &[Inline], run_style: FlatRunStyle, out: &mut Vec<FlatRun>) {
    for inline in inlines {
        match inline {
            Inline::Text(text) => {
                out.push(FlatRun {
                    text: text.clone(),
                    bold: run_style.bold,
                    semibold: run_style.semibold,
                    italic: run_style.italic,
                    code: run_style.code,
                    link: run_style.link,
                    link_url: None,
                    strikethrough: run_style.strikethrough,
                    underline: run_style.underline,
                    highlight: run_style.highlight,
                    color_override: run_style.color_override,
                    script_position: run_style.script_position,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: None,
                    math_latex: None,
                    math_display: false,
                });
            }
            Inline::Bold(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        bold: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Italic(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        italic: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Code(text) => {
                out.push(FlatRun {
                    text: text.clone(),
                    bold: run_style.bold,
                    semibold: run_style.semibold,
                    italic: run_style.italic,
                    code: true,
                    link: run_style.link,
                    link_url: None,
                    strikethrough: run_style.strikethrough,
                    underline: run_style.underline,
                    highlight: run_style.highlight,
                    color_override: run_style.color_override,
                    script_position: run_style.script_position,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: None,
                    math_latex: None,
                    math_display: false,
                });
            }
            Inline::Link {
                text: children,
                url,
            } => {
                let start = out.len();
                collect_runs(
                    children,
                    FlatRunStyle {
                        link: true,
                        ..run_style
                    },
                    out,
                );
                for run in &mut out[start..] {
                    run.link_url = Some(url.clone());
                }
            }
            Inline::Strikethrough(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        strikethrough: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Kbd(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        code: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Subscript(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        script_position: ScriptPosition::Subscript,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Superscript(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        script_position: ScriptPosition::Superscript,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Underline(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        underline: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Highlight(children) => {
                collect_runs(
                    children,
                    FlatRunStyle {
                        highlight: true,
                        ..run_style
                    },
                    out,
                );
            }
            Inline::Image {
                alt,
                url,
                dimensions,
            } => {
                out.push(FlatRun {
                    text: format!("[{}]", alt),
                    bold: false,
                    semibold: false,
                    italic: false,
                    code: false,
                    link: false,
                    link_url: None,
                    strikethrough: false,
                    underline: false,
                    highlight: false,
                    color_override: None,
                    script_position: ScriptPosition::Normal,
                    image_url: Some(url.clone()),
                    image_dimensions: *dimensions,
                    anchor: None,
                    math_latex: None,
                    math_display: false,
                });
            }
            Inline::Math { latex, display } => {
                out.push(FlatRun {
                    text: String::new(),
                    bold: false,
                    semibold: false,
                    italic: false,
                    code: false,
                    link: false,
                    link_url: None,
                    strikethrough: false,
                    underline: false,
                    highlight: false,
                    color_override: None,
                    script_position: ScriptPosition::Normal,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: None,
                    math_latex: Some(latex.clone()),
                    math_display: *display,
                });
            }
            Inline::FootnoteReference {
                index, occurrence, ..
            } => {
                out.push(FlatRun {
                    text: format!("[{index}]"),
                    bold: run_style.bold,
                    semibold: run_style.semibold,
                    italic: run_style.italic,
                    code: run_style.code,
                    link: true,
                    link_url: Some(format!("#fn:{index}:from:{occurrence}")),
                    strikethrough: run_style.strikethrough,
                    underline: run_style.underline,
                    highlight: run_style.highlight,
                    color_override: run_style.color_override,
                    script_position: run_style.script_position,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: Some(format!("fnref:{index}:{occurrence}")),
                    math_latex: None,
                    math_display: false,
                });
            }
            Inline::LineBreak => {
                out.push(FlatRun {
                    text: "\n".into(),
                    bold: run_style.bold,
                    semibold: run_style.semibold,
                    italic: run_style.italic,
                    code: run_style.code,
                    link: run_style.link,
                    link_url: None,
                    strikethrough: run_style.strikethrough,
                    underline: run_style.underline,
                    highlight: run_style.highlight,
                    color_override: run_style.color_override,
                    script_position: run_style.script_position,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: None,
                    math_latex: None,
                    math_display: false,
                });
            }
            Inline::Html(html) => {
                out.push(FlatRun {
                    text: html.clone(),
                    bold: run_style.bold,
                    semibold: run_style.semibold,
                    italic: run_style.italic,
                    code: run_style.code,
                    link: run_style.link,
                    link_url: None,
                    strikethrough: run_style.strikethrough,
                    underline: run_style.underline,
                    highlight: run_style.highlight,
                    color_override: run_style.color_override,
                    script_position: run_style.script_position,
                    image_url: None,
                    image_dimensions: Default::default(),
                    anchor: None,
                    math_latex: None,
                    math_display: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mixed_flow_keeps_punctuation_with_formula_and_preserves_image_links() {
        let mut flat = Vec::new();
        collect_runs(
            &[
                Inline::Text("甲".into()),
                Inline::Math {
                    latex: "x".into(),
                    display: false,
                },
                Inline::Text("，乙".into()),
            ],
            FlatRunStyle::default(),
            &mut flat,
        );
        assert_eq!(
            inline_break_offsets(&flat).into_iter().collect::<Vec<_>>(),
            vec![3, 9, 12]
        );
        flat.clear();
        collect_runs(
            &[Inline::Link {
                url: "https://example.com".into(),
                text: vec![Inline::Image {
                    alt: "Chart".into(),
                    url: "chart.png".into(),
                    dimensions: Default::default(),
                }],
            }],
            FlatRunStyle::default(),
            &mut flat,
        );
        assert_eq!(
            (&flat[0].image_url, &flat[0].link_url),
            (
                &Some("chart.png".into()),
                &Some("https://example.com".into())
            )
        );
    }
    #[test]
    fn inline_baseline_normalizes_signed_font_descent() {
        // A 13px ascent and 3px descent leave 3px of leading on each side
        // in a 22px line, placing its alphabetic baseline at y = 16px.
        for (line_height, descent, expected) in
            [(22.0, -3.0, 6.0), (22.0, 3.0, 6.0), (16.0, -3.0, 3.0)]
        {
            assert_eq!(
                super::inline_text_baseline_depth(line_height, 13.0, descent),
                expected
            );
        }
    }

    #[test]
    fn measured_formula_blocks_allow_scrolling_to_the_final_block() {
        let opts = super::MarkdownOptions::default();
        let document =
            crate::parser::parse(&format!("{}The end", "$$\\frac{1}{2}$$\n\n".repeat(30)));
        let measurements = crate::layout::MarkdownMeasurements::default();
        let layout = measurements.prepare(&document, 640.0, &opts);
        for index in 0..30 {
            layout.record_height(index, 80.0);
        }
        layout.record_height(30, 22.0);
        let layout = measurements.prepare(&document, 640.0, &opts);
        let heights = layout.heights();
        assert_eq!(heights.total(), 2422.0);
        for viewport_top in [2222.0, 2322.0, 3222.0] {
            let window =
                super::markdown_virtual_window(&heights, viewport_top, 200.0, 0.0).unwrap();
            assert_eq!(window.range, 27..31);
            assert_eq!(window.top_spacer, 2160.0, "scroll top {viewport_top}");
            assert_eq!(window.bottom_spacer, 0.0);
        }
        let window = super::markdown_virtual_window(&heights, 2122.0, 200.0, 0.0).unwrap();
        assert_eq!(window.range, 26..30);
        assert_eq!(window.top_spacer, 2080.0);
        assert_eq!(window.bottom_spacer, 22.0);
        let resized = measurements.prepare(&document, 320.0, &opts);
        assert_eq!(f32::from(resized.item_sizes()[0].height), 22.0);
        let changed = crate::parser::parse("Replacement paragraph");
        let edited = measurements.prepare(&changed, 320.0, &opts);
        assert_eq!(
            edited.items().collect::<Vec<_>>(),
            vec![crate::MarkdownLayoutItem::Block(
                &crate::model::Block::Paragraph {
                    inlines: vec![crate::model::Inline::Text("Replacement paragraph".into())],
                }
            )]
        );
        // One list is one block even when its last row is thousands of pixels away.
        let long = crate::parser::parse(&"- line\n".repeat(500));
        let layout = measurements.prepare(&long, 640., &opts);
        let rows = &layout.rows[&0];
        let last = super::RowWindow::new(rows, rows.heights.borrow().total() - 200., 200., 0.);
        assert_eq!(last.visible.end, 500);
        assert_eq!(last.after, 0.);
        assert!(last.visible.start > 450 && last.before > 0.);
    }

    #[test]
    fn links_share_the_paragraph_text_and_keep_byte_ranges() {
        let tokens = oxideterm_theme::default_tokens();
        let opts = super::MarkdownOptions::default();
        let mut flat = Vec::new();
        super::collect_runs(
            &[
                super::Inline::Text("中文 ".into()),
                super::Inline::Link {
                    text: vec![super::Inline::Bold(vec![super::Inline::Text(
                        "long link".into(),
                    )])],
                    url: "https://example.com".into(),
                },
                super::Inline::Text(" 后文".into()),
            ],
            super::FlatRunStyle::default(),
            &mut flat,
        );
        assert!(flat[1].link);
        assert_eq!(flat[1].link_url.as_deref(), Some("https://example.com"));
        let (text, runs, links) = super::flat_text(&flat, &tokens, &opts);
        assert_eq!(text.as_ref(), "中文 long link 后文");
        assert_eq!(
            links
                .iter()
                .map(|link| link.range.clone())
                .collect::<Vec<_>>(),
            vec![7..16]
        );
        assert_eq!(runs[1].font.weight, gpui::FontWeight::BOLD);
    }

    #[test]
    fn link_resolution_enforces_schemes_and_requires_a_base_for_relative_paths() {
        let opts = MarkdownOptions::default();
        let source_opts = MarkdownOptions::default().with_source_path("/tmp/notes/readme.md");
        for (url, options, directly_openable, resolved) in [
            (
                "https://example.com",
                &opts,
                true,
                Some("https://example.com"),
            ),
            (
                "mailto:hello@example.com",
                &opts,
                true,
                Some("mailto:hello@example.com"),
            ),
            ("#intro", &opts, false, None),
            ("javascript:alert(1)", &opts, false, None),
            ("javascript:alert(1)", &source_opts, false, None),
            ("//other-host/file", &source_opts, false, None),
            ("relative.md", &opts, false, None),
            (
                "../guide%20one.md#intro",
                &source_opts,
                false,
                Some("file:///tmp/guide%20one.md#intro"),
            ),
        ] {
            assert_eq!(should_open_link(url, options), directly_openable, "{url}");
            assert_eq!(
                resolved_link_url(url, options).as_deref(),
                resolved,
                "{url}"
            );
        }
    }

    use super::*;

    #[test]
    fn image_resolution_preserves_local_paths_and_enforces_scheme_policy() {
        let opts = MarkdownOptions::default();
        let source_opts = MarkdownOptions::default().with_source_path("/tmp/docs/README.md");
        let remote_opts = MarkdownOptions {
            allowed_image_schemes: vec!["http", "https", "data"],
            ..MarkdownOptions::default()
        };
        for (url, options, allowed, path) in [
            ("images/logo.png", &opts, true, Some("images/logo.png")),
            ("images/logo.png", &remote_opts, false, None),
            ("/tmp/logo.png", &remote_opts, false, None),
            ("file:///tmp/logo.png", &remote_opts, false, None),
            (r"C:\images\logo.png", &remote_opts, false, None),
            ("https://example.com/logo.png", &remote_opts, true, None),
            ("file:///tmp/logo.png", &opts, true, Some("/tmp/logo.png")),
            ("https://example.com/logo.png", &opts, true, None),
            ("http://example.com/logo.png", &opts, true, None),
            ("data:image/png;base64,AAAA", &opts, true, None),
            ("javascript:alert(1)", &opts, false, None),
            ("ftp://example.com/logo.png", &opts, false, None),
            ("./assets/logo.png", &opts, true, Some("./assets/logo.png")),
            (
                "./assets/logo.png",
                &source_opts,
                true,
                Some("/tmp/docs/./assets/logo.png"),
            ),
        ] {
            assert_eq!(should_load_image(url, options), allowed, "{url}");
            assert_eq!(
                image_path_from_url(url, options),
                path.map(PathBuf::from),
                "{url}"
            );
        }
    }

    #[test]
    fn detects_mermaid_for_plain_text_code_blocks_only() {
        assert!(should_render_mermaid_block(None, "graph TD\nA --> B"));
        assert!(should_render_mermaid_block(
            Some("text"),
            "sequenceDiagram\nA->B: hi"
        ));
        assert!(should_render_mermaid_block(Some("mermaid"), "graph TD\nA"));
        assert!(!should_render_mermaid_block(
            Some("rust"),
            "graph TD\nA --> B"
        ));
        assert!(!should_render_mermaid_block(None, "echo graph TD"));
    }

    #[test]
    fn unlabeled_code_blocks_are_not_shell_runnable() {
        assert!(!is_shell_language(None));
        assert!(!is_shell_language(Some("text")));
        assert!(is_shell_language(Some("bash")));
        assert!(is_shell_language(Some("zsh")));
    }

    #[test]
    fn inline_html_runs_preserve_text_and_native_style_features() {
        let tokens = oxideterm_theme::default_tokens();
        let opts = MarkdownOptions::from_theme(&tokens);
        for (inlines, expected) in [
            (
                vec![Inline::Html("<kbd>Esc</kbd>".into())],
                vec![("<kbd>Esc</kbd>", false, false, None)],
            ),
            (
                vec![Inline::Underline(vec![Inline::Highlight(vec![
                    Inline::Text("styled".into()),
                ])])],
                vec![("styled", true, true, None)],
            ),
            (
                vec![
                    Inline::Subscript(vec![Inline::Text("2".into())]),
                    Inline::Superscript(vec![Inline::Text("3".into())]),
                ],
                vec![
                    ("2", false, false, Some("subs")),
                    ("3", false, false, Some("sups")),
                ],
            ),
        ] {
            let mut runs = Vec::new();
            collect_runs(&inlines, FlatRunStyle::default(), &mut runs);
            assert_eq!(runs.len(), expected.len(), "{inlines:?}");
            for (run, (text, underline, highlight, feature)) in runs.iter().zip(expected) {
                assert_eq!(
                    (run.text.as_str(), run.underline, run.highlight),
                    (text, underline, highlight)
                );
                assert_eq!(
                    (&run.link_url, &run.image_url, &run.math_latex),
                    (&None, &None, &None)
                );
                let styled = text_run_for_flat(run, run.text.len(), &tokens, &opts);
                assert_eq!(styled.underline.is_some(), underline, "{text}");
                assert_eq!(
                    styled.background_color,
                    highlight.then(|| style::highlight_bg_color(&tokens)),
                    "{text}"
                );
                if let Some(feature) = feature {
                    assert_eq!(
                        styled.font.features.tag_value_list(),
                        &[(feature.to_string(), 1)],
                        "{text}"
                    );
                }
            }
        }
    }

    #[test]
    fn format_markdown_table_preserves_alignments_escapes_pipes_and_pads_ragged_rows() {
        let headers = vec![
            vec![Block::Paragraph {
                inlines: vec![Inline::Text("Service".into())],
            }],
            vec![Block::Paragraph {
                inlines: vec![Inline::Text("Command".into())],
            }],
            vec![Block::Paragraph {
                inlines: vec![Inline::Text("Notes".into())],
            }],
        ];
        let alignments = vec![
            TableAlignment::Left,
            TableAlignment::Center,
            TableAlignment::Right,
        ];
        let rows = vec![
            vec![
                vec![Block::Paragraph {
                    inlines: vec![Inline::Text("a|b".into())],
                }],
                vec![Block::Paragraph {
                    inlines: vec![Inline::Code("ls -la".into())],
                }],
                vec![Block::Paragraph {
                    inlines: vec![
                        Inline::Text("line1".into()),
                        Inline::LineBreak,
                        Inline::Text("line2".into()),
                    ],
                }],
            ],
            // Ragged row with fewer cells than headers must still emit all columns.
            vec![vec![Block::Paragraph {
                inlines: vec![Inline::Text("only-first".into())],
            }]],
        ];
        let formatted = format_markdown_table(&headers, &alignments, &rows);
        assert_eq!(
            formatted,
            "| Service | Command | Notes |\n| :--- | :---: | ---: |\n| a\\|b | `ls -la` | line1<br>line2 |\n| only-first |  |  |"
        );
    }
}
