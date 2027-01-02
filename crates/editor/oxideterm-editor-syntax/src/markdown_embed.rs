// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, VecDeque},
    ops::Range,
    sync::Arc,
};

use oxideterm_editor_core::{BufferOffset, TextRange};
use tree_sitter::{Node, Parser};

use crate::{
    HighlightSpan, LanguageId, PluginGrammar, SyntaxError, SyntaxScope, SyntaxWork,
    highlight::highlight_spans_query,
    session::LanguageQueries,
    source::{SourceChunks, SourceSlice},
};

pub type EmbeddedGrammars = HashMap<LanguageId, Arc<PluginGrammar>>;

const MAX_MATH_BLOCK_BYTES: usize = 32 * 1024;
const MAX_EMBEDDED_BLOCK_BYTES: usize = 64 * 1024;
const MAX_CACHED_PARSERS: usize = 8;
const MATH_CHECKPOINT_STRIDE: usize = 512;

struct CachedEmbeddedParser {
    parser: Parser,
    queries: Arc<LanguageQueries>,
}

#[derive(Default)]
pub(crate) struct MarkdownEmbeddedCache {
    parsers: HashMap<LanguageId, CachedEmbeddedParser>,
    order: VecDeque<LanguageId>,
}

impl MarkdownEmbeddedCache {
    pub(crate) fn clear(&mut self) {
        self.parsers.clear();
        self.order.clear();
    }

    fn take_or_create(
        &mut self,
        language: &LanguageId,
        embedded_grammars: Option<&EmbeddedGrammars>,
    ) -> Result<Option<CachedEmbeddedParser>, SyntaxError> {
        if let Some(cached) = self.parsers.remove(language) {
            self.order.retain(|id| id != language);
            return Ok(Some(cached));
        }

        // Strict plugin boundary: languages extracted into plugins are ONLY
        // highlighted when their verified plugin grammar is installed and healthy.
        if language.plugin_key().is_some() {
            let Some(grammar) = embedded_grammars
                .and_then(|map| map.get(language))
                .filter(|grammar| !grammar.failed())
            else {
                return Ok(None);
            };
            let (parser, _ts_lang, queries) = match grammar.parser() {
                Ok(parts) => parts,
                Err(_) => return Ok(None),
            };
            return Ok(Some(CachedEmbeddedParser { parser, queries }));
        }

        let ts_lang = match language.tree_sitter_language() {
            Ok(ts_lang) => ts_lang,
            Err(_) => return Ok(None),
        };
        let mut parser = Parser::new();
        if parser.set_language(&ts_lang).is_err() {
            return Ok(None);
        }
        let queries = match LanguageQueries::shared(language, &ts_lang) {
            Ok(queries) => queries,
            Err(_) => return Ok(None),
        };
        Ok(Some(CachedEmbeddedParser { parser, queries }))
    }

    fn put(&mut self, language: LanguageId, entry: CachedEmbeddedParser) {
        self.order.retain(|id| id != &language);
        self.order.push_back(language.clone());
        self.parsers.insert(language, entry);
        while self.parsers.len() > MAX_CACHED_PARSERS {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            self.parsers.remove(&evicted);
        }
    }
}

pub(crate) enum MarkdownEmbeddedRegion {
    Math {
        range: Range<usize>,
        carve_parent: bool,
    },
    Language {
        language: LanguageId,
        range: Range<usize>,
        carve_parent: bool,
    },
}

pub(crate) fn is_markdown_math_fence(info: &str) -> bool {
    let token = info
        .trim()
        .split(|ch: char| ch.is_ascii_whitespace() || ch == ',' || ch == '{')
        .next()
        .unwrap_or_default();
    token.eq_ignore_ascii_case("latex")
        || token.eq_ignore_ascii_case("tex")
        || token.eq_ignore_ascii_case("math")
        || token.eq_ignore_ascii_case("katex")
}

pub(crate) fn read_bounded_utf8(
    source: &(impl crate::TextSource + ?Sized),
    range: Range<usize>,
    max_bytes: usize,
) -> Option<String> {
    if range.start >= range.end || range.end > source.len() || range.len() > max_bytes {
        return None;
    }
    let mut bytes = Vec::with_capacity(range.len());
    for chunk in SourceChunks::new(source, range) {
        bytes.extend_from_slice(chunk);
    }
    String::from_utf8(bytes).ok()
}

