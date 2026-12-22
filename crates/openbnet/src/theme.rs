// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours and widget styles. After the official client: dark navy with one
//! blue accent. openbnet's own: deep blue with the bright one of
//! its icon, dark writing on that, and rounder corners ([`crate::look`]).
//! Every game gets a franchise colour, for where the publisher's art is not
//! there (yet), since openbnet ships none.

use crate::look::{Shade, is_own};
use iced::border::{self, Radius};
use iced::gradient::Linear;
use iced::widget::{button, container, scrollable, text_input};
use iced::{Background, Border, Color, Degrees, Shadow, Theme, Vector, theme};

use openbnet_core::catalog::{self, Franchise, Title};

// Values come from the official client's style sheets. A colour given there
// with transparency is composited here over the official background it lies
// on (`--blz-grey-600` #15171e unless said otherwise), since openbnet draws
// it opaque.

/// Official: `body` background, `--blz-grey-600`.
pub const PAGE: Shade = Shade::rgb(0x15, 0x17, 0x1e);
pub const TOP_BAR: Shade = Shade::rgb(0x0b, 0x0c, 0x11);
/// Official: the favorites bar (`.game-nav-bg`), white at 6% over the page.
pub const STRIP: Shade = Shade::rgb(0x23, 0x25, 0x2b);
/// Official: `.toolbar-element`, `.friend:hover` and `.DropdownSelect-button`,
/// white at 6% over the page.
const CONTROL: Shade = Shade::rgb(0x23, 0x25, 0x2b);
/// Official: their hover (`.toolbar-element:hover`,
/// `.DropdownSelect-button:hover`), white at 12% over the page.
const CONTROL_HOVER: Shade = Shade::rgb(0x31, 0x33, 0x39);
/// Around menus and cards. Official: `.DropdownMenu-popper`,
/// `.modal-template` and `.tooltip` border, #35373d.
pub const MENU_LINE: Shade = Shade::rgb(0x35, 0x37, 0x3d);
/// Official: `.update-manager-card`, `--blz-grey-500-white-opacity-06`.
const CARD: Shade = Shade::rgb(0x28, 0x2a, 0x30);
/// Underlines and the bar beside a selected entry. Official: the underline
/// of `.main-nav-item` and `.game-nav-btn`, `--blz-blue-500`.
pub const MARKER: Shade = Shade::rgb(0x14, 0x8e, 0xff);
/// Says that something is for sale, or new. Official: `.main-nav-sale-btn`,
/// `--blz-green-500`.
pub const SHOP: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
/// An upgrade or something else that the account could have. Official:
/// `--blz-green-500`.
pub const OFFER: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
pub const PANEL: Shade = Shade::rgb(0x1b, 0x1e, 0x27);
pub const PANEL_RAISED: Shade = Shade::rgb(0x23, 0x27, 0x32);
/// Official: dividers (`.DropdownMenu-menu-divider`, `.modal-dialog-divider`,
/// the line under a panel's header), white at 12% over the page.
pub const LINE: Shade = Shade::rgb(0x31, 0x33, 0x39);

/// Official: `#fff`.
pub const TEXT: Shade = Shade::rgb(0xff, 0xff, 0xff);
/// Official: `--blz-white-opacity-72` (#ffffffb8) over the page.
pub const TEXT_SOFT: Shade = Shade::rgb(0xbe, 0xbe, 0xc0);
/// Official: `--blz-white-opacity-48` (#ffffff7a) over the page; the Qt
/// dialogs use the same #85868a.
pub const TEXT_MUTED: Shade = Shade::rgb(0x85, 0x86, 0x8a);
/// Official: a top-bar tab that is not chosen (`.main-nav-item`),
/// `--blz-white-opacity-60` over the page.
const TAB_TEXT: Shade = Shade::rgb(0xa1, 0xa2, 0xa5);

/// Official: `.play-btn`, `--blz-blue-600`.
pub const ACCENT: Shade = Shade::rgb(0x00, 0x74, 0xe0).own(0x14, 0x8e, 0xff);
/// What is written on it: in openbnet's own look dark, as its accent, the
/// blue of its icon, is brighter.
pub const ON_ACCENT: Shade = Shade::rgb(0xff, 0xff, 0xff).own(0x04, 0x12, 0x22);
/// Official: `--blz-blue-500`.
pub const ACCENT_HOVER: Shade = Shade::rgb(0x14, 0x8e, 0xff).own(0x4d, 0xab, 0xff);
/// Official: `.play-btn:active` and `.play-btn.disabled`, `--blz-blue-800`.
pub const ACCENT_PRESSED: Shade = Shade::rgb(0x00, 0x3f, 0x7a);
/// Official: the writing of `.play-btn.disabled`, white at 60% over
/// `--blz-blue-800`.
const ACCENT_DISABLED_TEXT: Shade = Shade::rgb(0x99, 0xb2, 0xca);

/// Bars of downloads. Official: `.progress-bar-fill.gray`, white at 24% over
/// [`TRACK`].
pub const PAUSED: Shade = Shade::rgb(0x79, 0x7a, 0x7e);
/// Official: `.progress-bar-fill.red`, `--blz-red-500`.
pub const NOT_PLAYABLE: Shade = Shade::rgb(0xdd, 0x00, 0x00);
/// Official: `.progress-bar-fill.yellow`, `--blz-yellow-500`.
pub const AVAILABLE: Shade = Shade::rgb(0xff, 0xb4, 0x00);
/// Official: `.progress-bar-fill.green` and `.Alert.text.success`,
/// `--blz-green-500`.
pub const GOOD: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
/// Official: `.Alert.text.warning`, `--blz-yellow-500`.
pub const WARNING: Shade = Shade::rgb(0xff, 0xb4, 0x00);
/// The star of a favorite game. Official:
/// `.AllGamesCard-favoriteBtn--isFavorited`, `--blz-yellow-500`.
pub const FAVORITE: Shade = Shade::rgb(0xff, 0xb4, 0x00);
/// Official: `.Alert.text.error`, `--blz-red-500`.
pub const ERROR: Shade = Shade::rgb(0xdd, 0x00, 0x00);

