use anyhow::Context as _;
use uuid::Uuid;
use x11rb::{
    connection::Connection as _,
    protocol::xproto::{AtomEnum, ConnectionExt as _},
    xcb_ffi::XCBConnection,
};

use crate::{Bounds, DisplayId, Pixels, PlatformDisplay, Size, point, px};

#[derive(Debug)]
pub(crate) struct X11Display {
    x_screen_index: usize,
    bounds: Bounds<Pixels>,
    work_area: Option<Bounds<Pixels>>,
    uuid: Uuid,
}

impl X11Display {
    pub(crate) fn new(
        xcb: &XCBConnection,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let screen = xcb
            .setup()
            .roots
            .get(x_screen_index)
            .with_context(|| format!("No screen found with index {x_screen_index}"))?;
        Ok(Self {
            x_screen_index,
            bounds: Bounds {
                origin: Default::default(),
                size: Size {
                    width: px(screen.width_in_pixels as f32 / scale_factor),
                    height: px(screen.height_in_pixels as f32 / scale_factor),
                },
            },
            work_area: None,
            uuid: Uuid::from_bytes([0; 16]),
        })
    }

    /// DuskTerm patch: the display with its work area, read from the root window's
    /// `_NET_WORKAREA` for the current desktop (`_NET_CURRENT_DESKTOP`). Costs two round trips,
    /// so only the display queries the app makes use it, not window creation.
    pub(crate) fn with_work_area(
        xcb: &XCBConnection,
        scale_factor: f32,
        x_screen_index: usize,
    ) -> anyhow::Result<Self> {
        let mut display = Self::new(xcb, scale_factor, x_screen_index)?;
        display.work_area = work_area(xcb, scale_factor, x_screen_index, display.bounds);
        Ok(display)
    }
}

/// `_NET_WORKAREA` of the current desktop in logical pixels, when the window manager sets one
/// that lies inside the screen.
fn work_area(
    xcb: &XCBConnection,
    scale_factor: f32,
    x_screen_index: usize,
    bounds: Bounds<Pixels>,
) -> Option<Bounds<Pixels>> {
    let root = xcb.setup().roots.get(x_screen_index)?.root;
    let atom = |name: &[u8]| {
        xcb.intern_atom(true, name)
            .ok()?
            .reply()
            .ok()
            .map(|reply| reply.atom)
            .filter(|atom| *atom != 0)
    };
    let workarea = atom(b"_NET_WORKAREA")?;
    let desktop = atom(b"_NET_CURRENT_DESKTOP")
        .and_then(|current| {
            xcb.get_property(false, root, current, AtomEnum::CARDINAL, 0, 1)
                .ok()?
                .reply()
                .ok()?
                .value32()?
                .next()
        })
        .unwrap_or(0) as usize;
    let reply = xcb
        .get_property(false, root, workarea, AtomEnum::CARDINAL, 0, 4 * 64)
        .ok()?
        .reply()
        .ok()?;
    let values: Vec<u32> = reply.value32()?.collect();
    let quad = values
        .chunks_exact(4)
        .nth(desktop)
        .or_else(|| values.chunks_exact(4).next())?;
    let logical = |value: u32| px(value as f32 / scale_factor);
    let area = Bounds {
        origin: point(logical(quad[0]), logical(quad[1])),
        size: Size {
            width: logical(quad[2]),
            height: logical(quad[3]),
        },
    };
    let inside = area.size.width > px(0.0)
        && area.size.height > px(0.0)
        && area.origin.x >= bounds.origin.x
        && area.origin.y >= bounds.origin.y
        && area.origin.x + area.size.width <= bounds.origin.x + bounds.size.width
        && area.origin.y + area.size.height <= bounds.origin.y + bounds.size.height;
    inside.then_some(area)
}

impl PlatformDisplay for X11Display {
    fn id(&self) -> DisplayId {
        DisplayId(self.x_screen_index as u32)
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn visible_bounds(&self) -> Bounds<Pixels> {
        self.work_area.unwrap_or(self.bounds)
    }
}
