// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::RefCell, cmp::Ordering, sync::Arc};

use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

use crate::{
    BufferOffset, EditTransaction, EditorError, LineCol, Selection, TextEdit, TextRange,
    line_index::LineIndex, piece_table::PieceTableTextBuffer,
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct HistoryEntry {
    edits: Vec<TextEdit>,
    selections: Option<Box<(Vec<Selection>, Vec<Selection>)>>,
    before_revision: u64,
    after_revision: u64,
}

// Count a retained allocation once even when hundreds of inverse edits
// reference it. A single oversized operation must remain undoable.
#[derive(Clone, Debug, Default)]
struct History {
    entries: std::collections::VecDeque<HistoryEntry>,
    allocations: std::collections::HashMap<(u8, usize), usize>,
    bytes: usize,
}

impl History {
    fn last(&self) -> Option<&HistoryEntry> {
        self.entries.back()
    }

    fn account(&mut self, entry: &HistoryEntry, adding: bool) {
        let mut bytes = size_of::<HistoryEntry>() + entry.edits.len() * size_of::<TextEdit>();
        if let Some(pair) = entry.selections.as_deref() {
            bytes += size_of_val(pair) + (pair.0.len() + pair.1.len()) * size_of::<Selection>();
        }
        for edit in &entry.edits {
            let slices = edit.replacement.slices();
            if slices.len() > 1 {
                bytes += size_of_val(slices);
            }
            for slice in slices {
                let key = slice.allocation.allocation_key();
                let refs = self.allocations.entry(key).or_default();
                if adding {
                    *refs += 1;
                    if *refs == 1 {
                        bytes += slice.allocation.text().len();
                    }
                } else {
                    *refs -= 1;
                    if *refs == 0 {
                        self.allocations.remove(&key);
                        bytes += slice.allocation.text().len();
                    }
                }
            }
        }
        if adding {
            self.bytes += bytes;
        } else {
            self.bytes -= bytes;
        }
    }

    fn push(&mut self, entry: HistoryEntry) {
        self.account(&entry, true);
        self.entries.push_back(entry);
        while self.entries.len() > 1
            && (self.bytes > 128 * 1024 * 1024 || self.entries.len() > 16_384)
        {
            let retired = self.entries.pop_front().unwrap();
            self.account(&retired, false);
        }
    }
    fn pop(&mut self) -> Option<HistoryEntry> {
        let entry = self.entries.pop_back()?;
        self.account(&entry, false);
        Some(entry)
    }
}

/// Editable text buffer with line lookup, transactions, undo/redo, and dirty state.
#[derive(Clone, Debug)]
pub struct TextBuffer {
    storage: PieceTableTextBuffer,
    text_cache: RefCell<Option<Arc<str>>>,
    line_starts: LineIndex,
    utf16: RefCell<Vec<(usize, usize)>>,
    version: u64,
    content_revision: u64,
    saved_revision: u64,
    next_content_revision: u64,
    undo_stack: History,
    redo_stack: History,
    changes: Option<Vec<BufferChange>>,
}

/// Immutable piece snapshot. Text allocations are shared; history and line indexes are not copied.
#[derive(Clone, Debug)]
pub struct TextSnapshot {
    storage: PieceTableTextBuffer,
}

impl TextSnapshot {
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        self.storage.chunks()
    }

    /// Materialize only for a consumer whose API requires contiguous text.
    pub fn with_text<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let mut chunks = self.chunks();
        let first = chunks.next().unwrap_or_default();
        if chunks.next().is_none() {
            f(first)
        } else {
            f(&self.storage.to_text())
        }
    }
}

/// Coordinate changes only; readers do not need another copy of edited text.
#[derive(Clone, Debug, PartialEq)]
pub struct BufferChange {
    pub before_version: u64,
    pub after_version: u64,
    pub replacements: Vec<(std::ops::Range<usize>, usize)>,
}

impl BufferChange {
    pub fn map_position(&self, position: f64) -> f64 {
        let mut shift = 0.0;
        for (range, length) in &self.replacements {
            if position < range.start as f64 {
                break;
            }
            if position <= range.end as f64 {
                return range.start as f64 + shift + *length as f64;
            }
            shift += *length as f64 - range.len() as f64;
        }
        (position + shift).max(0.0)
    }
}

#[cfg(test)]
mod change_tests {
    use super::*;
    #[test]
    fn anchors_follow_insert_undo_and_redo_without_retaining_text() {
        let mut buffer = TextBuffer::new("甲乙\nend");
        buffer.track_changes(true);
        buffer
            .apply_transaction(EditTransaction::single(TextEdit::insert(
                BufferOffset(0),
                "x\n",
            )))
            .unwrap();
        buffer.undo().unwrap();
        buffer.redo().unwrap();
        let changes = buffer.take_changes();
        assert_eq!(
            changes
                .iter()
                .map(|c| (c.before_version, c.after_version, c.replacements.clone()))
                .collect::<Vec<_>>(),
            [
                (0, 1, vec![(0..0, 2)]),
                (1, 2, vec![(0..2, 0)]),
                (2, 3, vec![(0..0, 2)])
            ]
        );
        assert_eq!(changes[0].map_position(6.0), 8.0);
        assert_eq!(changes[1].map_position(8.0), 6.0);
        assert_eq!(changes[2].map_position(6.0), 8.0);
        assert_eq!(buffer.text(), "x\n甲乙\nend");
    }
}

impl TextBuffer {
    /// The subscribing editor must drain changes after observing a new version.
    pub fn track_changes(&mut self, enabled: bool) {
        self.changes = enabled.then(Vec::new);
    }