pub fn theme() -> Theme {
    Theme::custom(
        "openbnet",
        theme::Palette {
            background: PAGE.get(),
            text: TEXT.get(),
            primary: ACCENT.get(),
            success: GOOD.get(),
            warning: WARNING.get(),
            danger: ERROR.get(),
        },
    )
}

/// The colour of a game. Those that only the publisher's catalog knows all
/// have the same.
pub fn accent(title: &Title) -> Color {
    match catalog::title(title.id) {
        Some(title) => franchise_color(title.franchise),
        None => Shade::rgb(0x4a, 0x5a, 0x78).get(),
    }
}

/// Our own colour per franchise; deliberately not taken from any game's
/// branding.
fn franchise_color(franchise: Franchise) -> Color {
    match franchise {
        Franchise::Warcraft => Color::from_rgb8(0x2f, 0x6f, 0xc9),
        Franchise::Diablo => Color::from_rgb8(0xa8, 0x2a, 0x22),
        Franchise::Overwatch => Color::from_rgb8(0xe0, 0x7a, 0x1f),
        Franchise::StarCraft => Color::from_rgb8(0x2a, 0x9d, 0xa8),
        Franchise::Hearthstone => Color::from_rgb8(0xc9, 0x93, 0x2b),
        Franchise::Heroes => Color::from_rgb8(0x7b, 0x4f, 0xd1),
        Franchise::Arcade => Color::from_rgb8(0xc2, 0x3f, 0x8f),
    }
}

pub fn mix(a: impl Into<Color>, b: impl Into<Color>, t: f32) -> Color {
    let (a, b) = (a.into(), b.into());
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn fill(color: impl Into<Color>) -> container::Style {
    container::Style {
        background: Some(color.into().into()),
        ..container::Style::default()
    }
}

/// Radius of the corners of a window that is not maximised.
pub const CORNER: f32 = 10.0;

/// The windows are transparent, so that their corners can be round.
pub fn window() -> theme::Style {
    theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: TEXT.get(),
    }
}

/// `style` with round corners, for what lies in a corner of the window.
pub fn rounded(
    radius: Radius,
    style: impl Fn(&Theme) -> container::Style,
) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let style = style(theme);
        container::Style {
            border: style.border.rounded(radius),
            ..style
        }
    }
}

/// Minimise and maximise.
pub fn window_button(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(CONTROL_HOVER.get()),
        _ => None,
    };
    flat(background, TEXT.get(), 3)
}

/// The whole of a download's bar. Official: `.progress-bar`, white at 18%
/// over [`CARD`].
const TRACK: Shade = Shade::rgb(0x4f, 0x50, 0x55);
/// A bar that is getting ready. Official: `.progress-bar-fill.initializing`.
pub const STRIPE_DARK: Shade = Shade::rgb(0x36, 0x36, 0x3d);
pub const STRIPE_LIGHT: Shade = Shade::rgb(0x43, 0x43, 0x46);
/// The mark on the tab of a busy game. Official:
/// `.play-status-icon-container.dark-bg`, `--blz-grey-300`.
const BUSY_BADGE: Shade = Shade::rgb(0x29, 0x2b, 0x33);

/// The whole of a bar that fills.
pub fn progress_track(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(2.5),
        ..fill(TRACK)
    }
}

/// The part of it that is done.
pub fn progress(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        border: border::rounded(2.5),
        ..fill(color)
    }
}

/// Numbers within a card of the download manager.
pub fn numbers_box(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(2),
        ..fill(Color { a: 0.2, ..TEXT.get() })
    }
}

/// A small button on such a card.
pub fn panel_button(_: &Theme, status: button::Status) -> button::Style {
    let alpha = match status {
        button::Status::Hovered | button::Status::Pressed => 0.35,
        _ => 0.2,
    };
    flat(Some(Color { a: alpha, ..TEXT.get() }), TEXT.get(), 2)
}

/// Red, like the official client's mark for something not yet seen.
/// Official: `.main-nav-item-notification-circle`, `--blz-red-500`.
pub const NEWS: Shade = Shade::rgb(0xdd, 0x00, 0x00);

pub fn news_dot(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(4),
        ..fill(NEWS)
    }
}

/// The number on the bell: a red circle while something is new, a white one
/// once the bell was opened. Round for one digit, a pill for more.
pub fn count_badge(new: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        border: border::rounded(7),
        ..fill(if new { NEWS.get() } else { TEXT.get() })
    }
}

/// The number on [`count_badge`].
pub fn count_badge_text(new: bool) -> Color {
    if new { TEXT.get() } else { PAGE.get() }
}

/// The panels under the icons at the right end of the top bar: a shade
/// lighter than the page, as the official client's. Official:
/// `.notification-center .wrapper`, `.update-manager-content`,
/// `--blz-grey-500`.
const TOP_PANEL: Shade = Shade::rgb(0x1a, 0x1c, 0x23);
/// Official: `.notification-card-container`,
/// `--blz-grey-500-white-opacity-06`.
pub const NOTICE: Shade = Shade::rgb(0x28, 0x2a, 0x30);
const NOTICE_BUTTON: Shade = Shade::rgb(0x5d, 0x5f, 0x68);

pub fn top_panel(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(TOP_PANEL.get().into()),
        ..menu(theme)
    }
}

/// A notification under the bell.
pub fn notice(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(4),
        ..fill(NOTICE)
    }
}

