// SPDX-License-Identifier: GPL-3.0-or-later
//! The home page: the big banner with a tile for each of its slides, and
//! rows of cards.

use iced::border::Radius;
use iced::widget::{
    button, center, column, container, mouse_area, responsive, row, scrollable, space,
    stack, text,
};
use iced::{Alignment, ContentFit, Element, Fill, Padding, Shrink};
use openbnet_content::{Home, HomeCard, Target};

use super::game::{blank, shown, to_keep};
use super::icons::{Icon, icon};
use super::{bold, picture, retry, rounded_picture, semibold};
use crate::app::{self, App, Message, Page, WebPage};
use crate::home::{self, Shown};
use crate::look;
use crate::media::Slot;
use crate::news::{self, Turn};
use crate::slides::{Line, slides};
use crate::{strip, theme};

const MARGIN: f32 = 38.0;
/// Banners narrower than this set their text tighter.
const NARROW: f32 = 900.0;

pub fn page(app: &App) -> Element<'_, Message> {
    let message = |words: &'static str| text(words).size(13).color(theme::TEXT_MUTED);
    let body: Element<'_, Message> = match app.home.shown() {
        Shown::Loading => center(message(t!("Loading…"))).into(),
        Shown::Failed => center(
            row![message(t!("Could not load the home page")), retry(Message::RetryHome)]
                .spacing(10)
                .align_y(Alignment::Center),
        )
        .into(),
        Shown::Home { home, stale } => {
            responsive(move |size| content(app, home, stale, size.width)).into()
        }
    };
    stack![
        blank(theme::rounded(Radius::default().bottom_left(app.page_corner()), theme::home)),
        body,
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

fn content<'a>(app: &'a App, home: &'a Home, stale: bool, width: f32) -> Element<'a, Message> {
    let margin = look::pick(24.0, MARGIN);
    let width = (width - 2.0 * margin).max(1.0);
    let mut page = column![]
        .spacing(26)
        .width(Fill)
        .padding(Padding::new(margin).top(look::pick(8, 22)).bottom(30));
    if stale {
        page = page.push(
            row![
                text(t!("This page could not be updated")).size(12).color(theme::TEXT_MUTED),
                retry(Message::RetryHome),
            ]
            .spacing(10),
        );
    }
    if !home.heroes.is_empty() {
        page = page.push(heroes(app, home, width));
    }
    if app.sale_section(app::unix_now()).is_some() && !home.on_sale.is_empty() {
        page = page.push(on_sale(app, &home.on_sale, width));
    }
    if !home.recommended.is_empty() {
        page = page.push(cards(app, 0, t!("Recommended"), &home.recommended, width));
    }
    for (index, (heading, section)) in home.sections.iter().enumerate() {
        if !section.is_empty() {
            page = page.push(cards(app, index + 1, heading, section, width));
        }
    }
    page = page.push(super::source_credit());
    scrollable(page)
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(6).scroller_width(6).margin(2),
        ))
        .id("home")
        .width(Fill)
        .height(Fill)
        .into()
}

const TILE_GAP: f32 = 13.0;
const TILE_TEXT: f32 = 70.0;
/// How far the tiles reach into the banner.
const OVERLAP: f32 = 20.0;

