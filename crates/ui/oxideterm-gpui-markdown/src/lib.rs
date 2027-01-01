// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! # oxideterm-gpui-markdown
//!
//! A basic GPUI markdown rendering component for OxideTerm.
//!
//! ## Usage
//!
//! ```ignore
//! use oxideterm_gpui_markdown::{markdown, MarkdownOptions};
//! use oxideterm_theme::default_tokens;
//!
//! let tokens = default_tokens();
//! let element = markdown(&tokens, "# Hello **world**");
//! ```
//!
//! ## Supported Features
//!
//! - Headings (h1 – h6)
//! - Paragraphs
//! - Bold / italic / inline code / strikethrough
//! - Fenced code blocks with syntax highlighting (syntect)
//! - Native Mermaid diagrams through mermaid-rs-renderer, with background rendering and theme mapping
//! - Blockquotes
//! - GFM tables
//! - GFM callouts (`[!NOTE]`, `[!WARNING]`, etc.)
//! - Ordered and unordered lists with task list checkboxes
//! - Footnotes
//! - Hidden YAML/TOML-style frontmatter metadata
//! - Generated heading IDs and safe fragment-link handling
//! - Clickable links and local/remote images via GPUI async image cache
//! - Link/image scheme allowlists for untrusted markdown surfaces
//! - Safe native inline HTML (`a`, `img`, `span`, `br`, emphasis, code, keyboard,
//!   underline, highlight, subscript, and superscript)
//! - Safe native block HTML (headings, containers, lists, quotes, preformatted
//!   code, tables, details content, and alignment); scripts are never executed
//!   and only image dimensions and text alignment are accepted from inline styles
//! - Bare `http://` / `https://` URL autolinks
//! - Horizontal rules
//! - Smart punctuation

mod disclosure;
pub mod highlight;
mod html;
pub mod layout;
pub mod math;
pub mod mermaid;
pub mod model;
pub mod navigation;
pub mod options;
pub mod parser;
pub mod render;
pub mod scroll_sync;
pub mod style;

pub use layout::{MarkdownBlockLayout, MarkdownLayoutItem};
pub use model::MarkdownDocument;
pub use options::{MARKDOWN_PREVIEW_MAX_WIDTH, MarkdownOptions};
pub use render::{
    MarkdownCodeBlockActions, MarkdownCodeBlockFooterRenderer, MarkdownCodeRunWithKeyHandler,
    MarkdownMermaidZoomHandler,
};

use gpui::{AnyElement, ElementId, ScrollHandle};
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Debug)]
pub struct MarkdownVirtualListScrollHandle {
    scroll: ScrollHandle,
    measurements: layout::MarkdownMeasurements,
    navigation: navigation::MarkdownNavigation,
    pub scroll_sync: scroll_sync::MarkdownScrollSync,
}

impl Default for MarkdownVirtualListScrollHandle {
    fn default() -> Self {
        let scroll = ScrollHandle::new();
        Self {
            navigation: navigation::MarkdownNavigation::new(scroll.clone()),
            scroll,
            measurements: Default::default(),
            scroll_sync: Default::default(),
        }
    }
}

impl MarkdownVirtualListScrollHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Release document copies while retaining offsets, measured heights and disclosures.
    /// Before resuming with changed source, call `invalidate_document_cache`.
    pub fn release_document_cache(&mut self) {
        self.measurements.release_document();
        self.navigation.release_targets();
    }

    /// Invalidate retained geometry when the source changed while suspended.
    pub fn invalidate_document_cache(&mut self) {
        self.measurements = Default::default();
        self.navigation = navigation::MarkdownNavigation::new(self.scroll.clone());
    }
}

impl std::ops::Deref for MarkdownVirtualListScrollHandle {
    type Target = ScrollHandle;

    fn deref(&self) -> &Self::Target {
        &self.scroll
    }
}

/// Parse and render markdown source into a GPUI element tree.
///
/// This is the primary entry point.  It parses the source into an
/// OxideTerm-owned model and immediately renders it using the given
/// theme tokens and default options.
pub fn markdown(tokens: &ThemeTokens, source: &str) -> AnyElement {
    markdown_with_options(tokens, source, &MarkdownOptions::from_theme(tokens))
}

/// Parse and render markdown source with custom options.
pub fn markdown_with_options(
    tokens: &ThemeTokens,
    source: &str,
    opts: &MarkdownOptions,
) -> AnyElement {
    let document = parser::parse_with_smart_punctuation(source, opts.enable_smart_punctuation);
    render::render_document(&document, tokens, opts)
}

