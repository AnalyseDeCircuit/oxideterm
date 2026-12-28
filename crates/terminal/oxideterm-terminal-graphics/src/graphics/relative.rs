impl GraphicsIngress {
    fn parent_placement(
        &self,
        image: TerminalImageId,
        placement: u32,
    ) -> Option<&TerminalImagePlacement> {
        self.kitty_placements
            .latest
            .get(&(image, placement))
            .map(|&i| &self.kitty_placements[i])
    }

    fn kitty_parent(
        &self,
        image: TerminalImageId,
        placement: u32,
        params: &HashMap<String, String>,
        replacing: bool,
    ) -> Result<Option<(TerminalImageId, u32, i32, i32)>, GraphicsError> {
        let Some(parent) = parse_u32(params.get("P")).filter(|p| *p != 0) else {
            return Ok(None);
        };
        if params.get("U").is_some_and(|u| u == "1") {
            return Err(GraphicsError::InvalidCommand);
        }
        let parent = self
            .kitty_wire_ids
            .get(&(self.alternate_screen, parent))
            .copied()
            .ok_or(GraphicsError::ParentNotFound)?;
        let parent_placement = parse_u32(params.get("Q")).unwrap_or(0);
        let mut next = Some((parent, parent_placement));
        let mut depth = 0;
        while let Some((id, p)) = next {
            if (id, p) == (image, placement) {
                return Err(GraphicsError::PlacementCycle);
            }
            if replacing && id == image {
                return Err(GraphicsError::ParentNotFound);
            }
            depth += 1;
            if depth > 8 {
                return Err(GraphicsError::PlacementDepth);
            }
            let ancestor = self
                .parent_placement(id, p)
                .ok_or(GraphicsError::ParentNotFound)?;
            next = ancestor
                .kitty
                .as_ref()
                .and_then(|k| k.parent)
                .map(|(id, p, _, _)| (id, p));
        }
        let horizontal = params
            .get("H")
            .and_then(|p| p.parse::<i32>().ok())
            .unwrap_or(0);
        let vertical = params
            .get("V")
            .and_then(|p| p.parse::<i32>().ok())
            .unwrap_or(0);
        Ok(Some((parent, parent_placement, horizontal, vertical)))
    }

    fn relative_origin(
        &self,
        placement: &TerminalImagePlacement,
        depth: usize,
    ) -> Option<(i32, i64)> {
        if depth > 8 {
            return None;
        }
        let kitty = placement.kitty.as_ref()?;
        if kitty.page != self.pages[placement.alternate_screen as usize] {
            return None;
        }
        if let Some((image, id, horizontal, vertical)) = kitty.parent {
            let parent = self.parent_placement(image, id)?;
            let (line, col) = self.relative_origin(parent, depth + 1)?;
            Some((
                line.saturating_add(vertical),
                col.saturating_add(i64::from(horizontal)),
            ))
        } else if kitty.virtual_placement {
            self.placeholder_rendered.origin(placement.id, kitty.id, kitty.page)
        } else {
            Some((placement.line, placement.col as i64 + kitty.column_offset))
        }
    }

    fn resolve_placement(&self, placement: &mut TerminalImagePlacement) {
        if placement.kitty.as_ref().is_none_or(|k| k.parent.is_none()) {
            return;
        }
        let position = self.relative_origin(placement, 0);
        let kitty = placement.kitty.as_mut().unwrap();
        kitty.hidden = position.is_none();
        if let Some((line, col)) = position {
            placement.line = line;
            placement.col = col.max(0) as usize;
            kitty.column_offset = col.min(0);
        }
    }

    fn refresh_relatives(&mut self, events: &mut Vec<TerminalGraphicsEvent>) {
        for i in 0..self.kitty_placements.relatives.len() {
            let index = self.kitty_placements.relatives[i];
            let mut next = self.kitty_placements[index].clone();
            self.resolve_placement(&mut next);
            if next != self.kitty_placements[index] {
                self.kitty_placements.rows[index] = next.clone();
                events.push(TerminalGraphicsEvent::Place(next));
            }
        }
    }

    fn cascade_missing_parents(&mut self, events: &mut Vec<TerminalGraphicsEvent>) {
        if !std::mem::take(&mut self.kitty_placements.removed)
            || self.kitty_placements.relatives.is_empty()
        {
            return;
        }
        let mut children: HashMap<PlacementKey, Vec<usize>> = HashMap::new();
        let mut counts = HashMap::<PlacementKey, usize>::new();
        let mut missing = VecDeque::new();
        for (index, p) in self.kitty_placements.iter().enumerate() {
            let k = p.kitty.as_ref().unwrap();
            *counts.entry((p.id, k.id)).or_default() += 1;
            if let Some((parent, id, ..)) = k.parent {
                if self.kitty_placements.latest.contains_key(&(parent, id)) {
                    children.entry((parent, id)).or_default().push(index);
                } else {
                    missing.push_back(index);
                }
            }
        }
        // Anonymous placements can share a key. A child becomes orphaned only
        // when the last occurrence of its parent is gone.
        let mut removed = std::collections::HashSet::new();
        let mut affected = std::collections::HashSet::new();
        while let Some(index) = missing.pop_front() {
            let p = &self.kitty_placements[index];
            let k = p.kitty.as_ref().unwrap();
            removed.insert(k.serial);
            affected.insert(p.id);
            if let Some(grid) = &self.grid_events {
                grid.set_anchor(p.alternate_screen, k.serial, None);
            }
            events.push(TerminalGraphicsEvent::DeletePlacement { serial: k.serial });
            let key = (p.id, k.id);
            let count = counts.get_mut(&key).unwrap();
            *count -= 1;
            if *count == 0
                && let Some(next) = children.remove(&key)
            {
                missing.extend(next);
            }
        }
        if removed.is_empty() {
            return;
        }
        self.kitty_placements
            .retain(|p| !removed.contains(&p.kitty.as_ref().unwrap().serial));
        self.kitty_placements.removed = false;
        for id in affected {
            if !self.kitty_placements.counts.contains_key(&id) {
                let event = TerminalGraphicsEvent::Delete { id: Some(id) };
                self.account_image_event(&event);
                events.push(event);
            }
        }
    }
}
