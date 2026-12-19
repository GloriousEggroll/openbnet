// SPDX-License-Identifier: GPL-3.0-or-later
//! Gives a Wayland desktop openbnet's icon for its windows. Otherwise it
//! takes the one of an installed `openbattlenet.desktop`, if there is any. winit
//! sets the icon of a window on X11 only.

use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::sync::{Mutex, PoisonError};

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_buffer, wl_registry, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::{
    xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1, xdg_toplevel_icon_v1::XdgToplevelIconV1,
};

use crate::notify::rasterize;

/// For taskbars, window switchers and title bars, on displays of any scale.
const SIZES: [u32; 5] = [32, 48, 64, 128, 256];
const CHANNELS: u32 = 4;

/// Nothing openbnet asks for here has an answer it needs.
struct Ignore;

struct Desktop {
    queue: EventQueue<Ignore>,
    manager: XdgToplevelIconManagerV1,
    shm: wl_shm::WlShm,
}

enum State {
    Unasked,
    /// The desktop does not know icons of windows.
    Unable,
    /// Never dropped: by the end of the program the connection it needs may
    /// be gone already.
    Ready(&'static mut Desktop),
}

static STATE: Mutex<State> = Mutex::new(State::Unasked);

/// Sets the icon of a window that has not been drawn yet. `connection` is
/// the one of the event loop, so it is the same for every window.
pub fn set(connection: &Connection, window: &XdgToplevel) {
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if matches!(*state, State::Unasked) {
        *state = match connect(connection) {
            Some(desktop) => State::Ready(Box::leak(Box::new(desktop))),
            None => State::Unable,
        };
    }
    if let State::Ready(desktop) = &mut *state {
        let _ = desktop.queue.dispatch_pending(&mut Ignore);
        if let Err(error) = give(desktop, window) {
            eprintln!("openbnet: no icon for the window: {error}");
        }
    }
}

fn connect(connection: &Connection) -> Option<Desktop> {
    let (globals, queue) = registry_queue_init::<Ignore>(connection).ok()?;
    let handle = queue.handle();
    let manager = globals.bind(&handle, 1..=1, ()).ok()?;
    let shm = globals.bind(&handle, 1..=1, ()).ok()?;
    Some(Desktop { queue, manager, shm })
}

fn give(desktop: &Desktop, window: &XdgToplevel) -> std::io::Result<()> {
    let drawings: Vec<(u32, Vec<u8>)> = SIZES
        .into_iter()
        .filter_map(|size| Some((size, shared_pixels(&rasterize(crate::look::icon(), size)?.2))))
        .collect();
    let total: usize = drawings.iter().map(|(_, pixels)| pixels.len()).sum();
    if total == 0 {
        return Err(std::io::Error::other("it could not be drawn"));
    }
    let mut memory = File::from(memfd_create("openbnet-icon", MemfdFlags::CLOEXEC)?);
    for (_, pixels) in &drawings {
        memory.write_all(pixels)?;
    }

    let handle = desktop.queue.handle();
    let pool = desktop.shm.create_pool(memory.as_fd(), total as i32, &handle, ());
    let icon = desktop.manager.create_icon(&handle, ());
    let mut offset = 0;
    let mut buffers = Vec::new();
    for (size, pixels) in &drawings {
        let side = *size as i32;
        let row = side * CHANNELS as i32;
        let format = wl_shm::Format::Argb8888;
        let buffer = pool.create_buffer(offset, side, side, row, format, &handle, ());
        icon.add_buffer(&buffer, 1);
        buffers.push(buffer);
        offset += pixels.len() as i32;
    }
    desktop.manager.set_icon(window, Some(&icon));
    // The window keeps it. The buffers have to outlive the icon.
    icon.destroy();
    for buffer in buffers {
        buffer.destroy();
    }
    pool.destroy();
    Ok(())
}

/// RGBA as `Argb8888`: a little-endian number, with the colors multiplied by
/// the opacity.
fn shared_pixels(rgba: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgba.as_chunks::<{ CHANNELS as usize }>();
    let multiplied = |color: u8, alpha: u8| {
        ((u16::from(color) * u16::from(alpha) + 127) / 255) as u8
    };
    pixels
        .iter()
        .flat_map(|&[r, g, b, a]| [multiplied(b, a), multiplied(g, a), multiplied(r, a), a])
        .collect()
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Ignore {
    fn event(
        _: &mut Ignore,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Ignore>,
    ) {
    }
}

delegate_noop!(Ignore: ignore XdgToplevelIconManagerV1);
delegate_noop!(Ignore: ignore XdgToplevelIconV1);
delegate_noop!(Ignore: ignore wl_shm::WlShm);
delegate_noop!(Ignore: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Ignore: ignore wl_buffer::WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_are_converted() {
        let rgba = [255, 128, 0, 255, 255, 128, 0, 128, 9, 9, 9, 0];
        let shared = [0, 128, 255, 255, 0, 64, 128, 128, 0, 0, 0, 0];
        assert_eq!(shared_pixels(&rgba), shared);
    }

    #[test]
    fn the_icon_can_be_drawn_in_every_size() {
        for size in SIZES {
            let (width, height, rgba) = rasterize(crate::look::icon(), size).unwrap();
            assert_eq!((width, height), (size, size));
            assert_eq!(shared_pixels(&rgba).len() as u32, size * size * CHANNELS);
            assert!(rgba.iter().any(|value| *value != 0));
        }
    }
}
