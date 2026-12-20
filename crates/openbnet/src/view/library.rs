// SPDX-License-Identifier: GPL-3.0-or-later
//! The GAMES tab: the collections on the left, and the covers of the games
//! in the chosen one.

use iced::border::Radius;
use iced::widget::image::Handle;
use iced::widget::{
    Space, button, center, column, container, image, responsive, row, scrollable, space, stack,
    text, text_input,
};
use iced::{Alignment, ContentFit, Element, Fill, Padding};

use super::icons::{Icon, icon};
use super::{bold, menu, retry, rounded_picture, semibold};
use crate::app::{App, Menu, Message};
use crate::model::MenuEntry;
use crate::popup::{Width, popup};
use crate::shelf::{Collection, Entry};
use crate::look::{Each, Shade, is_own};
use crate::theme;

/// The sizes are those of the official client.
const COLUMN: f32 = 134.0;
const COVER: (f32, f32) = (143.0, 190.0);
/// Between covers in a row.
const GAP: f32 = 21.0;

/// The light behind the page: blue on the left, and a little red beside it.
/// It is smooth, so it can be small, and is stretched to its size.
static GLOW: Each<Handle> = Each::new();

/// In the colours of the look that shows.
fn glow() -> Handle {
    const WIDTH: u32 = 240;
    const HEIGHT: u32 = 160;
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    let page = theme::PAGE.get().into_rgba8();
    // Centre and radii in parts of the whole, colour, and strength.
    let lights = [
        ((0.60, 0.05), (0.42, 0.60), Shade::rgb(0x2c, 0x1f, 0x38), 0.9_f32),
        ((0.31, 0.36), (0.48, 0.64), Shade::rgb(0x0a, 0x2f, 0x58), 1.0),
        ((0.00, 0.55), (0.30, 0.42), Shade::rgb(0x12, 0x2e, 0x40), 0.9),
    ]
    .map(|(at, size, light, strength)| (at, size, light.get().into_rgba8(), strength));
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = (x as f32 / WIDTH as f32, y as f32 / HEIGHT as f32);
            let mut color = [page[0], page[1], page[2]].map(f32::from);
            for ((cx, cy), (rx, ry), light, strength) in lights {
                let away = ((at.0 - cx) / rx).hypot((at.1 - cy) / ry).min(1.0);
                // Level in the middle and at the edge.
                let part = strength * (1.0 - away * away * (3.0 - 2.0 * away));
                for (color, light) in color.iter_mut().zip(light) {
                    *color += (light as f32 - *color) * part;
                }
            }
            // Colours this close show steps, which a little noise hides.
            let noise = (x * 7 + y * 13) % 5;
            pixels.extend(color.map(|value| (value + noise as f32 / 5.0) as u8));
            pixels.push(0xff);
        }
    }
    Handle::from_rgba(WIDTH, HEIGHT, pixels)
}
const GLOW_SIZE: (f32, f32) = (1000.0, 520.0);

pub fn page(app: &App) -> Element<'_, Message> {
    if is_own() {
        return under_chips(app);
    }
    // Beside a name are its count and the mark of the chosen one.
    let names = Collection::OWN.iter().chain(&Collection::GENERAL).map(|collection| collection.name());
    let wide = crate::fit::width(COLUMN - 34.0, names, 11.0, bold()) + 34.0;
    let collections = container(collections(app))
        .width(wide + 18.0)
        .padding(Padding::ZERO.top(17).left(18).bottom(12));
    let glow = image(GLOW.get(glow).clone())
        .width(GLOW_SIZE.0)
        .height(GLOW_SIZE.1)
        .content_fit(ContentFit::Fill);
    let glow = container(glow).width(Fill).height(Fill).clip(true);
    stack![glow, row![collections, games(app)].width(Fill).height(Fill)].into()
}

