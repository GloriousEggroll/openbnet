// SPDX-License-Identifier: GPL-3.0-or-later
//! A tab for one of the publisher's web pages. It fills everything below
//! the tabs with the page.

use iced::widget::{
    button, center, column, container, mouse_area, opaque, pin, responsive, row,
    scrollable, space, stack, text,
};
use iced::{Alignment, Element, Fill};

use super::{bold, icons, semibold};
use crate::app::{App, Message, Notes, WebPage};
use crate::model::AccountState;
use crate::theme;
use crate::web::Web;
use crate::web_pane::web_pane;

pub fn page(app: &App, page: WebPage) -> Element<'_, Message> {
    // Beside the controls of a game it is not in the window's corner.
    let corner = if matches!(page, WebPage::Game(_)) { 0.0 } else { app.page_corner() };
    if let Some(reason) = app.no_pane() {
        let words = t!("It opened in your browser: {reason}.", reason = reason);
        return explanation(page.name(), words, None, Message::WebInBrowser);
    }
    if let Some(reason) = &app.web.failure {
        let words = t!("The page could not be shown: {reason}", reason = reason);
        return explanation(page.name(), words, Some(Message::ReloadWeb), Message::WebInBrowser);
    }
    // Below a dialog it takes no input.
    let content =
        content(&app.web, !app.settings_open && !crate::tour::Tour::dims(app.tour), corner);
    let signed_out = app.account.as_ref().filter(|account| account.needs_sign_in);
    column![signed_out.map(|account| sign_in_line(account)), content].into()
}

/// The page in the window with patch notes.
pub fn notes(notes: &Notes) -> Element<'_, Message> {
    if let Some(reason) = &notes.web.failure {
        let words = t!("The page could not be shown: {reason}", reason = reason);
        let reload = Some(Message::ReloadNotes);
        return explanation(t!("Patch Notes"), words, reload, Message::NotesInBrowser);
    }
    content(&notes.web, true, 0.0)
}

fn content(web: &Web, active: bool, corner: f32) -> Element<'_, Message> {
    let loading = (!web.drawn).then(|| {
        center(text(t!("Loading…")).size(13).color(theme::TEXT_MUTED)).style(theme::page)
    });
    let picture = web.pane.as_ref().map(|pane| web_pane(pane, &web.hints, active, corner));
    stack![
        space().width(Fill).height(Fill),
        picture,
        // Above it, because the pane says nothing about pictures that were
        // not looked at.
        loading,
        web.menu.as_ref().map(list),
    ]
    .width(Fill)
    .height(Fill)
    .clip(true)
    .into()
}

/// Above a page that is signed out because the session has run out, which
/// only shows while a game keeps the client open.
fn sign_in_line<'a>(account: &AccountState) -> Element<'a, Message> {
    let can = account.can_sign_in_again();
    let sign_in = button(text(t!("Sign in")).size(12).wrapping(text::Wrapping::None))
        .padding([5, 12])
        .style(theme::primary)
        .on_press_maybe(can.then_some(Message::SignInAgain));
    let words = t!("You are not signed in on this page.");
    container(
        row![text(words).size(13).color(theme::TEXT_SOFT).width(Fill), sign_in]
            .align_y(Alignment::Center),
    )
    .padding([7, 18])
    .style(theme::page)
    .into()
}

/// Instead of the page.
fn explanation<'a>(
    name: &'a str,
    words: String,
    reload: Option<Message>,
    in_browser: Message,
) -> Element<'a, Message> {
    let reload = reload.map(|reload| {
        button(text(t!("Reload")).size(14).font(bold()))
            .padding([9, 22])
            .style(theme::primary)
            .on_press(reload)
    });
    let browser = button(text(t!("Open in browser")).size(14).font(bold())).padding([9, 22]);
    let browser = if reload.is_some() {
        browser.style(theme::secondary)
    } else {
        browser.style(theme::primary)
    };
    center(
        column![
            text(name).size(24).font(bold()),
            container(text(words).size(13).color(theme::TEXT_SOFT).align_x(Alignment::Center))
                .max_width(520),
            row![reload, browser.on_press(in_browser)].spacing(12),
        ]
        .spacing(16)
        .align_x(Alignment::Center),
    )
    .width(Fill)
    .height(Fill)
    .into()
}

/// The list of a field on the page, which the page leaves to openbnet.
fn list(menu: &openbnet_pane::Menu) -> Element<'_, Message> {
    responsive(move |size| {
        let height = (menu.items.len() as f32 * ENTRY + 2.0 * PADDING).min(LONGEST);
        let (top, left) = (menu.area.y as f32, menu.area.x as f32);
        let below = top + menu.area.height as f32;
        // Above the field where there is no room below it.
        let above = below + height > size.height && top >= height;
        let entries = container(scrollable(column(entries(menu))).style(theme::scroll_bar).width(Fill))
            .padding(PADDING)
            .style(theme::menu)
            .width((menu.area.width as f32).max(90.0))
            .max_height(LONGEST);
        // Anything beside the list closes it.
        let outside = mouse_area(space().width(Fill).height(Fill))
            .on_press(Message::ChooseOnPage(None));
        let list = pin(opaque(entries)).x(left).y(if above { top - height } else { below });
        stack![outside, list].into()
    })
    .into()
}

const ENTRY: f32 = 26.0;
const PADDING: f32 = 4.0;
const LONGEST: f32 = 320.0;

fn entries(menu: &openbnet_pane::Menu) -> impl Iterator<Item = Element<'_, Message>> {
    menu.items.iter().enumerate().map(|(index, item)| {
        let choose = (item.enabled && !item.heading).then_some(Message::ChooseOnPage(Some(index)));
        let label = text(item.label.trim()).size(13).wrapping(text::Wrapping::None);
        let label = if item.heading { label.font(semibold()) } else { label };
        let mark = item.selected.then(|| icons::icon(icons::Icon::Check, 11, theme::TEXT));
        button(
            row![container(label).width(Fill).clip(true), mark]
                .height(Fill)
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .height(ENTRY)
        .padding([0, 8])
        .style(theme::menu_item(item.selected))
        .on_press_maybe(choose)
        .into()
    })
}
