// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::ops::Range;

use gpui::{Bounds, Context, EntityInputHandler, Pixels, UTF16Selection, Window};
use oxideterm_editor_core::{BufferOffset, Selection, TextRange};

use super::{MarkedText, TextEditorView};

impl EntityInputHandler for TextEditorView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let buffer_end = self.buffer.utf16_offset(self.buffer.len());
        if let Some(marked) = &self.marked_text {
            let marked_start = self.buffer.utf16_offset(marked.range.start.0);
            let replaced_end = self.buffer.utf16_offset(marked.range.end.0);
            let marked_end = marked_start + marked.text.encode_utf16().count();
            let end = buffer_end - (replaced_end - marked_start) + marked_end - marked_start;
            let range = range_utf16.start.min(end)..range_utf16.end.min(end);
            *adjusted_range = Some(range.clone());
            let mut text = String::new();
            // Compose only the requested slice, not another copy of the document.
            if range.start < marked_start {
                text.push_str(
                    &self
                        .buffer
                        .slice_utf16(range.start..range.end.min(marked_start)),
                );
            }
            if range.start < marked_end && range.end > marked_start {
                text.push_str(&utf16_slice(
                    &marked.text,
                    range.start.saturating_sub(marked_start)
                        ..range.end.min(marked_end) - marked_start,
                ));
            }
            if range.end > marked_end {
                text.push_str(&self.buffer.slice_utf16(
                    replaced_end + range.start.max(marked_end) - marked_end
                        ..replaced_end + range.end - marked_end,
                ));
            }
            Some(text)
        } else {
            let end = buffer_end;
            let range = range_utf16.start.min(end)..range_utf16.end.min(end);
            *adjusted_range = Some(range.clone());
            Some(self.buffer.slice_utf16(range))
        }
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let selection = self.cursor.selection();
        if let Some(marked) = self.marked_text.as_ref() {
            let start = self.buffer.utf16_offset(marked.range.start.0);
            return Some(UTF16Selection {
                range: start + marked.selection.start..start + marked.selection.end,
                reversed: false,
            });
        }
        let range = selection.range();
        Some(UTF16Selection {
            range: self.buffer.utf16_offset(range.start.0)..self.buffer.utf16_offset(range.end.0),
            reversed: selection.anchor > selection.head,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let marked = self.marked_text.as_ref()?;
        let start = self.buffer.utf16_offset(marked.range.start.0);
        let end = start + marked.text.encode_utf16().count();
        Some(start..end)
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(marked) = self.marked_text.take() {
            self.cursor.set_selection(marked.original_selection);
            self.secondary_cursors = marked.original_secondary_cursors;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.activate_caret_blink(cx);
        let version = self.buffer.version();
        let typing = range_utf16.is_none()
            && self.marked_text.is_none()
            && self.secondary_cursors.is_empty()
            && self.cursor.selection().is_caret()
            && text.chars().count() == 1
            && !text.contains(['\n', '\r']);
        let range = self
            .ime_replacement_range(range_utf16)
            .unwrap_or_else(|| self.cursor.selection().range());
        if let Some(marked) = self.marked_text.take() {
            self.cursor.set_selection(marked.original_selection);
            self.secondary_cursors = marked.original_secondary_cursors;
        }
        self.replace_selection_ranges(range, text, cx);
        if typing {
            self.finish_key_edit(version, "typing");
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        self.activate_caret_blink(cx);
        let range = self
            .ime_replacement_range(range_utf16)
            .unwrap_or_else(|| self.cursor.selection().range());
        // Keep the original replacement range separate from the committed
        // buffer so IME updates can replace the same composing segment without
        // corrupting the underlying text before commit.
        let text_len = new_text.encode_utf16().count();
        let selection = new_selected_range.unwrap_or(text_len..text_len);
        let selection_start = selection.start.min(text_len);
        let selection_end = selection.end.min(text_len).max(selection_start);
        // Repeated preedit updates must retain the selection from before composition,
        // including its direction and secondary cursors, rather than the temporary caret.
        let (original_selection, original_secondary_cursors) = match self.marked_text.take() {
            Some(marked) => (marked.original_selection, marked.original_secondary_cursors),
            None => (
                self.cursor.selection(),
                std::mem::take(&mut self.secondary_cursors),
            ),
        };
        if new_text.is_empty() {
            self.cursor.set_selection(original_selection);
            self.secondary_cursors = original_secondary_cursors;
            cx.notify();
            return;
        }
        self.marked_text = Some(MarkedText {
            text: new_text.to_string(),
            range,
            selection: selection_start..selection_end,
            original_selection,
            original_secondary_cursors,
        });
        // The buffer cursor must stay on a real buffer boundary while the IME
        // owns a virtual selection inside the preedit text.
        self.cursor.set_selection(Selection::caret(range.start));
        self.secondary_cursors.clear();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let mut index = range_utf16.start;
        let mut shift = gpui::px(0.);
        if let Some(marked) = self.marked_text.as_ref() {
            let marked_start = self.buffer.utf16_offset(marked.range.start.0);
            let marked_end = marked_start + marked.text.encode_utf16().count();
            if (marked_start..=marked_end).contains(&index) {
                let relative = index - marked_start;
                let byte = utf16_index_to_byte(&marked.text, relative);
                let mut bounds = self.bounds_for_byte_offset(
                    BufferOffset(marked.range.start.0),
                    element_bounds,
                    window,
                );
                let prefix = &marked.text[..byte];
                bounds.origin.x += self.displayed_text_width(prefix, window);
                return Some(bounds);
            }
            if index > marked_end {
                index = self.buffer.utf16_offset(marked.range.end.0) + (index - marked_end);
                let byte = BufferOffset(self.buffer.byte_offset_for_utf16(index));
                let from = self.bounds_for_byte_offset(marked.range.start, element_bounds, window);
                let to = self.bounds_for_byte_offset(marked.range.end, element_bounds, window);
                let target = self.bounds_for_byte_offset(byte, element_bounds, window);
                if target.top() == to.top() {
                    shift =
                        self.displayed_text_width(&marked.text, window) + from.left() - to.left();
                }
            }
        }
        let byte = self.buffer.byte_offset_for_utf16(index);
        let mut bounds = self.bounds_for_byte_offset(BufferOffset(byte), element_bounds, window);
        bounds.origin.x += shift;
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let mut point = point;
        if let Some(marked) = &self.marked_text {
            let bounds = self.content_bounds?;
            let from = self.bounds_for_byte_offset(marked.range.start, bounds, window);
            let to = self.bounds_for_byte_offset(marked.range.end, bounds, window);
            let start = self.buffer.utf16_offset(marked.range.start.0);
            let end = start + marked.text.encode_utf16().count();
            let mut after = point.y >= to.bottom();
            if point.y >= from.top() && point.y < from.bottom() && point.x >= from.left() {
                let x = point.x - from.left();
                let width = self.displayed_text_width(&marked.text, window);
                if x <= width {
                    let byte = self.grapheme_byte_for_x(&marked.text, f32::from(x), window, false);
                    return Some(start + marked.text[..byte].encode_utf16().count());
                }
                point.x = to.left() + x - width;
                after = true;
            }
            if after {
                let offset = self.offset_for_window_point(point, window)?;
                return Some(
                    end + self
                        .buffer
                        .utf16_offset(offset.0)
                        .saturating_sub(self.buffer.utf16_offset(marked.range.end.0)),
                );
            }
        }
        let offset = self.offset_for_window_point(point, window)?;
        Some(self.buffer.utf16_offset(offset.0))
    }
}

impl TextEditorView {
    pub(super) fn ime_replacement_range(
        &self,
        range_utf16: Option<Range<usize>>,
    ) -> Option<TextRange> {
        let Some(range_utf16) = range_utf16 else {
            return self.marked_text.as_ref().map(|marked| marked.range);
        };
        if let Some(marked) = self.marked_text.as_ref() {
            let marked_start = self.buffer.utf16_offset(marked.range.start.0);
            let marked_end = marked_start + marked.text.encode_utf16().count();
            let original_end = self.buffer.utf16_offset(marked.range.end.0);
            let map = |index: usize, right: bool| {
                if index <= marked_start {
                    index
                } else if index >= marked_end {
                    original_end + (index - marked_end)
                } else if right {
                    original_end
                } else {
                    marked_start
                }
            };
            return Some(TextRange::new(
                BufferOffset(
                    self.buffer
                        .byte_offset_for_utf16(map(range_utf16.start, false)),
                ),
                BufferOffset(
                    self.buffer
                        .byte_offset_for_utf16(map(range_utf16.end, true)),
                ),
            ));
        }

        let start = self.buffer.byte_offset_for_utf16(range_utf16.start);
        let end = self.buffer.byte_offset_for_utf16(range_utf16.end);
        Some(TextRange::new(BufferOffset(start), BufferOffset(end)))
    }
}

pub(super) fn keystroke_commits_platform_text(keystroke: &gpui::Keystroke) -> bool {
    if keystroke.modifiers.platform || keystroke.modifiers.control {
        return false;
    }

    keystroke
        .key_char
        .as_deref()
        .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

pub(super) fn utf16_index_to_byte(text: &str, utf16_index: usize) -> usize {
    if utf16_index == 0 {
        return 0;
    }

    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        let next = units + ch.len_utf16();
        if next > utf16_index {
            return byte;
        }
        if next == utf16_index {
            return byte + ch.len_utf8();
        }
        units = next;
    }
    text.len()
}

fn utf16_slice(text: &str, range: Range<usize>) -> String {
    let start = utf16_index_to_byte(text, range.start);
    let end = utf16_index_to_byte(text, range.end);
    text[start..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn platform_reads_compose_only_requested_text_and_preserve_commit_ranges(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("a🚀你\nlast", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor
                    .cursor
                    .set_selection(oxideterm_editor_core::Selection::new(
                        BufferOffset(5),
                        BufferOffset(8),
                    ));
                editor.insert_text("界", cx);
                editor
                    .cursor
                    .set_selection(oxideterm_editor_core::Selection::new(
                        BufferOffset(8),
                        BufferOffset(1),
                    ));
                let selection = editor.selected_text_range(false, window, cx).unwrap();
                assert_eq!(selection.range, 1..4);
                assert!(selection.reversed);
                assert_eq!(
                    editor
                        .text_for_range(1..3, &mut None, window, cx)
                        .as_deref(),
                    Some("🚀")
                );
                editor.replace_and_mark_text_in_range(Some(1..4), "中文🙂", None, window, cx);
                assert_eq!(editor.marked_text_range(window, cx), Some(1..5));
                for (range, expected, adjusted) in [
                    (0..99, "a中文🙂\nlast", 0..10),
                    (1..5, "中文🙂", 1..5),
                    (2..6, "文🙂\n", 2..6),
                    (5..9, "\nlas", 5..9),
                ] {
                    let mut actual_range = None;
                    assert_eq!(
                        editor
                            .text_for_range(range, &mut actual_range, window, cx)
                            .as_deref(),
                        Some(expected)
                    );
                    assert_eq!(actual_range, Some(adjusted));
                }
                assert_eq!(
                    editor.ime_replacement_range(Some(6..8)),
                    Some(TextRange::new(BufferOffset(9), BufferOffset(11)))
                );
                editor.replace_text_in_range(Some(1..5), "文", window, cx);
                assert_eq!(editor.buffer.text(), "a文\nlast");
                editor.undo(cx);
                assert_eq!(editor.buffer.text(), "a🚀界\nlast");
                assert_eq!(
                    editor.cursor.selection(),
                    Selection::new(BufferOffset(8), BufferOffset(1))
                );
            });
        });
    }

    #[gpui::test]
    fn undo_during_preedit_drops_obsolete_byte_ranges(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("中", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor.replace_text_in_range(None, "x", window, cx);
                editor.replace_text_in_range(None, "y", window, cx);
                editor.replace_and_mark_text_in_range(None, "wen", None, window, cx);
                editor.undo_external(cx);
                assert_eq!(editor.buffer.text(), "中");
                assert_eq!(editor.marked_text_range(window, cx), None);
                assert_eq!(editor.cursor.selection(), Selection::caret(BufferOffset(0)));
            });
            window.draw(app).clear(app);
        });
    }

    #[gpui::test]
    fn marked_text_advances_caret_and_unmark_restores_origin(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("abc", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor
                    .cursor
                    .set_selection(oxideterm_editor_core::Selection::caret(BufferOffset(1)));
                editor.replace_and_mark_text_in_range(Some(1..1), "zhong", Some(5..5), window, cx);
                assert_eq!(editor.cursor.selection().head, BufferOffset(1));
                assert!(
                    editor
                        .buffer
                        .offset_to_line_col(editor.cursor.selection().head)
                        .is_ok()
                );
                let expected_range = 1 + "zhong".encode_utf16().count();
                assert_eq!(
                    editor
                        .selected_text_range(false, window, cx)
                        .expect("marked text keeps a selected range")
                        .range,
                    expected_range..expected_range
                );

                editor.unmark_text(window, cx);
                assert_eq!(editor.cursor.selection().head, BufferOffset(1));
            });
        });
    }

    #[gpui::test]
    fn marked_text_caret_maps_multibyte_selection_without_invalidating_cursor(
        cx: &mut gpui::TestAppContext,
    ) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("a", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor
                    .cursor
                    .set_selection(oxideterm_editor_core::Selection::caret(BufferOffset(1)));
                let selection_end = "中文".encode_utf16().count();
                editor.replace_and_mark_text_in_range(
                    Some(1..1),
                    "中文🙂",
                    Some(selection_end..selection_end),
                    window,
                    cx,
                );

                assert_eq!(editor.cursor.selection().head, BufferOffset(1));
                assert!(
                    editor
                        .buffer
                        .offset_to_line_col(editor.cursor.selection().head)
                        .is_ok()
                );
                let expected_caret = 1 + selection_end;
                assert_eq!(
                    editor
                        .selected_text_range(false, window, cx)
                        .expect("marked text keeps a selected range")
                        .range,
                    expected_caret..expected_caret
                );

                let element_bounds = gpui::Bounds::new(
                    gpui::point(gpui::px(0.0), gpui::px(0.0)),
                    gpui::size(gpui::px(400.0), gpui::px(100.0)),
                );
                let start = editor
                    .bounds_for_range(1..1, element_bounds, window, cx)
                    .expect("composition start has bounds");
                let caret = editor
                    .bounds_for_range(expected_caret..expected_caret, element_bounds, window, cx)
                    .expect("composition caret has bounds");
                assert!(caret.origin.x > start.origin.x);
            });
        });
    }

    #[gpui::test]
    fn committed_marked_text_without_range_replaces_composition(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                editor.replace_and_mark_text_in_range(Some(0..0), "zhong", Some(5..5), window, cx);
                editor.replace_text_in_range(None, "中", window, cx);
                assert_eq!(editor.buffer.text(), "中");
            });
        });
    }

    #[test]
    fn converts_utf16_indices_without_splitting_surrogates() {
        let text = "a🚀你";

        assert_eq!(utf16_index_to_byte(text, 2), 1);
        assert_eq!(utf16_index_to_byte(text, 3), 5);
        assert_eq!(utf16_slice(text, 1..3), "🚀");
    }

    #[gpui::test]
    fn ime_regression_cancel_and_undo_restore_original_selections(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = cx.add_window_view(|_, cx| {
            TextEditorView::new("abcdef", &oxideterm_theme::default_tokens(), cx)
        });
        cx.update(|window, app| {
            editor.update(app, |editor, cx| {
                let original = Selection::new(BufferOffset(3), BufferOffset(1));
                let secondary = Selection::caret(BufferOffset(5));
                for empty_update in [false, true] {
                    editor.cursor.set_selection(original);
                    editor.secondary_cursors = vec![secondary.into()];
                    editor.replace_and_mark_text_in_range(None, "zh", Some(2..2), window, cx);
                    editor.replace_and_mark_text_in_range(None, "zhong", Some(5..5), window, cx);
                    if empty_update {
                        editor.replace_and_mark_text_in_range(None, "", None, window, cx);
                    } else {
                        editor.unmark_text(window, cx);
                    }
                    assert_eq!(editor.buffer.text(), "abcdef");
                    assert_eq!(editor.cursor.selection(), original);
                    assert_eq!(
                        editor.selections_primary_first().collect::<Vec<_>>(),
                        [original, secondary]
                    );
                }
                for (range, committed) in [(0..2, "中cde中f"), (3..5, "abc中f")] {
                    editor.replace_and_mark_text_in_range(Some(range), "zh", None, window, cx);
                    editor.replace_text_in_range(None, "中", window, cx);
                    assert_eq!(editor.buffer.text(), committed);
                    editor.undo_external(cx);
                    assert_eq!(editor.buffer.text(), "abcdef");
                    assert_eq!(editor.cursor.selection(), original);
                    assert_eq!(
                        editor.selections_primary_first().collect::<Vec<_>>(),
                        [original, secondary]
                    );
                }
                editor.replace_text_in_range(None, "X", window, cx);
                assert_eq!(editor.buffer.text(), "aXdeXf");
                editor.replace_and_mark_text_in_range(None, "zh", None, window, cx);
                editor.replace_text_in_range(None, "中", window, cx);
                assert_eq!(editor.buffer.text(), "aX中deX中f");
                editor.delete_backward(cx);
                assert_eq!(editor.buffer.text(), "aXdeXf");
                editor.insert_text("ab", cx);
                assert_eq!(editor.buffer.text(), "aXabdeXabf");
                editor.undo_external(cx);
                assert_eq!(editor.buffer.text(), "aXdeXf");
                editor.redo_external(cx);
                editor.insert_text("!", cx);
                assert_eq!(editor.buffer.text(), "aXab!deXab!f");
            });
        });
    }
}
