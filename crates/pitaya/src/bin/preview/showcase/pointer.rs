//! The pointer of the system. It only moves: the app gets the clicks from the showcase, so that no
//! permission to control the computer is needed.

use gpui::{Pixels, Point};

#[cfg(target_os = "macos")]
pub struct Pointer;

#[cfg(target_os = "macos")]
impl Pointer {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self)
    }

    /// `position` counts from the top left of the main screen.
    pub fn move_to(&self, position: Point<Pixels>, _scale: f32) -> anyhow::Result<()> {
        use core_graphics::{display::CGDisplay, geometry::CGPoint};

        let position = CGPoint::new(f64::from(position.x), f64::from(position.y));
        CGDisplay::warp_mouse_cursor_position(position)
            .map_err(|error| anyhow::anyhow!("macOS did not move the pointer: error {error}"))
    }
}

#[cfg(target_os = "linux")]
pub struct Pointer {
    connection: x11rb::rust_connection::RustConnection,
    screen: u32,
}

#[cfg(target_os = "linux")]
impl Pointer {
    /// Wayland lets no program move the pointer.
    pub fn new() -> anyhow::Result<Self> {
        use anyhow::Context as _;
        use x11rb::connection::Connection as _;

        let (connection, screen) =
            x11rb::connect(None).context("the showcase needs an X11 session")?;
        let screen = connection.setup().roots[screen].root;
        Ok(Self { connection, screen })
    }

    pub fn move_to(&self, position: Point<Pixels>, scale: f32) -> anyhow::Result<()> {
        use x11rb::{connection::Connection as _, protocol::xproto::ConnectionExt as _};

        let at = |place: Pixels| (f32::from(place) * scale).round() as i16;
        let (x, y) = (at(position.x), at(position.y));
        let moved = self
            .connection
            .warp_pointer(x11rb::NONE, self.screen, 0, 0, 0, 0, x, y)?;
        moved.ignore_error();
        Ok(self.connection.flush()?)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub struct Pointer;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl Pointer {
    pub fn new() -> anyhow::Result<Self> {
        anyhow::bail!("the showcase runs on macOS, and on Linux with X11")
    }

    pub fn move_to(&self, _: Point<Pixels>, _: f32) -> anyhow::Result<()> {
        Ok(())
    }
}