/// "Dismiss", "Decline" and "…" on a notification.
pub fn notice_button(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => mix(NOTICE_BUTTON, TEXT, 0.12),
        button::Status::Pressed => mix(NOTICE_BUTTON, PAGE, 0.2),
        button::Status::Active | button::Status::Disabled => NOTICE_BUTTON.get(),
    };
    flat(Some(background), TEXT.get(), 2)
}

/// The cross that shows on a notification under the pointer.
pub fn notice_close(_: &Theme, status: button::Status) -> button::Style {
    let text = match status {
        button::Status::Hovered | button::Status::Pressed => TEXT.get(),
        _ => TEXT_SOFT.get(),
    };
    flat(None, text, 2)
}

/// Official: `.blz-alert` writing, #000.
pub const ALERT_TEXT: Shade = Shade::rgb(0x00, 0x00, 0x00);
pub const ALERT_MARK: Shade = Shade::rgb(0x5c, 0x42, 0x00);

/// The line with the publisher's word on trouble with a game. Official:
/// `.blz-alert`, `--blz-grey-50`.
pub fn alert(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(3),
        ..fill(Shade::rgb(0xeb, 0xec, 0xef))
    }
}

pub fn alert_sign(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(border::left(3)),
        ..fill(Shade::rgb(0xee, 0xca, 0xa2))
    }
}

/// An entry in one of the panels of the top bar.
pub fn panel_card(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(3),
        ..fill(CARD)
    }
}

/// Words to click that do not stand out.
pub fn quiet_link(_: &Theme, status: button::Status) -> button::Style {
    let is_over = matches!(status, button::Status::Hovered | button::Status::Pressed);
    flat(None, if is_over { TEXT.get() } else { TEXT_SOFT.get() }, 0)
}

/// Behind a dialog, over the rest of the window. Official:
/// `.modal-container.show-overlay`, `--blz-black-opacity-72`.
pub fn scrim(_: &Theme) -> container::Style {
    fill(Shade::rgba(0, 0, 0, 0.72))
}

/// The mark on the tab of a game that has an update.
pub fn update_badge(_: &Theme) -> container::Style {
    container::Style {
        border: Border {
            color: STRIP.get(),
            width: 1.5,
            radius: 9.0.into(),
        },
        ..fill(ACCENT)
    }
}

pub fn busy_badge(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(BUSY_BADGE.get().into()),
        ..update_badge(theme)
    }
}

pub fn strip(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(3),
        ..fill(STRIP)
    }
}

/// The panel with all favorites, over the bar and the page. Official:
/// `.game-nav-list.is-overflow-open`, `--blz-grey-500`.
pub fn open_strip(theme: &Theme) -> container::Style {
    let mut style = menu(theme);
    style.border = Border { color: OPEN_LINE.get(), width: 1.0, radius: round(3.0).into() };
    container::Style {
        background: Some(Shade::rgb(0x1a, 0x1c, 0x23).get().into()),
        ..style
    }
}

/// Official: its edge and the line under its first row, white at 12% over
/// `--blz-grey-500` (`--blz-grey-500-white-opacity-12`).
const OPEN_LINE: Shade = Shade::rgb(0x35, 0x37, 0x3d);

/// Between its rows.
pub fn strip_line(_: &Theme) -> container::Style {
    fill(OPEN_LINE)
}

pub fn page(_: &Theme) -> container::Style {
    fill(PAGE)
}

/// The window with patch notes, which lies over the client.
pub fn notes(_: &Theme) -> container::Style {
    container::Style {
        border: Border { color: MENU_LINE.get(), width: 1.0, radius: 0.0.into() },
        ..fill(PAGE)
    }
}

pub fn hairline(_: &Theme) -> container::Style {
    fill(LINE)
}

pub fn card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(PANEL.get().into()),
        border: Border {
            color: LINE.get(),
            width: 1.0,
            radius: round(6.0).into(),
        },
        ..container::Style::default()
    }
}

/// One of several answers in the questions of the first start.
pub fn answer(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (chosen, over) {
            (true, _) => mix(PANEL, ACCENT, 0.18),
            (false, true) => PANEL_RAISED.get(),
            (false, false) => PANEL.get(),
        };
        button::Style {
            border: Border {
                color: if chosen { ACCENT.get() } else { LINE.get() },
                width: 1.0,
                radius: round(6.0).into(),
            },
            ..flat(Some(background), TEXT.get(), 6)
        }
    }
}

/// A message that openbnet shows itself.
pub fn toast(tone: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        background: Some(mix(PANEL, tone, 0.12).into()),
        border: Border {
            color: mix(PANEL, tone, 0.6),
            width: 1.0,
            radius: round(6.0).into(),
        },
        ..menu(theme)
    }
}

/// Behind a game page without art: the franchise colour fading into the
/// page.
pub fn hero(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| gradient(
        Degrees(100.0),
        &[
            (0.0, mix(PAGE, accent, 0.5)),
            (0.35, mix(PAGE, accent, 0.18)),
            (0.7, PAGE.get()),
        ],
    )
}

fn gradient(angle: impl Into<iced::Radians>, stops: &[(f32, Color)]) -> container::Style {
    let gradient = stops
        .iter()
        .fold(Linear::new(angle), |gradient, (at, color)| gradient.add_stop(*at, *color));
    container::Style {
        background: Some(Background::Gradient(gradient.into())),
        ..container::Style::default()
    }
}

fn page_tint(alpha: f32) -> Color {
    Color { a: alpha, ..PAGE.get() }
}

/// Over the art: darkens it a little on the left and hides its right edge.
pub fn fade_right(_: &Theme) -> container::Style {
    gradient(
        Degrees(90.0),
        &[
            (0.0, page_tint(0.05)),
            (0.45, page_tint(0.1)),
            (0.8, page_tint(0.75)),
            (1.0, page_tint(1.0)),
        ],
    )
}