/// openbnet's own layout: the collections as pills in a row over the covers.
fn under_chips(app: &App) -> Element<'_, Message> {
    let chip = |collection: Collection| {
        let chosen = app.search.trim().is_empty() && app.collection == collection;
        let count = text(app.collection(collection).len().to_string()).size(10).font(bold());
        let label = row![
            text(collection.name()).size(12).font(semibold()).wrapping(text::Wrapping::None),
            container(count).padding([1, 6]).style(theme::chip_count(chosen)),
        ]
        .spacing(8)
        .height(Fill)
        .align_y(Alignment::Center);
        button(label)
            .height(28)
            .padding(Padding::ZERO.left(13).right(8))
            .style(theme::chip(chosen))
            .on_press(Message::ShowCollection(collection))
            .into()
    };
    let all = Collection::OWN.iter().chain(&Collection::GENERAL);
    let chips = row(all.map(|collection| chip(*collection))).spacing(8).wrap().vertical_spacing(8);
    // The search box gives way in a narrow window.
    let search = container(search(app)).width(Fill).max_width(260);
    let top = row![search, space::horizontal(), filters(app), sort(app)]
        .spacing(16)
        .align_y(Alignment::Center);
    let searching = !app.search.trim().is_empty();
    let body: Element<'_, Message> = if app.covers().is_empty() {
        center(nothing(app, searching)).into()
    } else {
        responsive(move |size| covers(app, size.width)).into()
    };
    let credit = container(super::source_credit()).padding(Padding::ZERO.right(18).bottom(10));
    column![
        container(column![top, chips].spacing(14)).padding(Padding::ZERO.right(24)),
        container(body).height(Fill),
        credit,
    ]
    .spacing(18)
    .padding(Padding::ZERO.top(14).left(24))
    .width(Fill)
    .height(Fill)
    .into()
}

fn search(app: &App) -> Element<'_, Message> {
    container(
        row![
            text_input(t!("Search games"), &app.search)
                .size(11)
                .padding([5, 0])
                .style(theme::search)
                .on_input(Message::Search),
            if app.search.is_empty() {
                icon(Icon::Search, 12, theme::TEXT)
            } else {
                button(icon(Icon::Close, 9, theme::TEXT_SOFT))
                    .padding(3)
                    .style(theme::window_button)
                    .on_press(Message::Search(String::new()))
                    .into()
            },
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .height(25)
    .padding([0, 6])
    .style(theme::search_box)
    .into()
}

fn collections(app: &App) -> Element<'_, Message> {
    let entries = |collections: &[Collection]| {
        column(collections.iter().map(|collection| collection_entry(app, *collection))).spacing(2)
    };
    let line = || container(Space::new().width(Fill).height(1)).style(theme::faint_line);
    scrollable(
        column![
            search(app),
            space().height(8),
            line(),
            space().height(8),
            entries(&Collection::OWN),
            space().height(4),
            line(),
            space().height(4),
            entries(&Collection::GENERAL),
        ],
    )
    .style(theme::scroll_bar)
    .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::hidden()))
    .into()
}

fn collection_entry(app: &App, collection: Collection) -> Element<'_, Message> {
    let selected = app.search.trim().is_empty() && app.collection == collection;
    let count = app.collection(collection).len();
    let font = if selected { bold() } else { semibold() };
    button(
        row![
            container(Space::new().width(2).height(Fill)).style(theme::menu_marker(selected)),
            text(collection.name()).size(11).font(font).width(Fill),
            container(text(count.to_string()).size(9.5).font(bold()))
                .center_x(18)
                .padding([1, 0])
                .style(theme::count),
        ]
        .spacing(8)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(20)
    .padding(Padding::ZERO.right(5))
    .style(theme::collection(selected))
    .on_press(Message::ShowCollection(collection))
    .into()
}

fn games(app: &App) -> Element<'_, Message> {
    let searching = !app.search.trim().is_empty();
    let heading = if searching { t!("Search Results") } else { app.collection.name() };
    let top = row![
        text(heading).size(17).font(bold()),
        space::horizontal(),
        filters(app),
        sort(app),
    ]
    .spacing(16)
    .align_y(Alignment::Center);

    let entries = app.covers();
    let body: Element<'_, Message> = if entries.is_empty() {
        center(nothing(app, searching)).into()
    } else {
        responsive(move |size| covers(app, size.width)).into()
    };
    let body = container(body).height(Fill);
    let credit = container(super::source_credit()).padding(Padding::ZERO.right(18).bottom(10));
    column![container(top).padding(Padding::ZERO.right(18)), body, credit]
        .spacing(12)
        .padding(Padding::ZERO.top(14).left(21))
        .width(Fill)
        .height(Fill)
        .into()
}

