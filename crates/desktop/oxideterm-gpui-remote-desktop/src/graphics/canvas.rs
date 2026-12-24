// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_wsl_graphics::vnc::GraphicsVncFrame;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui::{
    App, Bounds, Corners, DevicePixels, IntoElement, ObjectFit, Pixels, Point, RenderImage,
    ScrollDelta, Styled, Window, canvas, fill, px, rgb, size,
};
use image::{Frame, RgbaImage};
const VNC_BUTTON_LEFT: u8 = 1;
const VNC_BUTTON_MIDDLE: u8 = 2;
const VNC_BUTTON_RIGHT: u8 = 4;
const VNC_WHEEL_UP: u8 = 8;
const VNC_WHEEL_DOWN: u8 = 16;
const VNC_SCROLL_LINE: f32 = 38.0;

pub(super) fn render_image(frame: GraphicsVncFrame) -> Option<Arc<RenderImage>> {
    // The native RFB client negotiates 32-bit little-endian true color:
    // bytes arrive as B,G,R,unused. GPUI's atlas accepts that BGRA layout.
    let buffer = RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(buffer)])))
}

#[derive(Clone, Default)]
pub(super) struct SharedGraphicsVncGeometry(Rc<RefCell<GraphicsVncGeometry>>);

#[derive(Clone, Copy, Debug, Default)]
struct GraphicsVncGeometry {
    image_bounds: Option<Bounds<Pixels>>,
    frame_size: Option<(u32, u32)>,
}

impl SharedGraphicsVncGeometry {
    pub(super) fn clear(&self) {
        *self.0.borrow_mut() = GraphicsVncGeometry::default();
    }

    fn update(&self, image_bounds: Option<Bounds<Pixels>>, frame_size: Option<(u32, u32)>) {
        *self.0.borrow_mut() = GraphicsVncGeometry {
            image_bounds,
            frame_size,
        };
    }

    pub(super) fn pointer(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        let geometry = self.0.borrow();
        let bounds = geometry.image_bounds?;
        let (width, height) = geometry.frame_size?;
        let left = f32::from(bounds.origin.x);
        let top = f32::from(bounds.origin.y);
        let image_w = f32::from(bounds.size.width).max(1.0);
        let image_h = f32::from(bounds.size.height).max(1.0);
        let local_x = f32::from(position.x) - left;
        let local_y = f32::from(position.y) - top;
        if local_x < 0.0 || local_y < 0.0 || local_x > image_w || local_y > image_h {
            return None;
        }
        let x = ((local_x / image_w) * width as f32).clamp(0.0, width.saturating_sub(1) as f32);
        let y = ((local_y / image_h) * height as f32).clamp(0.0, height.saturating_sub(1) as f32);
        Some((x.round() as u16, y.round() as u16))
    }
}

pub(super) fn graphics_vnc_canvas(
    frame_size: Option<(u32, u32)>,
    image: Option<Arc<RenderImage>>,
    geometry: SharedGraphicsVncGeometry,
    background: u32,
) -> impl IntoElement {
    canvas(
        move |bounds, _window: &mut Window, _cx: &mut App| {
            let image_bounds = frame_size.map(|(width, height)| {
                ObjectFit::Contain.get_bounds(
                    bounds,
                    size(DevicePixels(width as i32), DevicePixels(height as i32)),
                )
            });
            geometry.update(image_bounds, frame_size);
            image_bounds
        },
        move |bounds, image_bounds, window: &mut Window, _cx: &mut App| {
            window.paint_quad(fill(bounds, rgb(background)));
            if let (Some(image), Some(image_bounds)) = (image, image_bounds) {
                let _ = window.paint_image(
                    image_bounds,
                    image_bounds,
                    Corners::all(px(0.0)),
                    image,
                    0,
                    false,
                );
            }
        },
    )
    .size_full()
}

pub(super) fn vnc_button_mask(button: gpui::MouseButton) -> u8 {
    match button {
        gpui::MouseButton::Left => VNC_BUTTON_LEFT,
        gpui::MouseButton::Middle => VNC_BUTTON_MIDDLE,
        gpui::MouseButton::Right => VNC_BUTTON_RIGHT,
        gpui::MouseButton::Navigate(_) => 0,
    }
}

pub(super) fn vnc_scroll_masks(delta: &ScrollDelta) -> Vec<u8> {
    let y_delta = match delta {
        ScrollDelta::Pixels(point) => f32::from(point.y),
        ScrollDelta::Lines(point) | ScrollDelta::Pages(point) => point.y * VNC_SCROLL_LINE,
    };
    if y_delta.abs() < f32::EPSILON {
        return Vec::new();
    }
    let steps = (y_delta.abs() / VNC_SCROLL_LINE).ceil().clamp(1.0, 6.0) as usize;
    let mask = if y_delta > 0.0 {
        VNC_WHEEL_DOWN
    } else {
        VNC_WHEEL_UP
    };
    vec![mask; steps]
}

pub(super) fn graphics_vnc_keysyms(key: &str, key_char: Option<&str>) -> Option<u32> {
    if let Some(key_char) = key_char
        && let Some(ch) = key_char.chars().next()
        && !ch.is_control()
    {
        return Some(ch as u32);
    }

    match key {
        "space" => Some(0x20),
        "enter" => Some(0xff0d),
        "tab" => Some(0xff09),
        "escape" => Some(0xff1b),
        "backspace" => Some(0xff08),
        "delete" => Some(0xffff),
        "left" => Some(0xff51),
        "up" => Some(0xff52),
        "right" => Some(0xff53),
        "down" => Some(0xff54),
        "pageup" => Some(0xff55),
        "pagedown" => Some(0xff56),
        "home" => Some(0xff50),
        "end" => Some(0xff57),
        "f1" => Some(0xffbe),
        "f2" => Some(0xffbf),
        "f3" => Some(0xffc0),
        "f4" => Some(0xffc1),
        "f5" => Some(0xffc2),
        "f6" => Some(0xffc3),
        "f7" => Some(0xffc4),
        "f8" => Some(0xffc5),
        "f9" => Some(0xffc6),
        "f10" => Some(0xffc7),
        "f11" => Some(0xffc8),
        "f12" => Some(0xffc9),
        _ => None,
    }
}
