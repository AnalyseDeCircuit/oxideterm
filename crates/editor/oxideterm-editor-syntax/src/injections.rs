// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{HighlightSpan, PluginGrammar, SyntaxError, SyntaxSession, SyntaxWork};
use oxideterm_editor_core::{BufferOffset, TextRange};
use std::{cell::Cell, ops::ControlFlow, sync::Arc};
use tree_sitter::{Query, QueryCursor, StreamingIterator};

pub(crate) struct PluginInjection {
    pub query: Query,
    pub structural_only: bool,
    pub grammar: Arc<PluginGrammar>,
}

pub(crate) struct InjectionSyntax {
    definition: usize,
    pub syntax: Box<SyntaxSession>,
    ranges: Vec<tree_sitter::Range>,
}

impl SyntaxSession {
    pub(crate) fn refresh_injections(
        &mut self,
        source: &(impl crate::TextSource + ?Sized),
        change: Option<&crate::SyntaxChange>,
        work: Option<&SyntaxWork>,
    ) -> Result<(), SyntaxError> {
        if self.queries.injections.is_empty() {
            return Ok(());
        }
        let edit = change.map(|c| c.edit);
        let interior = change.is_some_and(|change| {
            let e = change.edit;
            let leaf = |tree: &tree_sitter::Tree| {
                let node = tree
                    .root_node()
                    .descendant_for_byte_range(e.start_byte, e.new_end_byte)?;
                (node.child_count() == 0
                    && node.start_byte() < e.start_byte
                    && e.new_end_byte < node.end_byte())
                .then_some((node.kind_id(), node.byte_range()))
            };
            let old = leaf(&change.old_tree);
            old.is_some() && old == leaf(&change.new_tree) && change.structural_ranges().len() == 0
        });
        let mut previous = std::mem::take(&mut self.injections).into_iter().peekable();
        for (index, definition) in self.queries.injections.iter().enumerate() {
            // One parser per embedded language keeps global byte coordinates and
            // avoids a separate WASM execution store for every template expression.
            while previous.peek().is_some_and(|item| item.definition < index) {
                previous.next();
            }
            let existing = previous.next_if(|item| item.definition == index);
            let ranges = if interior
                && definition.structural_only
                && let Some(edit) = edit
            {
                // A strictly interior edit of an unchanged leaf neither adds
                // nor removes a structural capture, including an empty result.
                let Some(old) = &existing else {
                    continue;
                };
                let input = edit.as_input_edit();
                let mut ranges = old.ranges.clone();
                for range in &mut ranges {
                    input.edit_range(range);
                }
                ranges
            } else {
                injection_ranges(&definition.query, &self.tree, source, work)?
            };
            if ranges.is_empty() {
                continue;
            }
            let syntax = if let Some(existing) = existing {
                // Included bytes and all their coordinates are unchanged
                // when the host edit lies strictly after the final region.
                if existing.ranges == ranges
                    && edit.is_some_and(|edit| ranges.last().unwrap().end_byte < edit.start_byte)
                {
                    self.injections.push(existing);
                    continue;
                }
                let mut syntax = existing.syntax;
                syntax
                    .parser
                    .set_included_ranges(&ranges)
                    .map_err(|error| SyntaxError::Plugin(error.to_string()))?;
                if let Some(edit) = edit {
                    // A change in a host-only gap may translate every subsequent
                    // region without changing the input of a leaf grammar.
                    let shifted = syntax.queries.injections.is_empty()
                        && existing.ranges.len() == ranges.len()
                        && existing.ranges.iter().zip(&ranges).all(|(old, new)| {
                            if old.end_byte < edit.start_byte {
                                return old == new;
                            }
                            if old.start_byte <= edit.old_end_byte {
                                return false;
                            }
                            let mut translated = *old;
                            edit.as_input_edit().edit_range(&mut translated);
                            translated == *new
                        });
                    if shifted {
                        syntax.tree.edit(&edit.as_input_edit());
                        syntax.revision += 1;
                    } else {
                        syntax.apply_edit_controlled(source, edit, work)?;
                    }
                } else {
                    syntax.reparse_controlled(source, work)?;
                }
                syntax
            } else {
                Box::new(Self::parse_plugin_in_ranges(
                    &definition.grammar,
                    source,
                    &ranges,
                    work,
                )?)
            };
            self.injections.push(InjectionSyntax {
                definition: index,
                syntax,
                ranges,
            });
        }
        Ok(())
    }
}

