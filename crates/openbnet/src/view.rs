// SPDX-License-Identifier: GPL-3.0-or-later
//! openbnet's two windows. The client window: top bar ([`top`]), favorites
//! bar, a page ([`home`], [`library`], [`game`] or [`web`]) and friends
//! panel, with the settings ([`settings`]) over them; shown once
//! somebody signed in. The login window: the fallback when openbnet's own sign-in
//! window cannot be used, and where sign-in errors show. Decisions about
//! what they say live in [`crate::model`].

use iced::border::Radius;
use iced::widget::{
    Space, button, center, column, container, image, mouse_area, opaque, responsive, row,
    scrollable, space, stack, svg, text, tooltip,
};
use iced::font::Weight;
use iced::{Alignment, Color, ContentFit, Element, Fill, Font, Padding, Size};
use openbnet_account::Profile;

use openbnet_core::catalog::Title;

use crate::app::{App, Menu, Message, Notes, Page, Toast};
use crate::frame;
use crate::hover::{Side, hover};
use crate::look;
use crate::media::Picture;
use crate::model::{self, AccountState, Login, MenuEntry, Press, Tone, Window};
use crate::popup::{Width, popup};
use crate::reorder::{Cells, reorder};
use crate::shelf::{self, Collection, Sort};
use crate::strip;
use crate::theme;
use crate::web_pane::probe;

mod add_friend;
mod avatar_picker;
mod profile;
mod app_settings;
mod chat;
mod gif;
mod group;
mod group_settings;
mod group_menu;
mod group_invite;
mod member_menu;
mod multichat;
mod download_settings;
mod downloads;
mod game;
mod game_settings;
mod home;
mod icons;
mod install;
mod library;
mod panels;
pub mod safety;
mod notify_settings;
mod settings;
mod setup;
mod side;
mod social;
mod tip;
mod top;
mod tour;
mod voice_chat;
mod voice_settings;
mod web;

use icons::{Icon, icon};


fn bold() -> Font {
    Font {
        weight: Weight::Bold,
        ..Font::DEFAULT
    }
}

fn semibold() -> Font {
    Font {
        weight: Weight::Semibold,
        ..Font::DEFAULT
    }
}

fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Normal => theme::TEXT.get(),
        Tone::Good => theme::GOOD.get(),
        Tone::Warning => theme::WARNING.get(),
        Tone::Error => theme::ERROR.get(),
    }
}

/// Small upper-case caption above a control.
fn caption(label: &str) -> iced::widget::Text<'_> {
    text(label).size(11).font(semibold()).color(theme::TEXT_MUTED)
}

/// The client window.
pub fn client(app: &App) -> Element<'_, Message> {
    let undocked = app.friends_window.is_some();
    let pages =
        if look::is_own() { side::around(app, page(app)) } else { under_bars(app) };
    let body = row![
        container(container(pages).width(Fill)).id(crate::tour::MAIN).width(Fill),
        (!undocked).then(|| container(social::panel(app)).id(crate::tour::SOCIAL)),
    ]
    .height(Fill);
    // Folded away or in a window of its own, the friends panel leaves the
    // window's buttons in the corner.
    let corner = (app.settings.social_collapsed || undocked).then(|| {
        container(container(top::title_strip(app)).width(110))
            .width(Fill)
            .align_x(Alignment::End)
    });
    let body = stack![body, corner];
    let body = crate::tour::spotlight(body, app.tour.map(|shown| (shown, tour::card(shown))));

    // Also from the settings, which stay open below them.
    let dialog = app.elsewhere_asked.then(|| social::elsewhere_dialog(app));
    let dialog = dialog.or_else(|| Some(install::modify_dialog(app, app.modify.as_ref()?)));
    let dialog = dialog.or_else(|| Some(install::remove_dialog(app, app.remove.as_ref()?)));
    let dialog = dialog.or_else(|| app.settings_open.then(|| settings::dialog(app)));
    let dialog = dialog.or_else(|| Some(install::dialog(app, app.install.as_ref()?)));
    let dialog = dialog.or_else(|| Some(install::key_dialog(app, app.key_dialog.as_ref()?)));
    let dialog =
        dialog.or_else(|| Some(install::remove_download_dialog(app, app.removing_download?)));
    let dialog = dialog.or_else(|| Some(game::phone(app, app.phone()?)));
    // Over the friends list, wherever it is.
    let dialog = dialog.or_else(|| {
        let report = app.report.as_ref().filter(|_| !undocked && !app.chats.person_dialogs)?;
        Some(social::report_dialog(app, report))
    });
    let dialog = dialog.or_else(|| {
        let dialog = app.friend_dialog.as_ref().filter(|_| !undocked && !app.chats.person_dialogs)?;
        Some(social::friend_dialog(app, dialog))
    });
    let toasts = (!app.toasts.is_empty()).then(|| toasts(&app.toasts));
    // Until it is known.
    let probe = app.shaders.is_none().then(|| probe(Message::Shaders));
    let closing = app.closing.map(app_settings::closing);
    let window = stack![body, dialog, toasts, closing, probe];
    if app.maximized {
        window.into()
    } else {
        frame::resizable(window, Message::Resize)
    }
}

