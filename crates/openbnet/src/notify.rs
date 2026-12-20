// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages to the user as desktop notifications (the freedesktop.org
//! specification, over D-Bus). Where nothing answers there, the application
//! shows them itself.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use iced::advanced::svg::Data;
use iced::futures::channel::mpsc::UnboundedSender;
use iced::widget::image;
use zbus::blocking::{Proxy, connection};
use zbus::zvariant::Value;

use crate::media::Picture;
use crate::model::Tone;

/// Something to tell the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    /// What it is about: a game, or openbnet.
    pub title: String,
    pub text: String,
    /// Log file worth opening to find out more.
    pub log: Option<PathBuf>,
    /// The game it is about, for its icon.
    pub product: Option<String>,
    /// The sound the desktop plays with it, by its freedesktop.org name;
    /// with `silent`, none at all (openbnet plays it itself).
    pub sound: Option<&'static str>,
    pub silent: bool,
}

impl Notice {
    pub fn new(tone: Tone, text: impl Into<String>) -> Notice {
        Notice {
            tone,
            title: "OpenBattlenet".to_owned(),
            text: text.into(),
            log: None,
            product: None,
            sound: None,
            silent: false,
        }
    }

    /// About a product, called `name`.
    pub fn about(product: &str, name: String, tone: Tone, text: impl Into<String>) -> Notice {
        Notice {
            title: name,
            product: Some(product.to_owned()),
            ..Notice::new(tone, text)
        }
    }

    pub fn with_log(self, log: Option<PathBuf>) -> Notice {
        Notice { log, ..self }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing showed the notice; with the reason.
    Failed(Notice, String),
    /// The user wants to see the log.
    OpenLog(PathBuf),
}

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const OPEN_LOG: &str = "open-log";
/// How long the notification service may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Width and height of the icon sent, in pixels.
const ICON: u32 = 96;

/// Shows `notice` and, if it has a log, waits for the user to ask for it or
/// to close the notification. Reports what happened to `outcomes`. Blocks:
/// needs a thread of its own, not one that quitting waits for.
pub fn run(notice: Notice, icon: Option<Picture>, outcomes: &UnboundedSender<Outcome>) {
    let outcome = match show(&notice, icon.as_ref()) {
        Ok(Some(log)) => Outcome::OpenLog(log),
        Ok(None) => return,
        Err(error) => Outcome::Failed(notice, error.to_string()),
    };
    let _ = outcomes.unbounded_send(outcome);
}

/// The log to open, if the user asked for it.
fn show(notice: &Notice, icon: Option<&Picture>) -> zbus::Result<Option<PathBuf>> {
    let connection = connection::Builder::session()?
        .method_timeout(PATIENCE)
        .build()?;
    let service = Proxy::new(&connection, SERVICE, PATH, SERVICE)?;
    let can: Vec<String> = service.call("GetCapabilities", &())?;
    let can = |what: &str| can.iter().any(|capability| capability == what);

    let actions = if can("actions") && notice.log.is_some() {
        vec![OPEN_LOG, t!("Open log")]
    } else {
        Vec::new()
    };
    let waits = !actions.is_empty();
    // Asked for first, so no answer is missed.
    let signals = if waits { Some(service.receive_all_signals()?) } else { None };

    let pixels = icon.and_then(pixels).or_else(|| rasterize(crate::ICON, ICON));
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", "openbattlenet".into());
    if let Some((width, height, rgba)) = pixels {
        hints.insert("image-data", image_data(width, height, rgba).into());
    }
    if notice.silent {
        hints.insert("suppress-sound", true.into());
    } else if let Some(sound) = notice.sound {
        hints.insert("sound-name", sound.into());
    }
    let body = body(notice, can("body-markup"), waits);
    let id: u32 = service.call(
        "Notify",
        &("OpenBattlenet", 0u32, "openbattlenet", notice.title.as_str(), body, actions, hints, -1i32),
    )?;

    for signal in signals.into_iter().flatten() {
        let header = signal.header();
        let Some(member) = header.member() else { continue };
        match member.as_str() {
            "ActionInvoked" => {
                let (about, action): (u32, String) = signal.body().deserialize()?;
                if about == id && action == OPEN_LOG {
                    return Ok(notice.log.clone());
                }
            }
            "NotificationClosed" => {
                let (about, _reason): (u32, u32) = signal.body().deserialize()?;
                if about == id {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

/// The player of the freedesktop.org sound theme that libcanberra comes
/// with, on GNOME, KDE and most other desktops.
#[cfg_attr(test, allow(dead_code))]
const PLAYER: &str = "canberra-gtk-play";

/// Whether sounds can be played here, other than with a notification.
#[cfg_attr(test, allow(dead_code))]
pub fn can_play() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join(PLAYER).is_file())
        })
    })
}