impl InjectionSyntax {
    pub(crate) fn overlay_highlights(
        &self,
        source: &(impl crate::TextSource + ?Sized),
        range: TextRange,
        spans: Vec<HighlightSpan>,
        work: Option<&SyntaxWork>,
    ) -> Result<Vec<HighlightSpan>, SyntaxError> {
        let mut combined = Vec::with_capacity(spans.len());
        for span in spans {
            crate::work::checkpoint(work)?;
            let mut start = span.range.start.0;
            let end = span.range.end.0;
            for included in self.overlapping_ranges(start, end) {
                if start < included.start_byte {
                    combined.push(HighlightSpan {
                        range: TextRange::new(
                            BufferOffset(start),
                            BufferOffset(included.start_byte.min(end)),
                        ),
                        scope: span.scope,
                    });
                }
                start = start.max(included.end_byte).min(end);
            }
            if start < end {
                combined.push(HighlightSpan {
                    range: TextRange::new(BufferOffset(start), BufferOffset(end)),
                    scope: span.scope,
                });
            }
        }
        // Embedded captures own only their included regions. Parent captures
        // keep delimiters; a child node spanning separate regions cannot color tags.
        for span in self.syntax.highlights_controlled(source, range, work)? {
            crate::work::checkpoint(work)?;
            for included in self.overlapping_ranges(span.range.start.0, span.range.end.0) {
                combined.push(HighlightSpan {
                    range: TextRange::new(
                        BufferOffset(span.range.start.0.max(included.start_byte)),
                        BufferOffset(span.range.end.0.min(included.end_byte)),
                    ),
                    scope: span.scope,
                });
            }
        }
        Ok(combined)
    }

