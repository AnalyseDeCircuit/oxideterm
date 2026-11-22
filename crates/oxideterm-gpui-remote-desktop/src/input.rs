// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{cell::RefCell, rc::Rc};

use gpui::{Bounds, Pixels, Point};
use oxideterm_remote_desktop::{
    RemoteDesktopHelperRequest, RemoteDesktopSize, RemoteDesktopWheelDelta,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteDesktopMappedPoint {
    pub x: u32,
    pub y: u32,
}

#[derive(Clone, Default)]
pub struct SharedRemoteDesktopGeometry(Rc<RefCell<RemoteDesktopGeometry>>);

#[derive(Clone, Copy, Debug)]
struct RemoteDesktopGeometry {
    image_bounds: Option<Bounds<Pixels>>,
    frame_size: Option<RemoteDesktopSize>,
    viewport_size: Option<RemoteDesktopSize>,
    scale_factor: f32,
}

impl Default for RemoteDesktopGeometry {
    fn default() -> Self {
        Self {
            image_bounds: None,
            frame_size: None,
            viewport_size: None,
            scale_factor: 1.0,
        }
    }
}

impl SharedRemoteDesktopGeometry {
    pub fn clear(&self) {
        *self.0.borrow_mut() = RemoteDesktopGeometry::default();
    }

    pub(crate) fn update(
        &self,
        image_bounds: Option<Bounds<Pixels>>,
        frame_size: Option<RemoteDesktopSize>,
        viewport_size: Option<RemoteDesktopSize>,
        scale_factor: f32,
    ) {
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        *self.0.borrow_mut() = RemoteDesktopGeometry {
            image_bounds,
            frame_size,
            viewport_size,
            scale_factor,
        };
    }

    pub fn viewport_size(&self) -> Option<RemoteDesktopSize> {
        self.0.borrow().viewport_size
    }

    pub fn map_window_point(&self, position: Point<Pixels>) -> Option<RemoteDesktopMappedPoint> {
        let geometry = self.0.borrow();
        let bounds = geometry.image_bounds?;
        let remote_size = geometry.frame_size?;
        let viewport_width = f32::from(bounds.size.width).max(1.0);
        let viewport_height = f32::from(bounds.size.height).max(1.0);
        let local_x = f32::from(position.x) - f32::from(bounds.origin.x);
        let local_y = f32::from(position.y) - f32::from(bounds.origin.y);
        if local_x < 0.0 || local_y < 0.0 || local_x > viewport_width || local_y > viewport_height {
            return None;
        }
        RemoteDesktopViewportMapper::new(remote_size, viewport_width, viewport_height)
            .map(|mapper| mapper.map_point(local_x, local_y))
    }

    /// Scales a window-space motion delta into remote framebuffer pixels.
    ///
    /// The platform reports relative motion in device pixels (raw mouse counts),
    /// while the framebuffer is painted into logical-pixel bounds, so a scaled
    /// window needs the display scale factored out to keep the remote cursor
    /// moving at the same physical speed as the local one.
    /// Relative-pointer servers only consume deltas, so this must not clamp
    /// against the framebuffer edges the way absolute mapping does.
    pub fn map_window_delta(&self, delta: Point<Pixels>) -> Option<(f32, f32)> {
        let geometry = self.0.borrow();
        let bounds = geometry.image_bounds?;
        let remote_size = geometry.frame_size?;
        let viewport_width = (f32::from(bounds.size.width) * geometry.scale_factor).max(1.0);
        let viewport_height = (f32::from(bounds.size.height) * geometry.scale_factor).max(1.0);
        Some((
            f32::from(delta.x) * remote_size.width as f32 / viewport_width,
            f32::from(delta.y) * remote_size.height as f32 / viewport_height,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteDesktopViewportMapper {
    remote_size: RemoteDesktopSize,
    viewport_width: f32,
    viewport_height: f32,
}

impl RemoteDesktopViewportMapper {
    pub fn new(
        remote_size: RemoteDesktopSize,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Option<Self> {
        if viewport_width <= 0.0 || viewport_height <= 0.0 {
            return None;
        }

        Some(Self {
            remote_size,
            viewport_width,
            viewport_height,
        })
    }

    pub fn map_point(self, local_x: f32, local_y: f32) -> RemoteDesktopMappedPoint {
        let scaled_x = scale_axis(local_x, self.viewport_width, self.remote_size.width);
        let scaled_y = scale_axis(local_y, self.viewport_height, self.remote_size.height);
        RemoteDesktopMappedPoint {
            x: scaled_x,
            y: scaled_y,
        }
    }

    pub fn mouse_move_request(self, local_x: f32, local_y: f32) -> RemoteDesktopHelperRequest {
        let point = self.map_point(local_x, local_y);
        RemoteDesktopHelperRequest::MouseMove {
            x: point.x,
            y: point.y,
        }
    }

    pub fn resize_request(width: f32, height: f32) -> Option<RemoteDesktopHelperRequest> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }

        Some(RemoteDesktopHelperRequest::Resize {
            size: RemoteDesktopSize::clamped(width.round() as u32, height.round() as u32),
            scale_factor: None,
        })
    }

    pub fn wheel_request(delta_x: f32, delta_y: f32) -> RemoteDesktopHelperRequest {
        RemoteDesktopHelperRequest::Wheel {
            delta: RemoteDesktopWheelDelta {
                x: delta_x,
                y: delta_y,
            },
        }
    }
}

fn scale_axis(local: f32, viewport: f32, remote: u32) -> u32 {
    if remote == 0 {
        return 0;
    }

    let max = remote.saturating_sub(1) as f32;
    let ratio = (local / viewport).clamp(0.0, 1.0);
    (ratio * max).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{bounds, point, px, size};

    #[test]
    fn mapper_scales_and_clamps_points_to_remote_framebuffer() {
        let mapper = RemoteDesktopViewportMapper::new(
            RemoteDesktopSize {
                width: 1920,
                height: 1080,
            },
            960.0,
            540.0,
        )
        .unwrap();

        assert_eq!(
            mapper.map_point(480.0, 270.0),
            RemoteDesktopMappedPoint { x: 960, y: 540 }
        );
        let mapper = RemoteDesktopViewportMapper::new(
            RemoteDesktopSize {
                width: 100,
                height: 80,
            },
            50.0,
            40.0,
        )
        .unwrap();

        assert_eq!(
            mapper.map_point(-10.0, 90.0),
            RemoteDesktopMappedPoint { x: 0, y: 79 }
        );
    }

    #[test]
    fn invalid_viewport_has_no_mapper() {
        assert!(
            RemoteDesktopViewportMapper::new(
                RemoteDesktopSize {
                    width: 100,
                    height: 100,
                },
                0.0,
                10.0,
            )
            .is_none()
        );
    }

    #[test]
    fn shared_geometry_maps_only_points_inside_image_bounds() {
        let geometry = SharedRemoteDesktopGeometry::default();
        geometry.update(
            Some(bounds(
                point(px(10.0), px(20.0)),
                size(px(400.0), px(200.0)),
            )),
            Some(RemoteDesktopSize {
                width: 800,
                height: 600,
            }),
            Some(RemoteDesktopSize {
                width: 400,
                height: 200,
            }),
            1.0,
        );

        assert_eq!(
            geometry.map_window_point(point(px(210.0), px(120.0))),
            Some(RemoteDesktopMappedPoint { x: 400, y: 300 })
        );
        assert_eq!(geometry.map_window_point(point(px(9.0), px(120.0))), None);
        geometry.clear();
        assert_eq!(geometry.map_window_point(point(px(210.0), px(120.0))), None);
    }

    #[test]
    fn relative_deltas_are_converted_from_device_pixels_to_remote_pixels() {
        let geometry = SharedRemoteDesktopGeometry::default();
        // 800x600 logical pixels at 150% display scaling cover 1200x900 device
        // pixels; the remote framebuffer matches that device-pixel viewport.
        geometry.update(
            Some(bounds(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)))),
            Some(RemoteDesktopSize {
                width: 1200,
                height: 900,
            }),
            Some(RemoteDesktopSize {
                width: 800,
                height: 600,
            }),
            1.5,
        );

        let (dx, dy) = geometry
            .map_window_delta(point(px(10.0), px(-20.0)))
            .expect("geometry is complete");
        assert!((dx - 10.0).abs() < 0.001, "dx was {dx}");
        assert!((dy + 20.0).abs() < 0.001, "dy was {dy}");
    }
}