fn heroes<'a>(app: &'a App, home: &'a Home, width: f32) -> Element<'a, Message> {
    let count = home.heroes.len();
    let current = app.heroes.carousel.current(count);
    let own = look::is_own();
    // openbnet's own layout has the slides in a list beside the banner
    // rather than in a row under it.
    let list = if own && count > 1 { (width * 0.3).clamp(190.0, 300.0) } else { 0.0 };
    let width = if own && count > 1 { width - list - TILE_GAP } else { width };
    let height = (width / if own { 1.9 } else { 3.0 }).clamp(300.0, 560.0);
    let slide = |index: usize| hero(app, &home.heroes[index], width, height);
    let images = home.heroes.iter().flat_map(|hero| {
        [(&hero.card.image, Slot::Hero), (&hero.card.logo, Slot::HeroLogo)]
    });
    let mut slides = slides(slide(current), to_keep(app, images));
    if let Some(leaving) = app.heroes.leaving.filter(|leaving| leaving.index < count) {
        slides = slides.pushing(
            slide(leaving.index),
            leaving,
            Message::HeroArrived,
        );
    }
    if count < 2 {
        return slides.into();
    }
    // Stays where it is while the slides move.
    let symbol = if app.heroes.carousel.paused { Icon::Play } else { Icon::Pause };
    let pause = button(center(icon(symbol, 11, theme::TEXT)))
        .width(24)
        .height(24)
        .padding(0)
        .style(theme::star)
        .on_press(Message::TurnHero(Turn::TogglePause));
    if own {
        let pause = container(pause).width(Fill).align_x(Alignment::End).padding(12);
        let marked = app.heroes.marked(count);
        let lines = column(home.heroes.iter().enumerate().map(|(index, card)| {
            list_entry(app, card, index, index == marked, list)
        }));
        return row![
            stack![slides, pause].width(width).height(height),
            lines.spacing(8).width(list).height(height),
        ]
        .spacing(TILE_GAP)
        .into();
    }
    // Above the tiles, which reach that far in a narrow window.
    let pause = container(pause)
        .height(height)
        .padding(Padding::new(10.0).bottom(OVERLAP + 8.0))
        .align_y(Alignment::End);
    let banner = stack![slides, pause];
    let marked = app.heroes.marked(count);
    let gaps = TILE_GAP * (count - 1) as f32;
    let tile_width = ((width - 2.0 * TILE_GAP - gaps) / count as f32).min(173.0);
    let tiles = row(home
        .heroes
        .iter()
        .enumerate()
        .map(|(index, card)| tile(app, card, index, index == marked, tile_width)))
    .spacing(TILE_GAP);
    let tiles_height = tile_width * 9.0 / 16.0 + TILE_TEXT;
    stack![
        container(banner).width(Fill).height(Fill),
        container(tiles)
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::End),
    ]
    .width(Fill)
    .height(height + tiles_height - OVERLAP)
    .into()
}

fn hero<'a>(
    app: &'a App,
    hero: &'a HomeCard,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    // Its words are in the middle of its left half, or in openbnet's own
    // layout in its bottom left corner.
    let own = look::is_own();
    let (align, radius) = if own { (Alignment::Start, 12.0) } else { (Alignment::Center, 4.0) };
    let narrow = width < NARROW;
    let card = &hero.card;
    let image = shown(app, &card.image, Slot::Hero)
        .map(|image| rounded_picture(image, ContentFit::Cover, 1.0, Radius::new(radius)));

    let mut words = column![].spacing(if narrow { 9 } else { 13 }).align_x(align);
    if let Some(logo) = shown(app, &card.logo, Slot::HeroLogo) {
        let size = if narrow { (150, 70) } else { (220, 110) };
        words = words.push(
            container(picture(logo, ContentFit::Contain, 1.0))
                .width(size.0)
                .height(size.1),
        );
    }
    words = words.push(
        text(&card.title)
            .size(if narrow { 16 } else { 19 })
            .font(bold())
            .align_x(align),
    );
    if !card.summary.is_empty() {
        words = words.push(
            text(strip::ellipsis(&card.summary, 150))
                .size(if narrow { 12 } else { 13 })
                .color(theme::TEXT_SOFT)
                .align_x(align),
        );
    }
    let action = card.action.as_ref().filter(|action| app.shelf.is_usable(&action.target));
    if let Some(action) = action {
        words = words.push(
            button(text(&action.label).size(13).font(bold()).wrapping(text::Wrapping::None))
                .padding([9, 22])
                .style(theme::primary)
                .on_press(Message::Follow(action.target.clone())),
        );
    }
    let words = container(words)
        .width(width * if own { 0.8 } else { 0.46 })
        .height(Fill)
        .padding(Padding::ZERO.horizontal(26).bottom(if own { 24.0 } else { OVERLAP }))
        .align_x(align)
        .align_y(if own { Alignment::End } else { Alignment::Center });

    let shade = if own { theme::shade_bottom } else { theme::banner_shade };
    stack![
        blank(theme::rounded(Radius::new(radius), theme::placeholder)),
        image,
        blank(theme::rounded(Radius::new(radius), shade)),
        words,
    ]
    .width(Fill)
    .height(height)
    .clip(true)
    .into()
}