/// The page under the top bar and the favorites bar: the official client's
/// layout.
fn under_bars(app: &App) -> Element<'_, Message> {
    // Web pages have a menu of their own in the place of the favorites.
    let has_strip = !matches!(app.page, Page::Web(_));
    // The bar leaves a margin at its sides, and the window is transparent.
    let below_strip = has_strip
        .then(|| container(space()).width(Fill).height(STRIP_HEIGHT).style(theme::page));
    let strip =
        has_strip.then(|| container(strip(app)).padding(Padding::ZERO.top(top::HEIGHT)));
    stack![column![top::bar(app), below_strip, page(app)], strip].into()
}

/// What pressing the big button of a product does.
fn press_message(press: Press, product: &'static str) -> Message {
    match press {
        Press::Play => Message::Play(product),
        Press::Update => Message::Update(product),
        Press::Install => Message::Install(product),
        Press::Continue => Message::ResumeDownload(product),
        Press::Stop => Message::Stop(product),
    }
}

/// `control` with an explanation that shows while the pointer is on it.
fn tip<'a>(
    control: impl Into<Element<'a, Message>>,
    explanation: Option<String>,
    position: tooltip::Position,
) -> Element<'a, Message> {
    let control = control.into();
    match explanation {
        Some(explanation) => {
            let label = container(text(explanation).size(12))
                .padding([6, 10])
                .max_width(300)
                .style(theme::menu);
            tooltip(control, label, position).gap(4).into()
        }
        None => control,
    }
}

/// A picture filling its place: cut off to cover it, or fitted into it.
fn picture<'a>(picture: &Picture, fit: ContentFit, opacity: f32) -> Element<'a, Message> {
    rounded_picture(picture, fit, opacity, Radius::default())
}

/// [`picture`] with round corners, if it is not a drawing.
fn rounded_picture<'a>(
    picture: &Picture,
    fit: ContentFit,
    opacity: f32,
    radius: Radius,
) -> Element<'a, Message> {
    match picture {
        Picture::Raster { handle, .. } => image(handle.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(fit)
            .opacity(opacity)
            .border_radius(radius)
            .into(),
        Picture::Vector { handle, .. } => svg(handle.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(fit)
            .opacity(opacity)
            .into(),
    }
}


/// The BattleTag with its number muted, as the official client shows it.
fn battle_tag(profile: &Profile, size: u32, color: Color) -> Element<'_, Message> {
    let name = model::display_name(profile);
    match name.split_once('#') {
        Some((name, number)) => row![
            text(name).size(size).font(semibold()).color(color),
            text(format!("#{number}")).size(size).color(theme::TEXT_MUTED),
        ]
        .into(),
        None => text(name).size(size).font(semibold()).color(color).into(),
    }
}

/// Small text button: Cancel, Sign out, Dismiss.
fn link(label: &str, message: Option<Message>) -> Element<'_, Message> {
    button(text(label).size(12))
        .padding(0)
        .style(theme::link)
        .on_press_maybe(message)
        .into()
}

