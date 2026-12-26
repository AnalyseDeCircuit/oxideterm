// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_editor_core::BufferOffset;

use crate::BracketPair;

pub(crate) fn bracket_pairs(source: &(impl crate::TextSource + ?Sized)) -> Vec<BracketPair> {
    bracket_pairs_controlled(source, None).expect("uncontrolled bracket scans cannot be cancelled")
}

pub(crate) fn bracket_pairs_controlled(
    source: &(impl crate::TextSource + ?Sized),
    work: Option<&crate::SyntaxWork>,
) -> Result<Vec<BracketPair>, crate::SyntaxError> {
    let mut stacks = [Vec::new(), Vec::new(), Vec::new()];
    let mut pairs = Vec::new();

    let mut base = 0;
    for chunk in crate::source::SourceChunks::new(source, 0..source.len()) {
        for (offset, &byte) in chunk.iter().enumerate() {
            let index = base + offset;
            if index % 4096 == 0 {
                crate::work::checkpoint(work)?;
            }
            let kind = match byte {
                b'(' | b')' => 0,
                b'[' | b']' => 1,
                b'{' | b'}' => 2,
                _ => continue,
            };
            if matches!(byte, b'(' | b'[' | b'{') {
                stacks[kind].push(index);
            } else if let Some(open) = stacks[kind].pop() {
                pairs.push(BracketPair {
                    open: BufferOffset(open),
                    close: BufferOffset(index),
                });
            }
        }
        base += chunk.len();
    }

    pairs.sort_by_key(|pair| pair.open);
    crate::work::checkpoint(work)?;
    Ok(pairs)
}

/// Keep each pair once. Two sorted endpoints replace four hash-map entries.
#[derive(Debug, Default)]
pub struct BracketIndex {
    pairs: Box<[BracketPair]>,
    by_close: Box<[usize]>,
}

impl BracketIndex {
    pub(crate) fn new(
        pairs: Vec<BracketPair>,
        work: Option<&crate::SyntaxWork>,
    ) -> Result<Self, crate::SyntaxError> {
        crate::work::checkpoint(work)?;
        let mut by_close: Vec<_> = (0..pairs.len()).collect();
        by_close.sort_unstable_by_key(|&index| pairs[index].close.0);
        crate::work::checkpoint(work)?;
        Ok(Self {
            pairs: pairs.into_boxed_slice(),
            by_close: by_close.into_boxed_slice(),
        })
    }

    /// Shift endpoints only after verifying neither side of the edit contains delimiters.
    pub fn shift_after_edit(&mut self, start: usize, bytes: isize) {
        if bytes == 0 {
            return;
        }
        let first = self
            .by_close
            .partition_point(|&i| self.pairs[i].close.0 < start);
        for &index in &self.by_close[first..] {
            let pair = &mut self.pairs[index];
            pair.close.0 = pair.close.0.saturating_add_signed(bytes);
            if pair.open.0 >= start {
                pair.open.0 = pair.open.0.saturating_add_signed(bytes);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    pub fn pair_at(&self, caret: usize) -> Option<&BracketPair> {
        let mut first = None;
        for position in [Some(caret), caret.checked_sub(1)].into_iter().flatten() {
            if let Ok(index) = self
                .pairs
                .binary_search_by_key(&position, |pair| pair.open.0)
            {
                first = Some(first.map_or(index, |old: usize| old.min(index)));
            }
            if let Ok(index) = self
                .by_close
                .binary_search_by_key(&position, |&index| self.pairs[index].close.0)
            {
                let index = self.by_close[index];
                first = Some(first.map_or(index, |old: usize| old.min(index)));
            }
        }
        // Adjacent/nested brackets can claim the same caret slot. The old map
        // kept the pair with the earliest opening byte; preserve that priority.
        first.map(|index| &self.pairs[index])
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;

    #[test]
    fn caret_priority_and_character_scanning_semantics_are_preserved() {
        for (source, endpoints) in [
            ("()[]", vec![(0, 1), (2, 3)]),
            ("[()]", vec![(0, 3), (1, 2)]),
            ("{([])}", vec![(0, 5), (1, 4), (2, 3)]),
            ("([)]", vec![(0, 2), (1, 3)]),
            ("你()🙂[]", vec![(3, 4), (9, 10)]),
            ("// ()\n\"[]\"", vec![(3, 4), (7, 8)]),
            ("(]", vec![]),
        ] {
            let pairs = endpoints
                .into_iter()
                .map(|(open, close)| BracketPair {
                    open: BufferOffset(open),
                    close: BufferOffset(close),
                })
                .collect::<Vec<_>>();
            assert_eq!(bracket_pairs(source), pairs, "{source:?}");
            let index = BracketIndex::new(pairs.clone(), None).unwrap();
            for caret in 0..=source.len() + 1 {
                let expected = pairs.iter().find(|pair| {
                    [pair.open.0, pair.open.0 + 1, pair.close.0, pair.close.0 + 1].contains(&caret)
                });
                assert_eq!(index.pair_at(caret), expected, "{source:?} at {caret}");
            }
        }
        let index = BracketIndex::new(bracket_pairs("[()]"), None).unwrap();
        assert_eq!(index.pair_at(usize::MAX), None);
    }
}