pub(crate) fn collect_markdown_block_embeds(
    node: Node<'_>,
    source: &(impl crate::TextSource + ?Sized),
    requested: &Range<usize>,
    info_spans: &mut Vec<HighlightSpan>,
    regions: &mut Vec<MarkdownEmbeddedRegion>,
    work: Option<&SyntaxWork>,
) -> Result<(), SyntaxError> {
    crate::work::checkpoint(work)?;
    if node.start_byte() >= requested.end || node.end_byte() <= requested.start {
        return Ok(());
    }

    match node.kind() {
        "html_block" => {
            let range = node.byte_range();
            if range.start < range.end && range.end <= source.len() {
                regions.push(MarkdownEmbeddedRegion::Language {
                    language: LanguageId::Html,
                    range,
                    carve_parent: false,
                });
            }
            return Ok(());
        }
        "fenced_code_block" => {
            let mut info_text: Option<String> = None;
            let mut content_range: Option<Range<usize>> = None;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                match child.kind() {
                    "info_string" => {
                        let info_range = child.byte_range();
                        if info_range.start < info_range.end
                            && info_range.end <= source.len()
                            && info_range.start < requested.end
                            && requested.start < info_range.end
                        {
                            info_spans.push(HighlightSpan {
                                range: TextRange::new(
                                    BufferOffset(info_range.start),
                                    BufferOffset(info_range.end),
                                ),
                                scope: SyntaxScope::Type,
                            });
                        }
                        info_text = read_bounded_utf8(source, info_range, 128);
                    }
                    "code_fence_content" => {
                        let r = child.byte_range();
                        if r.start < r.end && r.end <= source.len() {
                            content_range = Some(r);
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(info), Some(range)) = (info_text, content_range) {
                if is_markdown_math_fence(&info) {
                    regions.push(MarkdownEmbeddedRegion::Math {
                        range,
                        carve_parent: true,
                    });
                } else if let Some(language) = LanguageId::from_fence_token(&info)
                    && language != LanguageId::Markdown
                {
                    regions.push(MarkdownEmbeddedRegion::Language {
                        language,
                        range,
                        carve_parent: true,
                    });
                }
            }
            return Ok(());
        }
        _ => {}
    }

    let mut cursor = node.walk();
    if cursor.goto_first_child_for_byte(requested.start).is_some() {
        loop {
            let child = cursor.node();
            if child.start_byte() >= requested.end {
                break;
            }
            collect_markdown_block_embeds(child, source, requested, info_spans, regions, work)?;
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }
    Ok(())
}

pub(crate) fn collect_markdown_inline_embeds(
    node: Node<'_>,
    base_offset: usize,
    source_len: usize,
    requested: &Range<usize>,
    delimiter_spans: &mut Vec<HighlightSpan>,
    regions: &mut Vec<MarkdownEmbeddedRegion>,
    work: Option<&SyntaxWork>,
) -> Result<(), SyntaxError> {
    crate::work::checkpoint(work)?;
    let abs_start = base_offset.saturating_add(node.start_byte());
    let abs_end = base_offset.saturating_add(node.end_byte());
    if abs_start >= requested.end || abs_end <= requested.start || abs_end > source_len {
        return Ok(());
    }

    match node.kind() {
        "latex_block" => {
            let mut content_start = abs_start;
            let mut content_end = abs_end;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.kind() == "latex_span_delimiter" {
                    let ds = base_offset.saturating_add(child.start_byte());
                    let de = base_offset.saturating_add(child.end_byte());
                    if ds < de && de <= source_len {
                        if ds < requested.end && requested.start < de {
                            delimiter_spans.push(HighlightSpan {
                                range: TextRange::new(BufferOffset(ds), BufferOffset(de)),
                                scope: SyntaxScope::Punctuation,
                            });
                        }
                        if ds == content_start {
                            content_start = de;
                        } else if de == content_end {
                            content_end = ds;
                        }
                    }
                }
            }
            if content_start < content_end {
                regions.push(MarkdownEmbeddedRegion::Math {
                    range: content_start..content_end,
                    carve_parent: false,
                });
            }
            return Ok(());
        }
        "html_tag" => {
            if abs_start < abs_end {
                regions.push(MarkdownEmbeddedRegion::Language {
                    language: LanguageId::Html,
                    range: abs_start..abs_end,
                    carve_parent: false,
                });
            }
            return Ok(());
        }
        _ => {}
    }

    let mut cursor = node.walk();
    let local_start = requested.start.saturating_sub(base_offset);
    if cursor.goto_first_child_for_byte(local_start).is_some() {
        loop {
            let child = cursor.node();
            if base_offset.saturating_add(child.start_byte()) >= requested.end {
                break;
            }
            collect_markdown_inline_embeds(
                child,
                base_offset,
                source_len,
                requested,
                delimiter_spans,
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

/// Panic-free, UTF-8-safe byte-level LaTeX math tokenizer for Markdown `$...$` / `$$...$$`
/// and fenced `math`/`latex` blocks.
fn highlight_latex_region(
    source: &(impl crate::TextSource + ?Sized),
    range: Range<usize>,
    requested: &Range<usize>,
    out: &mut Vec<HighlightSpan>,
    work: Option<&SyntaxWork>,
) -> Result<bool, SyntaxError> {
    if range.start >= range.end || range.end > source.len() || range.len() > MAX_MATH_BLOCK_BYTES {
        return Ok(false);
    }
    let mut bytes = Vec::with_capacity(range.len());
    for chunk in SourceChunks::new(source, range.clone()) {
        bytes.extend_from_slice(chunk);
    }

    let base = range.start;
    let len = bytes.len();
    let mut i = 0usize;
    let mut next_checkpoint = MATH_CHECKPOINT_STRIDE;
    let initial_len = out.len();

    let push_span = |out: &mut Vec<HighlightSpan>, local_start: usize, local_end: usize, scope| {
        let abs_start = base + local_start;
        let abs_end = base + local_end;
        if abs_start < abs_end
            && abs_end <= source.len()
            && abs_start < requested.end
            && requested.start < abs_end
        {
            out.push(HighlightSpan {
                range: TextRange::new(BufferOffset(abs_start), BufferOffset(abs_end)),
                scope,
            });
        }
    };

    while i < len {
        if i >= next_checkpoint {
            crate::work::checkpoint(work)?;
            next_checkpoint = i + MATH_CHECKPOINT_STRIDE;
        }
        let b = bytes[i];
        // Never split a multi-byte UTF-8 sequence.
        if b >= 0x80 {
            i += 1;
            while i < len && (bytes[i] & 0b1100_0000) == 0b1000_0000 {
                i += 1;
            }
            continue;
        }

        if b == b'%' {
            let start = i;
            i += 1;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            push_span(out, start, i, SyntaxScope::Comment);
            continue;
        }

        if b == b'\\' {
            let start = i;
            i += 1;
            if i < len {
                let next = bytes[i];
                if next.is_ascii_alphabetic() {
                    i += 1;
                    while i < len && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    // Optional star variant such as `\begin*` or `\operatorname*`.
                    if i < len && bytes[i] == b'*' {
                        i += 1;
                    }
                } else if next < 0x80 && !next.is_ascii_control() {
                    // Single escaped symbol (`\\`, `\{`, `\}`, `\%`, `\,`, `\ `).
                    i += 1;
                }
            }
            push_span(out, start, i, SyntaxScope::Keyword);
            continue;
        }

        if b.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < len && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 2;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            push_span(out, start, i, SyntaxScope::Number);
            continue;
        }

        if matches!(
            b,
            b'^' | b'_' | b'=' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'&' | b'!' | b'|'
        ) {
            push_span(out, i, i + 1, SyntaxScope::Operator);
            i += 1;
            continue;
        }

        if matches!(b, b'{' | b'}' | b'(' | b')' | b'[' | b']') {
            push_span(out, i, i + 1, SyntaxScope::Punctuation);
            i += 1;
            continue;
        }

        i += 1;
    }

    Ok(out.len() > initial_len)
}

pub(crate) fn apply_markdown_embedded_highlights(
    source: &(impl crate::TextSource + ?Sized),
    requested: &Range<usize>,
    regions: Vec<MarkdownEmbeddedRegion>,
    embedded_grammars: Option<&EmbeddedGrammars>,
    cache: &mut MarkdownEmbeddedCache,
    parent_spans: Vec<HighlightSpan>,
    work: Option<&SyntaxWork>,
) -> Result<Vec<HighlightSpan>, SyntaxError> {
    if regions.is_empty() {
        return Ok(parent_spans);
    }

    let mut embedded_spans = Vec::new();
    let mut carved_ranges: Vec<Range<usize>> = Vec::new();

    // Enforce deterministic per-block limits so full-document cache builds and
    // per-block incremental refreshes always produce identical spans.
    for region in regions {
        crate::work::checkpoint(work)?;
        match region {
            MarkdownEmbeddedRegion::Math {
                range,
                carve_parent,
            } => {
                if range.len() > MAX_MATH_BLOCK_BYTES {
                    continue;
                }
                let produced = highlight_latex_region(
                    source,
                    range.clone(),
                    requested,
                    &mut embedded_spans,
                    work,
                )?;
                if carve_parent && produced {
                    carved_ranges.push(range);
                }
            }
            MarkdownEmbeddedRegion::Language {
                language,
                range,
                carve_parent,
            } => {
                if range.start >= range.end
                    || range.end > source.len()
                    || range.len() > MAX_EMBEDDED_BLOCK_BYTES
                {
                    continue;
                }
                let Some(mut cached) = cache.take_or_create(&language, embedded_grammars)? else {
                    continue;
                };

                let slice = SourceSlice::new(source, range.clone());
                let parsed = crate::work::parse(&mut cached.parser, &slice, None, work);
                let tree = match parsed {
                    Ok(tree) => tree,
                    Err(SyntaxError::ParseCancelled) => {
                        cache.put(language, cached);
                        return Err(SyntaxError::ParseCancelled);
                    }
                    Err(_) => {
                        // Drop the cached parser if its runtime failed, and degrade cleanly.
                        continue;
                    }
                };

                let local_requested = requested.start.saturating_sub(range.start)
                    ..requested.end.min(range.end).saturating_sub(range.start);
                let queried = highlight_spans_query(
                    &language,
                    &tree,
                    &cached.queries.highlight,
                    &slice,
                    local_requested,
                    work,
                );
                cache.put(language, cached);

                let local_spans = match queried {
                    Ok(spans) => spans,
                    Err(SyntaxError::ParseCancelled) => return Err(SyntaxError::ParseCancelled),
                    Err(_) => continue,
                };

                let mut added_any = false;
                for span in local_spans {
                    let abs_start = range.start.saturating_add(span.range.start.0);
                    let abs_end = range.start.saturating_add(span.range.end.0);
                    if abs_start < abs_end
                        && abs_end <= range.end
                        && abs_end <= source.len()
                        && abs_start < requested.end
                        && requested.start < abs_end
                    {
                        embedded_spans.push(HighlightSpan {
                            range: TextRange::new(BufferOffset(abs_start), BufferOffset(abs_end)),
                            scope: span.scope,
                        });
                        added_any = true;
                    }
                }
                if carve_parent && added_any {
                    carved_ranges.push(range);
                }
            }
        }
    }

    if embedded_spans.is_empty() {
        return Ok(parent_spans);
    }

    if carved_ranges.is_empty() {
        let mut combined = parent_spans;
        combined.extend(embedded_spans);
        return Ok(combined);
    }

    carved_ranges.sort_by_key(|r| (r.start, r.end));
    let mut combined = Vec::with_capacity(parent_spans.len() + embedded_spans.len());
    for span in parent_spans {
        let mut start = span.range.start.0;
        let end = span.range.end.0;
        for carved in &carved_ranges {
            if carved.end <= start {
                continue;
            }
            if carved.start >= end {
                break;
            }
            if start < carved.start {
                combined.push(HighlightSpan {
                    range: TextRange::new(BufferOffset(start), BufferOffset(carved.start.min(end))),
                    scope: span.scope,
                });
            }
            start = start.max(carved.end).min(end);
        }
        if start < end {
            combined.push(HighlightSpan {
                range: TextRange::new(BufferOffset(start), BufferOffset(end)),
                scope: span.scope,
            });
        }
    }
    combined.extend(embedded_spans);
    Ok(combined)
}