    pub fn take_changes(&mut self) -> Vec<BufferChange> {
        self.changes
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn new(text: impl Into<Arc<str>>) -> Self {
        let text = text.into();
        let line_starts = LineIndex::new(&text);
        let storage = PieceTableTextBuffer::new(text);
        let text_cache = RefCell::new(Some(storage.original.clone()));
        Self {
            storage,
            text_cache,
            line_starts,
            utf16: RefCell::default(),
            version: 0,
            content_revision: 0,
            saved_revision: 0,
            next_content_revision: 1,
            undo_stack: History::default(),
            redo_stack: History::default(),
            changes: None,
        }
    }

    pub fn text(&self) -> String {
        self.with_text(str::to_string)
    }

    pub fn text_snapshot(&self) -> Arc<str> {
        self.with_text(|_| ());
        self.text_cache
            .borrow()
            .as_ref()
            .expect("text cache was materialized")
            .clone()
    }

    pub fn shared_snapshot(&self) -> TextSnapshot {
        TextSnapshot {
            storage: self.storage.clone(),
        }
    }

    pub fn shared_text(&self) -> crate::SharedText {
        self.storage.shared_text()
    }

    pub fn from_shared_text(text: crate::SharedText) -> Self {
        let line_starts = LineIndex::from_chunks(text.chunks(), text.len());
        let storage = PieceTableTextBuffer::from_shared_text(text);
        let text_cache = if storage.add.is_empty() {
            Some(storage.original.clone())
        } else {
            None
        };
        Self {
            storage,
            text_cache: RefCell::new(text_cache),
            line_starts,
            utf16: RefCell::default(),
            version: 0,
            content_revision: 0,
            saved_revision: 0,
            next_content_revision: 1,
            undo_stack: History::default(),
            redo_stack: History::default(),
            changes: None,
        }
    }

    /// Drop only the contiguous read cache; pieces and undo history retain ownership.
    pub fn release_text_cache(&self) {
        let mut cache = self.text_cache.borrow_mut();
        // Shared save/workspace snapshots already own these bytes. Keep their
        // identity instead of allocating a duplicate on the next read.
        if cache
            .as_ref()
            .is_some_and(|text| Arc::strong_count(text) == 1)
        {
            cache.take();
        }
    }

    pub fn with_text<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        if self.text_cache.borrow().is_none() {
            *self.text_cache.borrow_mut() = Some(self.storage.to_text().into());
        }
        let cache = self.text_cache.borrow();
        f(cache
            .as_deref()
            .expect("text cache should be materialized before callback"))
    }