/// Whether "Sign out" can be used now.
fn can_sign_out(app: &App, account: &AccountState) -> bool {
    account.can_sign_out() && !app.flow.signing_out()
}

/// The entries of a menu, for a [`crate::popup`].
fn menu<'a>(entries: Vec<MenuEntry<Message>>) -> Element<'a, Message> {
    let entries = column(entries.into_iter().map(|entry| match entry {
        MenuEntry::Separator => container(
            container(Space::new().width(Fill).height(1)).style(theme::hairline),
        )
        .padding([6, 0])
        .into(),
        MenuEntry::Item {
            label,
            selected,
            value,
        } => menu_item(label, selected, Some(value)),
    }));
    menu_of(entries)
}

/// A menu with these entries.
fn menu_of<'a>(entries: iced::widget::Column<'a, Message>) -> Element<'a, Message> {
    let list = scrollable(container(entries.spacing(2)).padding(7))
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .width(Fill);
    container(list).width(Fill).style(theme::menu).into()
}

fn menu_item<'a>(label: String, selected: bool, message: Option<Message>) -> Element<'a, Message> {
    let font = if selected { semibold() } else { iced::Font::DEFAULT };
    button(
        row![
            container(Space::new().width(2).height(Fill)).style(theme::menu_marker(selected)),
            container(text(label).size(12).font(font).wrapping(text::Wrapping::None))
                .width(Fill)
                .clip(true),
        ]
        .spacing(6)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(24)
    .padding(0)
    .style(theme::menu_item(selected))
    .on_press_maybe(message)
    .into()
}

fn retry<'a>(message: Message) -> Element<'a, Message> {
    button(text(t!("Retry")).size(12))
        .padding(0)
        .style(theme::link)
        .on_press(message)
        .into()
}

const STRIP_HEIGHT: f32 = 47.0;
const STRIP_MARGIN: f32 = 18.0;

/// The favorites bar. It lies over the page, so that the favorites that do
/// not fit can open over it.
fn strip(app: &App) -> Element<'_, Message> {
    responsive(|size| {
        let bar = favorites(app, size.width - 2.0 * STRIP_MARGIN);
        let bar = container(bar).id(crate::tour::FAVORITES).width(Fill);
        container(bar).padding([0.0, STRIP_MARGIN]).width(Fill).into()
    })
    .into()
}

