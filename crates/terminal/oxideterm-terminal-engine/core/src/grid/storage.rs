// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use std::cmp::max;
use std::collections::VecDeque;
use std::mem;
use std::ops::{Index, IndexMut};
use std::sync::OnceLock;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use super::{GridCell, Row, row::RowData};
use crate::index::Line;

// A short session should not reserve an archive page on its first scroll.
const INITIAL_CACHE_SIZE: usize = 32;

// A mutable row borrow may even replace the whole row. Charge its final capacity
// on the next exclusive access, or read the outstanding delta during a sample.
#[derive(Debug, Default)]
struct HeapSample {
    total: usize,
    borrowed: Option<(usize, usize)>,
}

impl HeapSample {
    fn current<T: GridCell>(&self, rows: &VecDeque<Row<T>>) -> usize {
        match self.borrowed {
            Some((index, before)) => self.total - before + rows[index].heap_bytes(),
            None => self.total,
        }
    }
}

/// Scrolling moves only the logical origin. When growing a wrapped ring,
/// VecDeque shifts the shorter side instead of rotating the entire history.
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Storage<T: GridCell> {
    inner: VecDeque<Row<T>>,
    #[cfg_attr(feature = "serde", serde(skip))]
    sample: OnceLock<HeapSample>,

    /// Starting point for the storage of rows.
    ///
    /// This value represents the starting line offset within the ring buffer. The value of this
    /// offset may be larger than the `len` itself, and will wrap around to the start to form the
    /// ring buffer. It represents the bottommost line of the terminal.
    zero: usize,

    /// Number of visible lines.
    visible_lines: usize,

    /// Total number of lines currently active in the terminal (scrollback + visible)
    ///
    /// Shrinking this length allows reducing the number of lines in the scrollback buffer without
    /// having to truncate the raw `inner` buffer.
    /// As long as `len` is bigger than `inner`, it is also possible to grow the scrollback buffer
    /// without any additional insertions.
    len: usize,
}

impl<T: GridCell> Clone for Storage<T> {
    fn clone(&self) -> Self {
        // Cloned vectors need not have the source allocation's spare capacity.
        Self {
            inner: self.inner.clone(),
            sample: OnceLock::new(),
            visible_lines: self.visible_lines,
            zero: self.zero,
            len: self.len,
        }
    }
}

impl<T: GridCell> PartialEq for Storage<T> {
    fn eq(&self, other: &Self) -> bool {
        // Both storage buffers need to be truncated and zeroed.
        assert_eq!(self.zero, 0);
        assert_eq!(other.zero, 0);

        self.inner == other.inner && self.len == other.len
    }
}

impl<T: GridCell> Storage<T> {
    #[cfg(feature = "serde")]
    pub(super) fn restore_visible_lines(&mut self, lines: usize) -> bool {
        if self.visible_lines != lines && self.visible_lines.checked_add(1) != Some(lines) {
            return false;
        }
        self.visible_lines = lines;
        true
    }

    #[inline]
    pub fn with_capacity(visible_lines: usize, columns: usize) -> Storage<T>
    where
        T: Default,
    {
        // Initialize visible lines; the scrollback buffer is initialized dynamically.
        let mut inner = VecDeque::with_capacity(visible_lines);
        inner.resize_with(visible_lines, || Row::new(columns));

        Storage { inner, sample: OnceLock::new(), zero: 0, visible_lines, len: visible_lines }
    }

    /// Increase the number of lines in the buffer.
    #[inline]
    pub fn grow_visible_lines(&mut self, next: usize)
    where
        T: Default,
    {
        // Number of lines the buffer needs to grow.
        let additional_lines = next - self.visible_lines;

        let columns = self[Line(0)].len();
        self.initialize(additional_lines, columns);

        // Update visible lines.
        self.visible_lines = next;
    }

    /// Decrease the number of lines in the buffer.
    #[inline]
    pub fn shrink_visible_lines(&mut self, next: usize) {
        // Shrink the size without removing any lines.
        let shrinkage = self.visible_lines - next;
        self.shrink_lines(shrinkage);

        // Update visible lines.
        self.visible_lines = next;
    }