/// Over the art: lets it end in the page, so the controls below are easy to
/// read.
pub fn fade_bottom(_: &Theme) -> container::Style {
    gradient(
        Degrees(180.0),
        &[
            (0.0, page_tint(0.0)),
            (0.5, page_tint(0.0)),
            (0.8, page_tint(0.75)),
            (1.0, page_tint(1.0)),
        ],
    )
}

/// A game's letters, where its icon is missing.
pub fn mark(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(TEXT.get()),
        border: border::rounded(6),
        ..gradient(
            Degrees(180.0),
            &[
                (0.0, mix(accent, Color::WHITE, 0.08)),
                (1.0, mix(accent, Color::BLACK, 0.45)),
            ],
        )
    }
}

/// A game's name, where its cover is missing.
pub fn cover_blank(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        text_color: Some(TEXT.get()),
        border: border::rounded(4),
        ..gradient(
            Degrees(160.0),
            &[(0.0, mix(CARD, accent, 0.55)), (1.0, mix(CARD, PAGE, 0.5))],
        )
    }
}

/// Around a cover: only there while the pointer is on it.
pub fn cover(_: &Theme, status: button::Status) -> button::Style {
    let line = match status {
        button::Status::Hovered | button::Status::Pressed => TEXT_SOFT.get(),
        _ => Color::TRANSPARENT,
    };
    button::Style {
        border: Border {
            color: line,
            width: 1.0,
            radius: round(5.0).into(),
        },
        ..flat(None, TEXT.get(), 5)
    }
}

/// A small button on top of a picture.
pub fn star(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => CONTROL_HOVER.get(),
        _ => Color { a: 0.8, ..PAGE.get() },
    };
    flat(Some(background), TEXT.get(), 3)
}

/// A button that is only a line around its words.
pub fn outlined(_: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        border: Border {
            color: if hovered { TEXT.get() } else { TEXT_MUTED.get() },
            width: 1.0,
            radius: round(3.0).into(),
        },
        ..flat(hovered.then_some(CONTROL.get()), TEXT.get(), 3)
    }
}

/// The bar at the left of openbnet's own layout: a shade darker than the
/// page.
pub fn side_bar(_: &Theme) -> container::Style {
    fill(FIELD_BACK)
}

/// An entry of it: lit in the accent when its page shows.
pub fn side_item(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (chosen, over) {
            (true, _) => Some(mix(PAGE, ACCENT, 0.3)),
            (false, true) => Some(CONTROL.get()),
            (false, false) => None,
        };
        flat(background, if chosen || over { TEXT.get() } else { TEXT_SOFT.get() }, 4)
    }
}

/// A filter that is on or off, as a pill.
pub fn chip(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (chosen, over) {
            (true, _) => ACCENT.get(),
            (false, true) => CONTROL_HOVER.get(),
            (false, false) => CONTROL.get(),
        };
        flat(Some(background), if chosen { ON_ACCENT } else { TEXT }.get(), 14)
    }
}

/// The bar with a game's controls.
pub fn action_bar(_: &Theme) -> container::Style {
    fill(PANEL)
}

/// Behind the art across a game's page: a little of the game's colour, so
/// that the logo does not stand in the dark.
pub fn band(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| gradient(Degrees(90.0), &band_stops(accent))
}

fn band_stops(accent: Color) -> [(f32, Color); 3] {
    [(0.0, mix(PAGE, accent, 0.2)), (0.6, mix(PAGE, accent, 0.12)), (1.0, mix(PAGE, accent, 0.3))]
}

/// The colour of the band at `at` of its width, from 0 at its left to 1.
pub fn band_at(accent: Color, at: f32) -> Color {
    let stops = band_stops(accent);
    let at = at.clamp(0.0, 1.0);
    let (from, to) = if at <= stops[1].0 { (stops[0], stops[1]) } else { (stops[1], stops[2]) };
    mix(from.1, to.1, (at - from.0) / (to.0 - from.0))
}

/// Over a picture that does not fade by itself: lets its right part go
/// into `color`.
pub fn fade_into(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| gradient(
        Degrees(90.0),
        &[(0.0, Color { a: 0.0, ..color }), (0.25, Color { a: 0.0, ..color }), (1.0, color)],
    )
}

/// Over a banner with its words at the bottom.
pub fn shade_bottom(_: &Theme) -> container::Style {
    gradient(
        Degrees(180.0),
        &[
            (0.0, Color::TRANSPARENT),
            (0.35, Color::from_rgba8(0, 0, 0, 0.1)),
            (0.75, Color::from_rgba8(0, 0, 0, 0.7)),
            (1.0, Color::from_rgba8(0, 0, 0, 0.85)),
        ],
    )
}

/// Selects a slide of the home page's banner.
pub fn tile(current: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = match status {
            _ if current => mix(CONTROL_HOVER, TEXT, 0.06),
            button::Status::Hovered | button::Status::Pressed => CONTROL_HOVER.get(),
            _ => CARD.get(),
        };
        button::Style {
            shadow: Shadow {
                color: Shade::rgba(0, 0, 0, 0.4).get(),
                offset: Vector::new(0.0, 2.0),
                blur_radius: 8.0,
            },
            ..flat(Some(background), TEXT.get(), 3)
        }
    }
}

/// Behind the home page: a little colour at its left.
pub fn home(_: &Theme) -> container::Style {
    let tint = mix(PAGE, Shade::rgb(0x10, 0x6a, 0x82).get(), 0.28);
    gradient(Degrees(90.0), &[(0.0, tint), (0.3, PAGE.get()), (1.0, PAGE.get())])
}

/// Where a row of cards goes on.
pub fn fade_out(_: &Theme) -> container::Style {
    gradient(Degrees(90.0), &[(0.0, page_tint(0.0)), (1.0, page_tint(0.9))])
}