fn favorites(app: &App, width: f32) -> Element<'_, Message> {
    let titles = app.favorites();
    let fit = shelf::fitting(titles.len(), width);
    let hidden = titles.len() - fit;
    let open = app.bar_open && hidden > 0;
    let shown: Vec<_> = titles.into_iter().take(if open { usize::MAX } else { fit }).collect();
    let cells = Cells {
        size: Size::new(shelf::TAB_WIDTH, STRIP_HEIGHT),
        columns: fit.max(1),
        count: shown.len(),
    };
    let rows = column(shown.chunks(cells.columns).map(|titles| {
        row(titles.iter().map(|title| strip_tab(app, title))).into()
    }));
    let first_hidden = app.favorites().get(shown.len()).map(|title| title.id);
    // The game that the page is about is not in the first row.
    let hides_game = app.page == Page::Game
        && app.favorites().iter().skip(fit).any(|title| title.id == app.title.id);
    let icons = reorder(rows, cells, move |from, to| Message::MoveFavorite {
        id: shown[from].id,
        before: shown.get(to).map(|title| title.id).or(first_hidden),
    });

    let more = (hidden > 0).then(|| {
        let (mark, explanation): (Element<'_, Message>, _) = if open {
            (icon(Icon::FoldUp, 18, theme::TEXT).into(), t!("Hide Additional Favorites"))
        } else {
            let mark = text(format!("+{hidden}")).size(12).font(bold());
            (mark.into(), t!("Show Additional Favorites"))
        };
        let button = round_button(mark, 33, open, Message::ToggleBar);
        tip(button, Some(explanation.to_owned()), tooltip::Position::Bottom)
    });
    let adding = app.menu == Some(Menu::AddFavorite);
    let add = round_button(
        icon(if adding { Icon::Close } else { Icon::Plus }, 12, theme::TEXT),
        // As large as the button for the others, as in the official client.
        33,
        false,
        Message::ToggleMenu(Menu::AddFavorite),
    );
    let add = popup(
        add,
        adding.then(|| add_favorite(app)),
        Width::StartAligned(265.0),
        Message::CloseMenu,
    );
    let cell = |control, marked| {
        let marker = container(Space::new().width(Fill).height(2)).style(theme::tab_marker(marked));
        stack![center(control), container(marker).height(Fill).align_y(Alignment::End)]
            .width(shelf::BUTTON_WIDTH)
            .height(STRIP_HEIGHT)
    };
    let heading = text(t!("FAVORITES")).size(11).font(bold()).color(theme::TEXT_SOFT);
    let heading = container(heading)
        .width(shelf::HEADING_WIDTH)
        .height(STRIP_HEIGHT)
        .padding([0, 14])
        .align_y(Alignment::Center);

    // With a button for the others, that and the "+" are at the end of the
    // bar. All rows show on a panel of their own, over the bar and the page.
    let width = if hidden > 0 { Fill } else { iced::Shrink };
    let space_between = (hidden > 0).then(space::horizontal);
    let more = more.map(|more| cell(more, hides_game));
    let icons = row![icons, space_between, more].width(width);
    let icons: Element<'_, Message> = if open {
        let lines = column((1..cells.count.div_ceil(cells.columns)).map(|_| {
            let line = container(Space::new().width(Fill).height(1)).style(theme::strip_line);
            container(line).height(STRIP_HEIGHT).align_y(Alignment::End).into()
        }));
        let height = cells.count.div_ceil(cells.columns) as f32 * STRIP_HEIGHT;
        let panel = stack![Space::new().width(Fill).height(height), lines, icons];
        opaque(container(panel).width(Fill).style(theme::open_strip))
    } else {
        icons.into()
    };
    let content = row![heading, icons, cell(add, false)];
    let height = if open { cells.count.div_ceil(cells.columns) } else { 1 } as f32 * STRIP_HEIGHT;
    stack![
        Space::new().width(Fill).height(height),
        container(space()).width(Fill).height(STRIP_HEIGHT).style(theme::strip),
        content,
    ]
    .into()
}

fn round_button<'a>(
    mark: impl Into<Element<'a, Message>>,
    size: u32,
    on_panel: bool,
    message: Message,
) -> Element<'a, Message> {
    button(center(mark))
        .width(size)
        .height(size)
        .padding(0)
        .style(theme::round_button(on_panel))
        .on_press(message)
        .into()
}

/// The games that are no favorites yet.
fn add_favorite(app: &App) -> Element<'_, Message> {
    const ENTRY: f32 = 27.0;
    let mut others: Vec<_> = app
        .shelf
        .entries()
        .iter()
        .filter(|entry| !app.is_favorite(entry.title))
        .collect();
    Sort::Name.apply(&mut others, &app.settings.last_played);
    let height = others.len() as f32 * ENTRY;
    let entry = |mark, name: String, message| {
        button(
            row![mark, text(strip::ellipsis(&name, 33))
                .size(12)
                .font(semibold())
                .wrapping(text::Wrapping::None)]
                .spacing(10)
                .height(Fill)
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .height(ENTRY)
        .padding([0, 8])
        .clip(true)
        .style(theme::app_menu_item)
        .on_press(message)
    };
    let list = column(others.into_iter().map(|other| {
        let mark = title_icon(app, other.title, 18.0);
        entry(mark, other.name().to_owned(), Message::ToggleFavorite(other.title.id)).into()
    }));
    let list = scrollable(list)
        .style(theme::scroll_bar)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        ))
        .width(Fill)
        .height(Fill);
    let all = entry(
        icon(Icon::StarFull, 15, theme::TEXT),
        t!("Manage All Favorites").to_owned(),
        Message::ShowCollection(Collection::All),
    );
    let heading = container(caption(t!("ADD A FAVORITE")))
        .height(26)
        .padding([0, 8])
        .align_y(Alignment::Center);
    let line = container(container(Space::new().width(Fill).height(1)).style(theme::hairline))
        .padding([6, 0]);
    // As high as all games need, or as there is room for.
    container(column![heading, list, line, all])
        .width(Fill)
        .height(Fill)
        .max_height(26.0 + height + 13.0 + ENTRY + 14.0)
        .padding(7)
        .style(theme::menu)
        .into()
}

