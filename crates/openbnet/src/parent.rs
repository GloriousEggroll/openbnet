// SPDX-License-Identifier: GPL-3.0-or-later
//! Tells a Wayland desktop about new windows: their icon, and that one belongs
//! to another, so that it
//! opens in the middle of that one and stays above it. A program cannot place
//! its windows there itself. iced has no setting for this, and what it lets a
//! program do with a window comes after the desktop has placed it; hence the
//! hook in `vendor/iced_winit`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard, PoisonError};

use iced::window::Id;
use iced::window::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::{Connection, Proxy};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use winit::platform::wayland::WindowExtWayland;
use winit::window::Window;

use crate::icon;

#[derive(Default)]
struct Windows {
    /// The `xdg_toplevel` of every window that is open.
    open: HashMap<Id, usize>,
    /// The window that one about to open belongs to.
    parents: HashMap<Id, Id>,
}

static WINDOWS: Mutex<Option<Windows>> = Mutex::new(None);

fn windows() -> MutexGuard<'static, Option<Windows>> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// To be called once, before any window is opened.
pub fn watch() {
    iced_winit::on_created(created);
}

/// `child`, which was asked for but is not there yet, belongs to `parent`.
pub fn adopt(child: Id, parent: Id) {
    windows().get_or_insert_default().parents.insert(child, parent);
}

/// To be called before a window closes.
pub fn closing(window: Id) {
    let mut windows = windows();
    let windows = windows.get_or_insert_default();
    windows.open.remove(&window);
    windows.parents.remove(&window);
}

fn created(id: Id, window: &Window) {
    // There is none on X11.
    let Some(toplevel) = window.xdg_toplevel() else {
        return;
    };
    let mut windows = windows();
    let windows = windows.get_or_insert_default();
    windows.open.insert(id, toplevel.as_ptr() as usize);
    let parent = windows.parents.remove(&id).and_then(|parent| windows.open.get(&parent));
    let parent = parent.and_then(|parent| NonNull::new(*parent as *mut c_void));
    // Without these the desktop places the window as it likes, under an icon
    // of its choice.
    let _ = introduce(window, toplevel, parent);
}

/// Tells the desktop the icon of a window, and which one it belongs to.
fn introduce(
    window: &Window,
    toplevel: NonNull<c_void>,
    parent: Option<NonNull<c_void>>,
) -> Option<()> {
    let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: the display is the one of the event loop that calls this.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let proxy = |pointer: NonNull<c_void>| {
        // SAFETY: both windows are open: `toplevel` is borrowed from the
        // caller, and others are forgotten by `closing` before they are
        // destroyed, which happens on this same thread.
        let id = unsafe { ObjectId::from_ptr(XdgToplevel::interface(), pointer.as_ptr().cast()) };
        XdgToplevel::from_id(&connection, id.ok()?).ok()
    };
    let toplevel = proxy(toplevel)?;
    if let Some(parent) = parent.and_then(proxy) {
        toplevel.set_parent(Some(&parent));
    }
    icon::set(&connection, &toplevel);
    connection.flush().ok()
}
