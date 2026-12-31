// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only
//! Storage contracts for lossless history reads without materializing writable cells.
use std::fmt::Debug;

use crate::grid::GridCell;
use crate::screen::cell::Flags;

pub trait CellView<T>: Copy + PartialEq {
    fn is_graphics_placeholder(&self) -> bool { false }
    fn flags(&self) -> &Flags;
    fn is_empty(&self) -> bool;
    fn into_owned(self) -> T;
}

impl<T: GridCell> CellView<T> for &T {
    fn flags(&self) -> &Flags {
        T::flags(self)
    }
    fn is_empty(&self) -> bool {
        T::is_empty(self)
    }
    fn into_owned(self) -> T {
        self.clone()
    }
}

/// Position within a history row. Readers own this state; history remains immutable.
#[derive(Default, Clone, Copy, Debug)]
pub struct HistoryCursor {
    pub(crate) column: usize,
    pub(crate) byte: usize,
    pub(crate) run: usize,
}

pub trait HistoryStorage<T: GridCell>: Clone + Debug {
    type Iter<'a>: DoubleEndedIterator<Item = T::View<'a>> + ExactSizeIterator
    where
        Self: 'a,
        T: 'a;
    fn encode(cells: &[T], reuse: Option<Self>) -> Option<Self>;
    // Cell types with a smaller writable representation can recycle it across scrolls.
    fn spare() -> Option<Self> { None }
    // Only independent, unstyled text may be pooled. Other representations
    // keep their own storage and all original attributes.
    fn archive_text(&self) -> Option<(&str, bool)> { None }
    fn into_page(self) -> Option<std::sync::Arc<std::sync::OnceLock<String>>> { None }
    fn pack_cells(_cells: &[T], _out: &mut super::PageWriter) -> Option<Self> { None }
    fn pack_page(&self, _occ: usize, _out: &mut super::PageWriter) -> Option<Self> { None }
    fn screen(_columns: usize) -> Option<Self> { None }
    fn screen_from_cells(_cells: &[T]) -> Option<Self> { None }
    fn reset_screen(&mut self, _occ: usize, _template: &T) {}
    fn pack_screen(&self, _occ: usize, _reuse: Option<Self>) -> Option<Self> { None }
    fn dense_fallback(_cells: &[T]) -> Option<Self> { None }
    fn is_dense_fallback(&self) -> bool { false }
    fn iter_cells(&self) -> Self::Iter<'_>;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool { self.len() == 0 }
    fn bytes(&self) -> usize;
    fn cell(&self, index: usize) -> T::View<'_>;
    fn cell_with_cursor(&self, index: usize, _: &mut HistoryCursor) -> T::View<'_> {
        self.cell(index)
    }
    /// Materialize a stored span for editing or reflow, with one destination allocation.
    fn decode(&self, range: std::ops::Range<usize>) -> Vec<T> {
        let mut cursor = HistoryCursor::default();
        range
            .map(|i| self.cell_with_cursor(i, &mut cursor).into_owned())
            .collect()
    }
    /// One byte per stored column, without NULs, wide cells or combining characters.
    fn ascii_prefix(&self) -> Option<&str> {
        None
    }
    fn truncate(&mut self, len: usize);
    fn extend_tail(&mut self, len: usize);
    fn push(&mut self, value: T) -> bool;
}

pub struct CellIter<'a, T: GridCell>(pub(crate) std::slice::Iter<'a, T>);

impl<'a, T: GridCell> Iterator for CellIter<'a, T> {
    type Item = T::View<'a>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(T::view)
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth(n).map(T::view)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl<T: GridCell> DoubleEndedIterator for CellIter<'_, T> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        self.0.next_back().map(T::view)
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.0.nth_back(n).map(T::view)
    }
}
impl<T: GridCell> ExactSizeIterator for CellIter<'_, T> {}

// Generic grid users can retain their original cell representation; packing is cell-specific.
impl<T: GridCell> HistoryStorage<T> for Vec<T> {
    type Iter<'a>
        = CellIter<'a, T>
    where
        T: 'a;
    fn iter_cells(&self) -> Self::Iter<'_> {
        CellIter(self.as_slice().iter())
    }
    fn encode(_: &[T], _: Option<Self>) -> Option<Self> {
        None
    }
    fn len(&self) -> usize {
        Vec::len(self)
    }
    fn bytes(&self) -> usize {
        self.capacity() * std::mem::size_of::<T>() + std::mem::size_of::<Self>()
    }
    fn cell(&self, index: usize) -> T::View<'_> {
        self[index].view()
    }
    fn truncate(&mut self, len: usize) {
        Vec::truncate(self, len);
    }
    fn extend_tail(&mut self, len: usize) {
        self.resize(len, self.last().unwrap().clone());
    }
    fn push(&mut self, value: T) -> bool {
        Vec::push(self, value);
        true
    }
}