    /// Shrink the number of lines in the buffer.
    #[inline]
    pub fn shrink_lines(&mut self, shrinkage: usize) {
        self.len -= shrinkage;

        // Free memory.
        if self.inner.len() > self.len + super::archive::PAGE_ROWS * 2 {
            self.truncate();
        }
    }

    /// Truncate the invisible elements from the raw buffer.
    #[inline]
    pub fn truncate(&mut self) {
        self.rezero();

        if let Some(sample) = self.sample.get_mut() {
            sample.total -= self.inner.range(self.len..).map(Row::heap_bytes).sum::<usize>();
        }
        self.inner.truncate(self.len);
    }

    /// Release excess outer row-slot capacity after an explicit history purge or
    /// scrollback limit reduction without reallocating during normal scrolling.
    #[inline]
    pub fn shrink_capacity(&mut self) {
        self.truncate();
        self.inner.shrink_to_fit();
    }

    /// Dynamically grow the storage buffer at runtime.
    #[inline]
    pub fn initialize(&mut self, additional_rows: usize, columns: usize)
    where
        T: Default,
    {
        if self.len + additional_rows > self.inner.len() {
            self.rezero();

            let old_len = self.inner.len();
            let history = old_len.saturating_sub(self.visible_lines);
            let growth = history.clamp(INITIAL_CACHE_SIZE, super::archive::PAGE_ROWS);
            // The archive detaches a page once the ring reaches two pages. Allow
            // one viewport of overshoot for a batch crossing that threshold.
            let hot_limit = super::archive::PAGE_ROWS * 2 + self.visible_lines;
            let target = if history < hot_limit {
                self.visible_lines + (history + growth).min(hot_limit)
            } else {
                old_len + growth
            };
            let realloc_size = max(self.len + additional_rows, target);
            if history < hot_limit {
                self.inner.reserve_exact(realloc_size - old_len);
            }
            self.inner.resize_with(realloc_size, || Row::spare(columns));
            if let Some(sample) = self.sample.get_mut() {
                sample.total += self.inner.range(old_len..).map(Row::heap_bytes).sum::<usize>();
            }
        }

        self.len += additional_rows;
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Swap complete rows, including their source identities.
    pub fn swap(&mut self, a: Line, b: Line) {
        let a = self.compute_index(a);
        let b = self.compute_index(b);
        self.settle_borrow();
        self.inner.swap(a, b);
    }

    #[inline]
    pub fn compact_history<D>(&mut self, history: Line, screen: Line, template: &T,
        pack: impl FnOnce(&mut Row<T>, Option<T::History>) -> Option<(RowData<T>, usize)>)
    where T: crate::screen::cell::ResetDiscriminant<D>, D: PartialEq {
        let a = self.compute_index(history);
        let b = self.compute_index(screen);
        self.settle_borrow();
        let (front, back) = self.inner.as_mut_slices();
        let split = front.len();
        let (history, screen) = match (a < split, b < split) {
            (true, false) => (&mut front[a], &mut back[b - split]),
            (false, true) => (&mut back[a - split], &mut front[b]),
            (same, _) => {
                let (slice, base) = if same { (front, 0) } else { (back, split) };
                let [history, screen] = slice.get_disjoint_mut([a - base, b - base])
                    .expect("retained history and exposed screen rows are distinct");
                (history, screen)
            },
        };
        let sample = self.sample.get_mut();
        if let Some(sample) = sample.as_deref() {
            debug_assert!(sample.total >= history.heap_bytes() + screen.heap_bytes());
        }
        let before = sample.as_ref().map(|_| history.heap_bytes() + screen.heap_bytes());
        let reuse = screen.take_history();
        if let Some((buffer, occ)) = pack(history, reuse) {
            screen.recycle(buffer, occ, template);
        } else {
            screen.reset(template);
        }
        if let (Some(sample), Some(before)) = (sample, before) {
            sample.total = sample.total - before + history.heap_bytes() + screen.heap_bytes();
        }
    }

    /// Rotate the grid, moving all lines up/down in history.
    #[inline]
    pub fn rotate(&mut self, count: isize) {
        debug_assert!(count.unsigned_abs() <= self.inner.len());

        let len = self.inner.len();
        self.zero = (self.zero as isize + count + len as isize) as usize % len;
    }

    /// Rotate all existing lines down in history.
    ///
    /// This is a faster, specialized version of [`rotate_left`].
    ///
    /// [`rotate_left`]: https://doc.rust-lang.org/std/vec/struct.Vec.html#method.rotate_left
    #[inline]
    pub fn rotate_down(&mut self, count: usize) {
        self.zero = (self.zero + count) % self.inner.len();
    }

    /// Update the raw storage buffer.
    #[inline]
    pub fn replace_inner(&mut self, vec: Vec<Row<T>>) {
        self.len = vec.len();
        self.sample.take();
        self.inner = vec.into();
        self.zero = 0;
    }

    /// Move the retiring slots in logical order without rotating the live ring.
    pub(super) fn detach_oldest(&mut self, count: usize, columns: usize, mut out: Vec<Row<T>>) -> Vec<Row<T>>
    where T: Default {
        debug_assert!(out.is_empty());
        out.reserve_exact(count);
        self.sample.take();
        self.len -= count;
        // Split once at the logical wrap instead of dividing for every retired row.
        let start = (self.zero + self.len) % self.inner.len();
        let first = count.min(self.inner.len() - start);
        for range in [start..start + first, 0..count - first] {
            out.extend(self.inner.range_mut(range).map(|row| mem::replace(row, Row::spare(columns))));
        }
        out
    }

    pub(super) fn restore_oldest(&mut self, rows: Vec<Row<T>>) {
        self.truncate();
        self.sample.take();
        self.len += rows.len();
        self.inner.extend(rows);
    }

    /// Remove all rows from storage.
    #[inline]
    pub fn take_all(&mut self) -> Vec<Row<T>> {
        self.truncate();

        self.len = 0;
        self.sample.take();
        mem::take(&mut self.inner).into()
    }

    /// Compute actual index in underlying storage given the requested index.
    #[inline]
    fn compute_index(&self, requested: Line) -> usize {
        debug_assert!(requested.0 < self.visible_lines as i32);

        let positive = -(requested - self.visible_lines).0 as usize - 1;

        debug_assert!(positive < self.len);

        let zeroed = self.zero + positive;

        // Use if/else instead of remainder here to improve performance.
        //
        // Requires `zeroed` to be smaller than `self.inner.len() * 2`,
        // but both `self.zero` and `requested` are always smaller than `self.inner.len()`.
        if zeroed >= self.inner.len() { zeroed - self.inner.len() } else { zeroed }
    }

    /// Rotate the ringbuffer to reset `self.zero` back to index `0`.
    #[inline]
    fn rezero(&mut self) {
        self.settle_borrow();
        if self.zero == 0 {
            return;
        }

        self.inner.rotate_left(self.zero);
        self.zero = 0;
    }

    #[inline]
    fn settle_borrow(&mut self) {
        if let Some(sample) = self.sample.get_mut() {
            sample.total = sample.current(&self.inner);
            sample.borrowed = None;
        }
    }

    /// Approximate total bytes allocated for this ring buffer and its stored rows.
    pub(super) fn memory_bytes(&self) -> usize {
        let row_slots = self.inner.capacity() * mem::size_of::<Row<T>>();
        let sample = self.sample.get_or_init(|| HeapSample {
            total: self.inner.iter().map(Row::heap_bytes).sum(),
            borrowed: None,
        });
        row_slots.saturating_add(sample.current(&self.inner))
    }
}

impl<T: GridCell> Index<Line> for Storage<T> {
    type Output = Row<T>;

