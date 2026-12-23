use anyhow::Context as _;
use uuid::Uuid;
use x11rb::{
    connection::Connection as _,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{self, ConnectionExt as _},
    },
    xcb_ffi::XCBConnection,
};

use super::XcbAtoms;
use gpui::{Bounds, DevicePixels, DisplayId, Pixels, PlatformDisplay, Point, Size, px};

#[derive(Debug)]
pub(crate) struct X11Display {
    display_id: DisplayId,
    x_screen_index: usize,
    bounds: Bounds<Pixels>,
    work_area: Option<Bounds<Pixels>>,
    physical_bounds: Bounds<DevicePixels>,
    scale_factor: f32,
    uuid: Uuid,
    primary: bool,
}

// EWMH stores a rectangle per virtual desktop, not per RandR monitor.
fn current_work_area(
    xcb: &XCBConnection,
    root: xproto::Window,
    atoms: &XcbAtoms,
    scale_factor: f32,
) -> Option<Bounds<Pixels>> {
    let cardinal = xproto::AtomEnum::CARDINAL;
    let desktop = xcb
        .get_property(false, root, atoms._NET_CURRENT_DESKTOP, cardinal, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()?;
    let offset = desktop.checked_mul(4)?;
    let reply = xcb
        .get_property(false, root, atoms._NET_WORKAREA, cardinal, offset, 4)
        .ok()?
        .reply()
        .ok()?;
    let mut values = reply.value32()?;
    let area = Bounds {
        origin: Point {
            x: DevicePixels(values.next()? as i32),
            y: DevicePixels(values.next()? as i32),
        },
        size: Size {
            width: DevicePixels(i32::try_from(values.next()?).ok()?),
            height: DevicePixels(i32::try_from(values.next()?).ok()?),
        },
    };
    (!area.is_empty()).then(|| area.to_pixels(scale_factor))
}

fn randr_display_id(screen_index: usize, monitor_name: u32) -> DisplayId {
    DisplayId::new(((screen_index as u64) << 32) | u64::from(monitor_name))
}

fn select_window_display(
    mut displays: Vec<X11Display>,
    requested_id: Option<DisplayId>,
    fallback_screen_index: usize,
    screen_count: usize,
) -> Result<X11Display, usize> {
    if let Some(requested_id) = requested_id
        && let Some(index) = displays.iter().position(|display| {
            display.display_id == requested_id && display.x_screen_index < screen_count
        })
    {
        return Ok(displays.swap_remove(index));
    }

    let fallback_screen = if fallback_screen_index < screen_count {
        fallback_screen_index
    } else {
        0
    };

    if let Some(index) = displays
        .iter()
        .position(|display| display.x_screen_index == fallback_screen && display.primary)
        .or_else(|| {
            displays
                .iter()
                .position(|display| display.x_screen_index == fallback_screen)
        })
        .or_else(|| {
            displays
                .iter()
                .position(|display| display.x_screen_index < screen_count && display.primary)
        })
        .or_else(|| {
            displays
                .iter()
                .position(|display| display.x_screen_index < screen_count)
        })
    {
        return Ok(displays.swap_remove(index));
    }

    Err(fallback_screen)
}

impl X11Display {
    pub(crate) fn new(
        xcb: &XCBConnection,
        atoms: &XcbAtoms,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let screen = xcb
            .setup()
            .roots
            .get(x_screen_index)
            .with_context(|| format!("No screen found with index {x_screen_index}"))?;
        Ok(Self {
            display_id: DisplayId::new(x_screen_index as u64),
            work_area: current_work_area(xcb, screen.root, atoms, scale_factor),
            x_screen_index,
            physical_bounds: Bounds {
                origin: Default::default(),
                size: Size {
                    // X11 screen dimensions are u16, so widen them before converting to device pixels.
                    width: u32::from(screen.width_in_pixels).into(),
                    height: u32::from(screen.height_in_pixels).into(),
                },
            },
            bounds: Bounds {
                origin: Default::default(),
                size: Size {
                    width: px(screen.width_in_pixels as f32 / scale_factor),
                    height: px(screen.height_in_pixels as f32 / scale_factor),
                },
            },
            scale_factor,
            uuid: Uuid::from_bytes([0; 16]),
            primary: true,
        })
    }

    pub(crate) fn all(xcb: &XCBConnection, atoms: &XcbAtoms, scale_factor: f32) -> Vec<Self> {
        let mut displays = Vec::new();
        for (screen_index, screen) in xcb.setup().roots.iter().enumerate() {
            let Ok(monitors_cookie) = xcb.randr_get_monitors(screen.root, true) else {
                continue;
            };
            let Ok(monitors) = monitors_cookie.reply() else {
                continue;
            };
            let work_area = current_work_area(xcb, screen.root, atoms, scale_factor);
            for monitor in monitors.monitors {
                let name = xcb
                    .get_atom_name(monitor.name)
                    .ok()
                    .and_then(|cookie| cookie.reply().ok())
                    .and_then(|reply| String::from_utf8(reply.name).ok())
                    .unwrap_or_else(|| format!("monitor-{}", monitor.name));
                let stable_name = format!("{screen_index}:{name}");
                let display_id = randr_display_id(screen_index, monitor.name);
                let physical_bounds = Bounds {
                    origin: Point {
                        x: i32::from(monitor.x).into(),
                        y: i32::from(monitor.y).into(),
                    },
                    size: Size {
                        width: u32::from(monitor.width).into(),
                        height: u32::from(monitor.height).into(),
                    },
                };
                displays.push(Self {
                    display_id,
                    x_screen_index: screen_index,
                    work_area,
                    bounds: physical_bounds.to_pixels(scale_factor),
                    physical_bounds,
                    scale_factor,
                    uuid: Uuid::new_v5(&Uuid::NAMESPACE_DNS, stable_name.as_bytes()),
                    primary: monitor.primary,
                });
            }
        }
        if displays.is_empty() {
            displays.extend(xcb.setup().roots.iter().enumerate().filter_map(
                |(screen_index, _)| Self::new(xcb, atoms, scale_factor, screen_index).ok(),
            ));
        }
        displays
    }

    pub(crate) fn primary(
        xcb: &XCBConnection,
        atoms: &XcbAtoms,
        scale_factor: f32,
    ) -> Option<Self> {
        let mut displays = Self::all(xcb, atoms, scale_factor);
        let primary_index = displays
            .iter()
            .position(|display| display.primary)
            .unwrap_or(0);
        (primary_index < displays.len()).then(|| displays.swap_remove(primary_index))
    }

    pub(crate) fn resolve_for_window(
        xcb: &XCBConnection,
        atoms: &XcbAtoms,
        scale_factor: f32,
        requested_id: Option<DisplayId>,
        fallback_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let screen_count = xcb.setup().roots.len();
        anyhow::ensure!(screen_count > 0, "X11 connection reported no screens");

        match select_window_display(
            Self::all(xcb, atoms, scale_factor),
            requested_id,
            fallback_screen_index,
            screen_count,
        ) {
            Ok(display) => Ok(display),
            Err(screen_index) => Self::new(xcb, atoms, scale_factor, screen_index),
        }
    }

    pub(crate) fn x_screen_index(&self) -> usize {
        self.x_screen_index
    }
}

impl PlatformDisplay for X11Display {
    // An X screen spans every monitor, so it has no single refresh rate.
    fn refresh_interval(&self) -> Option<std::time::Duration> {
        None
    }

    fn id(&self) -> DisplayId {
        self.display_id
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn visible_bounds(&self) -> Bounds<Pixels> {
        self.work_area
            .map(|area| self.bounds.intersect(&area))
            .filter(|visible| !visible.is_empty())
            .unwrap_or(self.bounds)
    }

    fn physical_bounds(&self) -> Bounds<DevicePixels> {
        self.physical_bounds
    }

    fn scale_factor(&self) -> f32 {
        self.scale_factor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_display(display_id: DisplayId, x_screen_index: usize, primary: bool) -> X11Display {
        X11Display {
            display_id,
            x_screen_index,
            bounds: Bounds::default(),
            work_area: None,
            physical_bounds: Bounds::default(),
            scale_factor: 1.0,
            uuid: Uuid::nil(),
            primary,
        }
    }

    #[test]
    fn visible_bounds_clip_the_root_work_area_to_each_monitor() {
        let mut display = test_display(DisplayId::new(1), 0, false);
        display.bounds = Bounds::new(
            gpui::point(px(1280.), px(0.)),
            gpui::size(px(1024.), px(768.)),
        );
        display.work_area = Some(Bounds::new(
            gpui::point(px(0.), px(30.)),
            gpui::size(px(2304.), px(900.)),
        ));
        assert_eq!(
            display.visible_bounds(),
            Bounds::new(
                gpui::point(px(1280.), px(30.)),
                gpui::size(px(1024.), px(738.))
            )
        );
        display.work_area = Some(Bounds::new(
            Point::default(),
            gpui::size(px(1280.), px(768.)),
        ));
        assert_eq!(display.visible_bounds(), display.bounds);
    }

    #[test]
    fn select_window_display_resolves_randr_ids_and_falls_back_safely() {
        // Reproduces #958: single X11 screen (index 0) whose RandR monitor atom is 386.
        let primary_id = randr_display_id(0, 386);
        let secondary_id = randr_display_id(0, 387);
        let resolved = select_window_display(
            vec![
                test_display(primary_id, 0, true),
                test_display(secondary_id, 0, false),
            ],
            Some(primary_id),
            0,
            1,
        )
        .expect("matching RandR monitor should resolve");
        assert_eq!(resolved.id(), primary_id);
        assert_eq!(resolved.x_screen_index(), 0);

        // Multi-screen X11 setup preserves the real screen index (> 0) for monitors on other screens.
        let screen1_id = randr_display_id(1, 412);
        let multi = select_window_display(
            vec![
                test_display(primary_id, 0, true),
                test_display(screen1_id, 1, false),
            ],
            Some(screen1_id),
            0,
            2,
        )
        .expect("monitor on X11 screen 1 should resolve to screen 1");
        assert_eq!(multi.id(), screen1_id);
        assert_eq!(multi.x_screen_index(), 1);

        // Unplugged/stale DisplayId falls back to the primary display on the default X11 screen.
        let stale = select_window_display(
            vec![
                test_display(secondary_id, 0, false),
                test_display(primary_id, 0, true),
            ],
            Some(randr_display_id(0, 999)),
            0,
            1,
        )
        .expect("stale DisplayId should fall back to primary monitor");
        assert_eq!(stale.id(), primary_id);
        assert_eq!(stale.x_screen_index(), 0);

        // Empty display list with an out-of-range fallback screen clamps to screen 0.
        assert_eq!(
            select_window_display(Vec::new(), Some(primary_id), 5, 1).unwrap_err(),
            0
        );
    }
}