/// Plays the sound of the desktop's sound theme called `name`, at `volume`
/// (0 to 100) of its own loudness. Does not wait for it.
#[cfg_attr(test, allow(dead_code))]
pub fn play(name: &'static str, volume: u8) {
    if volume == 0 || !can_play() {
        return;
    }
    let decibels = format!("{:.1}", 20.0 * (f32::from(volume.min(100)) / 100.0).log10());
    let _ = std::thread::Builder::new().name("openbnet-sound".to_owned()).spawn(move || {
        let _ = std::process::Command::new(PLAYER)
            .args(["-i", name, "-V", &decibels, "-d", "OpenBattlenet"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    });
}

/// Plays the sound file that `find` gives, at `volume` (0 to 100) of its
/// own loudness, with whichever player is there. Does not wait for it.
#[cfg_attr(test, allow(dead_code))]
pub fn play_file(
    volume: u8,
    find: impl FnOnce() -> std::io::Result<PathBuf> + Send + 'static,
) {
    let share = f32::from(volume.min(100)) / 100.0;
    let _ = std::thread::Builder::new().name("openbnet-sound".to_owned()).spawn(move || {
        let file = match find() {
            Ok(file) => file,
            Err(error) => {
                eprintln!("openbnet: a sound could not be made: {error}");
                return;
            }
        };
        // PipeWire's and PulseAudio's own, then libcanberra's.
        let players = [
            ("pw-play", vec!["--volume".to_owned(), format!("{share:.3}")]),
            ("paplay", vec![format!("--volume={}", (share * 65536.0) as u32)]),
            (
                PLAYER,
                vec!["-V".to_owned(), format!("{:.1}", 20.0 * share.log10()), "-f".to_owned()],
            ),
        ];
        for (player, options) in players {
            let played = std::process::Command::new(player)
                .args(options)
                .arg(&file)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            if played.is_ok_and(|status| status.success()) {
                return;
            }
        }
    });
}

/// Shows `count` on openbnet's entry in the taskbar or dock, or none, with
/// the `com.canonical.Unity.LauncherEntry` signal that KDE Plasma's task
/// manager and GNOME's docks read. Does not wait.
#[cfg_attr(test, allow(dead_code))]
pub fn taskbar(count: Option<usize>) {
    let _ = std::thread::Builder::new().name("openbnet-taskbar".to_owned()).spawn(move || {
        if let Err(error) = send_count(count) {
            eprintln!("openbnet: no count in the taskbar: {error}");
        }
    });
}

#[cfg_attr(test, allow(dead_code))]
fn send_count(count: Option<usize>) -> zbus::Result<()> {
    use std::sync::Mutex;
    // The connection stays, as the signal's sender.
    static SESSION: Mutex<Option<zbus::blocking::Connection>> = Mutex::new(None);
    let mut session = SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if session.is_none() {
        *session = Some(connection::Builder::session()?.method_timeout(PATIENCE).build()?);
    }
    let Some(connection) = session.as_ref() else { return Ok(()) };
    let mut properties: HashMap<&str, Value<'_>> = HashMap::new();
    properties.insert("count", (count.unwrap_or(0) as i64).into());
    properties.insert("count-visible", count.is_some().into());
    connection.emit_signal(
        None::<&str>,
        "/com/canonical/unity/launcherentry/openbattlenet",
        "com.canonical.Unity.LauncherEntry",
        t!("Update"),
        &("application://openbattlenet.desktop", properties),
    )
}

/// `markup`: the service reads the text as a kind of HTML. `button`: the log
/// can be opened from the notification, so its path need not be named.
fn body(notice: &Notice, markup: bool, button: bool) -> String {
    let mut body = notice.text.clone();
    if let Some(log) = notice.log.as_ref().filter(|_| !button) {
        body.push_str(&t!("\nLog: {log}", log = log.display()));
    }
    if markup {
        body = body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    }
    body
}

type Pixels = (u32, u32, Vec<u8>);

/// A picture as RGBA.
pub fn pixels(picture: &Picture) -> Option<Pixels> {
    match picture {
        Picture::Raster {
            handle: image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            },
            ..
        } => Some((*width, *height, pixels.to_vec())),
        Picture::Raster { .. } => None,
        Picture::Vector { handle, .. } => match handle.data() {
            Data::Bytes(bytes) => rasterize(bytes, ICON),
            Data::Path(_) => None,
        },
    }
}

/// Draws an SVG into a square of `size` pixels, as RGBA.
pub fn rasterize(drawing: &[u8], size: u32) -> Option<Pixels> {
    rasterize_in(drawing, size, size)
}

/// Draws an SVG as large as fits into an area, in its middle.
pub fn rasterize_in(drawing: &[u8], width: u32, height: u32) -> Option<Pixels> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(drawing, &usvg::Options::default()).ok()?;
    let (across, down) = (width as f32, height as f32);
    let scale = (across / tree.size().width()).min(down / tree.size().height());
    let place = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (across - tree.size().width() * scale) / 2.0,
        (down - tree.size().height() * scale) / 2.0,
    );
    let mut canvas = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(&tree, place, &mut canvas.as_mut());
    let rgba = canvas
        .pixels()
        .iter()
        .map(|pixel| pixel.demultiply())
        .flat_map(|pixel| [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()])
        .collect();
    Some((width, height, rgba))
}