    #[inline]
    fn index(&self, index: Line) -> &Self::Output {
        let index = self.compute_index(index);
        &self.inner[index]
    }
}

impl<T: GridCell> IndexMut<Line> for Storage<T> {
    #[inline]
    fn index_mut(&mut self, index: Line) -> &mut Self::Output {
        let index = self.compute_index(index);
        if let Some(sample) = self.sample.get_mut()
            && sample.borrowed.is_none_or(|(i, _)| i != index)
        {
            sample.total = sample.current(&self.inner);
            sample.borrowed = Some((index, self.inner[index].heap_bytes()));
        }
        &mut self.inner[index]
    }
}

#[cfg(test)]
mod tests {
    use crate::grid::GridCell;
    use crate::grid::row::Row;
    use crate::grid::storage::{INITIAL_CACHE_SIZE, Storage};
    use crate::index::{Column, Line};
    use crate::screen::cell::Flags;

    impl GridCell for char {
    type View<'a> = &'a Self;
    type History = Vec<Self>;
    fn view(&self) -> &Self { self }
        fn is_empty(&self) -> bool {
            *self == ' ' || *self == '\t'
        }

        fn reset(&mut self, template: &Self) {
            *self = *template;
        }

        fn flags(&self) -> &Flags {
            unimplemented!();
        }

