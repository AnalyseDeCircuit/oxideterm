// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{BufferOffset, FindMatch, TextRange};

/// Ordered search ranges. Equal-length matches share their length; ordinary
/// files use 32-bit offsets without imposing a size limit on the document.
#[derive(Clone, Debug)]
pub struct FindMatches {
    storage: MatchStorage,
}

#[derive(Clone, Debug)]
enum MatchStorage {
    Compact {
        starts: Vec<u32>,
        length: usize,
        ends: Option<Vec<u32>>,
    },
    Wide(Vec<FindMatch>),
}

impl Default for FindMatches {
    fn default() -> Self {
        Self {
            storage: MatchStorage::Compact {
                starts: Vec::new(),
                length: 0,
                ends: None,
            },
        }
    }
}

impl FindMatches {
    pub fn len(&self) -> usize {
        match &self.storage {
            MatchStorage::Compact { starts, .. } => starts.len(),
            MatchStorage::Wide(matches) => matches.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, index: usize) -> Option<FindMatch> {
        match &self.storage {
            MatchStorage::Compact {
                starts,
                length,
                ends,
            } => {
                let start = *starts.get(index)? as usize;
                let end = ends
                    .as_ref()
                    .map_or(start + length, |ends| ends[index] as usize);
                Some(FindMatch {
                    range: TextRange::new(BufferOffset(start), BufferOffset(end)),
                })
            }
            MatchStorage::Wide(matches) => matches.get(index).cloned(),
        }
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = FindMatch> + DoubleEndedIterator + '_ {
        (0..self.len()).map(|index| self.get(index).unwrap())
    }

    pub fn partition_point(&self, mut predicate: impl FnMut(FindMatch) -> bool) -> usize {
        let (mut left, mut right) = (0, self.len());
        while left < right {
            let middle = left + (right - left) / 2;
            if predicate(self.get(middle).unwrap()) {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        left
    }

    /// Only starts within one query length of the splice (plus word
    /// neighbours) can change. The remaining compact offsets shift in place.
    pub fn update_literal(
        &mut self,
        buffer: &crate::TextBuffer,
        query: &str,
        options: crate::FindOptions,
        edit: TextRange,
        inserted: usize,
    ) -> bool {
        if query.is_empty()
            || query.len() + inserted > 64 * 1024
            || buffer.len() > u32::MAX as usize
        {
            return false;
        }
        let MatchStorage::Compact {
            starts,
            length,
            ends: None,
        } = &mut self.storage
        else {
            return false;
        };
        let pad = if options.whole_word { 4 } else { 0 };
        let left = edit.start.0.saturating_sub(query.len() + pad);
        let old_right = edit.end.0 + pad;
        let right = edit.start.0 + inserted + pad;
        let mut a = left.saturating_sub(pad);
        let mut b = (right + query.len() + pad).min(buffer.len());
        while buffer.offset_to_line_col(BufferOffset(a)).is_err() {
            a -= 1;
        }
        while buffer.offset_to_line_col(BufferOffset(b)).is_err() {
            b += 1;
        }
        let text = buffer
            .slice(TextRange::new(BufferOffset(a), BufferOffset(b)))
            .unwrap();
        let local = crate::find_all(&text, query, options)
            .into_iter()
            .map(|hit| a + hit.range.start.0)
            .filter(|pos| (left..right).contains(pos))
            .map(|pos| pos as u32);
        let first = starts.partition_point(|v| (*v as usize) < left);
        let last = starts.partition_point(|v| (*v as usize) < old_right);
        let delta = inserted as isize - edit.len() as isize;
        if delta != 0 {
            for v in &mut starts[last..] {
                *v = (*v as usize).saturating_add_signed(delta) as u32;
            }
        }
        starts.splice(first..last, local);
        *length = query.len();
        true
    }

    pub fn push(&mut self, hit: FindMatch) {
        if u32::try_from(hit.range.end.0).is_err()
            && matches!(self.storage, MatchStorage::Compact { .. })
        {
            self.storage = MatchStorage::Wide(self.iter().collect());
        }
        match &mut self.storage {
            MatchStorage::Compact {
                starts,
                length,
                ends,
            } => {
                let hit_length = hit.range.end.0 - hit.range.start.0;
                if starts.is_empty() {
                    *length = hit_length;
                }
                if hit_length != *length && ends.is_none() {
                    *ends = Some(
                        starts
                            .iter()
                            .map(|&start| (start as usize + *length) as u32)
                            .collect(),
                    );
                }
                starts.push(hit.range.start.0 as u32);
                if let Some(ends) = ends {
                    ends.push(hit.range.end.0 as u32);
                }
            }
            MatchStorage::Wide(matches) => matches.push(hit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_keep_order_across_variable_lengths_and_large_offsets() {
        let mut matches = FindMatches::default();
        let limit = u32::MAX as usize;
        let ranges = [2..5, 6..9, 10..15, limit..limit + 3];
        for range in &ranges {
            matches.push(FindMatch {
                range: TextRange::new(BufferOffset(range.start), BufferOffset(range.end)),
            });
        }
        assert_eq!(
            matches
                .iter()
                .map(|hit| hit.range.as_range())
                .collect::<Vec<_>>(),
            ranges
        );
        assert_eq!(matches.partition_point(|hit| hit.range.end.0 <= 9), 2);
        assert_eq!(matches.get(4), None);
    }
}
