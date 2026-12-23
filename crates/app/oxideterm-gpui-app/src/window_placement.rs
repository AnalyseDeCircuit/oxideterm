// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{App, Bounds, Pixels, WindowBounds, point, px, size};
use oxideterm_settings::{WindowGeometry, WindowUiState};
use oxideterm_theme::UiMetrics;

// Keep enough surrounding desktop visible for drag-and-drop and window switching.
const FIRST_LAUNCH_WORK_AREA_RATIO: f32 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq)]
struct LogicalWindowRect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl LogicalWindowRect {
    fn from_bounds(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
        }
    }

    fn to_bounds(self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }

    fn intersection_area(self, other: Self) -> f32 {
        let width = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let height = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        width.max(0.0) * height.max(0.0)
    }
}

pub(crate) fn default_window_bounds(cx: &App) -> Bounds<Pixels> {
    initial_window_bounds(cx, &WindowUiState::default(), true).get_bounds()
}

pub(crate) fn initial_window_bounds(
    cx: &App,
    state: &WindowUiState,
    use_system_titlebar: bool,
) -> WindowBounds {
    let visible_displays = cx
        .displays()
        .into_iter()
        .map(|display| LogicalWindowRect::from_bounds(display.visible_bounds()))
        .filter(valid_display_rect)
        .collect::<Vec<_>>();
    let primary_display = cx
        .primary_display()
        .map(|display| LogicalWindowRect::from_bounds(display.visible_bounds()))
        .filter(valid_display_rect)
        .or_else(|| visible_displays.first().copied());
    let restored = restore_window_rect(state.normal_bounds, &visible_displays, primary_display);
    let restored = if cfg!(target_os = "linux") && !use_system_titlebar {
        fit_client_frame(restored, &visible_displays, primary_display)
    } else {
        restored
    }
    .to_bounds();

    if state.fullscreen {
        WindowBounds::Fullscreen(restored)
    } else if state.maximized {
        WindowBounds::Maximized(restored)
    } else {
        WindowBounds::Windowed(restored)
    }
}

fn fit_client_frame(
    window: LogicalWindowRect,
    displays: &[LogicalWindowRect],
    primary: Option<LogicalWindowRect>,
) -> LogicalWindowRect {
    let Some(display) = display_for_window(window, displays).or(primary) else {
        return window;
    };
    // Keep a floating frame clear of panel edges, but sacrifice the gap
    // before shrinking a small display below the workspace minimum.
    let margin = oxideterm_gpui_platform::LINUX_CSD_SHADOW_SIZE + 12.0;
    let metrics = UiMetrics::tauri_default();
    let gap = |span: f32, min: f32| margin.min(((span - min) / 2.0).max(0.0));
    let x = gap(display.width, metrics.window_min_width);
    let y = gap(display.height, metrics.window_min_height);
    fit_window_to_display(
        window,
        LogicalWindowRect {
            x: display.x + x,
            y: display.y + y,
            width: display.width - 2.0 * x,
            height: display.height - 2.0 * y,
        },
    )
}

fn display_for_window(
    window: LogicalWindowRect,
    displays: &[LogicalWindowRect],
) -> Option<LogicalWindowRect> {
    displays
        .iter()
        .copied()
        .map(|display| (display, window.intersection_area(display)))
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .filter(|(_, area)| *area > 0.0)
        .map(|(display, _)| display)
}

fn restore_window_rect(
    saved: Option<WindowGeometry>,
    visible_displays: &[LogicalWindowRect],
    primary_display: Option<LogicalWindowRect>,
) -> LogicalWindowRect {
    let desired = saved
        .filter(|geometry| geometry.width > 0 && geometry.height > 0)
        .map(|geometry| LogicalWindowRect {
            x: geometry.x as f32,
            y: geometry.y as f32,
            width: geometry.width as f32,
            height: geometry.height as f32,
        });
    let Some(primary_display) = primary_display else {
        // Wayland can report outputs after the application creates its first window.
        // A bootstrap size is not a monitor boundary and must not clip saved bounds.
        return desired.unwrap_or_else(|| {
            let metrics = UiMetrics::tauri_default();
            LogicalWindowRect {
                x: 0.0,
                y: 0.0,
                width: metrics.window_min_width,
                height: metrics.window_min_height,
            }
        });
    };
    let Some(desired) = desired else {
        return centered_default_window(primary_display);
    };

    match display_for_window(desired, visible_displays) {
        Some(display) => fit_window_to_display(desired, display),
        None => center_window_on_display(desired, primary_display),
    }
}

fn valid_display_rect(display: &LogicalWindowRect) -> bool {
    display.x.is_finite()
        && display.y.is_finite()
        && display.width.is_finite()
        && display.height.is_finite()
        && display.width > 0.0
        && display.height > 0.0
}

fn centered_default_window(display: LogicalWindowRect) -> LogicalWindowRect {
    center_window_on_display(
        LogicalWindowRect {
            x: display.x,
            y: display.y,
            width: (display.width * FIRST_LAUNCH_WORK_AREA_RATIO).round(),
            height: (display.height * FIRST_LAUNCH_WORK_AREA_RATIO).round(),
        },
        display,
    )
}

