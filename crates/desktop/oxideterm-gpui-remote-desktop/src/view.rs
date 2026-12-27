// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    sync::{Arc, OnceLock},
    time::Instant,
};

use gpui::{
    AnyElement, Bounds, Corners, CursorStyle, DevicePixels, Div, HitboxBehavior, ObjectFit,
    ParentElement, Pixels, RenderImage, Styled, Window, canvas, div, fill, point, prelude::*, px,
    rgb, rgba, size, svg,
};
use oxideterm_gpui_ui::{empty_state, error_state, icons::LucideIcon};
use oxideterm_i18n::I18n;
use oxideterm_remote_desktop::{
    RemoteDesktopFrameFormat, RemoteDesktopProtocol, RemoteDesktopSessionStatus, RemoteDesktopSize,
};
use oxideterm_theme::ThemeTokens;

use crate::{
    FALLBACK_POINTER_SIZE, RemoteDesktopViewState, SharedRemoteDesktopGeometry,
    fallback_cursor_image, state::RemoteDesktopFrameSurface,
};

const VIEW_PADDING: f32 = 14.0;
const FRAME_BORDER_ALPHA: u32 = 0x80;
const FRAME_BG_ALPHA: u32 = 0x66;
const REMOTE_DESKTOP_DIAGNOSTICS_ENV: &str = "OXIDETERM_REMOTE_DESKTOP_DIAGNOSTICS";

fn localized_text(i18n: Option<&I18n>, key: &str, fallback: &str) -> String {
    i18n.map_or_else(|| fallback.to_string(), |translator| translator.t(key))
}

fn protocol_state_icon(tokens: &ThemeTokens, protocol: RemoteDesktopProtocol) -> AnyElement {
    let icon = match protocol {
        RemoteDesktopProtocol::Rdp => LucideIcon::Monitor,
        RemoteDesktopProtocol::Vnc => LucideIcon::Layers,
        RemoteDesktopProtocol::Spice => LucideIcon::Gpu,
    };
    svg()
        .path(icon.path())
        .size(px(20.0))
        .text_color(rgb(tokens.ui.accent))
        .into_any_element()
}

pub fn remote_desktop_surface(tokens: &ThemeTokens, state: &RemoteDesktopViewState) -> AnyElement {
    remote_desktop_surface_with_geometry(tokens, state, None)
}

pub fn remote_desktop_surface_with_geometry(
    tokens: &ThemeTokens,
    state: &RemoteDesktopViewState,
    geometry: Option<SharedRemoteDesktopGeometry>,
) -> AnyElement {
    remote_desktop_surface_with_geometry_and_i18n(tokens, state, geometry, None)
}

pub fn remote_desktop_surface_with_geometry_and_i18n(
    tokens: &ThemeTokens,
    state: &RemoteDesktopViewState,
    geometry: Option<SharedRemoteDesktopGeometry>,
    i18n: Option<&I18n>,
) -> AnyElement {
    remote_desktop_surface_with_appearance(tokens, state, geometry, i18n, false)
}

pub fn remote_desktop_surface_with_appearance(
    tokens: &ThemeTokens,
    state: &RemoteDesktopViewState,
    geometry: Option<SharedRemoteDesktopGeometry>,
    i18n: Option<&I18n>,
    has_background: bool,
) -> AnyElement {
    let snapshot = state.presentation();
    div()
        .size_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        // When a background is active, the enclosing `tab_canvas_surface` owns the base tint.
        .bg(if has_background {
            rgba(0x00000000)
        } else {
            rgb(tokens.ui.bg_panel)
        })
        .flex()
        .child(div().min_h(px(0.0)).flex_1().child(match snapshot.status {
            RemoteDesktopSessionStatus::Failed => {
                error_body(tokens, snapshot.message.map(str::to_owned), i18n)
            }
            status if should_render_remote_frame(status, snapshot.has_frame) => {
                // Keep the last framebuffer visible while an engine performs an
                // internal resize reconnect. The footer already exposes the
                // transient status without blanking the desktop surface.
                frame_body(
                    tokens,
                    state,
                    snapshot.protocol,
                    geometry,
                    i18n,
                    has_background,
                )
            }
            RemoteDesktopSessionStatus::Idle
            | RemoteDesktopSessionStatus::Connecting
            | RemoteDesktopSessionStatus::Reconnecting
            | RemoteDesktopSessionStatus::Disconnected => placeholder_body(
                tokens,
                snapshot.protocol,
                snapshot.status,
                snapshot.message.map(str::to_owned),
                geometry,
                i18n,
            ),
            RemoteDesktopSessionStatus::Connected => frame_body(
                tokens,
                state,
                snapshot.protocol,
                geometry,
                i18n,
                has_background,
            ),
        }))
        .into_any_element()
}

