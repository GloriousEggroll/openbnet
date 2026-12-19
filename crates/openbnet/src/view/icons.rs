// SPDX-License-Identifier: GPL-3.0-or-later
//! Small line icons, drawn for openbnet.

use iced::widget::svg;
use iced::{Color, Element};

use crate::look;
use crate::app::Message;
use crate::{hover, theme};

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    House,
    /// A bag: the shop.
    Bag,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Pause,
    Play,
    Gear,
    /// Settings › Game Settings.
    Games,
    Dots,
    ArrowLeft,
    ArrowRight,
    Download,
    /// The parts of that, one of which moves.
    DownArrow,
    Tray,
    Clock,
    Info,
    Disk,
    Speed,
    Person,
    /// Someone without a picture.
    NoPortrait,
    Help,
    Chat,
    /// Beside what opens in the browser.
    External,
    LogOut,
    Close,
    Minimize,
    Maximize,
    Restore,
    Chosen,
    NotChosen,
    FoldUp,
    Plus,
    Star,
    StarFull,
    Search,
    Check,
    /// On a drive.
    Installed,
    Eye,
    EyeOff,
    Sparkles,
    Bell,
    /// A bell struck through: a channel that notifies of nothing.
    BellOff,
    Warning,
    /// Copy the BattleTag.
    Copy,
    Heart,
    Gift,
    Barcode,
    /// A name tag with an arrow: change the BattleTag.
    Rename,
    /// A pencil: write or change.
    Pencil,
    /// A page with lines: a friend has a note.
    Note,
    /// Someone with a plus: add a friend.
    AddFriend,
    /// Someone with a cog: friend settings.
    FriendSettings,
    /// Two people: the friends list.
    People,
    Headset,
    /// Three people: a group.
    Party,
    /// The friends list in a window of its own.
    Undock,
    /// The way back into the client, for the undocked friends list.
    Dock,
    /// A plus and a person in outline: add people to a chat.
    AddPeople,
    /// An arrow out to the top right: open a chat in a window of its own.
    PopOut,
    /// The letters GIF in a rounded box.
    Gif,
    /// A smiling face.
    Smiley,
    /// The emoji list's groups: used last, faces, animals, food, travel,
    /// activities, objects and flags (symbols use the heart).
    Recent,
    Face,
    Animal,
    Cup,
    Plane,
    Ball,
    Hammer,
    Flag,
    /// An arrow into the window's edge: fold the friends panel away.
    Collapse,
    /// Out of the window's edge: bring it back.
    Expand,
    /// A filled triangle pointing down: an open list.
    Open,
    /// Pointing right: a folded one.
    Folded,
    /// A phone: the mobile app.
    Phone,
    /// A ticket: BlizzCon. The official client shows the event's own
    /// emblem, which is Blizzard's artwork and not drawn here.
    Ticket,
    /// A microphone: Settings › Voice Chat.
    Microphone,
    MicrophoneOff,
    Speaker,
    SpeakerOff,
    SpeakerLoud,
    /// A shield with a tick: the account safety guide.
    Shield,
    /// A padlock: the privacy policy.
    Lock,
}