/// How many games there are. Official: `.AllGames-filterOptionCount`,
/// `--blz-black-opacity-24`.
pub fn count(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT.get()),
        border: border::rounded(8),
        ..fill(Shade::rgba(0, 0, 0, 0.24))
    }
}

/// The same on a [`chip`], whose writing may be dark.
pub fn chip_count(chosen: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| container::Style {
        text_color: Some(if chosen { ON_ACCENT } else { TEXT }.get()),
        ..count(theme)
    }
}

/// A collection of games, which lies on a glow rather than on one colour.
pub fn collection(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (selected, hovered) {
            (true, _) => Some(Color { a: 0.12, ..TEXT.get() }),
            (false, true) => Some(Color { a: 0.07, ..TEXT.get() }),
            (false, false) => None,
        };
        flat(background, TEXT.get(), 2)
    }
}

/// A line on a glow.
pub fn faint_line(_: &Theme) -> container::Style {
    fill(Color { a: 0.18, ..TEXT.get() })
}

/// Marks a new game. Official: `.AllGamesCard-newBadge`, `--blz-red-500`.
pub fn new_tag(_: &Theme) -> container::Style {
    container::Style {
        text_color: Some(TEXT.get()),
        border: border::rounded(Radius::default().right(3)),
        ..fill(Shade::rgb(0xdd, 0x00, 0x00))
    }
}

/// The star on a cover. `tagged`: [`new_tag`] follows. Official:
/// `.AllGamesCard-favoriteBtn`, `--blz-grey-700`.
pub fn cover_star(tagged: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let radius = Radius::default().left(3).right(if tagged { 0 } else { 3 });
        let plain = Shade::rgb(0x11, 0x12, 0x18).get();
        flat(Some(if hovered { CONTROL_HOVER.get() } else { plain }), TEXT.get(), radius)
    }
}

/// Behind a mark on a cover that is not a button, as the star's.
pub fn cover_mark(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(3),
        ..fill(Shade::rgb(0x11, 0x12, 0x18).get())
    }
}

/// Official: `.game-search-input`, `--blz-white-opacity-06`.
pub fn search_box(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(3),
        ..fill(Color { a: 0.06, ..TEXT.get() })
    }
}

/// The text in [`search_box`], which draws the box.
pub fn search(_: &Theme, _: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        icon: TEXT_SOFT.get(),
        placeholder: TEXT_SOFT.get(),
        value: TEXT.get(),
        selection: ACCENT.get(),
    }
}

/// Behind a text field, darker than the window it is in. Official: the
/// dark Qt dialogs' line edit, black at 24% over the page.
pub const FIELD_BACK: Shade = Shade::rgb(0x10, 0x11, 0x17);
/// The edge of a text field; lighter under the pointer, and blue while it
/// is written in, as in the official client. Official: the same line
/// edit's border, #696b6f, #85868a under the pointer and `--blz-blue-500`
/// when focused.
pub const FIELD_LINE: Shade = Shade::rgb(0x69, 0x6b, 0x6f);
pub const FIELD_LINE_HOVER: Shade = Shade::rgb(0x85, 0x86, 0x8a);
const FIELD_FOCUS: Shade = Shade::rgb(0x14, 0x8e, 0xff);

/// A text field: dark, with a grey edge that lightens under the pointer and
/// turns blue while focused. Only the edge changes, never the inside.
pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let line = match status {
        text_input::Status::Focused { .. } => FIELD_FOCUS.get(),
        text_input::Status::Hovered => FIELD_LINE_HOVER.get(),
        text_input::Status::Active | text_input::Status::Disabled => FIELD_LINE.get(),
    };
    text_input::Style {
        background: FIELD_BACK.get().into(),
        border: Border { color: line, width: 1.0, radius: round(2.0).into() },
        placeholder: TEXT_MUTED.get(),
        ..search(theme, status)
    }
}

/// The buttons at the end of the favorites bar. Official:
/// `.add-to-favorites-icon-container` and `.overflow-counter`, white at 6%
/// (12% under the pointer) over the bar, or over `--blz-grey-500` in the
/// open panel (`--blz-grey-500-white-opacity-06` and `-12`).
pub fn round_button(on_panel: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let is_over = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match (on_panel, is_over) {
            (true, false) => Shade::rgb(0x28, 0x2a, 0x30).get(),
            (true, true) => Shade::rgb(0x35, 0x37, 0x3d).get(),
            (false, false) => Shade::rgb(0x30, 0x32, 0x37).get(),
            (false, true) => Shade::rgb(0x3e, 0x40, 0x45).get(),
        };
        flat(Some(background), TEXT.get(), 17)
    }
}

/// How round a corner is: `official` as given, and in openbnet's own look
/// more so. One that is not round at all joins something and stays so.
pub fn round(official: f32) -> f32 {
    if is_own() && official > 0.0 && official <= 6.0 { official + 6.0 } else { official }
}

/// The corners of a picture at the top of a [`news_card`], and of one that
/// stands alone: the official client's are square.
pub fn picture_top() -> Radius {
    Radius::default().top(picture_round())
}

pub fn picture_round() -> f32 {
    if is_own() { round(3.0) } else { 0.0 }
}

fn flat(background: Option<Color>, text: Color, radius: impl Into<Radius>) -> button::Style {
    let radius = radius.into();
    let radius = Radius {
        top_left: round(radius.top_left),
        top_right: round(radius.top_right),
        bottom_right: round(radius.bottom_right),
        bottom_left: round(radius.bottom_left),
    };
    button::Style {
        background: background.map(Into::into),
        text_color: text,
        border: border::rounded(radius),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn strip_tab(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = match status {
            _ if selected => Some(CONTROL_HOVER.get()),
            button::Status::Hovered | button::Status::Pressed => Some(mix(STRIP, TEXT, 0.06)),
            _ => None,
        };
        flat(background, TEXT.get(), 0)
    }
}

/// A closed dropdown, and the small buttons above the page.
pub fn control(open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let mut style = flat(Some(if open { CONTROL_HOVER.get() } else { CONTROL.get() }), TEXT.get(), 2);
        if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            style.border = style.border.width(1).color(Shade::rgb(0x9c, 0x9e, 0xa5).get());
        }
        style
    }
}

