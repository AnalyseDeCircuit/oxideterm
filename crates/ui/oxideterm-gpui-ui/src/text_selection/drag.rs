// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Context, Pixels, Point, ScrollHandle, Task, px};
use std::{cell::RefCell, collections::HashMap, time::Duration};
const SELECTABLE_TEXT_AUTOSCROLL_EDGE_PX: f32 = 48.0;
const SELECTABLE_TEXT_AUTOSCROLL_MAX_STEP_PX: f32 = 26.0;

#[derive(Default)]
pub struct DragScroll {
    handles: RefCell<HashMap<String, ScrollHandle>>,
    position: Option<Point<Pixels>>,
    tick: Option<Task<()>>,
}

impl DragScroll {
    pub fn handle(&self, key: impl Into<String>) -> ScrollHandle {
        self.handles
            .borrow_mut()
            .entry(key.into())
            .or_insert_with(ScrollHandle::new)
            .clone()
    }
    pub fn stop(&mut self) {
        self.position = None;
        self.tick = None;
    }
    pub fn schedule<H: 'static>(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<H>,
        tick: fn(&mut H, &mut Context<H>),
    ) {
        self.position = Some(position);
        if self.tick.is_some() {
            return;
        }
        self.tick = Some(cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let _ = owner.update(cx, tick);
        }));
    }
    pub fn take_tick(&mut self) -> Option<Point<Pixels>> {
        self.tick = None;
        self.position.take()
    }
    pub fn scroll(
        &self,
        position: Point<Pixels>,
        extra: impl IntoIterator<Item = ScrollHandle>,
    ) -> bool {
        let mut changed = false;
        for handle in self.handles.borrow().values() {
            changed |= scroll_handle(handle, position);
        }
        for handle in extra {
            changed |= scroll_handle(&handle, position);
        }
        changed
    }
}
pub fn edge_delta(bounds: gpui::Bounds<Pixels>, position: Point<Pixels>) -> Option<f32> {
    if bounds.size.height <= px(1.0) || bounds.size.width <= px(1.0) {
        return None;
    }
    if position.x < bounds.left() || position.x > bounds.right() {
        return None;
    }

    selectable_text_edge_scroll_step(bounds.top(), bounds.bottom(), position.y)
}
fn scroll_handle(handle: &ScrollHandle, position: Point<Pixels>) -> bool {
    let bounds = handle.bounds();
    let max_offset = handle.max_offset();
    if max_offset.y <= px(0.0)
        || bounds.size.height <= px(1.0)
        || bounds.size.width <= px(1.0)
        || position.x < bounds.left()
        || position.x > bounds.right()
    {
        return false;
    }

    let Some(step) = selectable_text_edge_scroll_step(bounds.top(), bounds.bottom(), position.y)
    else {
        return false;
    };
    let offset = handle.offset();
    let next_y = (offset.y - px(step)).clamp(-max_offset.y, px(0.0));
    if next_y == offset.y {
        return false;
    }
    handle.set_offset(Point::new(offset.x, next_y));
    true
}
fn selectable_text_edge_scroll_step(top: Pixels, bottom: Pixels, y: Pixels) -> Option<f32> {
    let edge = SELECTABLE_TEXT_AUTOSCROLL_EDGE_PX;
    let top = f32::from(top);
    let bottom = f32::from(bottom);
    let y = f32::from(y);
    let step = if y < top + edge {
        -((top + edge - y) / edge).clamp(0.0, 1.0) * SELECTABLE_TEXT_AUTOSCROLL_MAX_STEP_PX
    } else if y > bottom - edge {
        ((y - (bottom - edge)) / edge).clamp(0.0, 1.0) * SELECTABLE_TEXT_AUTOSCROLL_MAX_STEP_PX
    } else {
        0.0
    };
    (step.abs() >= 1.0).then_some(step)
}
