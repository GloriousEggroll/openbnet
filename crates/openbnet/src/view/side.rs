// SPDX-License-Identifier: GPL-3.0-or-later
//! What is around the page in openbnet's own layout: a bar down the
//! window's left side with the menu, the pages and the favorites by name,
//! and a low header over the page. The official client's layout has these
//! across the top ([`super::top`]).

use iced::border::Radius;
use iced::widget::{
    Space, button, center, column, container, mouse_area, row, scrollable, space, text,
};
use iced::{Alignment, Element, Fill, Padding, Size};
use openbnet_content::Target;
use openbnet_core::catalog::Title;

use super::icons::{Icon, icon};
use super::{bold, hover_card, panels, remove_favorite, round_button, semibold, tab_badge, title_icon, top};
use crate::app::{self, App, Menu, Message, Page, WebPage};
use crate::events::Event;
use crate::hover::{Side, hover};
use crate::news;
use crate::popup::{Width, popup};
use crate::reorder::{Cells, reorder};
use crate::strip::{self, Step};
use crate::theme;
use crate::tour;

pub const WIDTH: f32 = 220.0;
const HEADER: f32 = 46.0;
const MARGIN: f32 = 10.0;
/// Of a page's entry, and of a favorite's.
const ENTRY: f32 = 36.0;
const FAVORITE: f32 = 38.0;
/// Beside the favorites, for the bar that scrolls them.
const SCROLLER: f32 = 8.0;
/// Letters of a name that fit beside its icon and its badge.
const NAME: usize = 22;

/// The bar, and beside it the page under its header.
pub fn around<'a>(app: &'a App, page: Element<'a, Message>) -> Element<'a, Message> {
    row![bar(app), column![header(app), page].width(Fill)].into()
}

fn bar(app: &App) -> Element<'_, Message> {
    let brand = container(top::app_menu(app)).height(HEADER).align_y(Alignment::Center);
    let content = column![
        top::movable(container(brand).width(Fill).padding(Padding::ZERO.top(6).left(2))),
        space().height(10),
        pages(app),
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([14, 4]),
        container(favorites(app)).id(tour::FAVORITES).height(Fill),
    ];
    container(content)
        .width(WIDTH)
        .height(Fill)
        .padding(Padding::new(MARGIN).top(0))
        .style(theme::rounded(Radius::default().left(app.corner()), theme::side_bar))
        .into()
}

fn pages(app: &App) -> Element<'_, Message> {
    let entry = |symbol, label: &'static str, page: Page| {
        entry(symbol, label.to_owned(), app.page == page, Message::ShowPage(page))
    };
    let list = column![
        entry(Icon::House, t!("Home"), Page::Home),
        entry(Icon::Games, t!("Games"), Page::Library),
        entry(Icon::Bag, t!("Shop"), Page::Web(WebPage::Shop)),
    ]
    .extend(app.events(app::unix_now()).into_iter().map(|shown| event(app.page, shown)))
    .spacing(3);
    container(list).id(tour::MAIN_NAV).into()
}

fn event(current: Page, event: &'static Event) -> Element<'static, Message> {
    let outside = Message::Follow(Target::Url(event.url.clone()));
    if event.sale {
        let label = row![
            icon(Icon::Sparkles, 16, theme::SALE),
            text(t!("Sale")).size(13).font(bold()).color(theme::SALE),
        ];
        return line(label, false, outside);
    }
    let page = Page::Web(WebPage::Promotion(event));
    // A site of its own opens in the browser.
    let open = if news::is_shop_url(&event.url) { Message::ShowPage(page) } else { outside };
    entry(Icon::Ticket, event.name.clone(), page == current, open)
}

fn entry<'a>(symbol: Icon, label: String, chosen: bool, open: Message) -> Element<'a, Message> {
    let color = if chosen { theme::ACCENT_HOVER } else { theme::TEXT_SOFT };
    let label = row![
        icon(symbol, 16, color),
        container(text(label).size(13).font(semibold()).wrapping(text::Wrapping::None))
            .width(Fill)
            .clip(true),
    ];
    line(label, chosen, open)
}

fn line<'a>(label: iced::widget::Row<'a, Message>, chosen: bool, open: Message) -> Element<'a, Message> {
    button(label.spacing(11).height(Fill).align_y(Alignment::Center))
        .width(Fill)
        .height(ENTRY)
        .padding([0, 12])
        .style(theme::side_item(chosen))
        .on_press(open)
        .into()
}

