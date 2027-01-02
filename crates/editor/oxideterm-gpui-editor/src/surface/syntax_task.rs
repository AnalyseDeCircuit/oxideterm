// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_editor_syntax::{SyntaxError, SyntaxWork};
use std::sync::atomic::Ordering;

// Probe measurements establish cooperative slices, not a hard lexer deadline.
const SYNTAX_SLICE: Duration = Duration::from_millis(2);

pub(super) struct SyntaxRequest {
    generation: u64,
    version: u64,
    language: LanguageId,
    grammar: Option<Arc<oxideterm_editor_syntax::PluginGrammar>>,
    embedded_grammars: Option<Arc<oxideterm_editor_syntax::EmbeddedGrammars>>,
    edit: Option<SyntaxEdit>,
    base_version: u64,
    removed_plain: bool,
    reset: bool,
    tab_size: usize,
}

#[derive(Default)]
struct SyntaxState {
    version: Option<u64>,
    syntax: Option<SyntaxSession>,
    highlights: HighlightCache,
    structure: StructureCache,
    brackets: BracketIndex,
}

// A completion can be dropped by a closing view or a cancelled foreground
// receiver. Release large trees and indexes on the background executor either way.
struct OwnedSyntax {
    state: Option<SyntaxState>,
    executor: gpui::BackgroundExecutor,
}

impl Drop for OwnedSyntax {
    fn drop(&mut self) {
        if let Some(state) = self.state.take() {
            if state.syntax.is_some() {
                self.executor
                    .scheduler_executor()
                    .spawn_dedicated(move |_| async move {
                        drop(state);
                    })
                    .detach();
            }
        }
    }
}