    /// Contiguous access for one operation, without retaining a document-sized copy.
    pub fn with_temporary_text<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let cache = self.text_cache.borrow();
        if let Some(text) = cache.as_deref() {
            f(text)
        } else {
            f(&self.storage.to_text())
        }
    }

    pub(crate) fn chunks(&self) -> impl Iterator<Item = &str> {
        self.storage.chunks()
    }

    // Sparse checkpoints keep even a single long line bounded. Each entry
    // names a UTF-8 boundary and the number of UTF-16 units before it.
    fn utf16_points(&self) -> std::cell::Ref<'_, Vec<(usize, usize)>> {
        if self.utf16.borrow().is_empty() {
            *self.utf16.borrow_mut() = utf16_points(&self.storage, (0, 0), self.len());
        }
        self.utf16.borrow()
    }

    pub fn utf16_offset(&self, byte: usize) -> usize {
        let byte = byte.min(self.len());
        let points = self.utf16_points();
        let (mut base, mut units) = points[points.partition_point(|p| p.0 <= byte) - 1];
        while base < byte {
            let (chunk, start) = self.storage.chunk_at(base);
            let end = crate::utf16::floor_char_boundary(chunk, (byte - start).min(chunk.len()));
            units += chunk[base - start..end].encode_utf16().count();
            if start + chunk.len() >= byte {
                break;
            }
            base = start + chunk.len();
        }
        units
    }

    pub fn byte_offset_for_utf16(&self, offset: usize) -> usize {
        let points = self.utf16_points();
        let (mut base, mut units) = points[points.partition_point(|p| p.1 <= offset) - 1];
        while base < self.len() && units < offset {
            let (chunk, start) = self.storage.chunk_at(base);
            let tail = &chunk[base - start..];
            if tail.as_bytes()[..tail.len().min(offset - units)].is_ascii() {
                let n = tail.len().min(offset - units);
                base += n;
                units += n;
            } else {
                for ch in tail.chars() {
                    if units + ch.len_utf16() > offset {
                        return base;
                    }
                    units += ch.len_utf16();
                    base += ch.len_utf8();
                    if units == offset {
                        return base;
                    }
                }
            }
        }
        base
    }

    pub fn grapheme_column(&self, offset: BufferOffset) -> Option<usize> {
        let pos = self.offset_to_line_col(offset).ok()?;
        self.with_line_text(pos.line, |line| {
            let prefix = &line[..pos.column];
            if prefix.is_ascii() {
                prefix.len()
            } else {
                prefix.graphemes(true).count()
            }
        })
    }

    pub fn slice_utf16(&self, range: std::ops::Range<usize>) -> String {
        let start = self.byte_offset_for_utf16(range.start);
        let end = self.byte_offset_for_utf16(range.end);
        self.storage.slice_to_string(start..end)
    }

    pub fn len(&self) -> usize {
        self.storage.len()
    }

    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.content_revision != self.saved_revision
    }

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.content_revision;
    }

    pub fn slice(&self, range: TextRange) -> Result<String, EditorError> {
        self.validate_range(range)?;
        Ok(self.storage.slice_to_string(range.as_range()))
    }

    pub fn line_text(&self, line: usize) -> Option<String> {
        let start = self.line_starts.get(line)?;
        let end = self.line_end_offset(line)?.0;
        Some(self.storage.slice_to_string(start..end))
    }

    pub fn word_at(&self, offset: BufferOffset) -> String {
        let byte = offset.0.min(self.len());
        let line = self.line_starts.line_for_offset(byte);
        let start = self.line_starts.get(line).unwrap();
        self.with_line_text(line, |text| {
            crate::word_at(text, BufferOffset(byte - start))
        })
        .unwrap_or_default()
    }

    pub fn with_line_text<R>(&self, line: usize, f: impl FnOnce(&str) -> R) -> Option<R> {
        let start = self.line_starts.get(line)?;
        let end = self.line_end_offset(line)?.0;
        if let Some(text) = self.storage.borrow_range(start..end) {
            return Some(f(text));
        }
        if start == 0 && end == self.storage.len() {
            // A single-line document is already the requested row; cache it for repeated paints.
            return Some(self.with_text(f));
        }
        // A visible-row read must not rebuild the entire document after an edit.
        // Reuse a warm contiguous cache, otherwise materialize only this line.
        let cache = self.text_cache.borrow();
        if let Some(text) = cache.as_ref() {
            text.get(start..end).map(f)
        } else {
            drop(cache);
            Some(f(&self.storage.slice_to_string(start..end)))
        }
    }

    pub fn line_char_counts(&self) -> Vec<usize> {
        // Soft-wrap layout may scan every line after width changes. Count from
        // the materialized text cache so layout does not allocate one string per
        // line before it can rebuild display rows.
        self.with_text(|text| {
            (0..self.line_starts.len())
                .map(|line| {
                    let start = self.line_starts.get(line).unwrap();
                    let end = self
                        .line_starts
                        .get(line + 1)
                        .map(|next| next.saturating_sub(1))
                        .unwrap_or_else(|| text.len())
                        .max(start);
                    text.get(start..end)
                        .map(|line_text| line_text.chars().count())
                        .unwrap_or_default()
                })
                .collect()
        })
    }

    pub fn offset_to_line_col(&self, offset: BufferOffset) -> Result<LineCol, EditorError> {
        self.validate_offset(offset)?;
        let line = self.line_starts.line_for_offset(offset.0);
        Ok(LineCol::new(
            line,
            offset.0 - self.line_starts.get(line).unwrap(),
        ))
    }

    pub fn line_col_to_offset(&self, position: LineCol) -> Result<BufferOffset, EditorError> {
        let start = self
            .line_starts
            .get(position.line)
            .ok_or(EditorError::InvalidLine {
                line: position.line,
                line_count: self.line_count(),
            })?;
        let line_end = self
            .line_end_offset(position.line)
            .ok_or(EditorError::InvalidLine {
                line: position.line,
                line_count: self.line_count(),
            })?
            .0;
        let offset = start + position.column;
        if offset > line_end {
            return Err(EditorError::InvalidColumn {
                line: position.line,
                column: position.column,
                line_len: line_end - start,
            });
        }
        self.validate_offset(BufferOffset(offset))?;
        Ok(BufferOffset(offset))
    }

    pub fn line_start_offset(&self, line: usize) -> Option<BufferOffset> {
        self.line_starts.get(line).map(BufferOffset)
    }

    pub fn line_end_offset(&self, line: usize) -> Option<BufferOffset> {
        let start = self.line_starts.get(line)?;
        let next_start = self.line_starts.get(line + 1);
        let end = next_start
            .map(|next| next.saturating_sub(1))
            .unwrap_or_else(|| self.storage.len());
        Some(BufferOffset(end.max(start)))
    }

    pub fn next_grapheme_offset(&self, offset: BufferOffset) -> BufferOffset {
        if self.validate_offset(offset).is_err() || offset.0 >= self.storage.len() {
            return BufferOffset(self.storage.len());
        }
        self.grapheme_boundary(offset, true)
    }

    pub fn previous_grapheme_offset(&self, offset: BufferOffset) -> BufferOffset {
        if self.validate_offset(offset).is_err() || offset.0 == 0 {
            return BufferOffset::ZERO;
        }
        self.grapheme_boundary(offset, false)
    }

    fn grapheme_boundary(&self, offset: BufferOffset, forward: bool) -> BufferOffset {
        let at = if forward { offset.0 } else { offset.0 - 1 };
        let (piece, base) = self.storage.chunk_at(at);
        let step = |chunk: &str, start| {
            let mut cursor = GraphemeCursor::new(offset.0, self.len(), true);
            if forward {
                cursor.next_boundary(chunk, start)
            } else {
                cursor.prev_boundary(chunk, start)
            }
        };
        let mut result = step(piece, base);
        let mut radius = 32;
        loop {
            match result {
                Ok(boundary) => {
                    return BufferOffset(boundary.unwrap_or(if forward { self.len() } else { 0 }));
                }
                Err(GraphemeIncomplete::InvalidOffset) => unreachable!("caret outside its piece"),
                Err(_) => {
                    // A ZWJ and its preceding pictograph can be separate pieces.
                    // Retry with contiguous context, growing only for long clusters.
                    let mut start = offset.0.saturating_sub(radius);
                    let mut end = offset.0.saturating_add(radius).min(self.len());
                    while !self.storage.is_char_boundary(start) {
                        start -= 1;
                    }
                    while !self.storage.is_char_boundary(end) {
                        end += 1;
                    }
                    result = step(&self.storage.slice_to_string(start..end), start);
                    radius = radius.saturating_mul(2);
                }
            }
        }
    }

    pub fn apply_transaction(&mut self, transaction: EditTransaction) -> Result<(), EditorError> {
        self.apply_transaction_with_selections(transaction, None)
    }

    /// The first selection is the primary caret in each snapshot.
    pub fn apply_transaction_with_selections(
        &mut self,
        transaction: EditTransaction,
        selections: Option<(Vec<Selection>, Vec<Selection>)>,
    ) -> Result<(), EditorError> {
        if transaction.is_empty() {
            return Ok(());
        }
        let before_revision = self.content_revision;
        let after_revision = self.allocate_content_revision();
        let inverse = self.apply_edits_internal(transaction.into_edits())?;
        // Dirty tracking follows content revisions instead of the notification
        // version so undoing back to the saved content can clear the dirty flag.
        self.content_revision = after_revision;
        self.undo_stack.push(HistoryEntry {
            edits: inverse,
            selections: selections.map(Box::new),
            before_revision,
            after_revision,
        });
        self.redo_stack = History::default();
        Ok(())
    }

    /// Join adjacent platform keystrokes only. Pasting, IME commits, saves
    /// and explicit transactions remain independent undo boundaries.
    pub fn coalesce_keystroke(&mut self) {
        let n = self.undo_stack.entries.len();
        if n < 2 {
            return;
        }
        let a = &self.undo_stack.entries[n - 2];
        let b = &self.undo_stack.entries[n - 1];
        if a.after_revision == self.saved_revision || a.after_revision != b.before_revision {
            return;
        }
        let (Some(left), Some(right)) = (a.selections.as_deref(), b.selections.as_deref()) else {
            return;
        };
        if left.1 != right.0 || left.1.len() != 1 || !left.1[0].is_caret() {
            return;
        }
        let ([first], [second]) = (&a.edits[..], &b.edits[..]) else {
            return;
        };
        let edit = if first.replacement.is_empty()
            && second.replacement.is_empty()
            && first.range.end == second.range.start
        {
            TextEdit::new(TextRange::new(first.range.start, second.range.end), "")
        } else if first.range.is_empty()
            && second.range.is_empty()
            && first.replacement.slices().len() < 64
        {
            let slices = if first.range.start == second.range.start {
                [first.replacement.slices(), second.replacement.slices()]
            } else if first.range.start.0 == second.range.start.0 + second.replacement.len() {
                [second.replacement.slices(), first.replacement.slices()]
            } else {
                return;
            };
            TextEdit::with_shared_text(
                second.range,
                crate::SharedText::from_slices(slices.concat()),
            )
        } else {
            return;
        };
        let b = self.undo_stack.pop().unwrap();
        let mut a = self.undo_stack.pop().unwrap();
        a.edits[0] = edit;
        a.after_revision = b.after_revision;
        a.selections.as_mut().unwrap().1 = b.selections.unwrap().1;
        self.undo_stack.push(a);
    }

    pub fn replace_selection(
        &mut self,
        selection: Selection,
        replacement: impl Into<String>,
    ) -> Result<Selection, EditorError> {
        let range = selection.range();
        let replacement = replacement.into();
        let caret = BufferOffset(range.start.0 + replacement.len());
        self.apply_transaction(EditTransaction::single(TextEdit::new(range, replacement)))?;
        Ok(Selection::caret(caret))
    }

    pub fn history_edits(&self, redo: bool) -> Option<&[TextEdit]> {
        let history = if redo {
            &self.redo_stack
        } else {
            &self.undo_stack
        };
        Some(&history.last()?.edits)
    }

    pub fn selections_after_undo(&self) -> Option<&[Selection]> {
        Some(&self.redo_stack.last()?.selections.as_ref()?.0)
    }

    pub fn selections_after_redo(&self) -> Option<&[Selection]> {
        Some(&self.undo_stack.last()?.selections.as_ref()?.1)
    }

    pub fn undo(&mut self) -> Result<bool, EditorError> {
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(false);
        };
        let redo = self.apply_edits_internal(entry.edits)?;
        // Undo restores the exact content revision that existed before the
        // transaction. This keeps dirty state independent from stack movement.
        self.content_revision = entry.before_revision;
        self.redo_stack.push(HistoryEntry {
            edits: redo,
            selections: entry.selections,
            before_revision: entry.before_revision,
            after_revision: entry.after_revision,
        });
        Ok(true)
    }

    pub fn redo(&mut self) -> Result<bool, EditorError> {
        let Some(entry) = self.redo_stack.pop() else {
            return Ok(false);
        };
        let undo = self.apply_edits_internal(entry.edits)?;
        // Redo returns to the transaction's original after-revision instead of
        // minting a new one, preserving save/dirty parity with the first edit.
        self.content_revision = entry.after_revision;
        self.undo_stack.push(HistoryEntry {
            edits: undo,
            selections: entry.selections,
            before_revision: entry.before_revision,
            after_revision: entry.after_revision,
        });
        Ok(true)
    }

    fn allocate_content_revision(&mut self) -> u64 {
        let revision = self.next_content_revision;
        self.next_content_revision = self.next_content_revision.saturating_add(1);
        revision
    }

    fn apply_edits_internal(&mut self, edits: Vec<TextEdit>) -> Result<Vec<TextEdit>, EditorError> {
        let edits = normalize_edits_for_storage(edits, &self.storage)?;
        if let Some(changes) = &mut self.changes {
            changes.push(BufferChange {
                before_version: self.version,
                after_version: self.version.saturating_add(1),
                replacements: edits
                    .iter()
                    .map(|edit| (edit.range.as_range(), edit.replacement.len()))
                    .collect(),
            });
        }
        let mut delta: isize = 0;

        for edit in &edits {
            delta += edit.replacement.len() as isize - edit.range.len() as isize;
        }

        let new_len = apply_delta(self.len(), delta)?;
        self.line_starts.update(&edits, new_len);

        // Invalidate optional contiguous consumers without rebuilding text for shared readers.
        *self.text_cache.borrow_mut() = None;
        let inverse = self.storage.replace_batch(&edits, new_len);
        let points = self.utf16.get_mut();
        if !points.is_empty() {
            let mut first = points.partition_point(|p| p.0 <= edits[0].range.start.0) - 1;
            // Repeatedly appending at EOF must not add a checkpoint per key.
            if first > 0 && points[first].0 - points[first - 1].0 < 4093 {
                first -= 1;
            }
            let last = points
                .partition_point(|p| p.0 <= edits.last().unwrap().range.end.0)
                .min(points.len() - 1);
            let end = points[last].0.saturating_add_signed(delta);
            let updated = utf16_points(&self.storage, points[first], end);
            let unit_delta = updated.last().unwrap().1 as isize - points[last].1 as isize;
            for point in &mut points[last + 1..] {
                point.0 = point.0.saturating_add_signed(delta);
                point.1 = point.1.saturating_add_signed(unit_delta);
            }
            points.splice(first..=last, updated);
        }
        self.version = self.version.saturating_add(1);
        Ok(inverse)
    }

    fn validate_offset(&self, offset: BufferOffset) -> Result<(), EditorError> {
        if offset.0 > self.storage.len() {
            return Err(EditorError::OffsetOutOfBounds {
                offset: offset.0,
                len: self.storage.len(),
            });
        }
        if !self.storage.is_char_boundary(offset.0) {
            return Err(EditorError::InvalidUtf8Boundary { offset: offset.0 });
        }
        Ok(())
    }

    fn validate_range(&self, range: TextRange) -> Result<(), EditorError> {
        self.validate_offset(range.start)?;
        self.validate_offset(range.end)?;
        if range.start > range.end {
            return Err(EditorError::InvalidRange {
                start: range.start.0,
                end: range.end.0,
            });
        }
        Ok(())
    }
}

