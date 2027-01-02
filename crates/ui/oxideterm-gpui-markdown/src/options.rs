// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Configuration knobs for the markdown renderer.

use std::path::{Path, PathBuf};

use oxideterm_theme::{ThemeTokens, UiMetrics};

pub const MARKDOWN_IMAGE_CACHE_ID: &str = "oxideterm-markdown-images";
/// Maximum readable column width for standalone document previews while keeping
/// the surrounding scroll viewport and scrollbar full-width.
pub const MARKDOWN_PREVIEW_MAX_WIDTH: f32 = 1120.0;

/// Options that control markdown rendering behaviour.
#[derive(Clone, Debug)]
pub struct MarkdownOptions {
    pub code_windows: Option<crate::highlight::CodeWindows>,
    pub scroll_sync: Option<crate::scroll_sync::MarkdownScrollSync>,
    pub(crate) code_source: Option<crate::model::SourceSpan>,
    pub(crate) list_depth: usize,
    pub(crate) row_window: Option<crate::render::RowWindow>,
    pub(crate) disclosures: crate::disclosure::DisclosureState,
    pub html_details_label: String,
    pub navigation: Option<crate::navigation::MarkdownNavigation>,
    /// Base font size in pixels for body text.
    /// Heading sizes are derived as multiples of this value.
    pub base_font_size: f32,

    /// Font family used for body text.
    pub body_font_family: String,

    /// Font family used for code spans and code blocks.
    pub code_font_family: String,

    /// Per-level heading font scale, indexed as `level - 1`.
    pub heading_font_scales: [f32; 6],

    /// Inline and fenced code font-size scale relative to body text.
    pub code_font_scale: f32,

    /// Small language label font-size scale relative to code text.
    pub code_label_font_scale: f32,

    /// Footnote font-size scale relative to body text.
    pub footnote_font_scale: f32,

    /// Vertical gap between block-level elements, in pixels.
    pub block_gap: f32,

    /// Horizontal indentation per list nesting level, in pixels.
    pub list_indent: f32,

    /// Internal padding of fenced code blocks, in pixels.
    pub code_block_padding: f32,

    /// Whether markdown surfaces are rendered above a window background image.
    pub background_surface_active: bool,

    /// Enable GFM table rendering.
    pub enable_tables: bool,

    /// Render tables with lightweight horizontal hairlines and tighter cell
    /// padding for narrow sidebars instead of boxed cards.
    pub compact_tables: bool,

    /// Enable task list checkbox rendering.
    pub enable_task_lists: bool,

    /// Enable smart punctuation (curly quotes, em-dashes, etc.).
    pub enable_smart_punctuation: bool,

    /// Enable footnote references and a footnote section.
    pub enable_footnotes: bool,

    /// Render images through GPUI's async image cache.
    pub enable_async_images: bool,

    /// Stable element-state ID for the markdown image cache.
    pub image_cache_id: &'static str,

    /// Maximum rendered image width in pixels.
    pub max_image_width: f32,

    /// Optional maximum width for centered document content inside a full-width
    /// scrollable viewport.
    pub content_max_width: Option<f32>,

    /// Horizontal padding applied inside the scrollable virtual viewport so
    /// the overlay scrollbar stays flush with the pane edge without overlapping
    /// document content.
    pub viewport_padding_x: f32,

    /// Vertical padding applied inside the scrollable virtual viewport.
    pub viewport_padding_y: f32,

    /// Base directory used to resolve relative image paths.
    pub image_base_dir: Option<PathBuf>,

    /// URL schemes that the renderer may open from markdown links.
    pub allowed_link_schemes: Vec<&'static str>,

    /// URL schemes that the renderer may load from markdown images.
    pub allowed_image_schemes: Vec<&'static str>,

    /// Width of the left border on blockquotes, in pixels.
    pub blockquote_border_width: f32,

    /// Inline math font-size scale relative to body text.
    pub math_inline_scale: f32,

    /// Display math font-size scale relative to body text.
    pub math_display_scale: f32,