fn should_render_remote_frame(status: RemoteDesktopSessionStatus, has_frame: bool) -> bool {
    matches!(status, RemoteDesktopSessionStatus::Connected)
        || (status == RemoteDesktopSessionStatus::Reconnecting && has_frame)
}

fn frame_body(
    tokens: &ThemeTokens,
    state: &RemoteDesktopViewState,
    protocol: RemoteDesktopProtocol,
    geometry: Option<SharedRemoteDesktopGeometry>,
    i18n: Option<&I18n>,
    has_background: bool,
) -> AnyElement {
    if state.frame_size().is_some() {
        let Some(surface) = state.frame_surface() else {
            if let Some(geometry) = geometry {
                geometry.clear();
            }
            return corrupted_frame_body(tokens, state, i18n).into_any_element();
        };
        let current = state.cursor();
        let cursor = CursorGeometry {
            x: current.x,
            y: current.y,
            visible: current.visible,
            shape: current.shape.as_ref().map(|shape| CursorShapeGeometry {
                size: shape.size,
                hotspot_x: shape.hotspot_x,
                hotspot_y: shape.hotspot_y,
            }),
        };
        let cursor_image = state.cursor_image();
        // A captured pointer cannot use the hardware cursor, so the session
        // falls back to the guest or fallback cursor image in that case.
        let pointer_captured = state.pointer_captured();
        let local_cursor = state.local_cursor && !pointer_captured;

        return div()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(0x000000)
            })
            .overflow_hidden()
            .child(remote_desktop_frame_canvas(
                surface,
                cursor,
                cursor_image,
                geometry,
                if state.stretch_to_fill {
                    ObjectFit::Fill
                } else {
                    ObjectFit::Contain
                },
                local_cursor,
                pointer_captured,
                has_background,
            ))
            .into_any_element();
    }

    div()
        .size_full()
        .relative()
        .child(empty_state(
            tokens,
            protocol_state_icon(tokens, protocol),
            localized_text(
                i18n,
                "remote_desktop.waiting_first_frame_title",
                "Waiting for the first remote frame",
            ),
            Some(localized_text(
                i18n,
                "remote_desktop.waiting_first_frame_desc",
                "The helper is connected, but no desktop frame has arrived yet.",
            )),
            None,
        ))
        .when_some(geometry, |element, geometry| {
            element.child(remote_desktop_viewport_probe(geometry))
        })
        .into_any_element()
}

fn corrupted_frame_body(
    tokens: &ThemeTokens,
    state: &RemoteDesktopViewState,
    i18n: Option<&I18n>,
) -> Div {
    let details = state
        .corrupted_frame()
        .map(|frame| {
            let format_label = match frame.format {
                RemoteDesktopFrameFormat::Rgba8 => "RGBA",
                RemoteDesktopFrameFormat::Bgra8 => "BGRA",
            };
            format!(
                "{} x {}, {format_label}, {} bytes",
                frame.size.width, frame.size.height, frame.byte_len
            )
        })
        .unwrap_or_else(|| {
            localized_text(
                i18n,
                "remote_desktop.frame_incomplete_desc",
                "The framebuffer cache was not available.",
            )
        });

    div()
        .size_full()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .when(tokens.is_modern_shell(), |el| {
            el.rounded(px(tokens.radii.lg))
        })
        .border_1()
        .border_color(rgba((tokens.ui.error << 8) | FRAME_BORDER_ALPHA))
        .bg(rgba((tokens.ui.bg_sunken << 8) | FRAME_BG_ALPHA))
        .p(px(VIEW_PADDING))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(tokens.spacing.two))
        .text_color(rgb(tokens.ui.text_muted))
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_sm))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(tokens.ui.text_heading))
                .child(localized_text(
                    i18n,
                    "remote_desktop.frame_incomplete_title",
                    "Remote frame is incomplete",
                )),
        )
        .child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .child(details),
        )
}

struct CursorGeometry {
    x: u32,
    y: u32,
    visible: bool,
    shape: Option<CursorShapeGeometry>,
}