        fn flags_mut(&mut self) -> &mut Flags {
            unimplemented!();
        }
    }

    #[test]
    fn with_capacity() {
        let storage = Storage::<char>::with_capacity(3, 1);

        assert_eq!(storage.inner.len(), 3);
        assert_eq!(storage.len, 3);
        assert_eq!(storage.zero, 0);
        assert_eq!(storage.visible_lines, 3);
    }

    #[test]
    fn indexing() {
        let mut storage = Storage::<char>::with_capacity(3, 1);

        storage[Line(0)] = filled_row('0');
        storage[Line(1)] = filled_row('1');
        storage[Line(2)] = filled_row('2');

        storage.zero += 1;

        assert_eq!(storage[Line(0)], filled_row('2'));
        assert_eq!(storage[Line(1)], filled_row('0'));
        assert_eq!(storage[Line(2)], filled_row('1'));
    }

    #[test]
    #[should_panic]
    #[cfg(debug_assertions)]
    fn indexing_above_inner_len() {
        let storage = Storage::<char>::with_capacity(1, 1);
        let _ = &storage[Line(-1)];
    }

    #[test]
    fn rotate() {
        let mut storage = Storage::<char>::with_capacity(3, 1);
        storage.rotate(2);
        assert_eq!(storage.zero, 2);
        storage.shrink_lines(2);
        assert_eq!(storage.len, 1);
        assert_eq!(storage.inner.len(), 3);
        assert_eq!(storage.zero, 2);
    }

    /// Grow the buffer one line at the end of the buffer.
    ///
    /// Before:
    ///   0: 0 <- Zero
    ///   1: 1
    ///   2: -
    /// After:
    ///   0: 0 <- Zero
    ///   1: 1
    ///   2: -
    ///   3: \0
    ///   ...
    ///   INITIAL_CACHE_SIZE: \0
    #[test]
    fn grow_after_zero() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1'), filled_row('-')].into(),
            zero: 0,
            visible_lines: 3,
            len: 3,
        };

        // Grow buffer.
        storage.grow_visible_lines(4);

