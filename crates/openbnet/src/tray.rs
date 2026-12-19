// SPDX-License-Identifier: GPL-3.0-or-later
//! The icon in the system tray, by the freedesktop.org StatusNotifierItem
//! specification: the desktop's watcher is told of the icon, and reads it
//! and its menu (`com.canonical.dbusmenu`) over D-Bus.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use zbus::blocking::{Connection, connection, fdo::DBusProxy};
use zbus::fdo;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
/// Where watchers look for an icon that names only its service.
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/StatusNotifierItem/Menu";
/// How long the desktop may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long [`is_available`] may take.
const GLANCE: Duration = Duration::from_secs(1);
/// For trays of any size, on displays of any scale.
const SIZES: [u32; 4] = [22, 32, 48, 64];

/// What the user wants, from the icon or its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Open,
    Quit,
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;

/// The icon in the tray. Dropping it takes the icon away.
pub struct Tray {
    connection: Connection,
}

impl Tray {
    /// Offers the icon to the desktop's tray, now and whenever a tray starts
    /// later. `events` is called on a thread of D-Bus and must not block.
    /// Nothing is returned if D-Bus cannot be used; whether there is a tray
    /// to show the icon is for [`is_available`] to say.
    pub fn show(events: impl Fn(Event) + Send + Sync + 'static) -> Option<Tray> {
        match offer(Arc::new(events)) {
            Ok(tray) => Some(tray),
            Err(error) => {
                eprintln!("openbnet: no icon in the tray: {error}");
                None
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Its name goes with it, by which the desktop knows; so does the
        // thread that waits for trays.
        let _ = self.connection.clone().close();
    }
}

fn offer(events: Events) -> zbus::Result<Tray> {
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    let count = SHOWN.fetch_add(1, Ordering::Relaxed) + 1;
    let name = format!("org.kde.StatusNotifierItem-{}-{count}", std::process::id());
    let connection = connection::Builder::session()?
        .method_timeout(PATIENCE)
        .serve_at(ITEM_PATH, Item { icon: icon(), events: events.clone() })?
        .serve_at(MENU_PATH, Menu { events })?
        .name(name.as_str())?
        .build()?;
    let tray = Tray { connection: connection.clone() };
    std::thread::Builder::new()
        .name("openbnet-tray".to_owned())
        .spawn(move || {
            if let Err(error) = register(&connection, &name) {
                eprintln!("openbnet: the tray is not watched: {error}");
            }
        })?;
    Ok(tray)
}

/// Tells the watcher of the icon, and every watcher that starts later. Ends
/// with the connection.
fn register(connection: &Connection, name: &str) -> zbus::Result<()> {
    let bus = DBusProxy::new(connection)?;
    // Asked for first, so no watcher is missed.
    let changes = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)])?;
    if bus.name_has_owner(WATCHER.try_into()?)? {
        tell(connection, name);
    }
    for change in changes {
        if change.args()?.new_owner().is_some() {
            tell(connection, name);
        }
    }
    Ok(())
}

fn tell(connection: &Connection, name: &str) {
    let told = connection.call_method(
        Some(WATCHER),
        WATCHER_PATH,
        Some(WATCHER),
        "RegisterStatusNotifierItem",
        &name,
    );
    if let Err(error) = told {
        eprintln!("openbnet: the tray did not take the icon: {error}");
    }
}

/// Whether the desktop has a tray that shows icons. Takes a second at most.
pub fn is_available() -> bool {
    let (sender, receiver) = mpsc::channel();
    // On a thread, as connecting has no time limit of its own.
    let asked = std::thread::Builder::new().name("openbnet-tray-check".to_owned()).spawn(
        move || {
            let _ = sender.send(has_host().unwrap_or(false));
        },
    );
    asked.is_ok() && receiver.recv_timeout(GLANCE).unwrap_or(false)
}

fn has_host() -> zbus::Result<bool> {
    let connection = connection::Builder::session()?.method_timeout(GLANCE).build()?;
    let answer = connection.call_method(
        Some(WATCHER),
        WATCHER_PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(WATCHER, "IsStatusNotifierHostRegistered"),
    )?;
    let value: OwnedValue = answer.body().deserialize()?;
    Ok(bool::try_from(value)?)
}

/// The specification's `(iiay)`: width, height and the pixels.
type Pixmap = (i32, i32, Vec<u8>);

/// The icon in every size, for desktops where it is not installed.
fn icon() -> Vec<Pixmap> {
    SIZES
        .into_iter()
        .filter_map(|size| crate::notify::rasterize(crate::look::icon(), size))
        .map(|(width, height, rgba)| (width as i32, height as i32, argb(&rgba)))
        .collect()
}