/// The bar of a game's section in the settings, which folds it.
pub fn section_bar(_: &Theme, status: button::Status) -> button::Style {
    let over = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: Some(if over { MENU_LINE.get() } else { LINE.get() }.into()),
        text_color: TEXT.get(),
        border: Border { radius: round(2.0).into(), ..Border::default() },
        ..button::Style::default()
    }
}

/// What a section of the settings holds, under its bar.
pub fn section_body(_: &Theme) -> container::Style {
    container::Style { background: Some(CARD.get().into()), ..container::Style::default() }
}

/// What looks like a text field but only tells something.
pub fn read_only(_: &Theme) -> container::Style {
    container::Style {
        background: Some(FIELD_BACK.get().into()),
        border: Border { color: FIELD_LINE.get(), width: 1.0, radius: round(2.0).into() },
        ..container::Style::default()
    }
}

/// The panel of a dropdown menu, and tooltips. Its background is the page,
/// as the official `.modal-template`; the official dropdowns and tooltips
/// are `--blz-grey-500` instead.
pub fn menu(_: &Theme) -> container::Style {
    container::Style {
        background: Some(PAGE.get().into()),
        text_color: Some(TEXT.get()),
        border: Border {
            color: MENU_LINE.get(),
            width: 1.0,
            radius: round(4.0).into(),
        },
        // Official: `--blz-black-opacity-48`.
        shadow: Shadow {
            color: Shade::rgba(0, 0, 0, 0.48).get(),
            offset: Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..container::Style::default()
    }
}

pub fn menu_item(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (background, text) = match status {
            button::Status::Hovered | button::Status::Pressed => (Some(CONTROL_HOVER.get()), TEXT.get()),
            button::Status::Disabled => (None, TEXT_MUTED.get()),
            button::Status::Active if selected => (Some(CONTROL.get()), TEXT.get()),
            button::Status::Active => (None, TEXT_SOFT.get()),
        };
        flat(background, text, 2)
    }
}

/// An entry of openbnet's own menu.
pub fn app_menu_item(_: &Theme, status: button::Status) -> button::Style {
    let (background, text) = match status {
        button::Status::Hovered | button::Status::Pressed => (Some(CONTROL_HOVER.get()), TEXT.get()),
        button::Status::Active => (None, TEXT.get()),
        button::Status::Disabled => (None, TEXT_MUTED.get()),
    };
    flat(background, text, 2)
}

/// Back and forward, left of the tabs. Only the border shows the pointer, as
/// in the official client.
pub fn nav_arrow(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Disabled => STRIP.get(),
        _ => CONTROL_HOVER.get(),
    };
    let mut style = flat(Some(background), TEXT.get(), 3);
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        style.border = style.border.width(1).color(Shade::rgb(0x78, 0x7a, 0x81).get());
    }
    style
}

/// The bar beside the selected entry of a menu. Official:
/// `.DropdownMenu-menu-option.is-active` border, `--blz-blue-400`.
pub fn menu_marker(selected: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| fill(if selected { Shade::rgb(0x47, 0xa6, 0xff).get() } else { Color::TRANSPARENT })
}

/// Where a picture is missing.
pub fn placeholder(_: &Theme) -> container::Style {
    container::Style {
        background: Some(mix(CARD, PAGE, 0.4).into()),
        ..container::Style::default()
    }
}

/// A banner without its picture.
pub fn banner_blank(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| gradient(
        Degrees(90.0),
        &[(0.0, mix(CARD, accent, 0.25)), (1.0, CARD.get())],
    )
}

/// Over a banner: keeps its text readable on any picture.
pub fn banner_shade(_: &Theme) -> container::Style {
    gradient(
        Degrees(90.0),
        &[
            (0.0, Shade::rgba(0, 0, 0, 0.5).get()),
            (0.35, Shade::rgba(0, 0, 0, 0.35).get()),
            (0.7, Color::TRANSPARENT),
        ],
    )
}

/// Second button of a banner.
pub fn banner_button(_: &Theme, status: button::Status) -> button::Style {
    let alpha = match status {
        button::Status::Hovered | button::Status::Pressed => 0.35,
        _ => 0.2,
    };
    flat(Some(Color { a: alpha, ..Color::WHITE }), TEXT.get(), 2)
}

/// Previous and next on a banner.
pub fn banner_arrow(_: &Theme, status: button::Status) -> button::Style {
    let lift = match status {
        button::Status::Hovered | button::Status::Pressed => 0.25,
        _ => 0.0,
    };
    button::Style {
        border: Border {
            color: TEXT_SOFT.get(),
            width: 1.0,
            radius: round(4.0).into(),
        },
        ..flat(Some(mix(TOP_BAR, TEXT, lift)), TEXT.get(), 4)
    }
}

/// A dash under the banner.
pub fn dash(current: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        border: border::rounded(2),
        ..fill(if current { MARKER.get() } else { TEXT_MUTED.get() })
    }
}

/// A news card.
pub fn news_card(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => CONTROL_HOVER.get(),
        _ => CARD.get(),
    };
    flat(Some(background), TEXT.get(), 3)
}

/// A card that does nothing when clicked, as [`news_card`] looks.
pub fn feature_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(CARD.get().into()),
        text_color: Some(TEXT.get()),
        border: Border { radius: 3.0.into(), ..Border::default() },
        ..container::Style::default()
    }
}