        // Make sure the result is correct.
        let mut expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1'), filled_row('-')].into(),
            zero: 0,
            visible_lines: 4,
            len: 4,
        };
        expected.inner.extend(vec![filled_row('\0'); INITIAL_CACHE_SIZE]);

        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Grow the buffer one line at the start of the buffer.
    ///
    /// Before:
    ///   0: -
    ///   1: 0 <- Zero
    ///   2: 1
    /// After:
    ///   0: 0 <- Zero
    ///   1: 1
    ///   2: -
    ///   3: \0
    ///   ...
    ///   INITIAL_CACHE_SIZE: \0
    #[test]
    fn grow_before_zero() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('-'), filled_row('0'), filled_row('1')].into(),
            zero: 1,
            visible_lines: 3,
            len: 3,
        };

        // Grow buffer.
        storage.grow_visible_lines(4);

        // Make sure the result is correct.
        let mut expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1'), filled_row('-')].into(),
            zero: 0,
            visible_lines: 4,
            len: 4,
        };
        expected.inner.extend(vec![filled_row('\0'); INITIAL_CACHE_SIZE]);

        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Shrink the buffer one line at the start of the buffer.
    ///
    /// Before:
    ///   0: 2
    ///   1: 0 <- Zero
    ///   2: 1
    /// After:
    ///   0: 2 <- Hidden
    ///   0: 0 <- Zero
    ///   1: 1
    #[test]
    fn shrink_before_zero() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('2'), filled_row('0'), filled_row('1')].into(),
            zero: 1,
            visible_lines: 3,
            len: 3,
        };

        // Shrink buffer.
        storage.shrink_visible_lines(2);

        // Make sure the result is correct.
        let expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('2'), filled_row('0'), filled_row('1')].into(),
            zero: 1,
            visible_lines: 2,
            len: 2,
        };
        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Shrink the buffer one line at the end of the buffer.
    ///
    /// Before:
    ///   0: 0 <- Zero
    ///   1: 1
    ///   2: 2
    /// After:
    ///   0: 0 <- Zero
    ///   1: 1
    ///   2: 2 <- Hidden
    #[test]
    fn shrink_after_zero() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1'), filled_row('2')].into(),
            zero: 0,
            visible_lines: 3,
            len: 3,
        };

        // Shrink buffer.
        storage.shrink_visible_lines(2);

        // Make sure the result is correct.
        let expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1'), filled_row('2')].into(),
            zero: 0,
            visible_lines: 2,
            len: 2,
        };
        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Shrink the buffer at the start and end of the buffer.
    ///
    /// Before:
    ///   0: 4
    ///   1: 5
    ///   2: 0 <- Zero
    ///   3: 1
    ///   4: 2
    ///   5: 3
    /// After:
    ///   0: 4 <- Hidden
    ///   1: 5 <- Hidden
    ///   2: 0 <- Zero
    ///   3: 1
    ///   4: 2 <- Hidden
    ///   5: 3 <- Hidden
    #[test]
    fn shrink_before_and_after_zero() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 6,
            len: 6,
        };

        // Shrink buffer.
        storage.shrink_visible_lines(2);

        // Make sure the result is correct.
        let expected = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 2,
            len: 2,
        };
        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Check that when truncating all hidden lines are removed from the raw buffer.
    ///
    /// Before:
    ///   0: 4 <- Hidden
    ///   1: 5 <- Hidden
    ///   2: 0 <- Zero
    ///   3: 1
    ///   4: 2 <- Hidden
    ///   5: 3 <- Hidden
    /// After:
    ///   0: 0 <- Zero
    ///   1: 1
    #[test]
    fn truncate_invisible_lines() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 1,
            len: 2,
        };

        // Truncate buffer.
        storage.truncate();

        // Make sure the result is correct.
        let expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1')].into(),
            zero: 0,
            visible_lines: 1,
            len: 2,
        };
        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// Truncate buffer only at the beginning.
    ///
    /// Before:
    ///   0: 1
    ///   1: 2 <- Hidden
    ///   2: 0 <- Zero
    /// After:
    ///   0: 1
    ///   0: 0 <- Zero
    #[test]
    fn truncate_invisible_lines_beginning() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('1'), filled_row('2'), filled_row('0')].into(),
            zero: 2,
            visible_lines: 1,
            len: 2,
        };

        // Truncate buffer.
        storage.truncate();

        // Make sure the result is correct.
        let expected = Storage {
            sample: Default::default(),
            inner: vec![filled_row('0'), filled_row('1')].into(),
            zero: 0,
            visible_lines: 1,
            len: 2,
        };
        assert_eq!(storage.visible_lines, expected.visible_lines);
        assert_eq!(storage.inner, expected.inner);
        assert_eq!(storage.zero, expected.zero);
        assert_eq!(storage.len, expected.len);
    }

    /// First shrink the buffer and then grow it again.
    ///
    /// Before:
    ///   0: 4
    ///   1: 5
    ///   2: 0 <- Zero
    ///   3: 1
    ///   4: 2
    ///   5: 3
    /// After Shrinking:
    ///   0: 4 <- Hidden
    ///   1: 5 <- Hidden
    ///   2: 0 <- Zero
    ///   3: 1
    ///   4: 2
    ///   5: 3 <- Hidden
    /// After Growing:
    ///   0: 4
    ///   1: 5
    ///   2: -
    ///   3: 0 <- Zero
    ///   4: 1
    ///   5: 2
    ///   6: 3
    #[test]
    fn shrink_then_grow() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 0,
            len: 6,
        };

        // Shrink buffer.
        storage.shrink_lines(3);

        // Make sure the result after shrinking is correct.
        let shrinking_expected = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 0,
            len: 3,
        };
        assert_eq!(storage.inner, shrinking_expected.inner);
        assert_eq!(storage.zero, shrinking_expected.zero);
        assert_eq!(storage.len, shrinking_expected.len);

        // Grow buffer.
        storage.initialize(1, 1);

        // Make sure the previously freed elements are reused.
        let growing_expected = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 0,
            len: 4,
        };

        assert_eq!(storage.inner, growing_expected.inner);
        assert_eq!(storage.zero, growing_expected.zero);
        assert_eq!(storage.len, growing_expected.len);
    }

    #[test]
    fn initialize() {
        // Setup storage area.
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![
                filled_row('4'),
                filled_row('5'),
                filled_row('0'),
                filled_row('1'),
                filled_row('2'),
                filled_row('3'),
            ].into(),
            zero: 2,
            visible_lines: 0,
            len: 6,
        };

        // Initialize additional lines.
        let init_size = 3;
        storage.initialize(init_size, 1);

        // Generate expected grid.
        let mut expected_inner = vec![
            filled_row('0'),
            filled_row('1'),
            filled_row('2'),
            filled_row('3'),
            filled_row('4'),
            filled_row('5'),
        ];
        let expected_init_size = std::cmp::max(init_size, INITIAL_CACHE_SIZE);
        expected_inner.append(&mut vec![filled_row('\0'); expected_init_size]);
        let expected_storage = Storage { sample: Default::default(), inner: expected_inner.into(), zero: 0, visible_lines: 0, len: 9 };

        assert_eq!(storage.len, expected_storage.len);
        assert_eq!(storage.zero, expected_storage.zero);
        assert_eq!(storage.inner, expected_storage.inner);
    }

    #[test]
    fn rotate_wrap_zero() {
        let mut storage: Storage<char> = Storage {
            sample: Default::default(),
            inner: vec![filled_row('-'), filled_row('-'), filled_row('-')].into(),
            zero: 2,
            visible_lines: 0,
            len: 3,
        };

        storage.rotate(2);

        assert!(storage.zero < storage.inner.len());
    }

    #[test]
    fn memory_samples_track_row_replacement_rotation_and_eviction() {
        use crate::screen::cell::Cell;
        let mut store = Storage::<Cell>::with_capacity(2, 120);
        let verify = |storage: &Storage<Cell>| {
            let actual = storage.inner.capacity() * std::mem::size_of::<Row<Cell>>()
                + storage.inner.iter().map(Row::heap_bytes).sum::<usize>();
            assert_eq!(storage.memory_bytes(), actual);
        };
        verify(&store);
        for n in 0..1_050 {
            store[Line(0)].cell_mut(crate::index::Column(0)).c = 'x';
            if n % 200 == 0 { verify(&store); }
            store.initialize(1, 120);
            store.rotate(-1);
            store.compact_history(Line(-1), Line(1), &Cell::default(), Row::compact_reusing);
        }
        verify(&store);
        store[Line(0)] = Row::from_vec(vec![Cell::default(); 120], 120);
        store.swap(Line(0), Line(1));
        verify(&store);
        verify(&store.clone());
        store.shrink_lines(1_050);
        store.shrink_capacity();
        verify(&store);
    }

    #[test]
    fn shrink_capacity_releases_excess_outer_slots() {
        let mut storage: Storage<char> = Storage::with_capacity(24, 4);
        storage.initialize(4_000, 4);
        assert!(storage.inner.capacity() >= 4_024);

        storage.shrink_lines(4_000);
        storage.shrink_capacity();

        assert_eq!(storage.len(), 24);
        assert_eq!(storage.inner.capacity(), 24);
        storage.initialize(1, 4);
        assert!(storage.inner.capacity() <= 24 + INITIAL_CACHE_SIZE);
        storage.shrink_lines(1);
        storage.shrink_capacity();
        assert_eq!(storage.inner.capacity(), 24);
    }

    fn filled_row(content: char) -> Row<char> {
        let mut row = Row::new(1);
        *row.cell_mut(Column(0)) = content;
        row
    }
}