/// On a 16 by 16 grid. The colour is replaced when drawing.
fn shape(icon: Icon) -> &'static str {
    match icon {
        Icon::Shield => r#"<path d="M8 1.8l5 1.9v4c0 3.200-2.100 5.400-5 6.500-2.900-1.100-5-3.300-5-6.500v-4z"/><path d="M5.800 8l1.600 1.600 3-3.200"/>"#,
        Icon::Lock => r#"<rect x="3" y="7" width="10" height="7" rx="1.2"/><path d="M5.2 7V4.8a2.8 2.8 0 0 1 5.6 0V7"/>"#,
        Icon::ChevronDown => r#"<path d="M4 6l4 4 4-4"/>"#,
        Icon::ChevronUp => r#"<path d="M4 10l4-4 4 4"/>"#,
        Icon::ChevronLeft => r#"<path d="M10 4l-4 4 4 4"/>"#,
        Icon::House => r#"<path stroke-width="1.5" d="M2.2 7.6L8 2.5l5.8 5.1M3.8 6.6v6.9h8.4V6.6M6.6 13.5V9.6h2.8v3.9"/>"#,
        Icon::Bag => r#"<path stroke-width="1.5" d="M3.2 5.5h9.6l.7 8H2.5zM5.6 7.4V4.6a2.4 2.4 0 0 1 4.8 0v2.8"/>"#,
        Icon::ChevronRight => r#"<path d="M6 4l4 4-4 4"/>"#,
        Icon::Pause => r#"<path stroke-width="2.4" d="M5.5 3.5v9M10.5 3.5v9"/>"#,
        Icon::Play => r#"<path fill="white" d="M5 3.5v9l7-4.5z"/>"#,
        Icon::Games => concat!(
            r#"<rect x="4.6" y="3" width="6.8" height="10" rx="1" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M1.2 4.5v7M14.8 4.5v7M7.2 6.3v3.4L9.8 8z"/>"#,
        ),
        Icon::Gear => concat!(
            r#"<circle cx="8" cy="8" r="3.6" stroke-width="2.4"/>"#,
            r#"<path stroke-width="2.4" stroke-linecap="butt" d="M8 1v2.5M8 12.5V15"#,
            r#"M1 8h2.5M12.5 8H15M3.05 3.05l1.8 1.8M11.15 11.15l1.8 1.8"#,
            r#"M3.05 12.95l1.8-1.8M11.15 4.85l1.8-1.8"/>"#,
        ),
        Icon::ArrowLeft => r#"<path stroke-width="2" d="M13 8H3M7 4L3 8l4 4"/>"#,
        Icon::ArrowRight => r#"<path stroke-width="2" d="M3 8h10M9 4l4 4-4 4"/>"#,
        Icon::FoldUp => {
            r#"<path stroke-width="1.6" d="M8 10.4V2.6M4.8 5.8L8 2.6l3.2 3.2M2 13.6h12"/>"#
        }
        Icon::Download => r#"<path stroke-width="1.8" d="M8 2.5v7M5 7l3 3 3-3M3 13h10"/>"#,
        Icon::DownArrow => r#"<path stroke-width="1.8" d="M8 2.5v7M5 7l3 3 3-3"/>"#,
        Icon::Tray => r#"<path stroke-width="1.8" d="M3 13h10"/>"#,
        Icon::Clock => concat!(
            r#"<circle cx="8" cy="8" r="6.2" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M8 4.5V8l2.4 1.8"/>"#,
        ),
        Icon::Warning => concat!(
            r#"<path stroke-width="1.5" d="M8 2.4l6.3 11H1.7z"/>"#,
            r#"<path stroke-width="1.5" d="M8 6.4v3.4M8 11.4v.1"/>"#,
        ),
        Icon::Info => concat!(
            r#"<circle cx="8" cy="8" r="6.2" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.6" d="M8 7.6v3.6M8 4.9v.1"/>"#,
        ),
        Icon::Disk => concat!(
            r#"<path stroke-width="1.4" d="M2.5 3h11v4h-11zM2.5 9.5h11v4h-11z"/>"#,
            r#"<path stroke-width="1.4" d="M5 5h.1M5 11.5h.1"/>"#,
        ),
        Icon::Speed => concat!(
            r#"<path stroke-width="1.5" d="M2.6 12a6.2 6.2 0 1 1 10.8 0"/>"#,
            r#"<path stroke-width="1.5" d="M8 9.5L10.8 6.4"/>"#,
        ),
        Icon::Person => concat!(
            r#"<circle cx="8" cy="8" r="6.3" stroke-width="1.4"/>"#,
            r#"<circle cx="8" cy="6.5" r="2" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M4.2 12.6c1-3 6.6-3 7.6 0"/>"#,
        ),
        Icon::NoPortrait => concat!(
            r#"<circle cx="8" cy="5.7" r="2.4" stroke-width=".8"/>"#,
            r#"<path stroke-width=".8" d="M3.2 13.4c0-2.4.9-3.8 2.5-4.1"#,
            r#"1.5.6 3.1.6 4.6 0 1.6.3 2.5 1.7 2.5 4.1"/>"#,
        ),
        Icon::Help => concat!(
            r#"<circle cx="8" cy="8" r="6.3" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M6.2 6.4a1.8 1.8 0 1 1 2.6 1.6"#,
            r#"c-.6.3-.8.6-.8 1.2M8 11.4v.1"/>"#,
        ),
        Icon::Chat => concat!(
            r#"<path stroke-width="1.4" d="M2 3h9v6H6l-2 2V9H2z"/>"#,
            r#"<path stroke-width="1.4" d="M13 6h1v6h-1.5v1.8L10.5 12H8"/>"#,
        ),
        Icon::External => concat!(
            r#"<path stroke-width="1.5" d="M9.5 2.5h4v4M13.5 2.5L7.5 8.5"#,
            r#"M6.5 3.5h-4v10h10v-4"/>"#,
        ),
        Icon::LogOut => {
            r#"<path stroke-width="1.5" d="M6 3h7.5v10H6M9.5 8h-7M5 5.5L2.5 8 5 10.5"/>"#
        }
        Icon::Close => r#"<path d="M3.5 3.5l9 9M12.5 3.5l-9 9"/>"#,
        Icon::Minimize => r#"<path d="M3 8h10"/>"#,
        Icon::Maximize => r#"<path stroke-linejoin="miter" d="M3 3h10v10H3z"/>"#,
        Icon::Restore => concat!(
            r#"<path stroke-linejoin="miter" d="M2.5 5.5h8v8h-8z"/>"#,
            r#"<path stroke-linejoin="miter" d="M5.5 5V2.5h8v8H11"/>"#,
        ),
        Icon::Chosen => concat!(
            r#"<circle cx="8" cy="8" r="6"/>"#,
            r#"<circle cx="8" cy="8" r="2.5" fill="white"/>"#,
        ),
        Icon::NotChosen => r#"<circle cx="8" cy="8" r="6"/>"#,
        Icon::Plus => r#"<path stroke-width="2" d="M8 3v10M3 8h10"/>"#,
        Icon::Copy => concat!(
            r#"<rect x="5.5" y="5.5" width="8" height="8" rx="1.2" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M10.5 3.5V3a.8.8 0 0 0-.8-.8H3a.8.8 0 0 0-.8.8v6.7"#,
            r#"a.8.8 0 0 0 .8.8h.5"/>"#,
        ),
        Icon::Heart => concat!(
            r#"<path stroke-width="1.4" d="M8 13.5S2 9.8 2 5.9A3 3 0 0 1 8 4.6 3 3 0 0 1 14 5.9"#,
            r#"C14 9.8 8 13.5 8 13.5z"/>"#,
        ),
        Icon::Gift => concat!(
            r#"<path stroke-width="1.4" d="M2.5 5.5h11v3h-11zM3.5 8.5v5h9v-5M8 5.5v8"/>"#,
            r#"<path stroke-width="1.4" d="M8 5.5C6.5 2.5 4 3 4.5 4.5 5 5.5 8 5.5 8 5.5z"#,
            r#"M8 5.5c1.5-3 4-2.5 3.5-1S8 5.5 8 5.5z"/>"#,
        ),
        Icon::Barcode => concat!(
            r#"<path stroke-width="1.2" stroke-linecap="butt" "#,
            r#"d="M2.5 3v10M4.5 3v10M7 3v10M9 3v10M11.5 3v10M13.5 3v10"/>"#,
            r#"<path stroke-width="2" stroke-linecap="butt" d="M5.7 3v10M12.4 3v10"/>"#,
        ),
        Icon::Note => concat!(
            r#"<path stroke-width="1.3" d="M4 1.8h5.2L12.5 5v9.2H4z"/>"#,
            r#"<path stroke-width="1.2" d="M9 2v3.2h3.3M6 8.2h4.4M6 10.8h4.4"/>"#,
        ),
        Icon::Pencil => concat!(
            r#"<path fill="white" stroke="none" d="M2.5 11.3V13.5h2.2l6.6-6.6-2.2-2.2z"/>"#,
            r#"<path fill="white" stroke="none" d="M12.2 6l1.1-1.1a.8.8 0 000-1.1l-1.1-1.1a.8.8 0 00-1.1 0L10 3.8z"/>"#,
        ),
        Icon::Rename => concat!(
            r#"<path stroke-width="1.4" d="M9 4.5H2.5v7H9"/>"#,
            r#"<path stroke-width="1.4" d="M11 5.5l2.5 2.5-2.5 2.5M6.5 8h7"/>"#,
        ),
        // Both measured off the official icons, 17 pixels square.
        Icon::AddFriend => concat!(
            r#"<g transform="scale(.941)" stroke="none" fill="white">"#,
            r#"<circle cx="5" cy="9" r="3"/>"#,
            r#"<path d="M0 17v-2.4c0-1.6 1.3-2.4 3-2.4h5c1.7 0 3 .8 3 2.4V17z"/></g>"#,
            r#"<path transform="scale(.941)" stroke-width="2" stroke-linecap="butt" "#,
            r#"d="M12.5 0v8.6M8.2 4.3h8.6"/>"#,
        ),
        Icon::FriendSettings => concat!(
            r#"<g transform="scale(.941)" stroke="none" fill="white">"#,
            r#"<circle cx="5" cy="9" r="3"/>"#,
            r#"<path d="M0 17v-2.4c0-1.6 1.3-2.4 3-2.4h5c1.7 0 3 .8 3 2.4V17z"/></g>"#,
            r#"<g transform="translate(12.2 4.7) scale(.941)" stroke-linecap="butt">"#,
            r#"<circle r="2.5" stroke-width="1.9"/>"#,
            r#"<path stroke-width="1.7" d="M0-3.2v-1.5M0 3.2v1.5M-3.2 0h-1.5M3.2 0h1.5"#,
            r#"M-2.3-2.3l-1 -1M2.3 2.3l1 1M-2.3 2.3l-1 1M2.3-2.3l1-1"/></g>"#,
        ),
        // A plus, and a person drawn in outline: adding people to a chat.
        Icon::AddPeople => concat!(
            // On the official icon's own grid, 18 by 13 pixels, fitted to 16.
            r#"<g transform="translate(0 2.2) scale(.889)" stroke-width="1.9" "#,
            r#"stroke-linecap="butt">"#,
            r#"<path d="M3 0v6.6M-.1 3h6.6"/>"#,
            r#"<circle cx="11.5" cy="3.2" r="2.6"/>"#,
            r#"<path d="M6 13v-2.6c0-2 2.4-2.8 5.5-2.8s5.5.8 5.5 2.8V13"/></g>"#,
        ),
        Icon::People => concat!(
            r#"<circle cx="5.5" cy="6" r="2.2" fill="white" stroke="none"/>"#,
            r#"<circle cx="11" cy="6.5" r="1.8" fill="white" stroke="none"/>"#,
            r#"<path fill="white" stroke="none" d="M1.5 13c0-2.5 1.8-3.8 4-3.8s4 1.3 4 3.8z"#,
            r#"M10.3 13c0-1.6-.5-2.8-1.4-3.5.6-.3 1.3-.4 2.1-.4 2 0 3.5 1.2 3.5 3.9z"/>"#,
        ),
        Icon::Headset => concat!(
            r#"<path stroke-width="1.5" d="M2.5 10V8a5.5 5.5 0 0 1 11 0v2"/>"#,
            r#"<rect x="2" y="8.5" width="2.8" height="4.5" rx="1" fill="white" stroke="none"/>"#,
            r#"<rect x="11.2" y="8.5" width="2.8" height="4.5" rx="1" fill="white" stroke="none"/>"#,
        ),
        Icon::Party => concat!(
            r#"<circle cx="8" cy="5" r="2.1" fill="white" stroke="none"/>"#,
            r#"<circle cx="3.6" cy="6.5" r="1.6" fill="white" stroke="none"/>"#,
            r#"<circle cx="12.4" cy="6.5" r="1.6" fill="white" stroke="none"/>"#,
            r#"<path fill="white" stroke="none" d="M4.5 12.5c0-2.4 1.6-3.6 3.5-3.6s3.5 1.2 3.5 3.6z"#,
            r#"M.8 12c0-1.8 1.1-2.8 2.8-2.8.4 0 .8 0 1.1.2-.6.7-1 1.6-1 2.6z"#,
            r#"M15.2 12c0-1.8-1.1-2.8-2.8-2.8-.4 0-.8 0-1.1.2.6.7 1 1.6 1 2.6z"/>"#,
        ),
        Icon::Dock => concat!(
            r#"<path stroke-width="1.5" d="M13.5 9v3.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9"#,
            r#"a1 1 0 0 1 1-1H7"/>"#,
            r#"<path stroke-width="1.5" d="M8.5 4.5V8H12M8.5 8L14 2.5"/>"#,
        ),
        Icon::Undock => concat!(
            r#"<path stroke-width="1.5" d="M13.5 9v3.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-9"#,
            r#"a1 1 0 0 1 1-1H7"/>"#,
            r#"<path stroke-width="1.5" d="M10 2.5h3.5V6M13.5 2.5L8 8"/>"#,
        ),
        Icon::PopOut => r#"<path stroke-width="1.6" d="M4 12L12 4M6 4h6v6"/>"#,
        // Filled shapes with the letters and the face cut out, as one colour.
        Icon::Gif => concat!(
            r#"<mask id="m"><rect width="16" height="16" fill="white"/>"#,
            r#"<path stroke="black" stroke-width="1.1" d="M6 6.4H4.6v3.2H6V8.2h-.6"#,
            r#"M7.8 6.4v3.2M9.8 9.6V6.4h1.6M9.8 8h1.2"/></mask>"#,
            r#"<rect x="1" y="3.5" width="14" height="9" rx="2" fill="white" "#,
            r#"stroke="none" mask="url(#m)"/>"#,
        ),
        Icon::Smiley => concat!(
            r#"<mask id="m"><rect width="16" height="16" fill="white"/>"#,
            r#"<circle cx="5.8" cy="6.6" r=".9" fill="black" stroke="none"/>"#,
            r#"<circle cx="10.2" cy="6.6" r=".9" fill="black" stroke="none"/>"#,
            r#"<path stroke="black" stroke-width="1.2" d="M5 9.4c1.6 2 4.4 2 6 0"/></mask>"#,
            r#"<circle cx="8" cy="8" r="6.5" fill="white" stroke="none" mask="url(#m)"/>"#,
        ),
        Icon::Recent => r#"<path stroke-width="1.3" d="M13.5 8A5.5 5.5 0 1 1 11.4 3.7M12 1.5v2.8H9.2"/>"#,
        Icon::Face => concat!(
            r#"<circle cx="8" cy="8" r="6" stroke-width="1.3"/>"#,
            r#"<path stroke-width="1.3" d="M5.3 9.3c1.4 1.9 4 1.9 5.4 0M6 6.3v.4M10 6.3v.4"/>"#,
        ),
        Icon::Animal => concat!(
            r#"<path stroke-width="1.2" d="M4.5 4.5C3 3 1.5 4 1.8 6.5S3.5 9 4 8.5M11.5 4.5"#,
            r#"C13 3 14.5 4 14.2 6.5S12.5 9 12 8.5"/>"#,
            r#"<path stroke-width="1.2" d="M4 6c0-2 1.8-3 4-3s4 1 4 3v3.5c0 2.3-1.8 4-4 4s-4-1.7-4-4z"/>"#,
            r#"<path stroke-width="1.2" d="M6.4 7.3v.3M9.6 7.3v.3M7 10.3h2L8 11.3z"/>"#,
        ),
        Icon::Cup => concat!(
            r#"<path stroke-width="1.2" d="M2 7.5h9.5v2.5a3.5 3.5 0 0 1-3.5 3.5h-2.5A3.5 3.5 0 0 1 2 10z"#,
            r#"M11.5 8.5h1a1.6 1.6 0 0 1 0 3.2h-1.3M5 2.5c-.6.8.6 1.5 0 2.5M8 2.5"#,
            r#"c-.6.8.6 1.5 0 2.5"/>"#,
        ),
        Icon::Plane => concat!(
            r#"<path stroke-width="1.2" d="M8 1.5c.8 0 1 1 1 2v3l5 2.5v1.5l-5-1.3V12l1.6 1.3v1.2L8 13.8"#,
            r#"l-2.6.7v-1.2L7 12V9.2L2 10.5V9l5-2.5v-3c0-1 .2-2 1-2z"/>"#,
        ),
        Icon::Ball => concat!(
            r#"<circle cx="8" cy="8" r="6" stroke-width="1.2"/>"#,
            r#"<path stroke-width="1.2" d="M8 2v12M2 8h12M3.8 3.8c2.4 2.3 2.4 6.1 0 8.4"#,
            r#"M12.2 3.8c-2.4 2.3-2.4 6.1 0 8.4"/>"#,
        ),
        Icon::Hammer => concat!(
            r#"<path stroke-width="1.2" d="M7.5 6.5l6.5 6.5-1 1-6.5-6.5M4 6.8L2.2 5 6.6 1.6"#,
            r#"l2.2 1.6-1.3 1.3 1 1-2.3 2.3-1-1z"/>"#,
        ),
        Icon::Flag => r#"<path stroke-width="1.2" d="M3.5 14.5V2.5M3.5 2.5h9l-2 3 2 3h-9"/>"#,
        Icon::Collapse => r#"<path stroke-width="1.5" d="M13.5 3v10M2.5 8h8M8 5l3 3-3 3"/>"#,
        Icon::Expand => r#"<path stroke-width="1.5" d="M2.5 3v10M13.5 8h-8M8 5L5 8l3 3"/>"#,
        Icon::Open => r#"<path fill="white" stroke="none" d="M3.5 5.5h9L8 11z"/>"#,
        Icon::Folded => r#"<path fill="white" stroke="none" d="M5.5 3.5v9L11 8z"/>"#,
        Icon::Phone => concat!(
            r#"<rect x="4" y="1.5" width="8" height="13" rx="1.5" stroke-width="1.4"/>"#,
            r#"<path stroke-width="1.4" d="M7 12h2"/>"#,
        ),
        Icon::Microphone => concat!(
            r#"<rect x="5.6" y="1.5" width="4.8" height="8" rx="2.4" fill="white" stroke="none"/>"#,
            r#"<path stroke-width="1.4" d="M3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2.5M5.5 14.5h5"/>"#,
        ),
        Icon::MicrophoneOff => concat!(
            r#"<rect x="5.6" y="1.5" width="4.8" height="8" rx="2.4" fill="white" stroke="none"/>"#,
            r#"<path stroke-width="1.4" d="M3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2.5M5.5 14.5h5M2 2l12 12"/>"#,
        ),
        Icon::Speaker => concat!(
            r#"<path fill="white" stroke="none" d="M2 5.8h2.8L8.6 2.6v10.8L4.8 10.2H2z"/>"#,
            r#"<path stroke-width="1.4" d="M11 6a2.8 2.8 0 0 1 0 4"/>"#,
        ),
        Icon::SpeakerLoud => concat!(
            r#"<path fill="white" stroke="none" d="M2 5.8h2.8L8.6 2.6v10.8L4.8 10.2H2z"/>"#,
            r#"<path stroke-width="1.4" d="M11 6a2.8 2.8 0 0 1 0 4M12.8 3.8a6 6 0 0 1 0 8.4"/>"#,
        ),
        Icon::SpeakerOff => concat!(
            r#"<path fill="white" stroke="none" d="M2 5.8h2.8L8.6 2.6v10.8L4.8 10.2H2z"/>"#,
            r#"<path stroke-width="1.4" d="M10.8 6l4 4M14.8 6l-4 4"/>"#,
        ),
        Icon::Ticket => concat!(
            r#"<path stroke-width="1.4" d="M2 4.5h12v2a1.5 1.5 0 0 0 0 3v2H2v-2"#,
            r#"a1.5 1.5 0 0 0 0-3z"/>"#,
            r#"<path stroke-width="1.2" stroke-dasharray="1 1.5" d="M10 5v6"/>"#,
        ),
        Icon::Star => concat!(
            r#"<path stroke-width="1.4" "#,
            r#"d="M8 1.8l1.9 4 4.4.6-3.2 3 .8 4.4L8 11.7l-3.9 2.1.8-4.4-3.2-3 4.4-.6z"/>"#,
        ),
        Icon::StarFull => concat!(
            r#"<path stroke-width="1.4" fill="white" "#,
            r#"d="M8 1.8l1.9 4 4.4.6-3.2 3 .8 4.4L8 11.7l-3.9 2.1.8-4.4-3.2-3 4.4-.6z"/>"#,
        ),
        Icon::Search => r#"<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5L14 14"/>"#,
        Icon::Check => r#"<path stroke-width="2" d="M3 8.5l3.2 3.2L13 4.5"/>"#,
        Icon::Installed => concat!(
            r#"<path stroke-width="2" d="M4.5 6l2.8 3L13 2.8"/>"#,
            r#"<path stroke-width="1.8" d="M2 10v3.5h12V10"/>"#,
        ),
        Icon::Eye => concat!(
            r#"<path stroke-width="1.4" d="M1.5 8c3-5.6 10-5.6 13 0-3 5.6-10 5.6-13 0z"/>"#,
            r#"<circle cx="8" cy="8" r="2" fill="white"/>"#,
        ),
        Icon::EyeOff => concat!(
            r#"<path stroke-width="1.4" d="M1.5 8c3-5.6 10-5.6 13 0-3 5.6-10 5.6-13 0z"/>"#,
            r#"<circle cx="8" cy="8" r="2" fill="white"/><path d="M2.5 2.5l11 11"/>"#,
        ),
        Icon::Sparkles => concat!(
            r#"<path stroke-width="1.3" d="M6.3 4.2c.5 2.6 1.4 3.5 4 4-2.6.5-3.5 1.4-4 4"#,
            r#"-.5-2.6-1.4-3.5-4-4 2.6-.5 3.5-1.4 4-4z"/>"#,
            r#"<path fill="white" stroke="none" d="M12.5 1C12.75 2.4 13.1 2.75 14.5 3 "#,
            r#"13.1 3.25 12.75 3.6 12.5 5 12.25 3.6 11.9 3.25 10.5 3 11.9 2.75 12.25 2.4 12.5 1z"#,
            r#"M12.5 11C12.75 12.4 13.1 12.75 14.5 13 13.1 13.25 12.75 13.6 12.5 15 "#,
            r#"12.25 13.6 11.9 13.25 10.5 13 11.9 12.75 12.25 12.4 12.5 11z"/>"#,
        ),
        Icon::Bell => concat!(
            r#"<path stroke-width="1.4" d="M2.8 11.7c1-1 1.4-2 1.4-4.2a3.8 3.8 0 0 1 7.6 0"#,
            r#"c0 2.2.4 3.2 1.4 4.2zM8 2v1.5M6.6 14c.7.7 2.1.7 2.8 0"/>"#,
        ),
        Icon::BellOff => concat!(
            r#"<path stroke-width="1.4" d="M2.8 11.7c1-1 1.4-2 1.4-4.2a3.8 3.8 0 0 1 7.6 0"#,
            r#"c0 2.2.4 3.2 1.4 4.2zM8 2v1.5M6.6 14c.7.7 2.1.7 2.8 0"/>"#,
            r#"<path stroke-width="1.4" d="M2 2.5l12 11"/>"#,
        ),
        Icon::Dots => concat!(
            r#"<g fill="white" stroke="none"><circle cx="3.5" cy="8" r="1.3"/>"#,
            r#"<circle cx="8" cy="8" r="1.3"/><circle cx="12.5" cy="8" r="1.3"/></g>"#,
        ),
    }
}