/// A card without a panel of its own.
pub fn bare(_: &Theme, _: button::Status) -> button::Style {
    flat(None, TEXT.get(), 0)
}

/// Back to the top, over the page.
pub fn to_top(theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(PAGE.get().into()),
        ..outlined(theme, status)
    }
}

/// Behind "NEW" on the picture of a video.
pub fn new_badge(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(2),
        ..fill(Shade::rgb(0x1f, 0x52, 0x0a))
    }
}

/// Length of a video, on its picture.
pub fn duration(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Shade::rgba(0, 0, 0, 0.75).get().into()),
        text_color: Some(TEXT.get()),
        border: border::rounded(10),
        ..container::Style::default()
    }
}

/// Big blue Play button.
pub fn primary(theme: &Theme, status: button::Status) -> button::Style {
    primary_part(Radius::new(2.0))(theme, status)
}

/// The Play button while its game runs, when it ends the game: red, as
/// Steam's turns another colour.
pub const STOP: Shade = Shade::rgb(0xc8, 0x2a, 0x2a);
const STOP_HOVER: Shade = Shade::rgb(0xde, 0x3b, 0x3b);
const STOP_PRESSED: Shade = Shade::rgb(0x8a, 0x1c, 0x1c);

/// The Play button of a game card while its game runs.
pub fn stop(theme: &Theme, status: button::Status) -> button::Style {
    stop_part(Radius::new(2.0))(theme, status)
}

/// A piece of the Play button while it ends the game.
pub fn stop_part(radius: Radius) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = match status {
            button::Status::Active | button::Status::Disabled => STOP.get(),
            button::Status::Hovered => STOP_HOVER.get(),
            button::Status::Pressed => STOP_PRESSED.get(),
        };
        flat(Some(background), Color::WHITE, radius)
    }
}

/// A piece of the big button: blue, or red while it stops the game.
pub fn big_button(
    radius: Radius,
    stops: bool,
) -> Box<dyn Fn(&Theme, button::Status) -> button::Style> {
    if stops { Box::new(stop_part(radius)) } else { Box::new(primary_part(radius)) }
}

/// A piece of the Play button, with its own corners.
pub fn primary_part(radius: Radius) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (background, text) = match status {
            button::Status::Active => (ACCENT.get(), ON_ACCENT.get()),
            button::Status::Hovered => (ACCENT_HOVER.get(), ON_ACCENT.get()),
            button::Status::Pressed => (ACCENT_PRESSED.get(), TEXT.get()),
            button::Status::Disabled => (ACCENT_PRESSED.get(), ACCENT_DISABLED_TEXT.get()),
        };
        flat(Some(background), text, radius)
    }
}