struct CursorShapeGeometry {
    size: RemoteDesktopSize,
    hotspot_x: u32,
    hotspot_y: u32,
}

fn remote_desktop_frame_canvas(
    surface: RemoteDesktopFrameSurface,
    cursor: CursorGeometry,
    cursor_image: Option<Arc<RenderImage>>,
    geometry: Option<SharedRemoteDesktopGeometry>,
    fit: ObjectFit,
    local_cursor: bool,
    pointer_captured: bool,
    has_background: bool,
) -> impl IntoElement {
    let hide_system_cursor = !local_cursor
        && (pointer_captured || should_hide_system_cursor(&cursor, cursor_image.is_some()));
    let width = surface.size.width;
    let height = surface.size.height;
    canvas(
        move |bounds, window: &mut Window, _cx| {
            let image_bounds = fit.get_bounds(
                bounds,
                size(DevicePixels(width as i32), DevicePixels(height as i32)),
            );
            if let Some(geometry) = geometry.as_ref() {
                geometry.update(
                    Some(image_bounds),
                    Some(oxideterm_remote_desktop::RemoteDesktopSize { width, height }),
                    Some(oxideterm_remote_desktop::RemoteDesktopSize::clamped(
                        f32::from(bounds.size.width).round() as u32,
                        f32::from(bounds.size.height).round() as u32,
                    )),
                    window.scale_factor(),
                );
            }
            // The letterbox margins do not accept remote pointer input.
            let cursor_hitbox = hide_system_cursor
                .then(|| window.insert_hitbox(image_bounds, HitboxBehavior::Normal));
            (image_bounds, cursor_hitbox)
        },
        move |bounds, (image_bounds, cursor_hitbox), window: &mut Window, cx| {
            if let Some(hitbox) = cursor_hitbox {
                window.set_cursor_style(CursorStyle::None, &hitbox);
            }
            if !has_background {
                window.paint_quad(fill(bounds, rgb(0x000000)));
            }
            surface.bind_renderer(window.window_handle(), cx);
            paint_remote_desktop_surface(window, image_bounds, &surface);
            if local_cursor {
                return;
            }
            let mut painted_cursor = false;
            if cursor.visible
                && let (Some(shape), Some(cursor_image)) = (cursor.shape.as_ref(), cursor_image)
                && let Some(cursor_bounds) =
                    cursor_bounds(image_bounds, width, height, &cursor, shape)
            {
                let _ = window.paint_image(
                    cursor_bounds,
                    cursor_bounds,
                    Corners::all(px(0.0)),
                    cursor_image,
                    0,
                    false,
                );
                painted_cursor = true;
            }
            // A captured pointer steals the hardware cursor, so draw a local
            // fallback arrow whenever the guest publishes no cursor shape.
            if !painted_cursor
                && pointer_captured
                && let Some(cursor_bounds) =
                    fallback_cursor_bounds(image_bounds, width, height, &cursor)
            {
                let _ = window.paint_image(
                    cursor_bounds,
                    cursor_bounds,
                    Corners::all(px(0.0)),
                    fallback_cursor_image(),
                    0,
                    false,
                );
            }
        },
    )
    .size_full()
}