/// How far into a rise and fall between `from` and `to` a moment is: 0
/// outside, 1 in the middle, eased.
fn bump(part: f32, from: f32, to: f32) -> f32 {
    if part <= from || part >= to {
        return 0.0;
    }
    (std::f32::consts::PI * (part - from) / (to - from)).sin().powi(2)
}

/// `shape` grown by `scale` around (`x`, `y`).
fn scaled(shape: &str, x: f32, y: f32, scale: f32) -> String {
    format!(
        r#"<g transform="translate({x} {y}) scale({scale:.3}) translate({} {})">{shape}</g>"#,
        -x, -y
    )
}

/// What's New: the lower small star swells while the others shrink, as in the
/// official client.
pub fn sparkles(part: Option<f32>) -> String {
    let part = part.unwrap_or(0.0);
    let swell = bump(part, 0.0, 0.75);
    let pulse = bump(part, 0.6, 1.0);
    let star = concat!(
        r#"<path stroke-width="1.3" d="M6.3 4.2c.5 2.6 1.4 3.5 4 4-2.6.5-3.5 1.4-4 4"#,
        r#"-.5-2.6-1.4-3.5-4-4 2.6-.5 3.5-1.4 4-4z"/>"#,
    );
    let upper = small_star(12.5, 3.0);
    let lower = small_star(12.5, 13.0);
    whole(&format!(
        "{}{}{}",
        scaled(star, 6.3, 8.2, 1.0 - 0.45 * swell + 0.15 * pulse),
        scaled(&upper, 12.5, 3.0, 1.0 - swell),
        scaled(&lower, 12.5, 13.0, 1.0 + 1.1 * swell),
    ))
}