/// RGBA as the specification's ARGB32 in network byte order.
fn argb(rgba: &[u8]) -> Vec<u8> {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels.iter().flat_map(|&[r, g, b, a]| [a, r, g, b]).collect()
}

struct Item {
    icon: Vec<Pixmap>,
    events: Events,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    /// A left click.
    fn activate(&self, _x: i32, _y: i32) {
        (self.events)(Event::Open);
    }

    /// A middle click, which does nothing here.
    fn secondary_activate(&self, _x: i32, _y: i32) {}

    /// Only for desktops that cannot show [`Menu`] themselves.
    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property(emits_changed_signal = "const"))]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn id(&self) -> &str {
        "openbattlenet"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn title(&self) -> &str {
        "OpenBattlenet"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn icon_name(&self) -> &str {
        "openbattlenet"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.icon.clone()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn overlay_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn attention_icon_pixmap(&self) -> Vec<Pixmap> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    /// Icon name, icon, title and text.
    #[zbus(property(emits_changed_signal = "const"))]
    fn tool_tip(&self) -> (&str, Vec<Pixmap>, &str, &str) {
        ("", Vec::new(), "OpenBattlenet", "")
    }

    /// Whether a left click, too, should open the menu.
    #[zbus(property(emits_changed_signal = "const"))]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }
}

/// The menu itself, which holds the entries.
const ROOT: i32 = 0;
const OPEN: i32 = 1;
const SEPARATOR: i32 = 2;
const EXIT: i32 = 3;
const ENTRIES: [i32; 3] = [OPEN, SEPARATOR, EXIT];
/// Of the layout, which never changes.
const REVISION: u32 = 1;

type Properties = HashMap<&'static str, Value<'static>>;
/// An entry's number, its properties, and the entries in it, each again one
/// of these.
type Layout = (i32, Properties, Vec<Value<'static>>);

/// Everything known about a menu entry, if there is one of that number.
fn properties(id: i32) -> Option<Properties> {
    let own: (&str, Value<'_>) = match id {
        ROOT => ("children-display", "submenu".into()),
        OPEN => ("label", t!("Open OpenBattlenet").into()),
        SEPARATOR => ("type", "separator".into()),
        EXIT => ("label", t!("Exit").into()),
        _ => return None,
    };
    Some(HashMap::from([own, ("enabled", true.into()), ("visible", true.into())]))
}

/// The properties with one of these `names`, or all if none is named.
fn named(id: i32, names: &[String]) -> Option<Properties> {
    let mut properties = properties(id)?;
    properties.retain(|name, _| names.is_empty() || names.iter().any(|wanted| wanted == name));
    Some(properties)
}

/// `depth`: how many levels of entries to include; below zero, all.
fn layout(id: i32, depth: i32, names: &[String]) -> Option<Layout> {
    let entries = if id == ROOT && depth != 0 {
        ENTRIES.into_iter().filter_map(|entry| layout(entry, 0, names)).map(Value::from).collect()
    } else {
        Vec::new()
    };
    Some((id, named(id, names)?, entries))
}

fn unknown(id: i32) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("there is no menu entry {id}"))
}

struct Menu {
    events: Events,
}

impl Menu {
    /// Whether there is an entry `id` that this can happen to.
    fn happened(&self, id: i32, what: &str) -> bool {
        if what == "clicked" {
            match id {
                OPEN => (self.events)(Event::Open),
                EXIT => (self.events)(Event::Quit),
                _ => {}
            }
        }
        properties(id).is_some()
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> fdo::Result<(u32, Layout)> {
        let layout = layout(parent_id, recursion_depth, &property_names);
        Ok((REVISION, layout.ok_or_else(|| unknown(parent_id))?))
    }

    /// Without any `ids`, of every entry.
    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let ids = if ids.is_empty() { vec![ROOT, OPEN, SEPARATOR, EXIT] } else { ids };
        ids.into_iter().filter_map(|id| Some((id, named(id, &property_names)?))).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<Value<'static>> {
        properties(id).ok_or_else(|| unknown(id))?.remove(name).ok_or_else(|| {
            fdo::Error::InvalidArgs(format!("menu entry {id} has no property {name:?}"))
        })
    }

    fn event(
        &self,
        id: i32,
        event_id: &str,
        _data: Value<'_>,
        _timestamp: u32,
    ) -> fdo::Result<()> {
        if self.happened(id, event_id) { Ok(()) } else { Err(unknown(id)) }
    }

    /// Returns the numbers that no entry has; it fails if none has any.
    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> fdo::Result<Vec<i32>> {
        let count = events.len();
        let wrong: Vec<i32> = events
            .into_iter()
            .filter(|(id, what, ..)| !self.happened(*id, what))
            .map(|(id, ..)| id)
            .collect();
        match wrong.first() {
            Some(id) if wrong.len() == count => Err(unknown(*id)),
            _ => Ok(wrong),
        }
    }

    /// Whether the entry has to be read again before it is shown.
    fn about_to_show(&self, id: i32) -> fdo::Result<bool> {
        properties(id).map(|_| false).ok_or_else(|| unknown(id))
    }

    /// Returns the entries to read again, and the numbers that none has.
    fn about_to_show_group(&self, ids: Vec<i32>) -> fdo::Result<(Vec<i32>, Vec<i32>)> {
        let count = ids.len();
        let wrong: Vec<i32> = ids.into_iter().filter(|id| properties(*id).is_none()).collect();
        match wrong.first() {
            Some(id) if wrong.len() == count => Err(unknown(*id)),
            _ => Ok((Vec::new(), wrong)),
        }
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn menu() -> (Menu, Arc<Mutex<Vec<Event>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events = seen.clone();
        (Menu { events: Arc::new(move |event| events.lock().unwrap().push(event)) }, seen)
    }

    #[test]
    fn the_icon_is_sent_in_every_size() {
        assert_eq!(argb(&[1, 2, 3, 4, 5, 6, 7, 8]), [4, 1, 2, 3, 8, 5, 6, 7]);
        let icon = icon();
        assert_eq!(icon.len(), SIZES.len());
        for ((width, height, pixels), size) in icon.into_iter().zip(SIZES) {
            assert_eq!((width, height), (size as i32, size as i32));
            assert_eq!(pixels.len() as u32, size * size * 4);
            // Transparent in the corner, with solid color elsewhere.
            assert_eq!(pixels[0], 0);
            assert!(pixels.iter().step_by(4).any(|alpha| *alpha == 255));
        }
    }

    #[test]
    fn the_menu_has_two_entries_and_a_line_between() {
        let (id, properties, entries) = layout(ROOT, -1, &[]).unwrap();
        assert_eq!((id, entries.len()), (ROOT, 3));
        assert_eq!(properties["children-display"], "submenu".into());
        assert_eq!(super::properties(OPEN).unwrap()["label"], "Open OpenBattlenet".into());
        assert_eq!(super::properties(SEPARATOR).unwrap()["type"], "separator".into());
        assert_eq!(super::properties(EXIT).unwrap()["label"], "Exit".into());
    }

    #[test]
    fn only_what_was_asked_for_is_returned() {
        assert!(layout(ROOT, 0, &[]).unwrap().2.is_empty());
        assert!(layout(OPEN, -1, &[]).unwrap().2.is_empty());
        assert!(layout(9, -1, &[]).is_none());
        let label = ["label".to_owned()];
        assert!(layout(ROOT, 0, &label).unwrap().1.is_empty());
        assert_eq!(named(EXIT, &label).unwrap().len(), 1);

        let (menu, _) = menu();
        assert_eq!(menu.get_group_properties(vec![], vec![]).len(), 4);
        assert_eq!(menu.get_group_properties(vec![EXIT, 9], vec![]).len(), 1);
        assert_eq!(menu.get_property(EXIT, "label").unwrap(), "Exit".into());
        assert!(menu.get_property(EXIT, "icon-name").is_err());
        assert!(menu.get_property(9, "label").is_err());
    }

    #[test]
    fn only_clicks_on_entries_do_something() {
        let (menu, seen) = menu();
        let none = || Value::from(0);
        menu.event(OPEN, "hovered", none(), 0).unwrap();
        menu.event(ROOT, "opened", none(), 0).unwrap();
        menu.event(SEPARATOR, "clicked", none(), 0).unwrap();
        assert!(menu.event(9, "clicked", none(), 0).is_err());
        assert!(seen.lock().unwrap().is_empty());

        menu.event(OPEN, "clicked", none(), 0).unwrap();
        let clicks = |ids: &[i32]| {
            ids.iter().map(|id| (*id, "clicked".to_owned(), none(), 0)).collect::<Vec<_>>()
        };
        assert_eq!(menu.event_group(clicks(&[EXIT, 9])).unwrap(), [9]);
        assert!(menu.event_group(clicks(&[9])).is_err());
        assert_eq!(*seen.lock().unwrap(), [Event::Open, Event::Quit]);
    }

    #[test]
    fn the_menu_never_has_to_be_read_again() {
        let (menu, _) = menu();
        assert!(!menu.about_to_show(ROOT).unwrap());
        assert!(menu.about_to_show(9).is_err());
        assert_eq!(menu.about_to_show_group(vec![ROOT, 9]).unwrap(), (vec![], vec![9]));
        assert!(menu.about_to_show_group(vec![9]).is_err());
    }
}
