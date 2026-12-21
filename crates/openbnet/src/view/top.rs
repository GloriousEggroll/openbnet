// SPDX-License-Identifier: GPL-3.0-or-later
//! The top of the client window: openbnet's menu, the arrows, the tabs
//! of the pages, and the window's buttons, since it has no system title bar.

use super::icons::{self, Icon, icon};
use super::{bold, can_sign_out, panels, semibold};
use crate::app::{self, App, Menu, Message, Page, WebPage};
use crate::events::Event;
use crate::frame;
use crate::look;
use crate::model::Window;
use crate::news;
use crate::popup::{Width, popup};
use crate::strip::Step;
use crate::theme;
use crate::tour;

use iced::border::Radius;
use iced::widget::{
    Space, button, center, column, container, row, space, stack, svg, text,
};
use iced::{Alignment, ContentFit, Element, Fill, Padding};
use openbnet_content::Target;

pub const HEIGHT: f32 = 68.0;
/// Of the strip with the window's buttons.
pub const STRIP_HEIGHT: f32 = 34.0;

/// Pages in the menu, as the official client links them.
/// Opens signed in as the account, as the official client's does.
const ACCOUNT: &str = "https://account.blizzard.com/overview";

const LINKS: [(Icon, &str, &str); 3] = [
    (Icon::Person, mark!("Account"), ACCOUNT),
    (Icon::Help, mark!("Support"), "https://us.support.blizzard.com/"),
    (Icon::Chat, mark!("Forums"), "https://us.forums.blizzard.com/en/blizzard/"),
];

/// Everything between the left edge and the friends panel.
pub fn bar(app: &App) -> Element<'_, Message> {
    let content = row![
        app_menu(app),
        space().width(16),
        arrow(app, Icon::ArrowLeft, Step::Back),
        space().width(3),
        arrow(app, Icon::ArrowRight, Step::Forward),
        space().width(13),
        tabs(app),
    ]
    .push(space::horizontal())
    .push(panels::bar(app))
    .height(Fill)
    .align_y(Alignment::Center);
    let bar = container(content)
        .width(Fill)
        .height(HEIGHT)
        .padding(Padding::ZERO.top(13).left(24).right(18))
        .style(theme::rounded(Radius::default().top_left(app.corner()), theme::page));
    movable(bar)
}

/// The top right corner: the window's buttons.
pub fn title_strip(app: &App) -> Element<'_, Message> {
    let size = if app.maximized { Icon::Restore } else { Icon::Maximize };
    movable(
        row![
            space::horizontal(),
            window_button(Icon::Minimize, Message::Minimize(Window::Client)),
            window_button(size, Message::ToggleMaximize(Window::Client)),
            window_button(Icon::Close, Message::CloseWindow(Window::Client)),
        ]
        .padding(5)
        .height(STRIP_HEIGHT),
    )
}

pub(super) fn movable<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    frame::bar(
        content,
        Message::DragWindow(Window::Client),
        Some(Message::ToggleMaximize(Window::Client)),
    )
}

pub fn window_button<'a>(symbol: Icon, message: Message) -> Element<'a, Message> {
    button(center(icon(symbol, 12, theme::TEXT_SOFT)))
        .width(32)
        .height(22)
        .padding(0)
        .style(theme::window_button)
        .on_press(message)
        .into()
}

/// The tabs of the pages, and of the events: what the tour's first step
/// lights.
fn tabs(app: &App) -> Element<'_, Message> {
    let tabs = row![
        nav_tab(t!("HOME"), Page::Home, app.page),
        nav_tab(t!("GAMES"), Page::Library, app.page),
        nav_tab(t!("SHOP"), Page::Web(WebPage::Shop), app.page),
    ]
    .extend(app.events(app::unix_now()).into_iter().map(|shown| event(app.page, shown)))
    .height(Fill)
    .align_y(Alignment::Center);
    container(tabs).id(tour::MAIN_NAV).height(Fill).into()
}

/// The icon with a menu under it.
pub(super) fn app_menu(app: &App) -> Element<'_, Message> {
    let open = app.menu == Some(Menu::App);
    let folded = look::is_own() && app.settings.side_collapsed;
    let control = button(
        row![
            icons::own(look::pick(24, 28)),
            (look::is_own() && !app.settings.side_collapsed).then(|| text("OpenBattlenet").size(14).font(bold())),
            (!folded).then(|| icon(Icon::ChevronDown, 13, theme::TEXT_SOFT)),
        ]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([2, 4])
    .style(if look::is_own() { theme::bare } else { theme::link })
    .on_press(Message::ToggleMenu(Menu::App));
    // The tour's last card points at it.
    let control = container(control).id(tour::MENU);
    let menu = open.then(|| app_menu_entries(app));
    popup(control, menu, Width::StartAligned(212.0), Message::CloseMenu)
}