/// The icon of a game, or its letters where there is none (yet).
fn title_icon<'a>(app: &'a App, title: &'static Title, size: f32) -> Element<'a, Message> {
    match app.icon(title).and_then(|key| app.gallery.get(&key)) {
        Some(art) => container(picture(art, ContentFit::Contain, 1.0))
            .width(size)
            .height(size)
            .into(),
        None => container(center(text(title.mark).size(size / 3.0).font(bold())))
            .width(size - 2.0)
            .height(size - 2.0)
            .style(theme::mark(theme::accent(title)))
            .into(),
    }
}

fn strip_tab<'a>(app: &'a App, title: &'static Title) -> Element<'a, Message> {
    let selected = app.page == Page::Game && title.id == app.title.id;
    let badge = tab_badge(app, title).map(|mark| {
        container(mark)
            .width(Fill)
            .height(Fill)
            .padding(Padding::ZERO.right(6).bottom(5))
            .align_x(Alignment::End)
            .align_y(Alignment::End)
    });
    let marker = container(Space::new().width(Fill).height(2)).style(theme::tab_marker(selected));
    let tab = button(stack![
        center(title_icon(app, title, 34.0)),
        badge,
        container(marker).height(Fill).align_y(Alignment::End),
    ])
    .width(shelf::TAB_WIDTH)
    .height(STRIP_HEIGHT)
    .padding(0)
    .style(theme::strip_tab(selected))
    .on_press(Message::SelectTitle(title.id));
    // A menu or a dialog has the window to itself.
    let enabled = app.menu.is_none() && !app.settings_open;
    let tab = hover(tab, hover_card(app.hover_card(title)), icons::card_arrow(), Side::Below, enabled);
    let which = Menu::Favorite(title.id);
    let remove = (app.menu == Some(which)).then(|| remove_favorite(title));
    popup(
        mouse_area(tab).on_right_press(Message::ToggleMenu(which)),
        remove,
        Width::StartAligned(180.0),
        Message::CloseMenu,
    )
}

/// On a favorite with an update, or one that is being installed or updated.
/// Only where the version that the game's page shows has one.
fn tab_badge<'a>(app: &App, title: &'static Title) -> Option<Element<'a, Message>> {
    let product = app.variant_of(title).product;
    let entry = app.downloads.get(product);
    let is_busy = entry.is_some_and(|entry| entry.stage().is_active());
    (entry.is_some() || app.has_update(product)).then(|| {
        let symbol = if is_busy { Icon::Dots } else { Icon::Download };
        let color = if is_busy { theme::TEXT } else { theme::ON_ACCENT };
        let mark = container(center(icon(symbol, 9, color))).width(17).height(17);
        if is_busy {
            mark.style(theme::busy_badge).into()
        } else {
            mark.style(theme::update_badge).into()
        }
    })
}

/// What a right click on a favorite offers.
fn remove_favorite<'a>(title: &'static Title) -> Element<'a, Message> {
    menu(vec![MenuEntry::Item {
        label: t!("Remove from Favorites").to_owned(),
        selected: false,
        value: Message::ToggleFavorite(title.id),
    }])
}