/// A filled four-pointed star around (`x`, `y`).
fn small_star(x: f32, y: f32) -> String {
    format!(
        concat!(
            r#"<path fill="white" stroke="none" transform="translate({} {})" "#,
            r#"d="M0-2C.25-.6.6-.25 2 0 .6.25.25.6 0 2-.25.6-.6.25-2 0-.6-.25-.25-.6 0-2z"/>"#,
        ),
        x, y
    )
}

/// Notifications: the bell rings.
pub fn bell(part: Option<f32>) -> String {
    let part = part.unwrap_or(0.0);
    let angle = 22.0 * (std::f32::consts::TAU * 2.0 * part).sin() * (1.0 - part);
    whole(&format!(
        r#"<g transform="rotate({angle:.2} 8 2.5)">{}</g>"#,
        shape(Icon::Bell)
    ))
}

/// Download Manager: the arrow dips into the tray.
pub fn download(part: Option<f32>) -> String {
    let dip = 2.2 * bump(part.unwrap_or(0.0), 0.0, 1.0);
    whole(&format!(
        r#"<g transform="translate(0 {dip:.2})">{}</g>{}"#,
        shape(Icon::DownArrow),
        shape(Icon::Tray)
    ))
}

fn whole(shapes: &str) -> String {
    format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" "#,
            r#"stroke="white" stroke-width="1.6" stroke-linecap="round" "#,
            r#"stroke-linejoin="round">{}</svg>"#,
        ),
        shapes
    )
}