/// Parse and render markdown with block-level virtual scrolling.
pub fn markdown_virtual_with_options(
    id: impl Into<ElementId>,
    tokens: &ThemeTokens,
    source: &str,
    opts: &MarkdownOptions,
    scroll_handle: &MarkdownVirtualListScrollHandle,
) -> AnyElement {
    let document = parser::parse_with_smart_punctuation(source, opts.enable_smart_punctuation);
    render::render_document_virtual(id, &document, tokens, opts, scroll_handle)
}

/// Parse and render virtualized markdown with caller-provided code-block actions.
pub fn markdown_virtual_with_code_actions(
    id: impl Into<ElementId>,
    tokens: &ThemeTokens,
    source: &str,
    opts: &MarkdownOptions,
    scroll_handle: &MarkdownVirtualListScrollHandle,
    code_actions: &render::MarkdownCodeBlockActions,
) -> AnyElement {
    let document = parser::parse_with_smart_punctuation(source, opts.enable_smart_punctuation);
    render::render_document_virtual_with_code_actions(
        id,
        &document,
        tokens,
        opts,
        scroll_handle,
        Some(code_actions),
    )
}

// Preview payloads are immutable. A weak owner identifies replacement without copying source text.
pub struct MarkdownPreviewCache<T> {
    owner: Option<std::sync::Weak<T>>,
    smart_punctuation: bool,
    document: Option<MarkdownDocument>,
    pending: Option<(
        gpui::Task<()>,
        std::rc::Rc<std::cell::OnceCell<MarkdownDocument>>,
    )>,
}

impl<T> Default for MarkdownPreviewCache<T> {
    fn default() -> Self {
        Self {
            owner: None,
            smart_punctuation: false,
            document: None,
            pending: None,
        }
    }
}

impl<T> MarkdownPreviewCache<T> {
    /// Parse large native documents away from layout. Dropping this cache
    /// cancels delivery; a stale result has no reference to its replacement.
    pub fn preview<V: 'static>(
        &mut self,
        owner: &std::sync::Arc<T>,
        source: fn(&T) -> &str,
        smart: bool,
        scroll: &mut MarkdownVirtualListScrollHandle,
        cx: &mut gpui::Context<V>,
    ) -> Option<MarkdownDocument>
    where
        T: Send + Sync + 'static,
    {
        if cfg!(target_family = "wasm") || source(owner).len() < 64 * 1024 {
            return Some(self.document(owner, source(owner), smart, scroll));
        }
        let key = std::sync::Arc::downgrade(owner);
        if self.smart_punctuation != smart || self.owner.as_ref().is_none_or(|o| !o.ptr_eq(&key)) {
            self.release(scroll);
            self.owner = Some(key);
            self.smart_punctuation = smart;
        }
        if let Some((_, cell)) = &self.pending {
            return cell.get().cloned();
        }
        let cell = std::rc::Rc::new(std::cell::OnceCell::new());
        let dest = cell.clone();
        let payload = owner.clone();
        let parse = cx
            .background_executor()
            .spawn(async move { parser::parse_with_smart_punctuation(source(&payload), smart) });
        let task = cx.spawn(async move |view, cx| {
            let _ = dest.set(parse.await);
            let _ = view.update(cx, |_, cx| cx.notify());
        });
        self.pending = Some((task, cell));
        None
    }

    pub fn document(
        &mut self,
        owner: &std::sync::Arc<T>,
        source: &str,
        smart_punctuation: bool,
        scroll: &mut MarkdownVirtualListScrollHandle,
    ) -> MarkdownDocument {
        let owner = std::sync::Arc::downgrade(owner);
        if !self
            .owner
            .as_ref()
            .is_some_and(|previous| previous.ptr_eq(&owner))
            || self.smart_punctuation != smart_punctuation
        {
            self.owner = Some(owner);
            self.smart_punctuation = smart_punctuation;
            self.document = None;
            self.pending = None;
            scroll.invalidate_document_cache();
        }
        self.document
            .get_or_insert_with(|| parser::parse_with_smart_punctuation(source, smart_punctuation))
            .clone()
    }

    pub fn release(&mut self, scroll: &mut MarkdownVirtualListScrollHandle) {
        self.document = None;
        self.pending = None;
        scroll.release_document_cache();
    }
}