/// The card beside a favorite.
fn hover_card<'a>(card: strip::Card) -> Element<'a, Message> {
    let wide = card.title.len() > 20;
    let name = text(card.title)
        .size(13)
        .font(bold())
        .wrapping(text::Wrapping::None);
    let Some(details) = card.details else {
        return container(name).padding([11, 18]).style(theme::menu).into();
    };
    let line = |what: &'a str, value: String| {
        row![
            text(what).size(11).color(theme::TEXT_SOFT),
            text(value)
                .size(11)
                .font(bold())
                .color(theme::TEXT_SOFT)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(4)
    };
    let symbol = match details.button.press {
        Some(Press::Play) => Some(Icon::Play),
        Some(Press::Update | Press::Install | Press::Continue) => Some(Icon::Download),
        Some(Press::Stop) => Some(Icon::Close),
        None => None,
    };
    let label = row![
        symbol.map(|symbol| icon(symbol, 12, theme::ON_ACCENT)),
        text(details.button.label).size(13).font(bold()),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let button = button(center(label).height(Fill))
        .width(Fill)
        .height(27)
        .padding(0)
        .style(if details.button.press == Some(Press::Stop) { theme::stop } else { theme::primary })
        .on_press_maybe(details.button.press.map(|press| press_message(press, details.product)));
    container(
        column![
            name,
            column![
                line(t!("Version:"), details.version),
                details.account.map(|account| line(t!("Account:"), account)),
            ]
            .spacing(3),
            button,
        ]
        .spacing(9),
    )
    // Wide enough for the name of a game or of a test realm.
    .width(if wide { 220 } else { 168 })
    .padding(Padding::new(17.0).top(14).bottom(12))
    .clip(true)
    .style(theme::menu)
    .into()
}

fn page(app: &App) -> Element<'_, Message> {
    let content = match app.page {
        Page::Home => match app.web_page() {
            Some(page) => web::page(app, page),
            None => home::page(app),
        },
        Page::Library => library::page(app),
        Page::Game => game::page(app),
        Page::Web(page) => web::page(app, page),
    };
    container(content)
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::default().bottom_left(app.page_corner()), theme::page))
        .into()
}

/// What openbnet says itself while no desktop notifications are to be had.
fn toasts(toasts: &[Toast]) -> Element<'_, Message> {
    let list = column(toasts.iter().map(|toast| {
        let notice = &toast.notice;
        let color = tone_color(notice.tone);
        let log = notice.log.clone().map(|log| link(t!("Open log"), Some(Message::OpenLog(log))));
        let words = column![
            text(&notice.title).size(13).font(bold()),
            text(&notice.text).size(12).color(theme::TEXT_SOFT),
            log,
        ]
        .spacing(5);
        let close = button(icon(Icon::Close, 12, theme::TEXT_SOFT))
            .padding(3)
            .style(theme::window_button)
            .on_press(Message::CloseToast(toast.id));
        container(row![words.width(Fill), close].spacing(10))
            .width(340)
            .padding([11, 14])
            .style(theme::toast(color))
            .into()
    }))
    .spacing(10);
    container(list)
        .width(Fill)
        .height(Fill)
        .padding(18)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .into()
}

fn body_text(content: &str) -> iced::widget::Text<'_> {
    text(content).size(13).color(theme::TEXT_MUTED)
}

fn wide_button(label: &str, style: fn(&iced::Theme, button::Status) -> button::Style)
-> iced::widget::Button<'_, Message> {
    button(center(text(label).size(14).font(semibold())).height(Fill))
        .width(Fill)
        .height(38)
        .padding(0)
        .style(style)
}

pub const LOGIN_SIZE: Size = Size::new(400.0, 600.0);

/// What [`openbnet_account::Error::NoKeyring`] says.
const NO_KEYRING: &str = mark!("OpenBattlenet needs a desktop keyring, such as GNOME Keyring or \
    KDE Wallet, to keep your sign-in, and none is running.");

/// An error of the sign-in, in the client's language where it has one.
fn in_language(error: &str) -> &str {
    if error == NO_KEYRING { crate::tr::text(NO_KEYRING) } else { error }
}