/// The name of a game in small capitals, after its icon.
pub fn game_line<'a>(app: &'a App, card: &'a HomeCard, width: f32) -> Option<Element<'a, Message>> {
    let game = card.game.as_ref()?;
    let symbol = shown(app, &card.icon, Slot::Icon).map(|symbol| {
        container(picture(symbol, ContentFit::Contain, 1.0)).width(14).height(14)
    });
    let letters = ((width - 20.0) / 7.4) as usize;
    let line = row![
        symbol,
        text(strip::ellipsis(&game.to_uppercase(), letters))
            .size(10)
            .font(semibold())
            .color(theme::TEXT_SOFT)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(6)
    .height(15)
    .align_y(Alignment::Center);
    Some(line.into())
}

/// The same as a line of a list, with a small picture before its words.
fn list_entry<'a>(
    app: &'a App,
    hero: &'a HomeCard,
    index: usize,
    current: bool,
    width: f32,
) -> Element<'a, Message> {
    const PICTURE: (f32, f32) = (64.0, 40.0);
    let image = shown(app, &hero.card.image, Slot::Tile)
        .map(|image| rounded_picture(image, ContentFit::Cover, 1.0, Radius::new(6.0)));
    let image = stack![blank(theme::rounded(Radius::new(6.0), theme::placeholder)), image]
        .width(PICTURE.0)
        .height(PICTURE.1)
        .clip(true);
    let label = hero.card.category.as_ref().unwrap_or(&hero.card.title);
    let room = width - PICTURE.0 - 34.0;
    let words = column![
        game_line(app, hero, room),
        text(strip::ellipsis(label, (room / 6.6) as usize)).size(12).font(bold()),
    ]
    .spacing(3);
    let content = row![image, container(words).width(Fill).clip(true)]
        .spacing(10)
        .height(Fill)
        .align_y(Alignment::Center);
    let line = current.then(|| {
        let line = Line {
            clock: app.heroes.clock,
            whole: home::STAY,
            color: theme::MARKER.get(),
            height: 3.0,
            over: Message::HeroOver(index),
        };
        container(line).height(Fill).padding([0, 12]).align_y(Alignment::End)
    });
    let entry = button(stack![container(content).padding([0, 12]), line])
        .width(Fill)
        .height(Fill)
        .padding(0)
        .style(theme::side_item(current))
        .on_press(Message::TurnHero(Turn::To(index)));
    mouse_area(container(entry).height(Fill))
        .on_enter(Message::HoverHero(index, true))
        .on_exit(Message::HoverHero(index, false))
        .into()
}

/// Selects a slide, and shows how much of its time is over.
fn tile<'a>(
    app: &'a App,
    hero: &'a HomeCard,
    index: usize,
    current: bool,
    width: f32,
) -> Element<'a, Message> {
    let image = shown(app, &hero.card.image, Slot::Tile)
        .map(|image| picture(image, ContentFit::Cover, 1.0));
    let line = current.then(|| {
        let line = Line {
            clock: app.heroes.clock,
            whole: home::STAY,
            color: theme::MARKER.get(),
            height: 3.0,
            over: Message::HeroOver(index),
        };
        container(line).width(Fill).height(Fill).align_y(Alignment::End)
    });
    let image = stack![
        blank(theme::placeholder),
        image,
        line,
    ]
    .width(Fill)
    .height(width * 9.0 / 16.0)
    .clip(true);
    let label = hero.card.category.as_ref().unwrap_or(&hero.card.title);
    // Two lines of bold letters.
    let letters = ((width - 20.0) / 7.4) as usize * 2;
    let words = column![
        game_line(app, hero, width - 20.0),
        text(strip::ellipsis(label, letters)).size(12).font(bold()),
    ]
    .spacing(4);
    let tile = button(column![
        image,
        container(words).width(Fill).height(TILE_TEXT).padding([8, 10]).clip(true),
    ])
    .width(width)
    .height(Shrink)
    .padding(0)
    .style(theme::tile(current))
    .on_press(Message::TurnHero(Turn::To(index)));
    mouse_area(tile)
        .on_enter(Message::HoverHero(index, true))
        .on_exit(Message::HoverHero(index, false))
        .into()
}

/// A heading with a row of cards that scrolls sideways.
fn cards<'a>(
    app: &'a App,
    index: usize,
    heading: &'a str,
    cards: &'a [HomeCard],
    width: f32,
) -> Element<'a, Message> {
    let cards = &cards[..cards.len().min(home::MAX_CARDS)];
    // Offers of the shop come first, and only they.
    let offers = index == 0;
    let shop = offers.then_some(Message::ShowPage(Page::Web(WebPage::Shop)));
    let card_width = home::card_width(width);
    let cards = cards.iter().map(|card| home_card(app, card, card_width, offers)).collect();
    sideways(app, index, heading, shop, cards, (card_width, width))
}