fn paint_remote_desktop_surface(
    window: &mut Window,
    image_bounds: Bounds<Pixels>,
    surface: &RemoteDesktopFrameSurface,
) {
    debug_assert!(surface.generation > 0);
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    if let Some(native) = &surface.native {
        native.paint(window, image_bounds, surface.texture.size());
        return;
    }
    let diagnostics_enabled = remote_desktop_view_diagnostics_enabled();
    let upload_started_at = diagnostics_enabled.then(Instant::now);
    let mut upload_count = 0usize;
    let mut upload_bytes = 0usize;
    let mut upload_pixels = 0u64;
    let mut largest_upload_pixels = 0u64;
    let renderer_resource_generation = window.renderer_resource_generation();
    let updates = surface.pending_texture_uploads(renderer_resource_generation);
    let mut uploaded_count = 0usize;
    let mut draw_count = 0usize;
    for update in updates.iter() {
        let rect_pixels =
            u64::from(update.rect.width).saturating_mul(u64::from(update.rect.height));
        let rect_bytes = update.bytes.len();
        let update_bounds = Bounds::new(
            point(
                DevicePixels(update.rect.x as i32),
                DevicePixels(update.rect.y as i32),
            ),
            size(
                DevicePixels(update.rect.width as i32),
                DevicePixels(update.rect.height as i32),
            ),
        );
        use oxideterm_remote_desktop::graphics::Draw;
        let result = match update.draw {
            Some(draw) => window.draw_dynamic_texture(
                &surface.texture,
                update_bounds,
                match draw {
                    Draw::CopyRect { x, y } => gpui::TextureDraw::Copy(point(
                        DevicePixels(x as i32),
                        DevicePixels(y as i32),
                    )),
                    Draw::SolidFill { bgra } => gpui::TextureDraw::Fill(bgra),
                },
            ),
            None => {
                window.update_dynamic_texture_shared(&surface.texture, update_bounds, &update.bytes)
            }
        };
        if result.is_ok() {
            uploaded_count = uploaded_count.saturating_add(1);
            if update.draw.is_some() {
                draw_count += 1;
                continue;
            }
            upload_count = upload_count.saturating_add(1);
            upload_bytes = upload_bytes.saturating_add(rect_bytes);
            upload_pixels = upload_pixels.saturating_add(rect_pixels);
            largest_upload_pixels = largest_upload_pixels.max(rect_pixels);
        } else {
            if updates.iter().any(|u| u.draw.is_some()) {
                // Never replay a partially executed copy chain. Restore the final snapshot instead.
                uploaded_count = 0;
                surface.invalidate_renderer();
                let refresh = surface.pending_texture_uploads(renderer_resource_generation);
                if let [full] = refresh.as_slice()
                    && window
                        .update_dynamic_texture_shared(
                            &surface.texture,
                            Bounds::new(
                                point(DevicePixels(0), DevicePixels(0)),
                                surface.texture.size(),
                            ),
                            &full.bytes,
                        )
                        .is_ok()
                {
                    surface.acknowledge_texture_uploads(&refresh);
                    upload_bytes += full.bytes.len();
                    let pixels = u64::from(full.rect.width) * u64::from(full.rect.height);
                    upload_pixels += pixels;
                    largest_upload_pixels = largest_upload_pixels.max(pixels);
                    upload_count += 1;
                }
            }
            break;
        }
    }
    if uploaded_count > 0 {
        // Confirm the successful prefix once so paint does not lock and compact queues per region.
        surface.acknowledge_texture_uploads(&updates[..uploaded_count]);
    }
    if let Some(upload_started_at) = upload_started_at
        && (upload_count > 0 || draw_count > 0)
    {
        let frame_pixels =
            u64::from(surface.size.width).saturating_mul(u64::from(surface.size.height));
        let upload_ratio_per_mille = ratio_per_mille(upload_pixels, frame_pixels);
        let largest_ratio_per_mille = ratio_per_mille(largest_upload_pixels, frame_pixels);
        eprintln!(
            "[oxideterm:remote-desktop-paint] gen={} draws={draw_count} uploads={} upload_bytes={} upload_pixels={} upload_ratio_per_mille={} largest_upload_ratio_per_mille={} upload_us={}",
            surface.generation,
            upload_count,
            upload_bytes,
            upload_pixels,
            upload_ratio_per_mille,
            largest_ratio_per_mille,
            duration_micros_u64(upload_started_at.elapsed()),
        );
    }
    let texture = Arc::clone(&surface.texture);
    let _ = window.paint_dynamic_texture(image_bounds, Corners::all(px(0.0)), texture, false);
}

fn remote_desktop_view_diagnostics_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(REMOTE_DESKTOP_DIAGNOSTICS_ENV).is_some())
}

