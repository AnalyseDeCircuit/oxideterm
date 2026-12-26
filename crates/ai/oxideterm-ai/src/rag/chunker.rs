// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::rag_keyword::is_cjk;
use crate::rag_model::{DocChunk, DocFormat};
use uuid::Uuid;

// ═══════════════════════════════════════════════════════════════════════════
// Configuration
// ═══════════════════════════════════════════════════════════════════════════

/// Target chunk size range in estimated tokens.
const MAX_CHUNK_TOKENS: usize = 1500;
/// Overlap window in characters to avoid semantic breaks.
const OVERLAP_CHARS: usize = 200;

// ═══════════════════════════════════════════════════════════════════════════
// Public API
// ═══════════════════════════════════════════════════════════════════════════

/// Split a document into chunks suitable for indexing.
pub fn chunk_document(doc_id: &str, content: &str, format: &DocFormat) -> Vec<DocChunk> {
    match format {
        DocFormat::Markdown => chunk_markdown(doc_id, content),
        DocFormat::PlainText => chunk_plaintext(doc_id, content),
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Markdown Chunker
// ═══════════════════════════════════════════════════════════════════════════

/// Split Markdown by heading hierarchy, producing section-aware chunks.
fn chunk_markdown(doc_id: &str, content: &str) -> Vec<DocChunk> {
    let mut chunks = Vec::new();
    let mut heading_stack: Vec<(usize, String)> = Vec::new(); // (level, title)
    let mut current_text = String::new();
    let mut section_offset: usize = 0;

    for (line_offset, line) in line_offsets(content) {
        if let Some((level, title)) = parse_heading(line) {
            // Flush accumulated text before this heading
            if !current_text.trim().is_empty() {
                let section_path = build_section_path(&heading_stack);
                emit_chunks(
                    doc_id,
                    &current_text,
                    section_path.as_deref(),
                    section_offset,
                    &mut chunks,
                );
            }

            // Update heading stack
            while heading_stack.last().map_or(false, |(l, _)| *l >= level) {
                heading_stack.pop();
            }
            heading_stack.push((level, title));
            current_text.clear();
            section_offset = line_offset;
        } else {
            if current_text.is_empty() && line.trim().is_empty() {
                continue; // skip leading blank lines
            }
            current_text.push_str(line);
            current_text.push('\n');
        }
    }

    // Flush remaining text
    if !current_text.trim().is_empty() {
        let section_path = build_section_path(&heading_stack);
        emit_chunks(
            doc_id,
            &current_text,
            section_path.as_deref(),
            section_offset,
            &mut chunks,
        );
    }

    // Edge case: empty document or no headings
    if chunks.is_empty() && !content.trim().is_empty() {
        emit_chunks(doc_id, content, None, 0, &mut chunks);
    }

    chunks
}

// ═══════════════════════════════════════════════════════════════════════════
// Plain Text Chunker
// ═══════════════════════════════════════════════════════════════════════════

/// Split plain text by paragraph boundaries (double newlines).
fn chunk_plaintext(doc_id: &str, content: &str) -> Vec<DocChunk> {
    let mut chunks = Vec::new();
    emit_chunks(doc_id, content, None, 0, &mut chunks);
    chunks
}

// ═══════════════════════════════════════════════════════════════════════════
// Core Splitting Logic
// ═══════════════════════════════════════════════════════════════════════════

/// Emit one or more chunks from a text block, splitting if too large.
fn emit_chunks(
    doc_id: &str,
    text: &str,
    section_path: Option<&str>,
    base_offset: usize,
    out: &mut Vec<DocChunk>,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    let est = estimate_tokens(trimmed);
    if est <= MAX_CHUNK_TOKENS {
        out.push(make_chunk(doc_id, trimmed, section_path, base_offset));
        return;
    }

    // Split into paragraphs and group into chunks
    let paragraphs = split_paragraphs(trimmed);
    let mut buf = String::new();
    let mut buf_offset = base_offset;
    let mut units = 0;

    for para in &paragraphs {
        let para_units = token_units(para);
        let para_est = rounded_tokens(para_units);

        // If a single paragraph is too large, hard-split by sentence
        if para_est > MAX_CHUNK_TOKENS {
            if !buf.trim().is_empty() {
                out.push(make_chunk(doc_id, buf.trim(), section_path, buf_offset));
                buf.clear();
                units = 0;
            }
            split_large_paragraph(doc_id, para, section_path, base_offset, out);
            buf_offset = base_offset + para.len();
            continue;
        }

        let combined_est = rounded_tokens(units) + para_est;
        if combined_est > MAX_CHUNK_TOKENS && !buf.trim().is_empty() {
            out.push(make_chunk(doc_id, buf.trim(), section_path, buf_offset));

            // Overlap: keep tail of previous chunk
            let overlap = tail_chars(&buf, OVERLAP_CHARS).to_string();
            buf.clear();
            buf.push_str(&overlap);
            units = token_units(&buf);
        }
        units += para_units + 2;
        buf.push_str(para);
        buf.push_str("\n\n");
    }

    if !buf.trim().is_empty() {
        out.push(make_chunk(doc_id, buf.trim(), section_path, buf_offset));
    }
}

/// Hard-split a very large paragraph by sentence boundaries.
fn split_large_paragraph(
    doc_id: &str,
    text: &str,
    section_path: Option<&str>,
    base_offset: usize,
    out: &mut Vec<DocChunk>,
) {
    let mut buf = String::new();
    let mut units = 0;
    for sentence in split_sentences(text) {
        let extra = token_units(sentence);
        if rounded_tokens(units) + rounded_tokens(extra) > MAX_CHUNK_TOKENS
            && !buf.trim().is_empty()
        {
            out.push(make_chunk(doc_id, buf.trim(), section_path, base_offset));
            let overlap = tail_chars(&buf, OVERLAP_CHARS).to_string();
            buf.clear();
            buf.push_str(&overlap);
            units = token_units(&buf);
        }
        units += extra;
        buf.push_str(sentence);
    }
    if !buf.trim().is_empty() {
        out.push(make_chunk(doc_id, buf.trim(), section_path, base_offset));
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// Helpers
// ═══════════════════════════════════════════════════════════════════════════

fn make_chunk(doc_id: &str, content: &str, section_path: Option<&str>, offset: usize) -> DocChunk {
    DocChunk {
        id: Uuid::new_v4().to_string(),
        doc_id: doc_id.to_string(),
        section_path: section_path.map(|s| s.to_string()),
        tokens_estimate: estimate_tokens(content),
        offset,
        length: content.len(),
        content: content.to_string(),
        context_prefix: None,
    }
}

/// CJK-aware token estimate matching frontend `estimateTokens()`.
pub fn estimate_tokens(text: &str) -> usize {
    rounded_tokens(token_units(text))
}

// Quarter-token units keep rounding at the same boundaries as the full estimate.
fn token_units(text: &str) -> usize {
    text.chars()
        .map(|ch| ch.len_utf16() + 5 * usize::from(is_cjk(ch)))
        .sum()
}
fn rounded_tokens(units: usize) -> usize {
    (units as f64 * 0.25 * 1.15).ceil() as usize
}

/// Parse a line as a Markdown heading, returning (level, title).
fn parse_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('#') {
        return None;
    }
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    if level > 6 {
        return None;
    }
    let title = trimmed[level..].trim().to_string();
    if title.is_empty() {
        return None;
    }
    Some((level, title))
}

/// Build a section path like "Deployment > Docker > Troubleshooting".
fn build_section_path(stack: &[(usize, String)]) -> Option<String> {
    if stack.is_empty() {
        return None;
    }
    Some(
        stack
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" > "),
    )
}

/// Iterate lines with their byte offsets.
fn line_offsets(text: &str) -> Vec<(usize, &str)> {
    let mut result = Vec::new();
    let mut offset = 0;
    for line in text.lines() {
        result.push((offset, line));
        offset += line.len() + 1; // +1 for \n
    }
    result
}

/// Split text into paragraphs (by double newline).
fn split_paragraphs(text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if i + 1 < len && bytes[i] == b'\n' && bytes[i + 1] == b'\n' {
            if i > start {
                result.push(&text[start..i]);
            }
            // skip consecutive newlines
            while i < len && bytes[i] == b'\n' {
                i += 1;
            }
            start = i;
        } else {
            i += 1;
        }
    }
    if start < len {
        result.push(&text[start..]);
    }
    result
}

/// Split text into sentences (rough heuristic).
fn split_sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut chars = text.char_indices().peekable();
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == text.len() {
            return None;
        }
        let mut end = text.len();
        while let Some((i, ch)) = chars.next() {
            if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？')
                && chars
                    .peek()
                    .is_none_or(|(_, next)| next.is_whitespace() || is_cjk(*next))
            {
                end = i + ch.len_utf8();
                break;
            }
        }
        let sentence = &text[start..end];
        start = end;
        Some(sentence)
    })
}

/// Get the last N characters of a string.
fn tail_chars(s: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    s.char_indices()
        .rev()
        .nth(n - 1)
        .map_or(s, |(i, _)| &s[i..])
}

// ═══════════════════════════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag_model::DocFormat;

    #[test]
    fn markdown_chunks_preserve_content_and_heading_hierarchy() {
        let md = "# Introduction\n\nThis is the intro.\n\n## Setup\n\nSetup instructions here.\n\n### Docker\n\nDocker stuff.\n";
        let chunks = chunk_document("doc1", md, &DocFormat::Markdown);
        let sections: Vec<_> = chunks
            .iter()
            .map(|chunk| (chunk.section_path.as_deref(), chunk.content.as_str()))
            .collect();
        assert_eq!(
            sections,
            [
                (Some("Introduction"), "This is the intro."),
                (Some("Introduction > Setup"), "Setup instructions here."),
                (Some("Introduction > Setup > Docker"), "Docker stuff."),
            ]
        );
    }
}