/// What to leave out of the list: games owned, from All Games on and in
/// search results, and those not in Xbox Game Pass, everywhere.
fn filters(app: &App) -> Element<'_, Message> {
    let tick = |label, on, change: fn(bool) -> Message| {
        iced::widget::checkbox(on)
            .label(label)
            .text_size(11)
            .size(13)
            .spacing(6)
            .on_toggle(change)
    };
    let mut filters = row![].spacing(14).align_y(Alignment::Center);
    if app.offers_not_owned() {
        let on = app.settings.only_not_owned;
        filters = filters.push(tick(t!("Not Owned"), on, Message::OnlyNotOwned));
    }
    let on = app.settings.only_game_pass;
    filters.push(tick(t!("Xbox Game Pass"), on, Message::OnlyGamePass)).into()
}

fn sort(app: &App) -> Element<'_, Message> {
    let current = app.sort();
    let open = app.menu == Some(Menu::Sort);
    let control = button(
        row![
            text(current.name()).size(11).font(semibold()),
            icon(Icon::ChevronDown, 11, theme::TEXT),
        ]
        .spacing(9)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .height(22)
    .padding([0, 6])
    .style(theme::control(open))
    .on_press(Message::ToggleMenu(Menu::Sort));
    let menu = open.then(|| {
        menu(
            app.sorts()
                .iter()
                .map(|sort| MenuEntry::Item {
                    label: sort.name().to_owned(),
                    selected: *sort == current,
                    value: Message::SelectSort(*sort),
                })
                .collect(),
        )
    });
    let control = popup(control, menu, Width::EndAligned(120.0), Message::CloseMenu);
    let label = text(t!("Sort by:")).size(11).wrapping(iced::widget::text::Wrapping::None);
    row![label, control].spacing(6).align_y(Alignment::Center).into()
}

/// Why there are no games.
fn nothing(app: &App, searching: bool) -> Element<'_, Message> {
    let words = |words: &str| {
        text(words.to_owned())
            .size(13)
            .color(theme::TEXT_SOFT)
            .align_x(Alignment::Center)
            .into()
    };
    if searching {
        return words(&t!("No game is called “{word}”.", word = app.search.trim()));
    }
    match app.collection {
        Collection::Mine if app.library().is_none() => {
            let refreshing = app.account.as_ref().is_some_and(|account| account.refreshing);
            if refreshing {
                words(t!("Loading your library…"))
            } else {
                row![words(t!("Your library could not be loaded.")), retry(Message::RetryLibrary)]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .into()
            }
        }
        Collection::Mine => words(t!("There are no games on your account, and none located here.")),
        Collection::Installed => words(
            t!("OpenBattlenet knows of no installed game.\n\
             Open the page of one and choose “Locate the game.”"),
        ),
        Collection::Favorites => {
            words(t!("You have no favorites. The star on a game makes it one."))
        }
        _ if app.catalog.failed() => row![
            words(t!("Could not load the games")),
            retry(Message::RetryNews),
        ]
            .spacing(10)
            .align_y(Alignment::Center)
            .into(),
        _ if app.presentations.is_none() => words(t!("Loading the games…")),
        _ => words(t!("There are no such games.")),
    }
}

fn covers(app: &App, width: f32) -> Element<'_, Message> {
    // Leaves room for the scrollbar.
    let width = (width - 18.0).max(COVER.0);
    let columns = (((width + GAP) / (COVER.0 + GAP)) as usize).max(1);
    let entries = app.covers();
    let rows = entries.chunks(columns).map(|entries| {
        row(entries.iter().map(|entry| cover(app, entry))).spacing(GAP).into()
    });
    scrollable(column(rows).spacing(24).padding(Padding::ZERO.bottom(24)).width(Fill))
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(6).scroller_width(6).margin(2),
        ))
        .id("library")
        .width(Fill)
        .height(Fill)
        .into()
}