fn utf16_points(
    storage: &PieceTableTextBuffer,
    first: (usize, usize),
    end: usize,
) -> Vec<(usize, usize)> {
    let mut points = vec![first];
    let (mut byte, mut units) = first;
    while byte < end {
        let (chunk, start) = storage.chunk_at(byte);
        let tail = &chunk[byte - start..];
        let n = tail.floor_char_boundary((end - byte).min(4096).min(tail.len()));
        units += tail[..n].encode_utf16().count();
        byte += n;
        if byte == end || byte - points.last().unwrap().0 >= 4093 {
            points.push((byte, units));
        }
    }
    points
}

fn normalize_edits_for_storage(
    edits: Vec<TextEdit>,
    storage: &PieceTableTextBuffer,
) -> Result<Vec<TextEdit>, EditorError> {
    let mut edits = edits;
    edits.sort_by(|left, right| {
        left.range
            .start
            .cmp(&right.range.start)
            .then_with(|| left.range.end.cmp(&right.range.end))
    });

    let mut previous_end = BufferOffset::ZERO;
    for edit in &edits {
        for offset in [edit.range.start, edit.range.end] {
            if offset.0 > storage.len() {
                return Err(EditorError::OffsetOutOfBounds {
                    offset: offset.0,
                    len: storage.len(),
                });
            }
        }
        if edit.range.start > edit.range.end {
            return Err(EditorError::InvalidRange {
                start: edit.range.start.0,
                end: edit.range.end.0,
            });
        }
        if edit.range.start < previous_end {
            return Err(EditorError::OverlappingEdits {
                offset: edit.range.start.0,
            });
        }
        previous_end = edit.range.end;
    }

    // Ordered boundaries share one forward walk, including undo on highly fragmented text.
    if let [edit] = edits.as_slice() {
        for offset in [edit.range.start.0, edit.range.end.0] {
            if !storage.is_char_boundary(offset) {
                return Err(EditorError::InvalidUtf8Boundary { offset });
            }
        }
        return Ok(edits);
    }
    let mut chunks = storage.chunks();
    let mut chunk = chunks.next().unwrap_or_default();
    let mut chunk_start = 0;
    for offset in edits
        .iter()
        .flat_map(|edit| [edit.range.start.0, edit.range.end.0])
    {
        while offset > chunk_start + chunk.len() {
            chunk_start += chunk.len();
            chunk = chunks
                .next()
                .expect("validated offset has a containing piece");
        }
        if !chunk.is_char_boundary(offset - chunk_start) {
            return Err(EditorError::InvalidUtf8Boundary { offset });
        }
    }
    Ok(edits)
}