    /// Internal padding around inline math SVG output, in pixels.
    pub math_inline_padding: f32,

    /// Internal padding around display math SVG output, in pixels.
    pub math_display_padding: f32,

    /// Stroke width for vector math paths, in pixels.
    pub math_stroke_width: f32,

    /// Localized prefix shown before Mermaid parse/layout/render errors.
    pub mermaid_error_prefix: String,

    /// Localized action label for opening Mermaid diagrams in a larger view.
    pub mermaid_expand_label: String,
    pub mermaid_loading_label: String,
    pub code_action_label: String,
    pub code_copy_label: String,
    pub code_copied_label: String,
    pub callout_labels: [String; 5],
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        Self::from_metrics(UiMetrics::tauri_default())
    }
}

impl MarkdownOptions {
    /// Build markdown renderer options from the active theme metrics.
    pub fn from_theme(tokens: &ThemeTokens) -> Self {
        Self::from_metrics(tokens.metrics)
    }

    /// Build markdown renderer options from UI metrics.
    pub fn from_metrics(metrics: UiMetrics) -> Self {
        Self {
            code_windows: None,
            scroll_sync: None,
            code_source: None,
            list_depth: 0,
            row_window: None,
            disclosures: Default::default(),
            html_details_label: "Details".into(),
            navigation: None,
            base_font_size: metrics.markdown_body_font_size,
            body_font_family: metrics.markdown_body_font_family.into(),
            code_font_family: metrics.markdown_code_font_family.into(),
            heading_font_scales: [
                metrics.markdown_heading_h1_scale,
                metrics.markdown_heading_h2_scale,
                metrics.markdown_heading_h3_scale,
                metrics.markdown_heading_h4_scale,
                metrics.markdown_heading_h5_scale,
                metrics.markdown_heading_h6_scale,
            ],
            code_font_scale: metrics.markdown_code_font_scale,
            code_label_font_scale: metrics.markdown_code_label_font_scale,
            footnote_font_scale: metrics.markdown_footnote_font_scale,
            block_gap: metrics.markdown_block_gap,
            list_indent: metrics.markdown_list_indent,
            code_block_padding: metrics.markdown_code_block_padding,
            background_surface_active: false,
            enable_tables: true,
            compact_tables: false,
            enable_task_lists: true,
            enable_smart_punctuation: true,
            enable_footnotes: true,
            enable_async_images: true,
            image_cache_id: MARKDOWN_IMAGE_CACHE_ID,
            max_image_width: metrics.markdown_max_image_width,
            content_max_width: None,
            viewport_padding_x: 0.0,
            viewport_padding_y: 0.0,
            image_base_dir: None,
            allowed_link_schemes: vec!["http", "https", "mailto", "file"],
            allowed_image_schemes: vec!["http", "https", "file", "data"],
            blockquote_border_width: metrics.markdown_blockquote_border_width,
            math_inline_scale: 1.0,
            math_display_scale: 1.2,
            math_inline_padding: 1.0,
            math_display_padding: 6.0,
            math_stroke_width: 1.5,
            mermaid_error_prefix: "Unsupported Mermaid diagram".to_string(),
            code_action_label: "RUN".into(),
            code_copy_label: "COPY".into(),
            code_copied_label: "COPIED".into(),
            callout_labels: [
                "NOTE".into(),
                "TIP".into(),
                "IMPORTANT".into(),
                "WARNING".into(),
                "CAUTION".into(),
            ],
            mermaid_expand_label: "EXPAND".to_string(),
            mermaid_loading_label: "Rendering diagram…".to_string(),
        }
    }

    /// Resolve relative markdown resources against the directory containing
    /// the rendered source file.
    pub fn with_source_path(mut self, source_path: impl AsRef<Path>) -> Self {
        self.image_base_dir = source_path.as_ref().parent().map(Path::to_path_buf);
        self
    }

    /// Resolve relative markdown resources against an explicit directory.
    pub fn with_image_base_dir(mut self, base_dir: impl Into<PathBuf>) -> Self {
        self.image_base_dir = Some(base_dir.into());
        self
    }
}