/// `icon` in `color`, and in `lit` while the pointer is on it.
pub fn lit_icon<'a>(
    icon: Icon,
    size: u32,
    color: impl Into<Color>,
    lit: impl Into<Color>,
) -> Element<'a, Message> {
    let (color, lit) = (color.into(), lit.into());
    let drawing = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" "#,
            r#"stroke="white" stroke-width="1.6" stroke-linecap="round" "#,
            r#"stroke-linejoin="round">{}</svg>"#,
        ),
        shape(icon)
    );
    svg(svg::Handle::from_memory(drawing.into_bytes()))
        .width(size)
        .height(size)
        .style(move |_, status| svg::Style {
            color: Some(if status == svg::Status::Hovered { lit } else { color }),
        })
        .into()
}

pub fn icon<'a>(icon: Icon, size: u32, color: impl Into<Color>) -> Element<'a, Message> {
    let color = color.into();
    let drawing = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" "#,
            r#"stroke="white" stroke-width="1.6" stroke-linecap="round" "#,
            r#"stroke-linejoin="round">{}</svg>"#,
        ),
        shape(icon)
    );
    svg(svg::Handle::from_memory(drawing.into_bytes()))
        .width(size)
        .height(size)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// openbnet's icon, in its own colours.
pub fn own<'a>(size: u32) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(crate::ICON)).width(size).height(size).into()
}