/// The specification's `(iiibiiay)`: width, height, bytes per row, whether
/// there is transparency, bits per sample, channels, and the pixels.
type ImageData = (i32, i32, i32, bool, i32, i32, Vec<u8>);

fn image_data(width: u32, height: u32, rgba: Vec<u8>) -> ImageData {
    let (width, height) = (width as i32, height as i32);
    (width, height, width * 4, true, 8, 4, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_escaped_only_where_it_is_markup() {
        let notice = Notice::about("fenris", "Diablo IV".to_owned(), Tone::Error, "a <b> & c")
            .with_log(Some(PathBuf::from("/data/x.log")));
        assert_eq!(notice.title, "Diablo IV");
        assert_eq!(body(&notice, false, true), "a <b> & c");
        assert_eq!(body(&notice, true, true), "a &lt;b&gt; &amp; c");
        // Without a button the path has to do.
        assert_eq!(body(&notice, false, false), "a <b> & c\nLog: /data/x.log");
    }

    #[test]
    fn the_own_icon_draws() {
        let (width, height, rgba) = rasterize(crate::ICON, 32).unwrap();
        assert_eq!((width, height, rgba.len()), (32, 32, 32 * 32 * 4));
        // Transparent in the corner, with solid color elsewhere.
        assert_eq!(rgba[3], 0);
        let solid = rgba.iter().skip(3).step_by(4).filter(|alpha| **alpha == 255).count();
        assert!(solid > 32 * 32 / 4, "{solid}");
        assert!(rasterize(b"no drawing", 32).is_none());

        let data = image_data(width, height, rgba);
        assert_eq!((data.2, data.6.len()), (128, 4096));
    }

    #[test]
    fn pictures_of_both_kinds_have_pixels() {
        let raster = Picture::Raster {
            handle: image::Handle::from_rgba(2, 1, vec![7; 8]),
            width: 2,
            height: 1,
        };
        assert_eq!(pixels(&raster), Some((2, 1, vec![7; 8])));
        let vector = Picture::Vector {
            handle: iced::widget::svg::Handle::from_memory(crate::ICON),
            bytes: 0,
        };
        assert_eq!(pixels(&vector).unwrap().0, ICON);
    }

    /// Shows one notification on the desktop this runs on.
    #[test]
    #[ignore = "shows a notification"]
    fn shows_on_this_desktop() {
        let notice = Notice::new(Tone::Normal, "This is a test of OpenBattlenet's notifications.");
        assert!(matches!(show(&notice, None), Ok(None)));
    }
}