/// Grey button next to Play. Official: `.secondary`, white at 12% over the
/// page; under the pointer an edge of white at 18%; pressed white at 6%
/// with an edge of 12% and writing of 60%; disabled white at 6% with
/// writing of 48%.
pub fn secondary(_: &Theme, status: button::Status) -> button::Style {
    let (background, text, border) = match status {
        button::Status::Active => (CONTROL_HOVER.get(), TEXT.get(), CONTROL_HOVER.get()),
        button::Status::Hovered => (CONTROL_HOVER.get(), TEXT.get(), Shade::rgb(0x56, 0x58, 0x5d).get()),
        button::Status::Pressed => (CONTROL.get(), TAB_TEXT.get(), Shade::rgb(0x3e, 0x40, 0x45).get()),
        button::Status::Disabled => (CONTROL.get(), TEXT_MUTED.get(), CONTROL.get()),
    };
    button::Style {
        background: Some(background.into()),
        text_color: text,
        border: Border {
            color: border,
            width: 1.0,
            radius: round(4.0).into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// The options next to the Play button: as bright as that button is.
pub fn options_part(
    radius: Radius,
    enabled: bool,
    stops: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if stops {
            return stop_part(radius)(theme, status);
        }
        if enabled || status != button::Status::Active {
            return primary_part(radius)(theme, status);
        }
        flat(Some(mix(PANEL_RAISED, ACCENT, 0.4)), TEXT.get(), radius)
    }
}

/// Between the parts of the Play button.
pub fn part_line(stops: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| fill(mix(if stops { STOP } else { ACCENT }, Color::WHITE, 0.4))
}

/// Text-only button (Retry, Dismiss). Official: `.u-link-blue-basic`,
/// `--blz-blue-500`, and `--blz-blue-400` under the pointer.
pub fn link(_: &Theme, status: button::Status) -> button::Style {
    let text = match status {
        button::Status::Hovered | button::Status::Pressed => Shade::rgb(0x47, 0xa6, 0xff).get(),
        button::Status::Active => ACCENT_HOVER.get(),
        button::Status::Disabled => TEXT_MUTED.get(),
    };
    button::Style {
        background: None,
        text_color: text,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

/// A link within a line of text, such as "Locate the game."
pub fn strong_link(theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => flat(None, TEXT.get(), 0),
        _ => link(theme, status),
    }
}

/// Top-bar tab; the active one is white, the others blue-grey.
pub fn tab(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let text = match (active, status) {
            (true, _) => TEXT.get(),
            (false, button::Status::Hovered | button::Status::Pressed) => TEXT.get(),
            (false, _) => TAB_TEXT.get(),
        };
        button::Style {
            background: None,
            text_color: text,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// The underline under the active tab.
pub fn tab_marker(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| fill(if active { MARKER.get() } else { Color::TRANSPARENT })
}

/// Behind the figure that stands for a portrait. Official: `.user-avatar`,
/// `--blz-grey-300`.
pub fn avatar(_: &Theme) -> container::Style {
    container::Style {
        border: border::rounded(17),
        ..fill(Shade::rgb(0x29, 0x2b, 0x33))
    }
}

/// Grey, and without anything behind it.
pub fn scroll_bar(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let held = matches!(
        status,
        scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. }
            | scrollable::Status::Dragged { is_vertical_scrollbar_dragged: true, .. }
    );
    let color = if held { (0x6a, 0x6d, 0x78) } else { (0x4d, 0x4f, 0x58) };
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Shade::rgb(color.0, color.1, color.2).get().into(),
            border: border::rounded(3),
        },
    };
    scrollable::Style {
        vertical_rail: rail,
        horizontal_rail: rail,
        ..scrollable::default(theme, status)
    }
}

/// The colours of what a friend, or the account, shows: as in the official
/// client. Official: `--blz-availability-online-color` and the others.
pub const ONLINE: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
/// "Sale" on the tab of a sale. Official: `.main-nav-sale-btn`,
/// `--blz-green-500`.
pub const SALE: Shade = Shade::rgb(0x6c, 0xdb, 0x00);
pub const AWAY: Shade = Shade::rgb(0xff, 0xb4, 0x00);
pub const BUSY: Shade = Shade::rgb(0xdd, 0x00, 0x00);
pub const OFFLINE: Shade = Shade::rgb(0x5a, 0x5d, 0x70);
/// A friend's name while they are online, and the account's own name.
/// Official: `.friend .name`, `.battletag .nickname`, `--blz-blue-200`.
pub const FRIEND_ONLINE: Shade = Shade::rgb(0xad, 0xd8, 0xff);

/// What is lit while the pointer is over it, and plain otherwise: the
/// account's name, a list's heading and a friend.
pub fn social_item(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered | button::Status::Pressed => Some(CONTROL.get()),
        _ => None,
    };
    flat(background, TEXT.get(), 3)
}

/// The square buttons beside the friend filter, and those of the card.
pub fn social_button(_: &Theme, status: button::Status) -> button::Style {
    let (background, text) = match status {
        button::Status::Hovered | button::Status::Pressed => (CONTROL_HOVER.get(), TEXT.get()),
        button::Status::Active => (CONTROL.get(), TEXT.get()),
        button::Status::Disabled => (CONTROL.get(), TEXT_MUTED.get()),
    };
    flat(Some(background), text, 3)
}

/// The friend filter: dark, with no border until it is used.
pub fn friend_filter(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = field(theme, status);
    style.background = CONTROL.get().into();
    if matches!(status, text_input::Status::Active) {
        style.border = style.border.color(CONTROL.get());
    }
    style
}


/// The tab of a sale: a thin grey box, a little lighter under the pointer.
pub fn sale_tab(_: &Theme, status: button::Status) -> button::Style {
    let edge = match status {
        button::Status::Hovered | button::Status::Pressed => Shade::rgb(0x86, 0x89, 0x92).get(),
        _ => Shade::rgb(0x5d, 0x60, 0x69).get(),
    };
    button::Style {
        background: None,
        text_color: SALE.get(),
        border: Border { color: edge, width: 1.0, radius: round(3.0).into() },
        ..button::Style::default()
    }
}

/// The tour's cards: `.shepherd-content{color:#111218;background-color:#ebecef}`
/// (the last card has the same, by `.bnet-button .NotificationCard
/// .NotificationCard-content`), corners of 4. Its shadow is drawn by the tour.
pub const TOUR_CARD: Shade = Shade::rgb(0xeb, 0xec, 0xef);
pub const TOUR_TEXT: Shade = Shade::rgb(0x11, 0x12, 0x18);
/// `.tour-tooltip-progress{color:#0000007a}`.
pub const TOUR_PROGRESS: Shade = Shade::rgba(0x00, 0x00, 0x00, 0x7a as f32 / 255.0);

pub fn tour_card(_: &Theme) -> container::Style {
    container::Style {
        background: Some(TOUR_CARD.get().into()),
        text_color: Some(TOUR_TEXT.get()),
        border: Border { radius: round(4.0).into(), ..Border::default() },
        ..container::Style::default()
    }
}

/// `.shepherd-button.btn-primary` with `.btn-sm`: white on #0074e0, an edge
/// of #47a6ff under the pointer, and pressed #003f7a with an edge of #005aad
/// and writing at 60%; corners of 3.
pub fn tour_primary(_: &Theme, status: button::Status) -> button::Style {
    let (background, text, edge) = match status {
        button::Status::Hovered => (ACCENT.get(), ON_ACCENT.get(), Shade::rgb(0x47, 0xa6, 0xff).get()),
        button::Status::Pressed => (
            Shade::rgb(0x00, 0x3f, 0x7a).get(),
            Shade::rgba(0xff, 0xff, 0xff, 0.6).get(),
            Shade::rgb(0x00, 0x5a, 0xad).get(),
        ),
        _ => (ACCENT.get(), ON_ACCENT.get(), Color::TRANSPARENT),
    };
    tour_button(background, text, edge)
}

/// `.shepherd-button.btn-secondary`: black at 24% with writing of black at
/// 72%; an edge of black at 12% under the pointer; pressed black at 48%
/// with writing at 60%.
pub fn tour_secondary(_: &Theme, status: button::Status) -> button::Style {
    let black = |alpha: u8| Shade::rgba(0, 0, 0, alpha as f32 / 255.0).get();
    let (background, text, edge) = match status {
        button::Status::Hovered => (black(0x3d), black(0xb8), black(0x1f)),
        button::Status::Pressed => (black(0x7a), black(0x99), Color::TRANSPARENT),
        _ => (black(0x3d), black(0xb8), Color::TRANSPARENT),
    };
    tour_button(background, text, edge)
}

fn tour_button(background: Color, text: Color, edge: Color) -> button::Style {
    button::Style {
        background: Some(background.into()),
        text_color: text,
        border: Border { color: edge, width: 1.0, radius: round(3.0).into() },
        shadow: Shadow::default(),
        snap: true,
    }
}
