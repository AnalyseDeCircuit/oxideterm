// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    cell::Cell,
    ops::{ControlFlow, Range},
};

use oxideterm_editor_core::{BufferOffset, TextRange};
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, StreamingIterator, Tree};

use crate::{HighlightSpan, LanguageId, SyntaxScope};

pub(crate) fn highlight_spans_query(
    language_id: &LanguageId,
    tree: &Tree,
    highlight_query: &Query,
    source: &(impl crate::TextSource + ?Sized),
    requested: Range<usize>,
    work: Option<&crate::SyntaxWork>,
) -> Result<Vec<HighlightSpan>, crate::SyntaxError> {
    let requested = requested.start..requested.end.min(source.len());
    if requested.start >= requested.end {
        return Ok(Vec::new());
    }
    let mut cursor = QueryCursor::new();
    // Query from the root so predicates and captures keep their ancestor context.
    cursor.set_byte_range(requested.clone());
    let paused = Cell::new(false);
    let mut pause = |_: &tree_sitter::QueryCursorState| {
        let stop = work.is_some_and(crate::SyntaxWork::should_pause);
        paused.set(stop);
        if stop {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let mut captures = cursor.captures_with_options(
        highlight_query,
        tree.root_node(),
        crate::source::QuerySource(source),
        tree_sitter::QueryCursorOptions::new().progress_callback(&mut pause),
    );
    let names = highlight_query.capture_names();
    let mut spans = Vec::new();

    loop {
        crate::work::checkpoint(work)?;
        captures.advance();
        if captures.get().is_none() {
            if paused.replace(false) {
                continue;
            }
            break;
        }
        let Some((query_match, capture_index)) = captures.get() else {
            continue;
        };
        let Some(capture) = query_match.captures().get(*capture_index).copied() else {
            continue;
        };
        let Some(capture_name) = names.get(capture.index as usize).copied() else {
            continue;
        };
        let Some(scope) = scope_for_capture(capture_name, capture.node.kind()) else {
            continue;
        };
        let range = if language_id == &LanguageId::Markdown {
            markdown_delimited_content_range(capture_name, capture.node)
                .unwrap_or_else(|| capture.node.byte_range())
        } else {
            capture.node.byte_range()
        };
        if range.start < range.end
            && range.end <= source.len()
            && range.start < requested.end
            && requested.start < range.end
        {
            spans.push(HighlightSpan {
                range: TextRange::new(BufferOffset(range.start), BufferOffset(range.end)),
                scope,
            });
        }
    }
    Ok(spans)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn highlight_spans(
    language_id: &LanguageId,
    tree: &Tree,
    highlight_query: &Query,
    markdown_inline_query: Option<&Query>,
    embedded_grammars: Option<&crate::markdown_embed::EmbeddedGrammars>,
    markdown_cache: &std::sync::Mutex<crate::markdown_embed::MarkdownEmbeddedCache>,
    source: &(impl crate::TextSource + ?Sized),
    requested: Range<usize>,
    work: Option<&crate::SyntaxWork>,
) -> Result<Vec<HighlightSpan>, crate::SyntaxError> {
    let requested = requested.start..requested.end.min(source.len());
    if requested.start >= requested.end {
        return Ok(Vec::new());
    }
    let mut spans = highlight_spans_query(
        language_id,
        tree,
        highlight_query,
        source,
        requested.clone(),
        work,
    )?;

    if language_id == &LanguageId::Markdown
        && let Some(inline_query) = markdown_inline_query
    {
        let mut parser = Parser::new();
        let language: Language = tree_sitter_md::INLINE_LANGUAGE.into();
        parser.set_language(&language)?;
        let mut cursor = QueryCursor::new();
        let mut regions = Vec::new();
        crate::markdown_embed::collect_markdown_block_embeds(
            tree.root_node(),
            source,
            &requested,
            &mut spans,
            &mut regions,
            work,
        )?;
        collect_markdown_inline_highlights(
            &mut parser,
            &mut cursor,
            tree.root_node(),
            source,
            inline_query,
            &requested,
            &mut spans,
            &mut regions,
            work,
        )?;
        if !regions.is_empty() {
            let mut cache = markdown_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            spans = crate::markdown_embed::apply_markdown_embedded_highlights(
                source,
                &requested,
                regions,
                embedded_grammars,
                &mut cache,
                spans,
                work,
            )?;
        }
    }

    crate::work::checkpoint(work)?;
    Ok(normalize_highlight_spans(spans))
}

fn scope_for_capture(capture: &str, node_kind: &str) -> Option<SyntaxScope> {
    if matches!(node_kind, "integer_literal" | "float_literal") {
        return Some(SyntaxScope::Number);
    }
    if capture == "punctuation.delimiter"
        && matches!(
            node_kind,
            "code_span_delimiter" | "fenced_code_block_delimiter"
        )
    {
        // Markdown code markers belong to the literal token visually. Keeping
        // them in the muted punctuation palette makes valid code look open.
        return Some(SyntaxScope::String);
    }
    match capture {
        "tag.attribute" => return Some(SyntaxScope::Attribute),
        "tag.delimiter" => return Some(SyntaxScope::Punctuation),
        // Tauri loads `@codemirror/lang-markdown`, whose Lezer tags include
        // heading/link/literal punctuation. The native editor maps those
        // Markdown-specific captures onto the existing syntax palette so `.md`
        // files are highlighted without adding a parallel color system.
        "text.title" => return Some(SyntaxScope::Keyword),
        "text.uri" => return Some(SyntaxScope::Function),
        "text.literal" => return Some(SyntaxScope::String),
        "text.reference" => return Some(SyntaxScope::Type),
        "text.emphasis" | "text.strong" => return Some(SyntaxScope::Variable),
        _ => {}
    }

    let root = capture.split('.').next().unwrap_or(capture);
    match root {
        "attribute" => Some(SyntaxScope::Attribute),
        "comment" => Some(SyntaxScope::Comment),
        "constant" => Some(SyntaxScope::Constant),
        "boolean" => Some(SyntaxScope::Constant),
        "function" => Some(SyntaxScope::Function),
        "keyword" => Some(SyntaxScope::Keyword),
        "module" | "namespace" => Some(SyntaxScope::Namespace),
        "number" => Some(SyntaxScope::Number),
        "operator" => Some(SyntaxScope::Operator),
        "property" | "field" => Some(SyntaxScope::Property),
        "punctuation" => Some(SyntaxScope::Punctuation),
        "string" | "character" => Some(SyntaxScope::String),
        "type" | "constructor" | "tag" => Some(SyntaxScope::Type),
        "variable" | "parameter" => Some(SyntaxScope::Variable),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_markdown_inline_highlights(
    parser: &mut Parser,
    query_cursor: &mut QueryCursor,
    node: Node<'_>,
    source: &(impl crate::TextSource + ?Sized),
    inline_query: &Query,
    requested: &Range<usize>,
    spans: &mut Vec<HighlightSpan>,
    regions: &mut Vec<crate::markdown_embed::MarkdownEmbeddedRegion>,
    work: Option<&crate::SyntaxWork>,
) -> Result<(), crate::SyntaxError> {
    crate::work::checkpoint(work)?;
    if node.start_byte() >= requested.end || node.end_byte() <= requested.start {
        return Ok(());
    }
    if node.kind() == "inline" {
        collect_markdown_inline_node_highlights(
            parser,
            query_cursor,
            node,
            source,
            inline_query,
            requested,
            spans,
            regions,
            work,
        )?;
        return Ok(());
    }

    let mut cursor = node.walk();
    if cursor.goto_first_child_for_byte(requested.start).is_some() {
        loop {
            let child = cursor.node();
            if child.start_byte() >= requested.end {
                break;
            }
            collect_markdown_inline_highlights(
                parser,
                query_cursor,
                child,
                source,
                inline_query,
                requested,
                spans,
                regions,
                work,
            )?;
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn collect_markdown_inline_node_highlights(
    parser: &mut Parser,
    query_cursor: &mut QueryCursor,
    node: Node<'_>,
    source: &(impl crate::TextSource + ?Sized),
    inline_query: &Query,
    requested: &Range<usize>,
    spans: &mut Vec<HighlightSpan>,
    regions: &mut Vec<crate::markdown_embed::MarkdownEmbeddedRegion>,
    work: Option<&crate::SyntaxWork>,
) -> Result<(), crate::SyntaxError> {
    crate::work::checkpoint(work)?;
    let range = node.byte_range();
    if range.start >= range.end || range.end > source.len() {
        return Ok(());
    }
    let inline_source = crate::source::SourceSlice::new(source, range.clone());
    let tree = crate::work::parse(parser, &inline_source, None, work)?;

    crate::markdown_embed::collect_markdown_inline_embeds(
        tree.root_node(),
        range.start,
        source.len(),
        requested,
        spans,
        regions,
        work,
    )?;

    query_cursor.set_byte_range(
        requested.start.saturating_sub(range.start)..requested.end.min(range.end) - range.start,
    );
    let paused = Cell::new(false);
    let mut pause = |_: &tree_sitter::QueryCursorState| {
        let stop = work.is_some_and(crate::SyntaxWork::should_pause);
        paused.set(stop);
        if stop {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let mut captures = query_cursor.captures_with_options(
        inline_query,
        tree.root_node(),
        crate::source::QuerySource(&inline_source),
        tree_sitter::QueryCursorOptions::new().progress_callback(&mut pause),
    );
    let names = inline_query.capture_names();

    loop {
        crate::work::checkpoint(work)?;
        captures.advance();
        if captures.get().is_none() {
            if paused.replace(false) {
                continue;
            }
            break;
        }
        let Some((query_match, capture_index)) = captures.get() else {
            continue;
        };
        let Some(capture) = query_match.captures().get(*capture_index).copied() else {
            continue;
        };
        let Some(capture_name) = names.get(capture.index as usize).copied() else {
            continue;
        };
        let Some(scope) = scope_for_capture(capture_name, capture.node.kind()) else {
            continue;
        };
        let capture_range = markdown_delimited_content_range(capture_name, capture.node)
            .unwrap_or_else(|| capture.node.byte_range());
        let start = range.start + capture_range.start;
        let end = range.start + capture_range.end;
        if start < end && end <= source.len() && start < requested.end && requested.start < end {
            spans.push(HighlightSpan {
                range: TextRange::new(BufferOffset(start), BufferOffset(end)),
                scope,
            });
        }
    }
    Ok(())
}

fn markdown_delimited_content_range(
    capture_name: &str,
    node: Node<'_>,
) -> Option<std::ops::Range<usize>> {
    // Markdown captures the complete construct and each delimiter token. Trim
    // the parent capture so the renderer never resolves their styles by order.
    let delimiter_kind = match (capture_name, node.kind()) {
        ("text.literal", "code_span") => "code_span_delimiter",
        ("text.literal", "fenced_code_block") => "fenced_code_block_delimiter",
        ("text.emphasis", "emphasis") | ("text.strong", "strong_emphasis") => "emphasis_delimiter",
        _ => return None,
    };
    let mut content_start = node.start_byte();
    let mut closing_delimiter_start = None;
    let mut cursor = node.walk();

    for child in node.children(&mut cursor) {
        if child.kind() != delimiter_kind {
            continue;
        }
        if closing_delimiter_start.is_none() && child.start_byte() == content_start {
            content_start = child.end_byte();
        } else {
            closing_delimiter_start.get_or_insert(child.start_byte());
        }
    }

    let content_end = closing_delimiter_start?;
    (content_start <= content_end).then_some(content_start..content_end)
}

pub(crate) fn normalize_highlight_spans(mut spans: Vec<HighlightSpan>) -> Vec<HighlightSpan> {
    spans.sort_by(|left, right| {
        left.range
            .start
            .cmp(&right.range.start)
            .then_with(|| left.range.end.cmp(&right.range.end))
    });
    spans.dedup_by(|left, right| left.range == right.range && left.scope == right.scope);
    spans
}