    fn overlapping_ranges(
        &self,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = &tree_sitter::Range> {
        let first = self.ranges.partition_point(|range| range.end_byte <= start);
        self.ranges[first..]
            .iter()
            .take_while(move |range| range.start_byte < end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        HighlightCache, LanguageId, PluginGrammarInjectionSource, PluginGrammarSource, SyntaxEdit,
        SyntaxScope,
    };
    use oxideterm_editor_core::{BufferOffset, TextRange};

    fn fixture() -> (tempfile::TempDir, PluginGrammarSource) {
        let directory = tempfile::tempdir().unwrap();
        zip::ZipArchive::new(std::io::Cursor::new(include_bytes!(
            "../tests/fixtures/vue.zip"
        )))
        .unwrap()
        .extract(directory.path())
        .unwrap();
        let manifest: oxideterm_plugin_manifest::NativePluginManifest =
            serde_json::from_slice(&std::fs::read(directory.path().join("plugin.json")).unwrap())
                .unwrap();
        let language = manifest.contributes.unwrap().language.unwrap();
        let source = PluginGrammarSource {
            language: LanguageId::from_plugin_key("vue").unwrap(),
            grammar_name: "vue".into(),
            parser: directory.path().join("parser.wasm"),
            highlights: directory.path().join(language.highlights),
            parser_sha256: language.parser_sha256,
            highlights_sha256: language.highlights_sha256,
            injections: language
                .injections
                .into_iter()
                .map(|injection| PluginGrammarInjectionSource {
                    query: directory.path().join(injection.query),
                    query_sha256: injection.query_sha256,
                    grammar: Box::new(PluginGrammarSource {
                        language: LanguageId::from_plugin_key(&injection.id).unwrap(),
                        grammar_name: injection.grammar_name.unwrap_or(injection.id),
                        parser: directory.path().join(injection.parser),
                        highlights: directory.path().join(injection.highlights),
                        parser_sha256: injection.parser_sha256,
                        highlights_sha256: injection.highlights_sha256,
                        injections: Vec::new(),
                    }),
                })
                .collect(),
        };
        (directory, source)
    }

    #[test]
    fn embedded_highlights_follow_global_offsets_edits_and_removed_regions() {
        fn chunked(source: &str) -> crate::ChunkedText<'_> {
            crate::ChunkedText::new(
                source
                    .char_indices()
                    .map(|(offset, ch)| &source[offset..offset + ch.len_utf8()]),
            )
        }
        let (_directory, grammar) = fixture();
        let grammar = PluginGrammar::new(grammar);
        let mut source = "<template><div>🙂 {{ count + 1 }}</div></template>\n<script lang=\"ts\">\nconst count: number = 42;\n</script>\n<style>\n.box { color: red; }\n</style>\n".to_string();
        let generation = Arc::new(std::sync::atomic::AtomicU64::new(1));
        let work = SyntaxWork::new(generation.clone(), 1, std::time::Duration::from_micros(1));
        let mut session =
            SyntaxSession::parse_plugin(&grammar, &chunked(&source), Some(&work)).unwrap();
        let mut cache = HighlightCache::default();
        cache
            .update_controlled(&session, &chunked(&source), None, Some(&work))
            .unwrap();
        let check = |cache: &HighlightCache, source: &str, word: &str, scope: SyntaxScope| {
            let start = source.find(word).unwrap();
            let range = TextRange::new(BufferOffset(start), BufferOffset(start + word.len()));
            assert!(
                cache
                    .spans_in_range(start..range.end.0)
                    .any(|span| span.range == range && span.scope == scope),
                "{word} at {start}"
            );
        };
        for (word, scope) in [
            ("42", SyntaxScope::Number),
            ("1", SyntaxScope::Number),
            ("const", SyntaxScope::Keyword),
            ("number", SyntaxScope::Type),
            ("color", SyntaxScope::Property),
        ] {
            check(&cache, &source, word, scope);
        }
        // The renderer consumes spans in order; an enclosing template capture
        // must not hide the embedded token even when both queries matched it.
        let number = source.find("1").unwrap();
        assert_eq!(
            cache
                .spans_in_range(number..number + 1)
                .next()
                .unwrap()
                .scope,
            SyntaxScope::Number
        );
        for (range, replacement) in [
            (0..0, "<!-- 你好 -->\n"),
            (
                source.find("42").unwrap() + "<!-- 你好 -->\n".len()
                    ..source.find("42").unwrap() + "<!-- 你好 -->\n".len() + 2,
                "100",
            ),
        ] {
            let edit = SyntaxEdit::replace(
                &source,
                TextRange::new(BufferOffset(range.start), BufferOffset(range.end)),
                replacement,
            );
            source.replace_range(range, replacement);
            let change = session
                .apply_edit_controlled(&chunked(&source), edit, Some(&work))
                .unwrap();
            cache
                .update_controlled(&session, &chunked(&source), Some(&change), Some(&work))
                .unwrap();
            check(&cache, &source, "const", SyntaxScope::Keyword);
            check(&cache, &source, "color", SyntaxScope::Property);
        }
        check(&cache, &source, "100", SyntaxScope::Number);
        let start = source.find("<style>").unwrap();
        let end = source.find("</style>").unwrap() + "</style>".len();
        // Keep "color" at the former CSS capture offset to expose a retained stale tree.
        let replacement = "<p>            color</p>";
        let edit = SyntaxEdit::replace(
            &source,
            TextRange::new(BufferOffset(start), BufferOffset(end)),
            replacement,
        );
        source.replace_range(start..end, replacement);
        let change = session
            .apply_edit_controlled(&chunked(&source), edit, Some(&work))
            .unwrap();
        cache
            .update_controlled(&session, &chunked(&source), Some(&change), Some(&work))
            .unwrap();
        check(&cache, &source, "100", SyntaxScope::Number);
        assert!(
            !cache
                .spans_in_range(0..source.len())
                .any(|span| span.scope == SyntaxScope::Property
                    && &source[span.range.start.0..span.range.end.0] == "color")
        );
        generation.store(2, std::sync::atomic::Ordering::Release);
        assert!(matches!(
            injection_ranges(
                &session.queries.injections[0].query,
                &session.tree,
                &chunked(&source),
                Some(&work)
            ),
            Err(SyntaxError::ParseCancelled)
        ));
    }
}

fn injection_ranges(
    query: &Query,
    tree: &tree_sitter::Tree,
    source: &(impl crate::TextSource + ?Sized),
    work: Option<&SyntaxWork>,
) -> Result<Vec<tree_sitter::Range>, SyntaxError> {
    let mut cursor = QueryCursor::new();
    let paused = Cell::new(false);
    let mut pause = |_: &tree_sitter::QueryCursorState| {
        let stop = work.is_some_and(SyntaxWork::should_pause);
        paused.set(stop);
        if stop {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let mut captures = cursor.captures_with_options(
        query,
        tree.root_node(),
        crate::source::QuerySource(source),
        tree_sitter::QueryCursorOptions::new().progress_callback(&mut pause),
    );
    let mut ranges = Vec::new();
    loop {
        crate::work::checkpoint(work)?;
        captures.advance();
        let Some((query_match, capture_index)) = captures.get() else {
            if paused.replace(false) {
                continue;
            }
            break;
        };
        let capture = query_match.captures()[*capture_index];
        if query.capture_names()[capture.index as usize] == "injection.content"
            && !capture.node.byte_range().is_empty()
        {
            ranges.push(capture.node.range());
        }
    }
    ranges.sort_by_key(|range| (range.start_byte, range.end_byte));
    let mut merged: Vec<tree_sitter::Range> = Vec::new();
    for range in ranges {
        if let Some(previous) = merged.last_mut()
            && range.start_byte <= previous.end_byte
        {
            if range.end_byte > previous.end_byte {
                previous.end_byte = range.end_byte;
                previous.end_point = range.end_point;
            }
        } else {
            merged.push(range);
        }
    }
    Ok(merged)
}