fn center_window_on_display(
    window: LogicalWindowRect,
    display: LogicalWindowRect,
) -> LogicalWindowRect {
    let mut fitted = fit_window_to_display(window, display);
    fitted.x = display.x + (display.width - fitted.width) / 2.0;
    fitted.y = display.y + (display.height - fitted.height) / 2.0;
    fitted
}

fn fit_window_to_display(
    window: LogicalWindowRect,
    display: LogicalWindowRect,
) -> LogicalWindowRect {
    let metrics = UiMetrics::tauri_default();
    let minimum_width = metrics.window_min_width.min(display.width);
    let minimum_height = metrics.window_min_height.min(display.height);
    let width = window.width.clamp(minimum_width, display.width);
    let height = window.height.clamp(minimum_height, display.height);
    // Adding the origin first can round a full-span window's upper bound below the origin.
    let max_x = display.x + (display.width - width);
    let max_y = display.y + (display.height - height);
    LogicalWindowRect {
        x: window.x.clamp(display.x, max_x),
        y: window.y.clamp(display.y, max_y),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_size_survives_missing_startup_display_information() {
        let restored = restore_window_rect(
            Some(WindowGeometry {
                x: 120,
                y: 90,
                width: 1100,
                height: 720,
            }),
            &[],
            None,
        );
        assert_eq!(
            restored,
            LogicalWindowRect {
                x: 120.0,
                y: 90.0,
                width: 1100.0,
                height: 720.0,
            }
        );
    }

    #[test]
    fn missing_display_uses_bootstrap_size_only_without_valid_saved_bounds() {
        for saved in [
            None,
            Some(WindowGeometry {
                x: 120,
                y: 90,
                width: 0,
                height: 720,
            }),
            Some(WindowGeometry {
                x: 120,
                y: 90,
                width: 1100,
                height: -1,
            }),
        ] {
            assert_eq!(
                restore_window_rect(saved, &[], None),
                LogicalWindowRect {
                    x: 0.0,
                    y: 0.0,
                    width: 800.0,
                    height: 600.0,
                }
            );
        }
    }

    #[test]
    fn known_displays_still_constrain_and_recenter_saved_windows() {
        let primary = LogicalWindowRect {
            x: 0.0,
            y: 0.0,
            width: 1600.0,
            height: 900.0,
        };
        let secondary = LogicalWindowRect {
            x: 1600.0,
            y: 0.0,
            width: 1280.0,
            height: 1024.0,
        };
        for (name, saved, expected) in [
            (
                "oversized",
                Some(WindowGeometry {
                    x: 100,
                    y: 80,
                    width: 2000,
                    height: 1200,
                }),
                LogicalWindowRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1600.0,
                    height: 900.0,
                },
            ),
            (
                "disconnected display",
                Some(WindowGeometry {
                    x: -2000,
                    y: 100,
                    width: 1100,
                    height: 720,
                }),
                LogicalWindowRect {
                    x: 250.0,
                    y: 90.0,
                    width: 1100.0,
                    height: 720.0,
                },
            ),
            (
                "secondary display",
                Some(WindowGeometry {
                    x: 1720,
                    y: 90,
                    width: 1100,
                    height: 720,
                }),
                LogicalWindowRect {
                    x: 1720.0,
                    y: 90.0,
                    width: 1100.0,
                    height: 720.0,
                },
            ),
            (
                "first launch",
                None,
                LogicalWindowRect {
                    x: 160.0,
                    y: 90.0,
                    width: 1280.0,
                    height: 720.0,
                },
            ),
        ] {
            assert_eq!(
                restore_window_rect(saved, &[primary, secondary], Some(primary)),
                expected,
                "{name}",
            );
        }

        // At 150% scaling, a full width or height must pin only that axis (#990).
        let scaled = LogicalWindowRect {
            x: 100.0 / 1.5,
            y: -154.0 / 1.5,
            width: 1280.0,
            height: 1040.0 / 1.5,
        };
        for (width, height, expected) in [
            (
                1000,
                694,
                LogicalWindowRect {
                    x: 100.0,
                    width: 1000.0,
                    ..scaled
                },
            ),
            (
                1280,
                600,
                LogicalWindowRect {
                    y: -60.0,
                    height: 600.0,
                    ..scaled
                },
            ),
        ] {
            let saved = WindowGeometry {
                x: 100,
                y: -60,
                width,
                height,
            };
            assert_eq!(
                restore_window_rect(Some(saved), &[scaled], Some(scaled)),
                expected
            );
        }

        // A saved full-work-area window on the second monitor needs room
        // for both shadows; a second restore must not subtract them again.
        let fitted = fit_client_frame(secondary, &[primary, secondary], Some(primary));
        assert_eq!(
            fitted,
            LogicalWindowRect {
                x: 1632.0,
                y: 32.0,
                width: 1216.0,
                height: 960.0,
            }
        );
        assert_eq!(
            fit_client_frame(fitted, &[primary, secondary], Some(primary)),
            fitted
        );
    }
}