/// The login window: the check of the saved session at the start, and what
/// to do when that or signing in did not work.
pub fn login<'a>(app: &'a App, login: &'a Login) -> Element<'a, Message> {
    let page = if app.settings_open {
        container(settings::page(app)).height(Fill).into()
    } else if *login == Login::Checking {
        logging_in(app.spins)
    } else {
        login_choice(login)
    };
    let gear = button(center(icon(Icon::Gear, 14, theme::TEXT)))
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::secondary)
        .on_press(if app.settings_open { Message::CloseSettings } else { Message::OpenSettings });
    let bar = row![
        space::horizontal(),
        top::window_button(Icon::Minimize, Message::Minimize(Window::Login)),
        top::window_button(Icon::Close, Message::CloseWindow(Window::Login)),
    ]
    .padding(5)
    .height(top::STRIP_HEIGHT);
    let bar = frame::bar(bar, Message::DragWindow(Window::Login), None);
    let corner = container(gear)
        .width(Fill)
        .align_x(Alignment::End)
        .padding(Padding::ZERO.top(top::STRIP_HEIGHT).right(8));
    container(stack![column![bar, page], corner])
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(theme::CORNER), theme::page))
        .into()
}

/// As large as that of the official client.
pub const NOTES_SIZE: Size = Size::new(600.0, 340.0);

/// The window with the patch notes of a game.
pub use profile::{
    FILTER as FRIENDS_OF_FILTER, FRIENDS_OF_SIZE, NOTE as PROFILE_NOTE, SIZE as PROFILE_SIZE, friends_of,
    window as profile,
};
pub use social::{FRIENDS_WINDOW_SIZE, friends_window, wish_list};
pub use profile::{SENT_REQUESTS_SIZE, sent_requests};
pub use setup::{SIZE as SETUP_SIZE, window as setup};
pub use add_friend::{FIELD as ADD_FRIEND_FIELD, SIZE as ADD_FRIEND_SIZE, window as add_friend};
pub use avatar_picker::{SIZE as AVATAR_PICKER_SIZE, window as avatar_picker};
pub use game_settings::section_offset as game_settings_offset;
pub use settings::PAGE_SCROLL as SETTINGS_PAGE_SCROLL;
pub use social::NOTE_FIELD as FRIEND_NOTE;
pub use group::DIALOG_FIELD;
pub use gif::{SEARCH_ID as GIF_SEARCH, scroll_to as gif_scroll_to};
pub use chat::{FIELD_ID as CHAT_FIELD, POPOUT_SIZE, emoji_group_offset, emoji_scroll_to, SIZE as CHATS_SIZE, popout, window as chats};

pub fn notes(notes: &Notes) -> Element<'_, Message> {
    let size = if notes.maximized { Icon::Restore } else { Icon::Maximize };
    let bar = row![
        space::horizontal(),
        top::window_button(Icon::Minimize, Message::Minimize(Window::Notes)),
        top::window_button(size, Message::ToggleMaximize(Window::Notes)),
        top::window_button(Icon::Close, Message::CloseWindow(Window::Notes)),
    ]
    .padding(5)
    .height(top::STRIP_HEIGHT);
    let toggle = Message::ToggleMaximize(Window::Notes);
    let bar = frame::bar(bar, Message::DragWindow(Window::Notes), Some(toggle));
    let heading = text(t!("Patch Notes for {name}", name = notes.name)).size(14).font(bold());
    let content = column![
        container(heading).padding(Padding::ZERO.top(top::STRIP_HEIGHT / 2.0).bottom(14)),
        container(Space::new().width(Fill).height(1)).style(theme::hairline),
        web::notes(notes),
    ]
    .padding(Padding::ZERO.horizontal(16).bottom(6));
    let corner = if notes.maximized { 0.0 } else { theme::CORNER };
    let window = container(stack![content, bar])
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(corner), theme::notes));
    if notes.maximized { window.into() } else { frame::resizable(window, Message::ResizeNotes) }
}

/// A turning ring around openbnet's icon.
fn logging_in<'a>(spins: u32) -> Element<'a, Message> {
    let mark = icons::own_busy(56, spins);
    let words = text(t!("Logging in")).size(14).color(theme::TEXT);
    let content = column![mark, words].spacing(14).align_x(Alignment::Center);
    // In the middle of the window rather than of what is below its bar.
    center(content).padding(Padding::ZERO.bottom(top::STRIP_HEIGHT)).into()
}

