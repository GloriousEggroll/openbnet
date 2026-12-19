// SPDX-License-Identifier: GPL-3.0-or-later
//! The window around the page, like that of the official client's login
//! instead of the desktop's or the GTK theme's.

use webkit6::gtk::prelude::*;
use webkit6::gtk::{self, cairo, gdk, pango};

use crate::policy;

/// Colours of the official client's login window.
const CSS: &str = "
window.openbnet {
  background: #171a25; border-radius: 8px;
  box-shadow: inset 0 0 0 1px #2a2c36;
}
window.openbnet.maximized, window.openbnet.tiled, window.openbnet.fullscreen { border-radius: 0; }
/* Themes paint what looks like a title bar to them. */
window.openbnet > box, window.openbnet windowhandle, window.openbnet windowhandle > *,
window.openbnet windowhandle box, window.openbnet windowhandle label {
  background: none; border: none; box-shadow: none;
}
window.openbnet .top { min-height: 26px; padding: 0 4px; }
window.openbnet .top label { font-size: 10px; color: #b7becc; }
window.openbnet .top label.foreign { background: #171a25; padding: 3px 8px; }
window.openbnet .top label.insecure { font-weight: 600; color: #ff6b6b; }
window.openbnet .top button {
  min-width: 22px; min-height: 18px; padding: 0; margin: 0;
  border: none; border-radius: 3px; outline: none;
  background: none; box-shadow: none; color: #62646d;
}
window.openbnet .top button:hover, window.openbnet .top button:focus-visible {
  color: #f2f4f8;
}
";

/// Puts `view` into `window`, which gets no title bar of the desktop's: a
/// strip of its own above the page, as in the official client, with two
/// buttons, and the game it signs in to, or the name of the site when it is
/// not the publisher's own, such as that of a company one can sign in with.
pub fn install(window: &gtk::Window, view: &impl IsA<gtk::Widget>) {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(CSS);
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(window),
        &provider,
        // Above the user's own style sheet, which is written for other apps.
        gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
    );
    window.add_css_class("openbnet");

    let site = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Middle).build();
    let show = {
        let site = site.clone();
        move |window: &gtk::Window| {
            let title = window.title().unwrap_or_default();
            let (label, host) = title.split_once(" — ").unwrap_or((&title, ""));
            // Looks like openbnet's own login otherwise.
            let game = if label.starts_with("Sign in to ") { label } else { "" };
            let foreign = host.contains('.') && !policy::is_publisher(host);
            site.set_text(if foreign { host } else { game });
            if foreign || !game.is_empty() {
                site.add_css_class("foreign");
            } else {
                site.remove_css_class("foreign");
            }
            if host.starts_with("NOT SECURE") {
                site.add_css_class("insecure");
            } else {
                site.remove_css_class("insecure");
            }
        }
    };
    show(window);
    window.connect_title_notify(show);

    let minimize = button("Minimize", |cr| {
        cr.move_to(3.0, 8.0);
        cr.line_to(13.0, 8.0);
    });
    minimize.connect_clicked(on_window(window, |window| window.minimize()));
    let close = button("Close", |cr| {
        cr.move_to(3.5, 3.5);
        cr.line_to(12.5, 12.5);
        cr.move_to(12.5, 3.5);
        cr.line_to(3.5, 12.5);
    });
    close.connect_clicked(on_window(window, |window| window.close()));

    let spacer = gtk::Box::builder().hexpand(true).build();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.add_css_class("top");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    buttons.set_valign(gtk::Align::Center);
    buttons.append(&minimize);
    buttons.append(&close);
    top.append(&site);
    top.append(&spacer);
    top.append(&buttons);
    // Moves the window, like a title bar.
    let handle = gtk::WindowHandle::builder().child(&top).build();
    let layers = gtk::Box::new(gtk::Orientation::Vertical, 0);
    layers.append(&handle);
    view.as_ref().set_vexpand(true);
    layers.append(view);
    // Leaves the border visible.
    for edge in ["top", "bottom", "start", "end"] {
        layers.set_property(&format!("margin-{edge}"), 1);
    }
    window.set_child(Some(&layers));
    // Something has to be there, or the desktop or GTK adds its own.
    let none = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    none.set_visible(false);
    window.set_titlebar(Some(&none));
}

/// A click handler that does not keep `window` alive.
fn on_window(
    window: &gtk::Window,
    act: impl Fn(&gtk::Window) + 'static,
) -> impl Fn(&gtk::Button) + 'static {
    let window = window.downgrade();
    move |_| {
        if let Some(window) = window.upgrade() {
            act(&window);
        }
    }
}

/// A button with a line drawing on a 16 by 16 grid, as the launcher's icons
/// are, so that it looks the same whatever icon theme is installed.
fn button(name: &str, path: impl Fn(&cairo::Context) + 'static) -> gtk::Button {
    let drawing = gtk::DrawingArea::builder()
        .content_width(12)
        .content_height(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    drawing.set_draw_func(move |area, cr, width, _| {
        let color: gdk::RGBA = area.color();
        cr.scale(f64::from(width) / 16.0, f64::from(width) / 16.0);
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        cr.set_line_width(1.6);
        cr.set_line_cap(cairo::LineCap::Round);
        path(cr);
        let _ = cr.stroke();
    });
    let button = gtk::Button::builder().child(&drawing).tooltip_text(name).build();
    // The page should have the keyboard when the window opens.
    button.set_focus_on_click(false);
    button
}