impl TextEditorView {
    /// Owners suspend derived state for hidden editors without replacing the buffer.
    pub fn set_render_cache_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.render_cache_active == active {
            return;
        }
        self.render_cache_active = active;
        if active {
            self.request_syntax(None, true, cx);
            self.viewport
                .clamp(self.document_row_count(), self.metrics.line_height);
            self.reveal_pending_find_match();
        } else {
            self.interim_colors.clear();
            self.find_work.painted.get_mut().clear();
            self.syntax_generation.fetch_add(1, Ordering::AcqRel);
            self.pending_syntax = None;
            // Keep the receiver until cancellation completes. A quick return
            // queues one fresh request rather than overlapping two parsers.
            drop(self.take_syntax_state());
            self.highlight_chunk_cache.borrow_mut().clear();
            self.display_rows_cache.borrow_mut().take();
            *self.segment_cache.borrow_mut() = Default::default();
            *self.wrap_measurements.borrow_mut() = Default::default();
            self.buffer.release_text_cache();
            self.finish_selection_drag(cx);
            self.sync_caret_blink_focus(false, cx);
            self.context_menu = None;
        }
        cx.notify();
    }

    fn take_syntax_state(&mut self) -> OwnedSyntax {
        OwnedSyntax {
            state: Some(SyntaxState {
                version: self.syntax_version.take(),
                syntax: self.syntax.take(),
                highlights: std::mem::take(&mut self.highlight_spans),
                structure: std::mem::take(&mut self.structure_cache),
                brackets: std::mem::take(&mut self.bracket_index),
            }),
            executor: self.syntax_executor.clone(),
        }
    }

    // Preserve only painted tokens while the parser owns the previous syntax tree.
    // Ranges intersecting an edit are discarded; unaffected ranges track byte shifts.
    pub(super) fn retain_visible_colors(&mut self, edits: &[(TextRange, usize)]) {
        let cache = self.highlight_chunk_cache.borrow();
        if self.syntax_version.is_some()
            && cache
                .recency
                .range(cache.frame_start + 1..)
                .next()
                .is_some()
        {
            self.interim_colors.clear();
            for (_, key) in cache.recency.range(cache.frame_start + 1..) {
                for chunk in cache.entries[key].chunks.iter() {
                    if chunk.color != self.appearance.text_hex {
                        self.interim_colors.push((
                            key.range_start + chunk.start..key.range_start + chunk.end,
                            chunk.color,
                        ));
                    }
                }
            }
            self.interim_colors
                .sort_unstable_by_key(|(range, _)| range.start);
        }
        let mut rebase = super::rebase_painted_ranges(edits);
        self.interim_colors.retain_mut(|(range, _)| rebase(range));
    }

    pub(super) fn request_syntax(
        &mut self,
        edit: Option<SyntaxEdit>,
        reset: bool,
        cx: &mut Context<Self>,
    ) {
        if reset {
            self.interim_colors.clear();
        }
        // Keep an in-flight predecessor alive: the next request can edit
        // its tree instead of restarting parsing on every keypress.
        let generation =
            if !reset && edit.is_some() && self.syntax_task.is_some() && !self.is_large_file() {
                self.syntax_generation.load(Ordering::Acquire)
            } else {
                self.syntax_generation.fetch_add(1, Ordering::AcqRel) + 1
            };
        self.highlight_chunk_cache.borrow_mut().clear();
        // The browser build detects languages but ships no tree-sitter parsers.
        // Keep editing and bracket matching independent of native syntax workers.
        if cfg!(target_family = "wasm") || !self.render_cache_active {
            self.pending_syntax = None;
            self.plugin_grammar = None;
            self.embedded_grammars = None;
            drop(self.take_syntax_state());
            return;
        }
        self.plugin_grammar = self.language.as_ref().and_then(|id| {
            cx.try_global::<crate::EditorLanguagePlugins>()
                .and_then(|plugins| plugins.grammars.get(id))
                .cloned()
        });
        self.embedded_grammars = (self.language == Some(LanguageId::Markdown))
            .then(|| {
                cx.try_global::<crate::EditorLanguagePlugins>()
                    .map(|plugins| Arc::clone(&plugins.grammars))
            })
            .flatten();
        let Some(language) = self.language.clone().filter(|language| {
            !self.is_large_file()
                && (language.plugin_key().is_none()
                    || self
                        .plugin_grammar
                        .as_ref()
                        .is_some_and(|grammar| !grammar.failed()))
        }) else {
            self.pending_syntax = None;
            drop(self.take_syntax_state());
            return;
        };
        let version = self.buffer.version();
        let mut base_version = version.saturating_sub(u64::from(edit.is_some()));
        let mut edit = edit;
        let mut reset = reset;
        let mut removed_plain = edit.is_none_or(|e| e.old_end_byte == e.start_byte ||
            (e.old_end_byte-e.start_byte <= 4096 && self.buffer.history_edits(false).is_some_and(|changes| {
                matches!(changes,[inverse] if !inverse.replacement.bytes().any(|b| b"()[]{}".contains(&b)))
            })));
        if !reset && let Some(previous) = self.pending_syntax.take() {
            if previous.version == base_version && previous.language == language {
                base_version = previous.base_version;
                reset = previous.reset;
                removed_plain &= previous.removed_plain;
                edit = match (previous.edit, edit) {
                    (Some(a), Some(b)) => Some(a.followed_by(b)),
                    (a, b) => a.or(b),
                };
            } else {
                reset = true;
            }
        }
        let request = SyntaxRequest {
            base_version,
            removed_plain,
            generation,
            version: self.buffer.version(),
            language,
            grammar: self.plugin_grammar.clone(),
            embedded_grammars: self.embedded_grammars.clone(),
            edit,
            reset,
            tab_size: self.settings.tab_size,
        };
        if self.syntax_task.is_some() {
            // Keep only metadata while busy; overwritten requests must not copy text.
            self.pending_syntax = Some(request);
        } else {
            let runtime = self.take_syntax_state();
            self.start_syntax(request, runtime, cx);
        }
    }

    fn start_syntax(
        &mut self,
        request: SyntaxRequest,
        runtime: OwnedSyntax,
        cx: &mut Context<Self>,
    ) {
        let generation = request.generation;
        let version = request.version;
        let language = request.language.clone();
        let token = self.syntax_generation.clone();
        let text = self.buffer.shared_snapshot();
        let background =
            self.syntax_executor
                .scheduler_executor()
                .spawn_dedicated(move |_| async move {
                    let work = SyntaxWork::new(token, generation, SYNTAX_SLICE);
                    let source = oxideterm_editor_syntax::ChunkedText::new(text.chunks());
                    compute(runtime, &request, &source, &work)
                });
        self.syntax_task = Some(cx.spawn(async move |weak, cx| {
            let result = background.await;
            let _ = weak.update(cx, |this, cx| {
                this.syntax_task = None;
                if let Err(error) = &result {
                    if !matches!(error, SyntaxError::ParseCancelled) {
                        tracing::warn!(%error, "Editor syntax calculation failed");
                        cx.notify();
                    }
                }
                if let Some(pending) = this.pending_syntax.take() {
                    let runtime = result.unwrap_or_else(|_| this.take_syntax_state());
                    this.start_syntax(pending, runtime, cx);
                    return;
                }
                if let Ok(runtime) = result {
                    this.publish_syntax(generation, version, language, runtime, cx);
                }
            });
        }));
    }

    fn publish_syntax(
        &mut self,
        generation: u64,
        version: u64,
        language: LanguageId,
        mut runtime: OwnedSyntax,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.syntax_generation.load(Ordering::Acquire) != generation
            || !self.render_cache_active
            || self.buffer.version() != version
            || self.language != Some(language)
        {
            return false;
        }
        let state = runtime
            .state
            .take()
            .expect("completed syntax owns its state");
        self.syntax = state.syntax;
        self.syntax_version = state.version;
        self.highlight_spans = state.highlights;
        self.structure_cache = state.structure;
        self.bracket_index = state.brackets;
        self.highlight_chunk_cache.borrow_mut().clear();
        if !self.folded_ranges.is_empty() {
            self.refresh_foldable_ranges();
        }
        // Completion must repaint even when the user has stopped typing.
        cx.notify();
        true
    }
}