/// openbnet's logo while it is busy, in the manner of the official client's
/// loading logo: a light runs around its three blades in turn. `spins`
/// counts frames of about 16 milliseconds.
pub fn own_busy<'a>(size: u32, spins: u32) -> Element<'a, Message> {
    /// Frames of one turn of the light, each drawn once.
    const FRAMES: usize = 60;
    static DRAWINGS: std::sync::OnceLock<Vec<svg::Handle>> = std::sync::OnceLock::new();
    let drawings = DRAWINGS.get_or_init(|| {
        let logo = String::from_utf8_lossy(crate::ICON).into_owned();
        (0..FRAMES)
            .map(|frame| {
                let turn = frame as f32 / FRAMES as f32 * std::f32::consts::TAU;
                let mut drawing = String::new();
                let mut rest = logo.as_str();
                let mut blade = 0;
                while let Some(at) = rest.find(r##"fill="#148eff""##) {
                    drawing.push_str(&rest[..at]);
                    // Brightest as the light passes, dim between.
                    let light = (turn - blade as f32 * std::f32::consts::TAU / 3.0).cos();
                    let light = ((light + 1.0) / 2.0).powf(2.5);
                    let (r, g, b) = mix((0x0b, 0x4a, 0x8c), (0x8f, 0xd0, 0xff), light);
                    drawing.push_str(&format!(r##"fill="#{r:02x}{g:02x}{b:02x}""##));
                    rest = &rest[at + r##"fill="#148eff""##.len()..];
                    blade += 1;
                }
                drawing.push_str(rest);
                svg::Handle::from_memory(drawing.into_bytes())
            })
            .collect()
    });
    // A turn of the light takes 1.2 seconds, as long as the frames.
    let frame = (spins as usize * 16 / 20) % FRAMES;
    svg(drawings[frame].clone()).width(size).height(size).into()
}

fn mix(from: (u8, u8, u8), to: (u8, u8, u8), amount: f32) -> (u8, u8, u8) {
    let one = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    (one(from.0, to.0), one(from.1, to.1), one(from.2, to.2))
}

/// Someone without an avatar, in chat: a blue figure on a dark blue disc,
/// in its own colours.
pub fn chat_no_portrait<'a>(size: f32) -> Element<'a, Message> {
    faint_chat_no_portrait(size, 1.0)
}

/// The same, see-through by `opacity`.
pub fn faint_chat_no_portrait<'a>(size: f32, opacity: f32) -> Element<'a, Message> {
    svg(svg::Handle::from_memory(look::drawing(CHAT_NO_PORTRAIT).into_bytes()))
        .width(size)
        .height(size)
        .opacity(opacity)
        .into()
}

/// openbnet's own drawing in the manner of the official client's: a navy
/// disc, a ring for the head and wide shoulders, in blues.
const CHAT_NO_PORTRAIT: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" "#,
    r#"stroke-linecap="round" stroke-linejoin="round">"#,
    r#"<defs><linearGradient id="d" x1="0" y1="0" x2="0" y2="1">"#,
    r##"<stop offset="0" stop-color="#2b4069"/><stop offset="1" stop-color="#151c2a"/>"##,
    r#"</linearGradient><linearGradient id="b" x1="0" y1="0" x2="0" y2="1">"#,
    r##"<stop offset="0" stop-color="#8ed0f8"/><stop offset=".35" stop-color="#2f9ae8"/>"##,
    r##"<stop offset="1" stop-color="#1b86dc"/></linearGradient>"##,
    r#"<clipPath id="c"><circle cx="8" cy="8" r="8"/></clipPath></defs>"#,
    r##"<circle cx="8" cy="8" r="8" fill="url(#d)"/>"##,
    r#"<g clip-path="url(#c)">"#,
    r##"<path fill="#1b2846" d="M1.9 16V11.2a1.6 1.6 0 0 1 1.6-1.6h9a1.6 1.6 0 0 1 1.6 1.6V16z"/>"##,
    r#"<path stroke="url(#b)" stroke-width=".95" d="M1.9 14.7V11.2a1.6 1.6 0 0 1 1.6-1.6h9"#,
    r#"a1.6 1.6 0 0 1 1.6 1.6v3.5"/></g>"#,
    r##"<circle cx="8" cy="4.6" r="2.55" stroke="#62bcf6" stroke-width=".95"/>"##,
    r#"</svg>"#,
);

/// A small ring that turns by itself.
pub fn turning<'a>(size: u32) -> Element<'a, Message> {
    crate::moving::turning(size as f32, theme::TEXT_SOFT.get()).into()
}

/// How far the stripes are from each other.
pub const STRIPE: f32 = 12.0;

/// Slanted stripes, which look the same when moved by [`STRIPE`].
pub fn stripes<'a>(width: f32, height: f32) -> Element<'a, Message> {
    let color = |color: Color| {
        let [r, g, b, _] = color.into_rgba8();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let half = STRIPE / 2.0;
    let mut path = String::new();
    let mut x = -STRIPE;
    while x < width + STRIPE {
        path += &format!("M{x} {height}h{half}l{height}-{height}h-{half}z");
        x += STRIPE;
    }
    let drawing = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">"#,
            r#"<path fill="{dark}" d="M0 0h{w}v{h}H0z"/><path fill="{light}" d="{path}"/></svg>"#,
        ),
        w = width,
        h = height,
        dark = color(theme::STRIPE_DARK.get()),
        light = color(theme::STRIPE_LIGHT.get()),
        path = path,
    );
    svg(svg::Handle::from_memory(drawing.into_bytes())).width(width).height(height).into()
}

/// The tip of a card, pointing up.
pub fn card_arrow<'a>() -> Element<'a, Message> {
    let hex = |color: Color| {
        let [r, g, b, _] = color.into_rgba8();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let drawing = format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 8">"#,
            r#"<path fill="{}" stroke="{}" d="M0 7.5L8 .5l8 7"/></svg>"#,
        ),
        hex(theme::PAGE.get()),
        hex(theme::MENU_LINE.get()),
    );
    svg(svg::Handle::from_memory(drawing.into_bytes()))
        .width(hover::ARROW.width)
        .height(hover::ARROW.height)
        .into()
}