fn login_choice(login: &Login) -> Element<'_, Message> {
    let heading = |label| text(label).size(20).font(bold()).color(theme::TEXT);
    let quit = || wide_button(t!("Quit"), theme::secondary).on_press(Message::Quit);

    let content: Element<'_, Message> = match login {
        Login::Checking => space().into(),
        Login::CheckFailed { error } => column![
            heading(t!("Could not log in")),
            text(error).size(14).color(theme::ERROR),
            body_text(
                t!("OpenBattlenet could not check your saved sign-in. Check your \
                 internet connection and try again."),
            ),
            space().height(4),
            wide_button(t!("Try again"), theme::primary).on_press(Message::Retry),
            wide_button(t!("Sign in again"), theme::secondary).on_press(Message::SignInAgain),
            quit(),
        ]
        .spacing(12)
        .into(),
        Login::Unavailable { reason } => column![
            heading(t!("Sign in to Battle.net")),
            text(t!("OpenBattlenet's own sign-in window could not be opened."))
                .size(14)
                .color(theme::TEXT_SOFT),
            text(reason).size(12).color(theme::TEXT_MUTED),
            body_text(
                t!("You can sign in with your web browser instead. It opens the \
                 official Battle.net page in a separate temporary profile. \
                 OpenBattlenet never sees your password; it keeps only the \
                 resulting session."),
            ),
            body_text(
                t!("Your password manager is not in that profile, but you can \
                 copy your password from it and paste it into the page."),
            ),
            space().height(4),
            wide_button(t!("Sign in with your browser"), theme::primary)
                .on_press(Message::UseBrowser),
            quit(),
        ]
        .spacing(12)
        .into(),
        Login::Waiting { cancelling, .. } => column![
            heading(t!("Waiting for sign-in in your browser…")),
            body_text(
                t!("Finish signing in on the Battle.net page in your browser. \
                 The browser window closes by itself when you are done."),
            ),
            space().height(4),
            wide_button(
                if *cancelling { t!("Cancelling…") } else { t!("Cancel") },
                theme::secondary,
            )
            .on_press_maybe((!cancelling).then_some(Message::CancelSignIn)),
        ]
        .spacing(12)
        .into(),
        Login::Failed { error } => column![
            heading(t!("Could not sign in")),
            text(t!("Sign-in failed: {error}", error = in_language(error)))
                .size(14)
                .color(theme::ERROR),
            body_text(
                t!("Try again to open the sign-in window once more. OpenBattlenet does \
                 not read or store your password; it keeps only the session \
                 that results from signing in."),
            ),
            space().height(4),
            wide_button(t!("Try again"), theme::primary).on_press(Message::Retry),
            quit(),
        ]
        .spacing(12)
        .into(),
    };

    let name = row![
        icons::own(34),
        text("OpenBattlenet").size(22).font(bold()).color(theme::TEXT),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    container(
        column![
            container(name).width(Fill).align_x(Alignment::Center),
            space().height(8),
            container(content).padding(22).width(Fill).style(theme::card),
            space::vertical(),
            container(
                text(t!("Unofficial client, not affiliated with Blizzard Entertainment"))
                    .size(11)
                    .color(theme::TEXT_MUTED),
            )
            .width(Fill)
            .align_x(Alignment::Center),
        ]
        .spacing(20)
        .height(Fill),
    )
    .padding(Padding::new(24.0).top(8))
    .width(Fill)
    .height(Fill)
    .into()
}

/// Under content of Blizzard's: whose it is, as its API terms ask for,
/// without a claim to belong to it. Not in the official client.
fn source_credit<'a>() -> Element<'a, Message> {
    let words = t!("Data, artwork and news from Blizzard Entertainment. OpenBattlenet is not \
                 affiliated with or endorsed by Blizzard.");
    text(words).size(11).color(theme::TEXT_MUTED).into()
}

#[cfg(test)]
mod snapshot_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn the_keyring_error_is_the_account_crates() {
        assert_eq!(super::NO_KEYRING, openbnet_account::Error::NoKeyring.to_string());
        assert_eq!(super::in_language("other"), "other");
    }
}