fn app_menu_entries(app: &App) -> Element<'_, Message> {
    let line = || {
        container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
            .padding([6, 0])
    };
    let links = LINKS.map(|(symbol, label, url)| {
        let open = if url == ACCOUNT {
            Message::OpenSignedIn(ACCOUNT)
        } else {
            Message::Follow(Target::Url(url.to_owned()))
        };
        entry(symbol, crate::tr::text(label), true, Some(open))
    });
    // As the official client's: the mobile app's page opens in the browser,
    // not signed in, and BlizzCon's in the client.
    let mobile = Message::Follow(Target::Url(app::nydus_url(app::MOBILE_APP, app.settings.region)));
    let sign_out = app
        .account
        .as_ref()
        .is_some_and(|account| can_sign_out(app, account))
        .then_some(Message::SignOut);
    // While the client stays open after the session has ended: offline, or
    // while a game keeps it.
    let again = app.account.as_ref().filter(|account| account.needs_sign_in);
    let again = again.map(|account| {
        let message = account.can_sign_in_again().then_some(Message::SignInAgain);
        entry(Icon::Person, t!("Log In"), false, message)
    });
    container(column![
        entry(Icon::Gear, t!("Settings"), false, Some(Message::OpenSettings)),
        line(),
        column(links),
        entry(Icon::Phone, t!("Mobile App"), true, Some(mobile)),
        entry(Icon::Ticket, "BlizzCon", false, Some(Message::OpenBlizzCon)),
        line(),
        // Where the official client has it, after "Send Feedback" and
        // "Report a Bug", which openbnet has no service for.
        entry(Icon::Flag, t!("Take Tour"), false, Some(Message::Tour(tour::Action::Start))),
        line(),
        again,
        entry(Icon::LogOut, t!("Log Out"), false, sign_out),
        entry(Icon::Close, t!("Exit"), false, Some(Message::Quit)),
    ])
    .width(Fill)
    .padding(7)
    .style(theme::menu)
    .into()
}

pub(super) fn entry<'a>(
    symbol: Icon,
    label: &'a str,
    external: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let color = if message.is_some() { theme::TEXT } else { theme::TEXT_MUTED };
    button(
        row![
            icon(symbol, 15, color.get()),
            text(label).size(13).font(semibold()).width(Fill),
            external.then(|| icon(Icon::External, 11, theme::TEXT_SOFT)),
        ]
        .spacing(9)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(27)
    .padding([0, 8])
    .style(theme::app_menu_item)
    .on_press_maybe(message)
    .into()
}

/// Through the web page showing, or to the nearest installed game on one
/// side.
pub(super) fn arrow(app: &App, symbol: Icon, step: Step) -> Element<'_, Message> {
    let leads = app.can_go(step);
    let color = if leads { theme::TEXT } else { theme::TEXT_MUTED };
    button(center(icon(symbol, 12, color.get())))
        .width(22)
        .height(22)
        .padding(0)
        .style(theme::nav_arrow)
        .on_press_maybe(leads.then_some(Message::Go(step)))
        .into()
}

/// The tab of an event, which lights up when its page shows. None of the
/// others does.
fn event(current: Page, event: &'static Event) -> Element<'static, Message> {
    if event.sale {
        return sale(event);
    }
    let page = Page::Web(WebPage::Promotion(event));
    let label = event.name.to_uppercase();
    // A site of its own opens in the browser.
    let open = if news::is_shop_url(&event.url) {
        Message::ShowPage(page)
    } else {
        Message::Follow(Target::Url(event.url.clone()))
    };
    let tab = tab(label, page == current, open);
    let glow = (current == page).then(|| {
        svg(svg::Handle::from_memory(GLOW))
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Fill)
    });
    // The tab is the first layer, so that it gives the others their size.
    let tab = container(tab).height(Fill).align_y(Alignment::Center);
    stack![tab].push_under(glow).into()
}

/// The tab of a sale, as the official client has it: "Sale" in green with
/// sparkles, in a thin grey box. Its page is the shop's, whose tab lights up.
fn sale(event: &'static Event) -> Element<'static, Message> {
    let label = row![
        icon(Icon::Sparkles, 12, theme::SALE),
        text(t!("Sale")).size(12).font(bold()).color(theme::SALE),
    ]
    .spacing(5)
    .align_y(Alignment::Center);
    let tab = button(center(label))
        .width(80)
        .height(25)
        .padding(0)
        .style(theme::sale_tab)
        .on_press(Message::Follow(Target::Url(event.url.clone())));
    container(tab).height(Fill).padding([0, 6]).align_y(Alignment::Center).into()
}

/// An oval of light that ends in the colour of the bar. Opaque, because the
/// renderer mixes faint colours darker than a browser does.
const GLOW: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 208 55">
<radialGradient id="g" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1"
 gradientTransform="translate(104 38) scale(104 38)">
<stop offset="0" stop-color="#0d3c6e"/>
<stop offset="0.1" stop-color="#0d3b6c"/>
<stop offset="0.2" stop-color="#0e3764"/>
<stop offset="0.3" stop-color="#0f3259"/>
<stop offset="0.4" stop-color="#102c4c"/>
<stop offset="0.5" stop-color="#122741"/>
<stop offset="0.6" stop-color="#132237"/>
<stop offset="0.7" stop-color="#141e2e"/>
<stop offset="0.8" stop-color="#141a27"/>
<stop offset="0.9" stop-color="#151822"/>
<stop offset="1" stop-color="#151720"/>
</radialGradient><rect width="208" height="55" fill="url(#g)"/></svg>"##;

fn nav_tab(label: &'static str, page: Page, current: Page) -> Element<'static, Message> {
    tab(label, page == current, Message::ShowPage(page))
}

fn tab(
    label: impl text::IntoFragment<'static>,
    active: bool,
    open: Message,
) -> Element<'static, Message> {
    let label = text(label).size(14).font(semibold()).wrapping(text::Wrapping::None);
    // The column takes the width of the label, and so does the marker.
    let marker = container(Space::new().width(Fill).height(2)).style(theme::tab_marker(active));
    button(column![label, marker].spacing(3).width(iced::Shrink))
        .padding(Padding::ZERO.horizontal(14).top(5))
        .style(theme::tab(active))
        .on_press(open)
        .into()
}
