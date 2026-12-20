// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::text_input::TextInputAnchor;
use gpui::{Pixels, Point, SharedString, TextLayout};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

pub struct FragmentUpdate {
    pub join_previous: bool,
    pub group_id: u64,
    pub fragment_id: u64,
    pub order: usize,
    pub text: SharedString,
    pub layout: TextLayout,
    pub anchor: TextInputAnchor,
}

struct Fragment {
    join_previous: bool,
    group_id: u64,
    order: usize,
    generation: u64,
    text: SharedString,
    layout: TextLayout,
    anchor: TextInputAnchor,
}

fn selectable_text_fragment_selection_content_changed(
    existing: Option<(u64, usize, &str)>,
    group_id: u64,
    order: usize,
    text: &str,
) -> bool {
    existing.is_none_or(|(existing_group_id, existing_order, existing_text)| {
        existing_group_id != group_id || existing_order != order || existing_text != text
    })
}

fn join_selectable_fragment_text<'a>(
    fragments: impl IntoIterator<Item = (bool, &'a str)>,
) -> String {
    let mut text = String::new();
    for (index, (join_previous, fragment)) in fragments.into_iter().enumerate() {
        if index > 0 && !join_previous {
            text.push('\n');
        }
        text.push_str(fragment);
    }
    text
}
// Only the selected group's offsets cross the frame boundary. Virtual rows never
// copy the backing text or retain shaped layouts from another window.
pub struct GroupIndex {
    group: u64,
    order: Vec<u64>,
    ranges: HashMap<u64, Range<usize>>,
}
impl GroupIndex {
    fn from_ordered<'a>(
        group: u64,
        rows: impl ExactSizeIterator<Item = (u64, bool, &'a str)>,
    ) -> Self {
        let mut order = Vec::with_capacity(rows.len());
        let mut ranges = HashMap::with_capacity(rows.len());
        let mut cursor = 0usize;
        for (id, join, text) in rows {
            if !order.is_empty() && !join {
                cursor += 1;
            }
            let end = cursor + text.encode_utf16().count();
            ranges.insert(id, cursor..end);
            order.push(id);
            cursor = end;
        }
        Self {
            group,
            order,
            ranges,
        }
    }
    pub fn local_range(
        &self,
        group_id: u64,
        id: u64,
        group_range: Range<usize>,
    ) -> Option<Range<usize>> {
        if group_id != self.group {
            return None;
        }
        let fragment_range = self.ranges.get(&id)?;
        let start = group_range.start.max(fragment_range.start);
        let end = group_range.end.min(fragment_range.end);
        (start < end).then(|| start - fragment_range.start..end - fragment_range.start)
    }
}

#[derive(Default)]
pub struct FragmentStore {
    generation: u64,
    fragments: HashMap<u64, Fragment>,
    active: RefCell<Option<Rc<GroupIndex>>>,
}