#[cfg(test)]
mod tests {
    use resvg::{tiny_skia, usvg};

    use super::*;

    /// Draws one moment of an animation, as pixels of 64 by 64.
    fn frame(drawing: fn(Option<f32>) -> String, part: Option<f32>) -> tiny_skia::Pixmap {
        let svg = drawing(part);
        let tree = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default())
            .unwrap_or_else(|error| panic!("{error}: {svg}"));
        let mut canvas = tiny_skia::Pixmap::new(64, 64).unwrap();
        resvg::render(&tree, tiny_skia::Transform::from_scale(4.0, 4.0), &mut canvas.as_mut());
        canvas
    }

    #[test]
    fn the_chat_figure_draws() {
        let tree = usvg::Tree::from_data(CHAT_NO_PORTRAIT.as_bytes(), &usvg::Options::default());
        assert!(tree.is_ok());
    }

    #[test]
    fn the_hover_drawings_move_and_come_back() {
        let sheets = std::env::var_os("OPENBNET_SNAPSHOT_DIR");
        for (name, drawing) in [
            ("sparkles", sparkles as fn(Option<f32>) -> String),
            ("bell", bell),
            ("download", download),
        ] {
            let rest = frame(drawing, None);
            assert_eq!(frame(drawing, Some(0.0)).data(), rest.data(), "{name} starts at rest");
            assert_ne!(frame(drawing, Some(0.3)).data(), rest.data(), "{name} moves");
            let mut sheet = tiny_skia::Pixmap::new(64 * 11, 64).unwrap();
            for step in 0..=10 {
                let moment = frame(drawing, Some(step as f32 / 10.0));
                let place = tiny_skia::Transform::from_translate(64.0 * step as f32, 0.0);
                let paint = tiny_skia::PixmapPaint::default();
                sheet.draw_pixmap(0, 0, moment.as_ref(), &paint, place, None);
            }
            if let Some(folder) = &sheets {
                sheet.save_png(std::path::Path::new(folder).join(format!("hover-{name}.png"))).unwrap();
            }
        }
    }
}