/// The favorites, one below the other, each with its name.
fn favorites(app: &App) -> Element<'_, Message> {
    let adding = app.menu == Some(Menu::AddFavorite);
    let add = round_button(
        icon(if adding { Icon::Close } else { Icon::Plus }, 10, theme::TEXT),
        22,
        false,
        Message::ToggleMenu(Menu::AddFavorite),
    );
    let add = popup(
        add,
        adding.then(|| super::add_favorite(app)),
        Width::StartAligned(265.0),
        Message::CloseMenu,
    );
    let heading = row![
        text(t!("FAVORITES")).size(11).font(bold()).color(theme::TEXT_MUTED).width(Fill),
        add,
    ]
    .align_y(Alignment::Center)
    .padding(Padding::ZERO.left(12).right(6));

    let titles = app.favorites();
    let cells = Cells {
        size: Size::new(WIDTH - 2.0 * MARGIN - SCROLLER, FAVORITE),
        columns: 1,
        count: titles.len(),
    };
    let list = column(titles.iter().map(|title| favorite(app, title)));
    let list = reorder(list, cells, move |from, to| Message::MoveFavorite {
        id: titles[from].id,
        before: titles.get(to).map(|title| title.id),
    });
    let list = scrollable(container(list).padding(Padding::ZERO.right(SCROLLER)))
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .height(Fill);
    column![heading, list].spacing(8).into()
}

fn favorite<'a>(app: &'a App, title: &'static Title) -> Element<'a, Message> {
    let chosen = app.page == Page::Game && title.id == app.title.id;
    let name = text(strip::ellipsis(app.shelf.name_of(title), NAME)).size(12.5).wrapping(text::Wrapping::None);
    let name = if chosen { name.font(semibold()) } else { name };
    let tab = button(
        row![
            center(title_icon(app, title, 24.0)).width(24),
            container(name).width(Fill).clip(true),
            tab_badge(app, title),
        ]
        .spacing(10)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(FAVORITE)
    .padding(Padding::ZERO.left(8).right(8))
    .style(theme::side_item(chosen))
    .on_press(Message::SelectTitle(title.id));
    // A menu or a dialog has the window to itself.
    let enabled = app.menu.is_none() && !app.settings_open;
    let tab = hover(tab, hover_card(app.hover_card(title)), space(), Side::Right, enabled);
    let which = Menu::Favorite(title.id);
    popup(
        mouse_area(tab).on_right_press(Message::ToggleMenu(which)),
        (app.menu == Some(which)).then(|| remove_favorite(title)),
        Width::StartAligned(180.0),
        Message::CloseMenu,
    )
}

/// What the page is, with the arrows before it and the panels at its end.
fn header(app: &App) -> Element<'_, Message> {
    let name = match app.page {
        Page::Home => t!("Home"),
        Page::Library => t!("Games"),
        Page::Game => app.shelf.name_of(app.title),
        Page::Web(page) => page.name(),
    };
    // The window's buttons are over the friends panel, or over this while
    // that is folded or in a window of its own.
    let buttons = if app.friends_window.is_some() {
        112.0
    } else if app.settings.social_collapsed {
        112.0 - super::social::FOLDED_WIDTH
    } else {
        0.0
    };
    let arrows = row![
        top::arrow(app, Icon::ArrowLeft, Step::Back),
        top::arrow(app, Icon::ArrowRight, Step::Forward),
    ]
    .spacing(4);
    let content = row![
        arrows,
        container(text(name).size(15).font(bold()).wrapping(text::Wrapping::None))
            .width(Fill)
            .clip(true),
        panels::bar(app),
    ]
    .spacing(16)
    .height(Fill)
    .align_y(Alignment::Center);
    top::movable(
        container(content)
            .width(Fill)
            .height(HEADER)
            .padding(Padding::ZERO.left(20).right(14.0 + buttons))
            .style(theme::page),
    )
}