fn apply_delta(offset: usize, delta: isize) -> Result<usize, EditorError> {
    match delta.cmp(&0) {
        Ordering::Less => offset
            .checked_sub(delta.unsigned_abs())
            .ok_or(EditorError::EditDeltaOverflow),
        Ordering::Equal => Ok(offset),
        Ordering::Greater => offset
            .checked_add(delta as usize)
            .ok_or(EditorError::EditDeltaOverflow),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cursor;

    #[test]
    fn unused_add_text_is_reclaimed_without_losing_history_or_snapshots() {
        let mut buffer = TextBuffer::new("base");
        let middle = "你".repeat(1024);
        let inserted = format!("left{middle}right");
        buffer
            .replace_selection(Selection::caret(BufferOffset(4)), &inserted)
            .unwrap();
        let snapshot = buffer.clone();
        let shared = buffer.shared_snapshot();
        assert!(Arc::ptr_eq(
            &shared.storage.original,
            &buffer.storage.original
        ));
        assert!(shared.storage.add[0].same_allocation(&buffer.storage.add[0]));
        buffer
            .replace_selection(
                Selection::new(BufferOffset(8), BufferOffset(8 + middle.len())),
                "",
            )
            .unwrap();
        assert_eq!(buffer.text(), "baseleftright");
        assert!(shared.storage.add[0].same_allocation(&buffer.storage.add[0]));
        assert_eq!(
            buffer.undo_stack.last().unwrap().edits[0]
                .replacement
                .chunks()
                .next()
                .unwrap()
                .as_ptr(),
            shared.storage.add[0].text().as_ptr().wrapping_add(4),
        );
        buffer
            .replace_selection(Selection::caret(BufferOffset(8)), "!")
            .unwrap();
        assert_eq!(buffer.text(), "baseleft!right");
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "baseleftright");
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), format!("baseleft{middle}right"));
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "base");
        assert_eq!(buffer.storage.add.capacity(), 0);
        assert_eq!(snapshot.text(), format!("baseleft{middle}right"));
        assert_eq!(
            shared.with_text(str::to_owned),
            format!("baseleft{middle}right")
        );
        buffer.redo().unwrap();
        buffer.redo().unwrap();
        buffer.redo().unwrap();
        assert_eq!(buffer.text(), "baseleft!right");
    }

    #[test]
    fn deleted_original_ranges_release_storage_without_losing_undo_or_snapshots() {
        let source: Arc<str> = format!("left{}right", "中".repeat(1024)).into();
        let mut buffer = TextBuffer::new(source.clone());
        assert!(Arc::ptr_eq(&source, &buffer.text_snapshot()));
        let end = source.len() - 5;
        buffer
            .replace_selection(Selection::new(BufferOffset(4), BufferOffset(end)), "")
            .unwrap();
        assert_eq!(buffer.text(), "leftright");
        assert!(Arc::ptr_eq(&source, &buffer.storage.original));
        let snapshot = buffer.text_snapshot();
        drop(source);
        buffer
            .replace_selection(Selection::caret(BufferOffset(4)), "!")
            .unwrap();
        assert_eq!(buffer.storage.original.len(), 4 + 3 * 1024 + 5);
        assert_eq!(buffer.text(), "left!right");
        assert_eq!(snapshot.as_ref(), "leftright");
        buffer.undo().unwrap();
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), format!("left{}right", "中".repeat(1024)));
        buffer.redo().unwrap();
        buffer.redo().unwrap();
        assert_eq!(buffer.text(), "left!right");
        buffer
            .replace_selection(
                Selection::new(BufferOffset(0), BufferOffset(buffer.len())),
                "new",
            )
            .unwrap();
        assert_eq!(buffer.storage.original.len(), 0);
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "left!right");
    }

    #[test]
    fn immutable_text_is_shared_while_edits_and_undo_stay_independent() {
        let mut buffer = TextBuffer::new("alpha\nbeta");
        let original = buffer.storage.original.as_ptr();
        assert_eq!(buffer.with_text(|text| text.as_ptr()), original);
        let initial_snapshot = buffer.clone();
        assert_eq!(initial_snapshot.storage.original.as_ptr(), original);
        buffer
            .apply_transaction(EditTransaction::single(TextEdit::new(
                TextRange::new(BufferOffset(6), BufferOffset(10)),
                "gamma",
            )))
            .unwrap();
        assert_eq!(buffer.text(), "alpha\ngamma");
        let edited_snapshot = buffer.clone();
        assert_eq!(
            buffer.with_text(|text| text.as_ptr()),
            edited_snapshot.with_text(|text| text.as_ptr())
        );
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "alpha\nbeta");
        assert!(!buffer.is_dirty());
        buffer.redo().unwrap();
        assert_eq!(buffer.text(), "alpha\ngamma");
        assert_eq!(initial_snapshot.text(), "alpha\nbeta");
        assert_eq!(edited_snapshot.text(), "alpha\ngamma");
    }

    #[test]
    fn unicode_line_index_preserves_byte_columns_and_empty_final_lines() {
        for (source, lines, char_counts, positions) in [
            (
                "aé\n你b\nlast",
                vec!["aé", "你b", "last"],
                vec![2, 2, 4],
                vec![(3, 0, 3), (4, 1, 0), (7, 1, 3)],
            ),
            (
                "aé\n你b\n",
                vec!["aé", "你b", ""],
                vec![2, 2, 0],
                vec![(9, 2, 0)],
            ),
        ] {
            let buffer = TextBuffer::new(source);
            assert_eq!(buffer.line_char_counts(), char_counts, "{source:?}");
            assert_eq!(
                (0..buffer.line_count())
                    .map(|line| buffer.line_text(line).unwrap())
                    .collect::<Vec<_>>(),
                lines
            );
            for (offset, line, column) in positions {
                assert_eq!(
                    buffer.offset_to_line_col(BufferOffset(offset)).unwrap(),
                    LineCol::new(line, column)
                );
                assert_eq!(
                    buffer
                        .line_col_to_offset(LineCol::new(line, column))
                        .unwrap(),
                    BufferOffset(offset)
                );
            }
        }
    }

    #[test]
    fn visible_line_reads_follow_edits_without_materializing_the_document() {
        let mut buffer = TextBuffer::new("alpha\n你b\nlast");
        assert_eq!(
            buffer.with_line_text(1, str::to_string),
            Some("你b".to_string())
        );
        buffer
            .apply_transaction(EditTransaction::single(TextEdit::new(
                TextRange::new(BufferOffset(6), BufferOffset(9)),
                "世",
            )))
            .unwrap();
        assert_eq!(
            buffer.with_line_text(1, str::to_string),
            Some("世b".to_string())
        );
        assert!(
            buffer.text_cache.borrow().is_none(),
            "reading one row rebuilt the full document"
        );
        buffer.undo().unwrap();
        assert_eq!(
            buffer.with_line_text(1, str::to_string),
            Some("你b".to_string())
        );
        buffer.redo().unwrap();
        assert_eq!(
            buffer.with_line_text(1, str::to_string),
            Some("世b".to_string())
        );
        assert_eq!(buffer.with_line_text(99, str::len), None);
    }

    #[test]
    fn indexed_edits_keep_unicode_and_lines_across_block_boundaries() {
        let mut buffer = TextBuffer::new("中\n".repeat(4096));
        assert_eq!(buffer.utf16_offset(buffer.len()), 8192);
        let snapshot = buffer.shared_snapshot();
        buffer
            .replace_selection(Selection::caret(BufferOffset(4096)), "🙂\n")
            .unwrap();
        assert_eq!(buffer.line_start_offset(1025), Some(BufferOffset(4101)));
        assert_eq!(buffer.byte_offset_for_utf16(2049), 4096);
        assert_eq!(buffer.utf16_offset(4101), 2051);
        assert_eq!(buffer.line_start_offset(4097), Some(BufferOffset(16389)));
        buffer
            .replace_selection(Selection::new(BufferOffset(4), BufferOffset(4101)), "a\n")
            .unwrap();
        assert_eq!(buffer.line_text(1).as_deref(), Some("a"));
        assert_eq!(buffer.line_start_offset(2), Some(BufferOffset(6)));
        assert_eq!(buffer.utf16_offset(buffer.len()), 6148);
        buffer.undo().unwrap();
        buffer.undo().unwrap();
        assert_eq!(buffer.line_start_offset(4096), Some(BufferOffset(16384)));
        assert_eq!(buffer.byte_offset_for_utf16(8192), 16384);
        assert_eq!(
            snapshot.with_text(|text| text.matches("中\n").count()),
            4096
        );
    }

    #[test]
    fn moves_by_grapheme_boundaries() {
        let buffer = TextBuffer::new("a🇨🇳é");
        let after_a = buffer.next_grapheme_offset(BufferOffset(0));
        let after_flag = buffer.next_grapheme_offset(after_a);
        let end = buffer.next_grapheme_offset(after_flag);

        assert_eq!(after_a, BufferOffset(1));
        let text = buffer.text();
        assert_eq!(&text[after_a.0..after_flag.0], "🇨🇳");
        assert_eq!(&text[after_flag.0..end.0], "é");
        assert_eq!(buffer.previous_grapheme_offset(end), after_flag);
        let mut pieces = TextBuffer::new("👩💻");
        pieces
            .replace_selection(Selection::caret(BufferOffset(4)), "\u{200d}")
            .unwrap();
        assert_eq!(
            pieces.next_grapheme_offset(BufferOffset(0)),
            BufferOffset(11)
        );
        assert_eq!(
            pieces.previous_grapheme_offset(BufferOffset(11)),
            BufferOffset(0)
        );
        assert_eq!(pieces.grapheme_column(BufferOffset(11)), Some(1));
    }

    #[test]
    fn bounded_reads_preserve_unicode_without_retaining_a_full_text_copy() {
        let mut buffer = TextBuffer::new("a🚀你\r\né\nend");
        buffer
            .replace_selection(Selection::caret(BufferOffset(5)), "🙂")
            .unwrap();
        assert_eq!(buffer.utf16_offset(9), 5);
        assert_eq!(buffer.utf16_offset(8), 3);
        assert_eq!(buffer.byte_offset_for_utf16(2), 1);
        assert_eq!(buffer.byte_offset_for_utf16(4), 5);
        assert_eq!(buffer.byte_offset_for_utf16(5), 9);
        assert_eq!(buffer.slice_utf16(1..6), "🚀🙂你");
        assert_eq!(
            buffer.next_grapheme_offset(BufferOffset(12)),
            BufferOffset(14)
        );
        assert_eq!(
            buffer.previous_grapheme_offset(BufferOffset(14)),
            BufferOffset(12)
        );
        assert_eq!(
            buffer.next_grapheme_offset(BufferOffset(14)),
            BufferOffset(17)
        );
        assert_eq!(
            buffer.previous_grapheme_offset(BufferOffset(17)),
            BufferOffset(14)
        );
        assert_eq!(
            buffer.find_all("你\r\né", crate::FindOptions::default())[0]
                .range
                .as_range(),
            9..17
        );
        assert!(buffer.with_temporary_text(|text| text.ends_with("\nend")));
        assert!(
            buffer.text_cache.borrow().is_none(),
            "bounded read retained the full document"
        );
    }

    #[test]
    fn multiline_transactions_keep_line_indexes_and_saved_state_through_undo_redo() {
        for (initial, edits, expected, lines) in [
            (
                "one\ntwo\nthree",
                vec![(4, 7, "2\nII")],
                "one\n2\nII\nthree",
                vec!["one", "2", "II", "three"],
            ),
            (
                "alpha\nbravo\ncharlie\ndelta",
                vec![(8, 20, "R\nS\nT\n")],
                "alpha\nbrR\nS\nT\ndelta",
                vec!["alpha", "brR", "S", "T", "delta"],
            ),
            (
                "alpha\nbeta\ngamma",
                vec![(0, 5, "A"), (11, 11, "B2\n")],
                "A\nbeta\nB2\ngamma",
                vec!["A", "beta", "B2", "gamma"],
            ),
            (
                "ab",
                vec![(1, 1, "X"), (1, 1, "你\n"), (1, 2, "Z")],
                "aX你\nZ",
                vec!["aX你", "Z"],
            ),
            (
                "aé\n你z",
                vec![(8, 8, "!\n"), (1, 3, ""), (4, 7, "🙂")],
                "a\n🙂z!\n",
                vec!["a", "🙂z!", ""],
            ),
            (
                "abcd",
                vec![(0, 2, ""), (2, 2, "X\n"), (2, 4, "")],
                "X\n",
                vec!["X", ""],
            ),
            (
                "",
                vec![(0, 0, "a"), (0, 0, "\n中")],
                "a\n中",
                vec!["a", "中"],
            ),
        ] {
            let mut buffer = TextBuffer::new(initial);
            buffer.mark_saved();
            let transaction = EditTransaction::new(
                edits
                    .into_iter()
                    .map(|(start, end, text)| {
                        TextEdit::new(TextRange::new(BufferOffset(start), BufferOffset(end)), text)
                    })
                    .collect(),
            );
            buffer.apply_transaction(transaction).unwrap();
            assert_eq!(buffer.text(), expected, "{initial}");
            assert!(buffer.is_dirty());
            assert_eq!(
                (0..buffer.line_count())
                    .map(|line| buffer.line_text(line).unwrap())
                    .collect::<Vec<_>>(),
                lines
            );
            assert_eq!(
                buffer
                    .offset_to_line_col(BufferOffset(buffer.len()))
                    .unwrap(),
                LineCol::new(lines.len() - 1, lines.last().unwrap().len())
            );
            assert!(buffer.undo().unwrap());
            assert_eq!(buffer.text(), initial);
            assert!(!buffer.is_dirty());
            assert!(buffer.redo().unwrap());
            assert_eq!(buffer.text(), expected);
            assert!(buffer.is_dirty());
        }
    }

    #[test]
    fn cross_piece_undo_shares_deleted_text_and_restores_lines_and_revision() {
        let mut buffer = TextBuffer::new("ab\ncd");
        buffer
            .replace_selection(Selection::caret(BufferOffset(1)), "é")
            .unwrap();
        buffer
            .replace_selection(Selection::caret(BufferOffset(5)), "🙂\n")
            .unwrap();
        buffer.mark_saved();
        let snapshot = buffer.shared_snapshot();
        let source_pointers: Vec<_> = snapshot.chunks().skip(1).map(str::as_ptr).collect();
        buffer.track_changes(true);
        buffer
            .replace_selection(Selection::new(BufferOffset(1), BufferOffset(11)), "")
            .unwrap();
        assert_eq!(buffer.text(), "ad");
        let deleted = &buffer.undo_stack.last().unwrap().edits[0].replacement;
        assert_eq!(
            deleted.chunks().collect::<Vec<_>>(),
            ["é", "b\n", "🙂\n", "c"]
        );
        assert_eq!(
            deleted.chunks().map(str::as_ptr).collect::<Vec<_>>(),
            source_pointers
        );
        assert_eq!(buffer.take_changes()[0].replacements, [(1..11, 0)]);
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "aéb\n🙂\ncd");
        assert_eq!(
            (0..buffer.line_count())
                .map(|line| buffer.line_text(line).unwrap())
                .collect::<Vec<_>>(),
            ["aéb", "🙂", "cd"]
        );
        assert!(!buffer.is_dirty());
        assert_eq!(buffer.take_changes()[0].replacements, [(1..1, 10)]);
        buffer.redo().unwrap();
        assert_eq!(buffer.text(), "ad");
        assert_eq!(buffer.line_count(), 1);
        assert!(buffer.is_dirty());
        assert_eq!(buffer.take_changes()[0].replacements, [(1..11, 0)]);
        assert_eq!(snapshot.with_text(str::to_owned), "aéb\n🙂\ncd");
    }

    #[test]
    fn rejects_overlapping_or_invalid_edits() {
        let mut buffer = TextBuffer::new("abcdef");

        let error = buffer
            .apply_transaction(EditTransaction::new(vec![
                TextEdit::new(TextRange::new(BufferOffset(1), BufferOffset(4)), "x"),
                TextEdit::new(TextRange::new(BufferOffset(3), BufferOffset(5)), "y"),
            ]))
            .unwrap_err();

        assert_eq!(error, EditorError::OverlappingEdits { offset: 3 });
        assert_eq!(buffer.text(), "abcdef");

        let mut unicode_buffer = TextBuffer::new("éx");
        let error = unicode_buffer
            .apply_transaction(EditTransaction::single(TextEdit::insert(
                BufferOffset(1),
                "x",
            )))
            .unwrap_err();
        assert_eq!(error, EditorError::InvalidUtf8Boundary { offset: 1 });
        unicode_buffer
            .replace_selection(Selection::caret(BufferOffset(0)), "abc")
            .unwrap();
        let error = unicode_buffer
            .apply_transaction(EditTransaction::new(vec![
                TextEdit::new(TextRange::new(BufferOffset(0), BufferOffset(3)), ""),
                TextEdit::insert(BufferOffset(4), "invalid"),
            ]))
            .unwrap_err();
        assert_eq!(error, EditorError::InvalidUtf8Boundary { offset: 4 });
        assert_eq!(unicode_buffer.text(), "abcéx");
        unicode_buffer.undo().unwrap();
        assert_eq!(unicode_buffer.text(), "éx");
    }

    #[test]
    fn replaces_selection_and_returns_new_caret() {
        let mut buffer = TextBuffer::new("hello world");
        let selection = Selection::new(BufferOffset(6), BufferOffset(11));

        let next_selection = buffer.replace_selection(selection, "OxideTerm").unwrap();

        assert_eq!(buffer.text(), "hello OxideTerm");
        assert_eq!(next_selection, Selection::caret(BufferOffset(15)));
    }

    #[test]
    fn cursor_extends_and_collapses_selection() {
        let buffer = TextBuffer::new("你a");
        let mut cursor = Cursor::new(BufferOffset(0));

        cursor.move_right(&buffer, true);
        assert_eq!(
            cursor.selection(),
            Selection::new(BufferOffset(0), BufferOffset(3))
        );

        cursor.move_right(&buffer, false);
        assert_eq!(cursor.selection(), Selection::caret(BufferOffset(3)));

        cursor.move_left(&buffer, false);
        assert_eq!(cursor.selection(), Selection::caret(BufferOffset(0)));

        cursor.set_selection(Selection::new(BufferOffset(4), BufferOffset(0)));
        cursor.move_right(&buffer, false);
        assert_eq!(cursor.selection(), Selection::caret(BufferOffset(4)));
    }
}