impl FragmentStore {
    pub fn begin_frame(&mut self) {
        let previous = self.fragments.len();
        self.generation = self.generation.saturating_add(1);
        let oldest = self.generation.saturating_sub(1);
        self.fragments.retain(|_, f| f.generation >= oldest);
        if previous != self.fragments.len() {
            self.active.get_mut().take();
        }
    }
    pub fn update_text(&mut self, id: u64, text: &SharedString) {
        if let Some(fragment) = self.fragments.get_mut(&id)
            && &fragment.text != text
        {
            fragment.text.clone_from(text);
            self.active.get_mut().take();
        }
    }
    pub fn apply(
        &mut self,
        updates: Vec<FragmentUpdate>,
        document: u64,
        active_group: Option<u64>,
    ) -> bool {
        if updates.is_empty() {
            return false;
        }
        self.active.get_mut().take();
        // One virtual-list frame can report hundreds of cell anchors. Replace stale row
        // fragments in one scan instead of scanning the whole cache once per visible row.
        let replaced_groups = updates
            .iter()
            .filter(|update| update.group_id != document && update.order == 0)
            .map(|update| update.group_id)
            .collect::<HashSet<_>>();
        let should_notify = active_group.is_some_and(|active_group_id| {
            let updated_fragment_ids = updates
                .iter()
                .filter(|update| update.group_id == active_group_id)
                .map(|update| update.fragment_id)
                .collect::<HashSet<_>>();
            let fragment_changed = updates
                .iter()
                .filter(|update| update.group_id == active_group_id)
                .any(|update| {
                    let previous = self.fragments.get(&update.fragment_id);
                    if previous.is_some_and(|old| old.join_previous != update.join_previous) {
                        return true;
                    }
                    let existing = previous
                        .map(|fragment| (fragment.group_id, fragment.order, &*fragment.text));
                    selectable_text_fragment_selection_content_changed(
                        existing,
                        update.group_id,
                        update.order,
                        &update.text,
                    )
                });
            let fragment_removed = replaced_groups.contains(&active_group_id)
                && self.fragments.iter().any(|(fragment_id, fragment)| {
                    fragment.group_id == active_group_id
                        && !updated_fragment_ids.contains(fragment_id)
                });
            fragment_changed || fragment_removed
        });
        // Compare against the previous frame before replacing its fragments.
        // Removing them first makes every selected frame look like changed text.
        if !replaced_groups.is_empty() {
            self.fragments
                .retain(|_, fragment| !replaced_groups.contains(&fragment.group_id));
        }
        for update in updates {
            self.fragments.insert(
                update.fragment_id,
                Fragment {
                    join_previous: update.join_previous,
                    group_id: update.group_id,
                    order: update.order,
                    generation: self.generation,
                    text: update.text,
                    layout: update.layout,
                    anchor: update.anchor,
                },
            );
        }
        should_notify
    }
    pub fn index(&self, group_id: u64) -> Rc<GroupIndex> {
        if let Some(index) = self
            .active
            .borrow()
            .as_ref()
            .filter(|idx| idx.group == group_id)
        {
            return index.clone();
        }
        let mut fragments = self
            .fragments
            .iter()
            .filter(|(_, fragment)| fragment.group_id == group_id)
            .collect::<Vec<_>>();
        fragments.sort_by(|(_, a), (_, b)| {
            a.order
                .cmp(&b.order)
                .then_with(|| {
                    f32::from(a.anchor.bounds.top())
                        .partial_cmp(&f32::from(b.anchor.bounds.top()))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| {
                    f32::from(a.anchor.bounds.left())
                        .partial_cmp(&f32::from(b.anchor.bounds.left()))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        let index = Rc::new(GroupIndex::from_ordered(
            group_id,
            fragments
                .into_iter()
                .map(|(id, f)| (*id, f.join_previous, &*f.text)),
        ));
        *self.active.borrow_mut() = Some(index.clone());
        index
    }
    pub fn text(&self, group_id: u64) -> Option<String> {
        let index = self.index(group_id);
        if index.order.is_empty() {
            return None;
        }
        Some(join_selectable_fragment_text(index.order.iter().map(
            |id| {
                let fragment = &self.fragments[id];
                (fragment.join_previous, &*fragment.text)
            },
        )))
    }
    pub fn closest(&self, group_id: u64, position: Point<Pixels>) -> Option<usize> {
        let index = self.index(group_id);
        let id = index.order.iter().min_by(|a, b| {
            let a = &self.fragments[*a];
            let b = &self.fragments[*b];
            let a_distance = distance_from_bounds(position, a.anchor.bounds);
            let b_distance = distance_from_bounds(position, b.anchor.bounds);
            a_distance
                .partial_cmp(&b_distance)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.order.cmp(&b.order))
        })?;
        let fragment = &self.fragments[id];
        let local_byte_index = match fragment.layout.index_for_position(position) {
            Ok(index) | Err(index) => index.min(fragment.text.len()),
        };
        let local_utf16 = utf16_offset_for_byte_index(&fragment.text, local_byte_index);
        Some(index.ranges[id].start + local_utf16)
    }

    pub fn exact(&self, group_id: u64, position: Point<Pixels>) -> Option<usize> {
        let index = self.index(group_id);
        if index.ranges[index.order.last()?].end == 0 {
            return None;
        }
        // Starting a selection must hit a shaped fragment; nearest-fragment
        // fallback is reserved for a drag that already owns the gesture.
        for id in &index.order {
            let fragment = &self.fragments[id];
            let Ok(local_byte_index) = fragment.layout.index_for_position(position) else {
                continue;
            };
            let local_byte_index = local_byte_index.min(fragment.text.len());
            let local_utf16 = utf16_offset_for_byte_index(&fragment.text, local_byte_index);
            return Some(index.ranges[id].start + local_utf16);
        }
        None
    }
}
fn utf16_offset_for_byte_index(value: &str, byte_index: usize) -> usize {
    value[..value.floor_char_boundary(byte_index.min(value.len()))]
        .chars()
        .map(char::len_utf16)
        .sum()
}

fn distance_from_bounds(point: Point<Pixels>, bounds: gpui::Bounds<Pixels>) -> f32 {
    let x = f32::from(point.x);
    let y = f32::from(point.y);
    let left = f32::from(bounds.left());
    let right = f32::from(bounds.right());
    let top = f32::from(bounds.top());
    let bottom = f32::from(bounds.bottom());
    let dx = if x < left {
        left - x
    } else if x > right {
        x - right
    } else {
        0.0
    };
    let dy = if y < top {
        top - y
    } else if y > bottom {
        y - bottom
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copying_wrapped_inline_fragments_preserves_paragraph_boundaries() {
        assert_eq!(
            super::join_selectable_fragment_text([
                (false, "中文"),
                (true, "与 English "),
                (true, "🙂"),
                (false, "下一段"),
            ]),
            "中文与 English 🙂\n下一段"
        );
        let index = GroupIndex::from_ordered(
            7,
            [
                (4, false, "中文"),
                (5, true, "与 English "),
                (1, true, "🙂"),
                (2, false, "下一段"),
            ]
            .into_iter(),
        );
        assert_eq!(index.local_range(7, 1, 10..16), Some(0..2));
        assert_eq!(index.local_range(7, 2, 10..16), Some(0..1));
        assert_eq!(index.local_range(7, 2, 14..15), None);
        assert_eq!(index.local_range(8, 1, 10..16), None);
    }
    #[test]
    fn unchanged_selectable_text_fragment_does_not_request_another_render() {
        let existing = Some((7, 3, "same text"));

        assert!(!selectable_text_fragment_selection_content_changed(
            existing,
            7,
            3,
            "same text",
        ));
        assert!(selectable_text_fragment_selection_content_changed(
            existing,
            7,
            3,
            "changed text",
        ));
    }
}