/// A penguin, crossed out: drawn for openbnet.
const NO_LINUX: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16">"#,
    // The penguin: body, belly, eyes, beak and feet.
    r##"<ellipse cx="8" cy="8.6" rx="4.1" ry="5.4" fill="#1b1c22" stroke="#a8aab3" stroke-width="0.7"/>"##,
    r##"<ellipse cx="8" cy="10" rx="2.6" ry="3.6" fill="#f2f2f2"/>"##,
    r##"<circle cx="6.9" cy="5.5" r="0.85" fill="#f2f2f2"/>"##,
    r##"<circle cx="9.1" cy="5.5" r="0.85" fill="#f2f2f2"/>"##,
    r##"<circle cx="7.05" cy="5.65" r="0.4" fill="#1b1c22"/>"##,
    r##"<circle cx="8.95" cy="5.65" r="0.4" fill="#1b1c22"/>"##,
    r##"<path d="M6.9 6.9h2.2L8 8.1z" fill="#f5a623"/>"##,
    r##"<ellipse cx="6.2" cy="14" rx="1.5" ry="0.7" fill="#f5a623"/>"##,
    r##"<ellipse cx="9.8" cy="14" rx="1.5" ry="0.7" fill="#f5a623"/>"##,
    // Not allowed: a red ring with a bar across.
    r##"<circle cx="8" cy="8" r="6.9" fill="none" stroke="#e0201b" stroke-width="1.8"/>"##,
    r##"<path d="M3.1 3.1l9.8 9.8" stroke="#e0201b" stroke-width="1.8"/>"##,
    "</svg>",
);

/// The mark of such a game, which says so when the pointer is on it.
fn no_linux<'a>() -> Element<'a, Message> {
    let picture = iced::widget::svg(iced::widget::svg::Handle::from_memory(NO_LINUX.as_bytes()))
        .width(15)
        .height(15);
    let mark = container(picture).center(19).style(theme::cover_mark);
    let words = t!("Contains Ricochet anti-cheat, which is not compatible with Linux");
    super::tip(mark, Some(words.to_owned()), iced::widget::tooltip::Position::Bottom)
}

fn cover<'a>(app: &'a App, entry: &Entry) -> Element<'a, Message> {
    let title = entry.title;
    // Greyed out where it cannot be played.
    let opacity = if entry.has_ricochet() { 0.35 } else { 1.0 };
    let art = app.cover(entry).and_then(|key| app.gallery.get(&key));
    let art: Element<'a, Message> = match art {
        // Not every picture is exactly as tall and wide. It is not the first
        // layer because only the others are clipped by every renderer.
        Some(art) => stack![
            container(space()).width(Fill).height(Fill),
            rounded_picture(art, ContentFit::Cover, opacity, Radius::new(4.0)),
        ]
        .width(Fill)
        .height(Fill)
        .clip(true)
        .into(),
        None => container(center(
            text(entry.name().to_owned())
                .size(16)
                .font(bold())
                .align_x(Alignment::Center),
        ))
        .padding(10)
        .style(theme::cover_blank(if opacity < 1.0 {
            theme::PAUSED.get()
        } else {
            theme::accent(title)
        }))
        .into(),
    };
    let art = button(art)
        .width(COVER.0)
        .height(COVER.1)
        .padding(1)
        .style(theme::cover)
        .on_press(Message::SelectTitle(title.id));
    let favorite = app.is_favorite(title);
    let (symbol, color) = if favorite {
        (Icon::StarFull, theme::FAVORITE)
    } else {
        (Icon::Star, theme::TEXT)
    };
    let star = button(center(icon(symbol, 11, color.get())))
        .width(19)
        .height(19)
        .padding(0)
        .style(theme::cover_star(entry.is_new()))
        .on_press(Message::ToggleFavorite(title.id));

    let no_linux = entry.has_ricochet().then(no_linux);

    let tag = entry.is_new().then(|| {
        container(text(t!("NEW")).size(10).font(bold()))
            .center_y(19)
            .padding([0, 5])
            .style(theme::new_tag)
    });

    let detail: Element<'a, Message> = if app.is_installed(title) {
        row![
            icon(Icon::Installed, 11, theme::OFFER),
            text(t!("Installed")).size(10).color(theme::TEXT_SOFT),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
        .into()
    } else {
        text(entry.genre().unwrap_or_default().to_owned())
            .size(10)
            .color(theme::TEXT_SOFT)
            .wrapping(text::Wrapping::None)
            .into()
    };
    column![
        stack![art, container(row![star, tag, space::horizontal(), no_linux]).padding(4)],
        column![
            text(entry.name().to_owned()).size(11).font(bold()),
            detail,
        ]
        .spacing(2)
        .padding(Padding::ZERO.top(5)),
    ]
    .width(COVER.0)
    .clip(true)
    .into()
}
