use gpui::{Pixels, Point, ScrollEvent, ScrollHandle, px};

/// Applies dominant wheel movement to a measured horizontal breadcrumb viewport.
pub fn scroll_breadcrumb_by_wheel(
    scroll_handle: &ScrollHandle,
    event: &ScrollEvent,
    line_height: Pixels,
) -> Option<bool> {
    let max_scroll = f32::from(scroll_handle.max_offset().x);
    if max_scroll <= 0.0 {
        return None;
    }
    let width = scroll_handle.bounds().size.width;
    let delta = event
        .delta
        .pixel_delta_for_viewport(line_height, gpui::size(width, width));
    let wheel_delta = dominant_wheel_delta(f32::from(delta.x), f32::from(delta.y));
    if wheel_delta == 0.0 {
        return None;
    }
    let current_scroll = f32::from(-scroll_handle.offset().x).clamp(0.0, max_scroll);
    let next_scroll = breadcrumb_scroll_after_wheel(current_scroll, wheel_delta, max_scroll);
    if (next_scroll - current_scroll).abs() < 0.01 {
        // Consume boundary wheel events so the file list behind the path bar does not scroll.
        return Some(false);
    }
    // GPUI represents rightward content movement as a negative x offset.
    scroll_handle.set_offset(Point::new(px(-next_scroll), px(0.0)));
    Some(true)
}

fn dominant_wheel_delta(delta_x: f32, delta_y: f32) -> f32 {
    if delta_x.abs() > delta_y.abs() {
        delta_x
    } else {
        delta_y
    }
}

fn breadcrumb_scroll_after_wheel(current_scroll: f32, wheel_delta: f32, max_scroll: f32) -> f32 {
    (current_scroll - wheel_delta).clamp(0.0, max_scroll)
}