/// The official row above "Recommended" while there is a sale. Its items
/// are the sale's own, not the official client's picks: see the content
/// crate's `sale` module for why.
fn on_sale<'a>(
    app: &'a App,
    cards: &'a [HomeCard],
    width: f32,
) -> Element<'a, Message> {
    let cards = &cards[..cards.len().min(home::MAX_CARDS)];
    let shop = Message::Follow(Target::Url(SALE_SHOP.to_owned()));
    let card_width = home::card_width(width);
    let cards = cards.iter().map(|card| home_card(app, card, card_width, true)).collect();
    sideways(app, app::SALE_ROW, t!("Recommended on Sale"), Some(shop), cards, (card_width, width))
}

/// Where "Visit Shop" beside "Recommended on Sale" goes, as on the official.
const SALE_SHOP: &str = "https://shop.battle.net/sale?autoRegion=true";

/// Cards in a row that scrolls sideways, under a heading. `widths`: of a card
/// and of the row. `shop`: what "Visit Shop" beside it does, if it is there.
pub fn sideways<'a>(
    app: &'a App,
    index: usize,
    heading: &'a str,
    shop: Option<Message>,
    cards: Vec<Element<'a, Message>>,
    widths: (f32, f32),
) -> Element<'a, Message> {
    let (back, forward) =
        home::arrows(app.row_offset(index), cards.len(), widths.0, widths.1);
    let arrow = |symbol, to: Option<f32>| {
        let color = if to.is_some() { theme::TEXT } else { theme::TEXT_MUTED };
        button(center(icon(symbol, 14, color.get())))
            .width(28)
            .height(24)
            .padding(0)
            .style(theme::window_button)
            .on_press_maybe(to.map(|to| Message::ScrollRow(index, to)))
    };
    let arrows = (back.is_some() || forward.is_some()).then(|| {
        row![arrow(Icon::ArrowLeft, back), arrow(Icon::ArrowRight, forward)].spacing(4)
    });
    let shop = shop.map(|visit| {
        button(text(t!("Visit Shop")).size(12).font(bold()))
            .padding([5, 14])
            .style(theme::outlined)
            .on_press(visit)
    });
    let top = row![
        text(heading).size(17).font(bold()),
        space::horizontal(),
        shop,
        arrows,
    ]
    .spacing(16)
    .height(28)
    .align_y(Alignment::Center);

    let list = scrollable(row(cards).spacing(home::GAP))
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::hidden()))
        .id(app::row_id(index))
        .on_scroll(move |view| Message::RowScrolled(index, view.absolute_offset().x))
        .width(Fill);
    let fade = forward.is_some().then(|| {
        container(container(space()).width(36).height(Fill).style(theme::fade_out))
            .width(Fill)
            .height(Fill)
            .align_x(Alignment::End)
    });
    column![top, stack![list, fade]].spacing(12).into()
}

const CARD_TEXT: f32 = 86.0;

fn home_card<'a>(
    app: &'a App,
    entry: &'a HomeCard,
    width: f32,
    offer: bool,
) -> Element<'a, Message> {
    let card = &entry.card;
    let image = stack![
        blank(theme::rounded(theme::picture_top(), theme::placeholder)),
        shown(app, &card.image, Slot::Tile)
            .map(|image| rounded_picture(image, ContentFit::Cover, 1.0, theme::picture_top())),
    ]
    .width(Fill)
    .height(width * 9.0 / 16.0)
    .clip(true);
    // About two lines of bold letters.
    let letters = ((width - 26.0) / 7.8) as usize * 2;
    let price = card.action.as_ref().map(|action| &action.label).filter(|_| offer);
    let detail = card.category.as_ref().or(price).map(|detail| {
        text(detail).size(11).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None)
    });
    let words = column![
        game_line(app, entry, width - 26.0),
        text(strip::ellipsis(&card.title, letters)).size(13).font(bold()),
        detail,
    ]
    .spacing(4);
    button(column![
        image,
        container(words).width(Fill).height(CARD_TEXT).padding([10, 13]).clip(true),
    ])
    .width(width)
    .height(Shrink)
    .padding(0)
    .style(theme::news_card)
    .on_press_maybe(news::card_target(&app.shelf, card).cloned().map(Message::Follow))
    .into()
}