impl Drop for TextEditorView {
    fn drop(&mut self) {
        self.syntax_generation.fetch_add(1, Ordering::AcqRel);
        drop(self.take_syntax_state());
    }
}

fn compute(
    mut runtime: OwnedSyntax,
    request: &SyntaxRequest,
    text: &(impl oxideterm_editor_syntax::TextSource + ?Sized),
    work: &SyntaxWork,
) -> Result<OwnedSyntax, SyntaxError> {
    let result = (|| -> Result<(), SyntaxError> {
        work.checkpoint()?;
        let state = runtime.state.as_mut().expect("worker owns syntax state");
        let same_language = state
            .syntax
            .as_ref()
            .is_some_and(|syntax| syntax.language_id() == request.language);
        let change =
            if !request.reset && same_language && state.version == Some(request.version) {
                None
            } else if !request.reset
                && same_language
                && state.version == Some(request.base_version)
                && let Some(edit) = request.edit
            {
                Some(state.syntax.as_mut().unwrap().apply_edit_controlled(
                    text,
                    edit,
                    Some(work),
                )?)
            } else {
                // A full parse cannot reuse the old tree or its owner-bound indexes.
                // Release them on this worker before allocating the replacement state.
                *state = SyntaxState::default();
                state.syntax = Some(if let Some(grammar) = &request.grammar {
                    SyntaxSession::parse_plugin(grammar, text, Some(work))?
                } else {
                    let mut session =
                        SyntaxSession::parse_controlled(request.language.clone(), text, Some(work))?;
                    session.set_embedded_grammars(request.embedded_grammars.clone());
                    session
                });
                None
            };
        if let Some(syntax) = state.syntax.as_mut() {
            syntax.set_embedded_grammars(request.embedded_grammars.clone());
        }
        let syntax = state.syntax.as_ref().unwrap();
        state
            .highlights
            .update_controlled(syntax, text, change.as_ref(), Some(work))?;
        state.structure.update_controlled(
            syntax,
            text,
            request.tab_size,
            change.as_ref(),
            Some(work),
        )?;
        if let Some(change) = &change
            && request.removed_plain
            && change.edit.new_end_byte - change.edit.start_byte <= 65536
            && {
                let mut at = change.edit.start_byte;
                while at < change.edit.new_end_byte {
                    let bytes = text.bytes_at(at);
                    let n = bytes.len().min(change.edit.new_end_byte - at);
                    if n == 0 || bytes[..n].iter().any(|b| b"()[]{}".contains(b)) {
                        break;
                    }
                    at += n;
                }
                at == change.edit.new_end_byte
            }
        {
            state.brackets.shift_after_edit(
                change.edit.old_end_byte,
                change.edit.new_end_byte as isize - change.edit.old_end_byte as isize,
            );
        } else if state.version != Some(request.version) {
            state.brackets = syntax.bracket_index_controlled(text, Some(work))?;
        }
        state.version = Some(request.version);
        work.checkpoint()
    })();
    // A cancelled parse may have edited its tree or partially moved cache blocks.
    // Discard that private state rather than reusing it for a different input.
    match result {
        Ok(()) => Ok(runtime),
        Err(error) => {
            // Already on the dedicated worker: finish teardown before starting
            // another request, so cancelled jobs cannot accumulate cleanup work.
            drop(runtime.state.take());
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext, TestAppContext};

    #[gpui::test]
    fn suspended_editor_releases_syntax_and_restores_dirty_state(cx: &mut TestAppContext) {
        let editor = cx.new(|cx| {
            TextEditorView::new(
                "fn main() {\n    call();\n}\n".repeat(100),
                &oxideterm_theme::default_tokens(),
                cx,
            )
        });
        editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx);
            editor.insert_text("// unsaved\n", cx);
            editor.viewport.scroll_y_px = 400.0;
        });
        cx.run_until_parked();
        let (generation, version, late_result) = editor.update(cx, |editor, cx| {
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
            assert!(editor.toggle_fold_at_line(1, cx));
            let generation = editor.syntax_generation.load(Ordering::Acquire);
            let version = editor.buffer.version();
            let result = editor.take_syntax_state();
            editor.set_render_cache_active(false, cx);
            (generation, version, result)
        });
        editor.update(cx, |editor, cx| {
            assert!(!editor.publish_syntax(generation, version, LanguageId::Rust, late_result, cx));
            assert!(editor.syntax.is_none());
            assert!(editor.display_rows_cache.borrow().is_none());
            assert_eq!(editor.viewport.scroll_y_px, 400.0);
            assert_eq!(
                editor.cursor.selection(),
                Selection::caret(BufferOffset(11))
            );
            assert_eq!(editor.folded_ranges[0].start_line, 1);
            editor.set_render_cache_active(true, cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
            assert_eq!(editor.folded_ranges[0].start_line, 1);
            assert_eq!(editor.viewport.scroll_y_px, 400.0);
            editor.undo_external(cx);
            assert_eq!(
                editor.buffer.text(),
                "fn main() {\n    call();\n}\n".repeat(100)
            );
            // Suspend while the undo parse is in flight; neither it nor a
            // subsequent hidden replacement may repopulate the tree.
            editor.set_render_cache_active(false, cx);
            editor.replace_text_external("fn hidden() {}", cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert!(editor.syntax.is_none());
            assert!(editor.syntax_task.is_none());
            assert!(editor.pending_syntax.is_none());
            assert!(editor.display_rows_cache.borrow().is_none());
            editor.set_render_cache_active(true, cx);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer.text(), "fn hidden() {}");
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
        });
    }

    #[gpui::test]
    fn tab_width_recalculation_preserves_an_existing_fold(cx: &mut TestAppContext) {
        let editor = cx.new(|cx| {
            TextEditorView::new(
                "fn main() {\n\tcall();\n\t}\n",
                &oxideterm_theme::default_tokens(),
                cx,
            )
        });
        editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx)
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert!(editor.toggle_fold_at_line(0, cx));
            let mut settings = editor.settings.clone();
            settings.tab_size = 8;
            editor.set_settings(settings, cx);
            assert_eq!(
                editor
                    .folded_ranges
                    .iter()
                    .map(|fold| (fold.start_line, fold.end_line))
                    .collect::<Vec<_>>(),
                [(0, 2)]
            );
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(
                editor
                    .folded_ranges
                    .iter()
                    .map(|fold| (fold.start_line, fold.end_line))
                    .collect::<Vec<_>>(),
                [(0, 2)]
            );
            assert_eq!(editor.structure_cache.columns_for_line(1), [8]);
        });
    }

    #[gpui::test]
    fn a_completed_old_result_cannot_overwrite_a_new_document(cx: &mut TestAppContext) {
        let editor =
            cx.new(|cx| TextEditorView::new("fn old() {}", &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx)
        });
        cx.run_until_parked();
        let (generation, version, completed) = editor.update(cx, |editor, _| {
            (
                editor.syntax_generation.load(Ordering::Acquire),
                editor.buffer.version(),
                editor.take_syntax_state(),
            )
        });
        editor.update(cx, |editor, cx| {
            editor.replace_text_external("{\"value\": 9}", cx);
            editor.set_language(Some(LanguageId::Json), cx);
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            assert!(!editor.publish_syntax(generation, version, LanguageId::Rust, completed, cx));
            assert_eq!(editor.buffer.text(), "{\"value\": 9}");
            assert_eq!(
                editor.syntax.as_ref().unwrap().language_id(),
                LanguageId::Json
            );
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn queued_edits_coalesce_and_complete_without_more_input(cx: &mut TestAppContext) {
        let editor = cx.new(|cx| {
            TextEditorView::new("fn main() {}\n", &oxideterm_theme::default_tokens(), cx)
        });
        editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx)
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            editor
                .cursor
                .set_selection(Selection::caret(BufferOffset(3)));
            let before = editor.highlighted_line_chunks(0, "fn main() {}", 0..12);
            let keyword = before
                .iter()
                .find(|chunk| chunk.start == 0 && chunk.end == 2)
                .unwrap()
                .color;
            assert_ne!(keyword, editor.appearance.text_hex);
            for text in ["a", "b", "c"] {
                editor.insert_text(text, cx);
            }
            let during = editor.highlighted_line_chunks(0, "fn abcmain() {}", 0..15);
            assert!(
                during
                    .iter()
                    .any(|chunk| chunk.start == 0 && chunk.end == 2 && chunk.color == keyword)
            );
            assert_eq!(editor.buffer.text(), "fn abcmain() {}\n");
            assert_eq!(
                editor.pending_syntax.as_ref().unwrap().version,
                editor.buffer.version()
            );
            assert!(
                editor.highlight_spans.is_empty(),
                "old coordinates remained visible"
            );
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert!(editor.pending_syntax.is_none());
            assert!(editor.syntax_task.is_none());
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
            assert_eq!(
                editor
                    .highlight_spans
                    .spans_in_range(0..editor.buffer.len())
                    .collect::<Vec<_>>(),
                crate::grammar_fixture::parse(LanguageId::Rust, "fn abcmain() {}\n")
                    .unwrap()
                    .highlight_spans("fn abcmain() {}\n")
            );
        });
        // The parser published between frames. Another keypress must retain
        // the visible keyword even though the new tree has not been painted.
        editor.update(cx, |editor, cx| {
            editor.insert_text("d", cx);
            let chunks = editor.highlighted_line_chunks(0, "fn abcdmain() {}", 0..16);
            assert!(chunks.iter().any(|chunk| {
                chunk.start == 0 && chunk.end == 2 && chunk.color != editor.appearance.text_hex
            }));
        });
    }

    #[gpui::test]
    fn replacing_document_and_language_rejects_the_queued_result(cx: &mut TestAppContext) {
        let editor =
            cx.new(|cx| TextEditorView::new("fn old() {}", &oxideterm_theme::default_tokens(), cx));
        editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx);
            editor.replace_text_external("{\"value\": 7}", cx);
            editor.set_language(Some(LanguageId::Json), cx);
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.buffer.text(), "{\"value\": 7}");
            assert_eq!(
                editor.syntax.as_ref().unwrap().language_id(),
                LanguageId::Json
            );
            assert_eq!(editor.syntax_version, Some(editor.buffer.version()));
            assert_eq!(
                editor
                    .highlight_spans
                    .spans_in_range(0..12)
                    .collect::<Vec<_>>(),
                SyntaxSession::parse(LanguageId::Json, "{\"value\": 7}")
                    .unwrap()
                    .highlight_spans("{\"value\": 7}")
            );
        });
    }

    #[gpui::test]
    fn closing_a_view_invalidates_queued_syntax_work(cx: &mut TestAppContext) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("fn main() {}", &oxideterm_theme::default_tokens(), cx)
        });
        let (token, generation) = editor.update(cx, |editor, cx| {
            crate::grammar_fixture::install_rust(cx);
            editor.set_language(Some(LanguageId::Rust), cx);
            (
                editor.syntax_generation.clone(),
                editor.syntax_generation.load(Ordering::Acquire),
            )
        });
        let weak = editor.downgrade();
        cx.update(|window, _| window.remove_window());
        drop(editor);
        cx.cx.update(|_| {});
        cx.run_until_parked();
        assert!(weak.upgrade().is_none());
        assert_ne!(token.load(Ordering::Acquire), generation);
    }
}