fn duration_micros_u64(duration: std::time::Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

fn ratio_per_mille(value: u64, total: u64) -> u64 {
    if total == 0 {
        return 0;
    }
    value.saturating_mul(1_000) / total
}

fn should_hide_system_cursor(cursor: &CursorGeometry, cursor_image_available: bool) -> bool {
    !cursor.visible || cursor_image_available
}

fn remote_desktop_viewport_probe(geometry: SharedRemoteDesktopGeometry) -> impl IntoElement {
    canvas(
        move |bounds, window: &mut Window, _cx| {
            // The placeholder has no remote framebuffer yet, but the app can
            // still use this measured viewport to request the initial desktop
            // size before starting the helper.
            geometry.update(
                None,
                None,
                Some(oxideterm_remote_desktop::RemoteDesktopSize::clamped(
                    f32::from(bounds.size.width).round() as u32,
                    f32::from(bounds.size.height).round() as u32,
                )),
                window.scale_factor(),
            );
            bounds
        },
        |_bounds, _state, _window: &mut Window, _cx| {},
    )
    .absolute()
    .inset_0()
}

fn fallback_cursor_bounds(
    image_bounds: Bounds<Pixels>,
    frame_width: u32,
    frame_height: u32,
    cursor: &CursorGeometry,
) -> Option<Bounds<Pixels>> {
    if frame_width == 0 || frame_height == 0 {
        return None;
    }
    let scale_x = f32::from(image_bounds.size.width) / frame_width as f32;
    let scale_y = f32::from(image_bounds.size.height) / frame_height as f32;
    Some(Bounds::new(
        point(
            image_bounds.origin.x + px(cursor.x as f32 * scale_x),
            image_bounds.origin.y + px(cursor.y as f32 * scale_y),
        ),
        size(
            px(FALLBACK_POINTER_SIZE.width as f32 * scale_x),
            px(FALLBACK_POINTER_SIZE.height as f32 * scale_y),
        ),
    ))
}

fn cursor_bounds(
    image_bounds: Bounds<Pixels>,
    frame_width: u32,
    frame_height: u32,
    cursor: &CursorGeometry,
    shape: &CursorShapeGeometry,
) -> Option<Bounds<Pixels>> {
    if frame_width == 0 || frame_height == 0 {
        return None;
    }
    let scale_x = f32::from(image_bounds.size.width) / frame_width as f32;
    let scale_y = f32::from(image_bounds.size.height) / frame_height as f32;
    let left = (cursor.x as f32 - shape.hotspot_x as f32) * scale_x;
    let top = (cursor.y as f32 - shape.hotspot_y as f32) * scale_y;
    Some(Bounds::new(
        point(
            image_bounds.origin.x + px(left),
            image_bounds.origin.y + px(top),
        ),
        size(
            px(shape.size.width as f32 * scale_x),
            px(shape.size.height as f32 * scale_y),
        ),
    ))
}

fn placeholder_body(
    tokens: &ThemeTokens,
    protocol: RemoteDesktopProtocol,
    status: RemoteDesktopSessionStatus,
    message: Option<String>,
    geometry: Option<SharedRemoteDesktopGeometry>,
    i18n: Option<&I18n>,
) -> AnyElement {
    let (key, fallback) = match status {
        RemoteDesktopSessionStatus::Idle => {
            ("remote_desktop.status_idle", "Remote desktop is idle")
        }
        RemoteDesktopSessionStatus::Connecting => {
            ("remote_desktop.status_connecting", "Opening remote desktop")
        }
        RemoteDesktopSessionStatus::Reconnecting => (
            "remote_desktop.status_reconnecting",
            "Reconnecting remote desktop",
        ),
        RemoteDesktopSessionStatus::Disconnected => (
            "remote_desktop.status_disconnected",
            "Remote desktop disconnected",
        ),
        RemoteDesktopSessionStatus::Connected | RemoteDesktopSessionStatus::Failed => {
            ("remote_desktop.status_default", "Remote desktop")
        }
    };
    let title = localized_text(i18n, key, fallback);

    div()
        .size_full()
        .relative()
        .child(empty_state(
            tokens,
            protocol_state_icon(tokens, protocol),
            title,
            message,
            None,
        ))
        .when_some(geometry, |element, geometry| {
            element.child(remote_desktop_viewport_probe(geometry))
        })
        .into_any_element()
}

fn error_body(tokens: &ThemeTokens, message: Option<String>, i18n: Option<&I18n>) -> AnyElement {
    error_state(
        tokens,
        svg()
            .path(LucideIcon::AlertCircle.path())
            .size(px(20.0))
            .text_color(rgb(tokens.ui.error)),
        localized_text(i18n, "remote_desktop.error_title", "Remote desktop failed"),
        message.or_else(|| {
            Some(localized_text(
                i18n,
                "remote_desktop.error_default_desc",
                "The helper reported a connection failure.",
            ))
        }),
        None,
    )
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnecting_session_keeps_last_frame_visible() {
        assert!(should_render_remote_frame(
            RemoteDesktopSessionStatus::Reconnecting,
            true
        ));
        assert!(!should_render_remote_frame(
            RemoteDesktopSessionStatus::Reconnecting,
            false
        ));
    }
}
