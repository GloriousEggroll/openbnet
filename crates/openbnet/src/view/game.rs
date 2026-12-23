// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of one game: its art and logo, the controls to start it, and
//! the publisher's news about it.

use iced::border::Radius;
use iced::widget::{
    Space, Stack, button, center, column, container, keyed_column, mouse_area, opaque,
    responsive, row, scrollable, space, stack, svg, text, tooltip,
};
use iced::{Alignment, ContentFit, Element, Fill, Padding, Shrink, Size};
use openbnet_content::{
    Card, CardAction, Code, HomeCard, ImageRef, Link, Page, Starter, StarterAction, Target,
};
use openbnet_core::catalog::Title;
use openbnet_core::ribbit::Region;

use super::home::{game_line, sideways};
use super::downloads::below_button;
use super::icons::{Icon, icon};
use super::{
    bold, caption, menu, menu_item, menu_of, picture, press_message, retry, rounded_picture,
    semibold, tip,
};
use openbnet_core::classic;
use crate::app::{self, App, Menu, Message, Page as ShownPage, WebPage};
use crate::model::Launching;
use crate::downloads::Kind;
use crate::home;
use crate::look;
use crate::media::{Key, Picture, Slot};
use crate::model::{self, Installed, MenuEntry, Press};
use crate::news::{self, More, News, Turn};
use crate::popup::{Width, popup};
use crate::slides::slides;
use crate::{strip, theme};

/// The controls, and their distance from the window's edge.
const LEFT_WIDTH: f32 = 228.0;
const MARGIN: f32 = 30.0;
const RATING_MARGIN: f32 = 10.0;
/// The logo fills the space left of the news; the publisher's files have a
/// wide transparent margin.
const LOGO: (f32, f32) = (LEFT_WIDTH + 2.0 * MARGIN, 260.0);
const CONTROL_HEIGHT: f32 = 27.0;
const PLAY_HEIGHT: f32 = 47.0;
const REGIONS_WIDTH: f32 = 120.0;

pub fn page(app: &App) -> Element<'_, Message> {
    if look::is_own() {
        return under_band(app);
    }
    // The age rating is closer to the window's edge.
    let is_rated = app.rating().is_some() && app.web_page().is_some();
    let left = if is_rated { RATING_MARGIN } else { MARGIN };
    let controls = container(controls(app, app.title))
        .width(LEFT_WIDTH + MARGIN)
        .height(Fill)
        .padding(Padding::ZERO.left(left).bottom(14))
        .align_y(Alignment::End);
    let left = stack![logo(app), controls].width(LOGO.0).height(Fill);
    let news = beside_controls(app);
    let foreground = row![left, news].width(Fill).height(Fill);

    stack![art(app), foreground].width(Fill).height(Fill).into()
}

/// The publisher's web page about the game, or the news about it.
fn beside_controls(app: &App) -> Element<'_, Message> {
    let own = look::is_own();
    match app.web_page() {
        Some(page) => {
            let alert = app.alert().map(|words| {
                let line = responsive(move |size| alert(words, size.width));
                container(line).height(48).padding(Padding::ZERO.right(14).left(14))
            });
            container(column![alert, super::web::page(app, page)])
                .padding(Padding::ZERO.top(if own { 0 } else { 12 }).right(if own { 0 } else { 4 }))
                .into()
        }
        None if app.is_finding_out() => {
            center(text(t!("Loading…")).size(13).color(theme::TEXT_MUTED)).into()
        }
        None => container(responsive(|size| right(app, size)))
            .padding(Padding::ZERO.top(12).right(18).bottom(14).left(if own { 24 } else { 4 }))
            .into(),
    }
}

/// openbnet's own layout: the art and the logo in a band across the page,
/// under it a bar with the controls, and under that the news.
fn under_band(app: &App) -> Element<'_, Message> {
    responsive(move |page| {
        let height = (page.height * 0.32).clamp(160.0, 280.0);
        column![band(app, page.width, height), action_bar(app), beside_controls(app)].into()
    })
    .into()
}

/// The art at the left, where the publisher's is drawn to be, with the logo
/// in the middle of what it leaves free.
fn band(app: &App, band_width: f32, height: f32) -> Element<'_, Message> {
    let accent = theme::accent(app.title);
    let edge = theme::band_at(accent, height / band_width);
    // Over the pixel a picture without a fade of its own can draw past its
    // box: see below.
    let seam = is_shop_page(app).then(|| {
        let strip = container(space()).width(3).height(Fill);
        let strip =
            strip.style(move |_: &iced::Theme| container::Style::default().background(edge));
        row![space().width(height - 1.0), strip]
    });
    let (art, width): (Element<'_, Message>, f32) = match shown(app, app.art(), Slot::Band) {
        // The shop's picture is of the whole scene, and does not fade: as
        // much of its middle as the publisher's art shows of a character.
        Some(art) if is_shop_page(app) => {
            // Not the first layer, as only the others are clipped by every
            // renderer: see [`art`].
            let art = stack![
                space(),
                picture(art, ContentFit::Cover, 1.0),
                // Into the band's colour where the picture ends.
                blank(theme::fade_into(edge)),
            ]
            .width(height)
            .height(height)
            .clip(true);
            (art.into(), height)
        }
        Some(art) => {
            let shape = match art {
                Picture::Raster { width, height, .. } => *width as f32 / *height as f32,
                Picture::Vector { .. } => 1.6,
            };
            let width = height * shape.clamp(1.0, 2.2);
            (container(picture(art, ContentFit::Cover, 1.0)).width(width).height(height).into(), width)
        }
        None => (blank(theme::hero(accent)), height),
    };
    // The publisher's logos have room around them; those of the shop's
    // pages do not.
    let (logo_width, logo_height) =
        if is_shop_page(app) { (height * 0.9, height * 0.4) } else { (height * 1.5, height) };
    let logo: Element<'_, Message> = match shown(app, app.logo(), Slot::Logo) {
        Some(logo) => container(picture(logo, ContentFit::Contain, 1.0))
            .width(logo_width)
            .height(logo_height)
            .into(),
        None => text(app.shelf.name_of(app.title)).size(32).font(bold()).into(),
    };
    // The art fades away over its last part.
    let logo = row![space().width(width * 0.66), center(logo)];
    stack![blank(theme::band(accent)), art, seam, logo].width(Fill).height(height).into()
}

/// The controls beside each other: what to play, then Play.
fn action_bar(app: &App) -> Element<'_, Message> {
    const PLAY_WIDTH: f32 = LEFT_WIDTH;
    let starter = app.starter().filter(|_| app.web_page().is_some());
    let (note, left, play): (_, Element<'_, Message>, Element<'_, Message>) = match starter {
        Some(starter) => {
            let left = match app.is_out(app.product()) {
                true => status(app),
                false => rating(app).unwrap_or_else(|| space().into()),
            };
            (None, left, starter_items(app, starter).into())
        }
        None => {
            let licenses = app.licenses();
            let version = has_version_menu(app, app.title).then(|| version_picker(app, app.title));
            let account = license_picker(app, app.title, &licenses);
            let is_picked = account.is_some() && !app.signs_in(app.product());
            // One alone is as wide as each of two.
            let rest = (version.is_none() || account.is_none()).then(space::horizontal);
            let pickers = row![version, account, rest].spacing(10);
            let has_pickers = has_version_menu(app, app.title) || !licenses.is_empty();
            let left = column![
                has_pickers.then_some(pickers),
                is_picked.then(license_note),
                status(app),
                needs_key(app).then(|| cd_key(11)),
            ]
            .spacing(7);
            let play = column![game_pass_line(app), play(app)].spacing(7);
            (sign_in_note(app), left.into(), play.into())
        }
    };
    let controls = row![container(left).width(Fill), container(play).width(PLAY_WIDTH)]
        .spacing(20)
        .align_y(Alignment::Center);
    container(column![note, controls].spacing(10))
        .width(Fill)
        .padding([13, 24])
        .style(theme::action_bar)
        .into()
}

pub fn shown<'a>(app: &'a App, image: &Option<ImageRef>, slot: Slot) -> Option<&'a Picture> {
    let image = image.clone()?;
    app.gallery.get(&Key { image, slot })
}

/// Size of the art, in the publisher's proportions.
const ART: (f32, f32) = (500.0, 651.0);

/// The art behind the page, dissolving into it towards the right and the
/// bottom.
fn art(app: &App) -> Element<'_, Message> {
    // The page ends in the window's bottom left corner.
    let corner = Radius::default().bottom_left(app.page_corner());
    let background = shown(app, app.art(), Slot::Background);
    let Some(background) = background else {
        let accent = theme::accent(app.title);
        return stack![
            blank(theme::rounded(corner, theme::hero(accent))),
            blank(theme::rounded(corner, theme::fade_bottom)),
        ]
        .into();
    };
    responsive(move |page| {
        let height = ART.1.min(page.height);
        let corner = if height < page.height { Radius::default() } else { corner };
        // The picture is not the first layer because only the others are
        // clipped by every renderer.
        stack![
            space(),
            rounded_picture(background, ContentFit::Cover, 1.0, corner),
            blank(theme::rounded(corner, theme::fade_right)),
            blank(theme::rounded(corner, theme::fade_bottom)),
        ]
        .width(ART.0)
        .height(height)
        .clip(true)
        .into()
    })
    .into()
}

/// An empty area with a style.
pub fn blank<'a>(style: impl Fn(&iced::Theme) -> container::Style + 'a) -> Element<'a, Message> {
    container(space()).width(Fill).height(Fill).style(style).into()
}

fn logo(app: &App) -> Element<'_, Message> {
    let logo = shown(app, app.logo(), Slot::Logo);
    let content = match logo {
        // As large as the publisher's look, with the room they have in them.
        Some(logo) if is_shop_page(app) => center(
            container(picture(logo, ContentFit::Contain, 1.0))
                .width(LOGO.0 * 0.8)
                .height(LOGO.1 * 0.4),
        )
        .into(),
        Some(logo) => picture(logo, ContentFit::Contain, 1.0),
        None => center(
            text(app.shelf.name_of(app.title))
                .size(30)
                .font(bold())
                .align_x(Alignment::Center),
        )
        .padding([0.0, MARGIN])
        .into(),
    };
    container(content).width(LOGO.0).height(LOGO.1).into()
}

/// Version, account and Play, with what is known about the installation.
fn controls<'a>(app: &'a App, title: &'static Title) -> Element<'a, Message> {
    if let Some(starter) = app.starter().filter(|_| app.web_page().is_some()) {
        return starter_controls(app, starter);
    }
    let licenses = app.licenses();
    let mut panel = column![].spacing(7);

    if let Some(note) = sign_in_note(app) {
        panel = panel.push(container(note).padding(Padding::ZERO.bottom(8)));
    }
    let has_versions = has_version_menu(app, title);
    if let Some(heading) = model::picker_heading(has_versions, !licenses.is_empty()) {
        panel = panel.push(caption(heading).color(theme::TEXT_SOFT));
    }
    if has_versions {
        panel = panel.push(version_picker(app, title));
    }
    if let Some(picker) = license_picker(app, title, &licenses) {
        panel = panel.push(picker);
        if !app.signs_in(app.product()) {
            panel = panel.push(license_note());
        }
    }
    panel = panel.push(game_pass_line(app));
    panel = panel.push(play(app));
    panel = panel.push(status(app));
    if needs_key(app) {
        panel = panel.push(cd_key(11));
    }
    panel.into()
}

/// "Included with Xbox Game Pass" above Play, for a game the account has only
/// through it, like the official client: with Xbox Game Pass's logo as
/// Battle.net serves it, and in words until that is there.
fn game_pass_line<'a>(app: &App) -> Option<Element<'a, Message>> {
    if !app.shows_game_pass(app.product()) {
        return None;
    }
    let info = icon(Icon::Info, 13, theme::TEXT_SOFT);
    let why = t!("Included with Xbox Game Pass. Playing it needs an active membership on the account.");
    let info = tip(info, Some(why.to_owned()), tooltip::Position::Top);
    let words = |words: &str| text(words.to_owned()).size(12).color(theme::TEXT_SOFT);
    let logo = ImageRef::Web { url: openbnet_content::GAME_PASS_LOGO.to_owned() };
    let line = match shown(app, &Some(logo), Slot::Mark) {
        Some(Picture::Vector { handle, .. }) => {
            // Where the logo goes in the words, which differs by language.
            let template = t!("Included with {logo}");
            let (before, after) = template.split_once("{logo}").unwrap_or((template, ""));
            let logo = svg(handle.clone())
                .width(LOGO_HEIGHT * 189.0 / 32.0)
                .height(LOGO_HEIGHT)
                .style(|_, _| svg::Style { color: Some(theme::TEXT_SOFT.get()) });
            let before = (!before.trim().is_empty()).then(|| words(before.trim()));
            let after = (!after.trim().is_empty()).then(|| words(after.trim()));
            row![before, logo, after].spacing(5).align_y(Alignment::Center)
        }
        _ => row![words(t!("Included with Xbox Game Pass"))],
    };
    Some(row![line, info].spacing(6).align_y(Alignment::Center).into())
}

/// The height of Xbox Game Pass's logo in its line: that of the capitals of
/// the words beside it, a little more.
const LOGO_HEIGHT: f32 = 11.0;

/// The game's auto-login tag, and what it means now. `None` for a game
/// that was not tested, while openbnet cannot tell whether Play signs it in.
fn sign_in_note<'a>(app: &App) -> Option<Element<'a, Message>> {
    use model::AutoLogin;
    let product = app.product();
    let kind = model::auto_login(product)
        .or_else(|| app.could_sign_in(product).then_some(AutoLogin::Optional))?;
    let tag = match kind {
        AutoLogin::Required => t!("Auto-login: Required"),
        AutoLogin::Optional => t!("Auto-login: Optional"),
        AutoLogin::Classic | AutoLogin::SinglePlayer => t!("Auto-login: Not used"),
        AutoLogin::Ricochet => t!("Not compatible: Ricochet Anti-Cheat"),
    };
    let signs_in = matches!(kind, AutoLogin::Required | AutoLogin::Optional);
    let (mark, words) = if !signs_in {
        let words = match kind {
            AutoLogin::Classic => t!("Auto-login does not work with classic Battle.net games. Login in-game with a classic Battle.net account, which is separate from your Battle.net account. You can create a new account in-game."),
            AutoLogin::SinglePlayer => t!("A single-player game: there is nothing to sign in to."),
            _ => t!("This game uses Ricochet, Activision's anti-cheat, which does not run on Linux. It cannot be installed."),
        };
        (if kind == AutoLogin::Ricochet { Mark::No } else { Mark::NotUsed }, Some(words))
    } else if !app.could_sign_in(product) {
        (Mark::No, None)
    } else if !app.settings.client.online_services {
        let words = match kind {
            AutoLogin::Required => t!("This game has no offline mode. Turn on Battle.net services in Settings, so that OpenBattlenet can sign you in."),
            _ => t!("Log in in-game with your Battle.net account, or turn on Battle.net services in Settings to be signed in when you press Play."),
        };
        (Mark::No, Some(words))
    } else if app.signed_in_elsewhere {
        (Mark::No, Some(t!("OpenBattlenet cannot sign you in to this game while you are offline. Go online first, or log in in-game with your Battle.net account.")))
    } else {
        let words = match kind {
            AutoLogin::Required => t!("OpenBattlenet signs you in when you press Play. This game has no offline mode."),
            _ => t!("OpenBattlenet signs you in when you press Play. You can also log in in-game."),
        };
        (Mark::Yes, Some(words))
    };
    let soft = |words| text(words).size(12).color(theme::TEXT_SOFT);
    let mut note = column![auto_login(mark, tag)].spacing(6);
    if let Some(words) = words {
        note = note.push(soft(words));
    }
    Some(note.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Yes,
    No,
    NotUsed,
}

/// A small box, ticked, crossed out or struck through, and the tag. Not to
/// be pressed.
fn auto_login<'a>(mark: Mark, words: &'static str) -> Element<'a, Message> {
    const SIZE: f32 = 15.0;
    let (inside, color): (Element<'a, Message>, _) = match mark {
        Mark::Yes => (icon(Icon::Check, 11, theme::ONLINE), theme::ONLINE),
        Mark::No => (icon(Icon::Close, 11, theme::ERROR), theme::ERROR),
        Mark::NotUsed => {
            (text("/").size(12).font(semibold()).color(theme::TEXT).into(), theme::TEXT)
        }
    };
    let mark = center(inside).width(SIZE).height(SIZE).style(move |_| {
        let border = iced::Border { color: color.into(), width: 1.0, radius: Radius::new(3) };
        container::Style { border, ..Default::default() }
    });
    let words = text(words).size(12).font(semibold()).color(theme::TEXT).width(Fill);
    row![mark, words].spacing(7).align_y(iced::Alignment::Center).into()
}

/// The account's games to choose from, where it has the game more than once.
fn license_picker<'a>(
    app: &'a App,
    title: &'static Title,
    licenses: &[&openbnet_account::License],
) -> Option<Element<'a, Message>> {
    let selected = app.selected_license(app.product(), licenses)?;
    let entries = licenses
        .iter()
        .map(|license| MenuEntry::Item {
            label: model::license_label(title, license),
            selected: license.key == selected.key,
            value: Message::SelectLicense(license.key.clone()),
        })
        .collect();
    Some(dropdown(app, Menu::License, model::license_label(title, selected), entries))
}

/// For a game that asks for the account itself.
fn license_note<'a>() -> Element<'a, Message> {
    text(crate::tr::text(model::LICENSE_NOTE))
        .size(10)
        .color(theme::TEXT_MUTED)
        .wrapping(text::Wrapping::None)
        .into()
}

/// Whether the page is made from the shop's, as that of a game with a CD key:
/// its pictures are not drawn for the client.
fn is_shop_page(app: &App) -> bool {
    classic::find(app.product()).is_some()
}

/// Whether the game asks for a CD key before it can be installed.
fn needs_key(app: &App) -> bool {
    classic::find(app.product()).is_some()
        && !matches!(app.current_install(), Some(Installed::Present { .. }))
        && app.has_classic(app.product()) != Some(true)
}

/// Says that a game asks for a CD key, with a link to the account's.
pub fn cd_key<'a>(size: u32) -> Element<'a, Message> {
    let page = Target::Url(classic::KEYS_PAGE.to_owned());
    row![
        text(t!("You need a CD key.")).size(size).color(theme::TEXT_SOFT),
        button(text(t!("Show my keys")).size(size))
            .padding(0)
            .style(theme::strong_link)
            .on_press(Message::Follow(page)),
    ]
    .spacing(6)
    .into()
}

/// What the publisher offers to those without the game. The shop's page
/// beside it has the button to buy it.
fn starter_controls<'a>(app: &'a App, starter: &'a Starter) -> Element<'a, Message> {
    let aside = if app.rating().is_some() { MARGIN - RATING_MARGIN } else { 0.0 };
    let items = container(starter_items(app, starter)).padding(Padding::ZERO.left(aside));
    let below = match app.is_out(app.product()) {
        true => Some(status(app)),
        false => rating(app),
    };
    column![items, below].spacing(9).into()
}

fn starter_items<'a>(app: &'a App, starter: &'a Starter) -> iced::widget::Column<'a, Message> {
    let mut items = column![].spacing(9).align_x(Alignment::Center).width(Fill);
    for item in &starter.items {
        let (message, leaves) = match &item.action {
            StarterAction::Install if app.is_out(app.product()) => {
                (Some(Message::Install(app.product())), false)
            }
            StarterAction::Install => (None, false),
            StarterAction::Open(url) => {
                (Some(Message::Follow(Target::Url(url.clone()))), !news::is_shop_url(url))
            }
            StarterAction::Show(code) => {
                (app.shelf.title_of_code(code).map(|title| Message::SelectTitle(title.id)), false)
            }
        };
        let on_button = look::is_own() && !item.is_link;
        let color = if on_button { theme::ON_ACCENT } else { theme::TEXT_SOFT };
        let outside = leaves.then(|| icon(Icon::External, 10, color));
        let size = if item.is_link { 11 } else { 16 };
        let words = text(&item.label).size(size).wrapping(text::Wrapping::None);
        let words = if item.is_link { words } else { words.font(bold()) };
        let label = row![words, outside].spacing(6).align_y(Alignment::Center);
        let item = if item.is_link {
            button(label).padding(0).style(theme::strong_link)
        } else {
            button(center(label)).width(Fill).height(PLAY_HEIGHT).padding(0).style(theme::primary)
        };
        items = items.push(item.on_press_maybe(message));
    }
    items
}

/// The age rating, at the window's edge: the board's symbol, and beside it
/// what the game contains.
fn rating(app: &App) -> Option<Element<'_, Message>> {
    const SYMBOL: (f32, f32) = (55.0, 82.0);
    let rating = app.rating()?;
    let symbol = shown(app, &Some(news::symbol(rating)), Slot::Rating)
        .map(|symbol| picture(symbol, ContentFit::Contain, 1.0));
    let symbol = container(symbol.unwrap_or_else(|| space().into()));
    let mut words = column![].spacing(5);
    for (index, group) in rating.groups.iter().enumerate() {
        let line = (index > 0).then(|| {
            container(Space::new().width(Fill).height(1)).style(theme::hairline)
        });
        let lines = group.iter().map(|word| text(word).size(10).font(semibold()).into());
        words = words.push(line).push(column(lines));
    }
    let rating = row![
        symbol.width(SYMBOL.0).height(SYMBOL.1),
        container(words).max_width(LOGO.0 - SYMBOL.0 - 30.0),
    ];
    let rating = rating.spacing(8).align_y(Alignment::Center);
    Some(container(rating).width(Fill).padding(Padding::ZERO.top(16).bottom(10)).into())
}

fn version_picker<'a>(app: &'a App, title: &'static Title) -> Element<'a, Message> {
    // The menu's own name for a version first, as the official client's
    // version menu has it.
    let name = |product: &str| {
        let shown = app.presentation(product)?;
        shown.menu_name.as_deref().or(shown.name.as_deref())
    };
    let label = model::version_label(title, app.variant(), name(app.product()));
    let published = |product: &str| app.is_published(product);
    let menu = model::version_menu(title, app.product(), name, published);
    let mut entries: Vec<MenuEntry<Message>> = menu
        .into_iter()
        .map(|entry| match entry {
            MenuEntry::Separator => MenuEntry::Separator,
            MenuEntry::Item {
                label,
                selected,
                value,
            } => MenuEntry::Item {
                label,
                selected,
                value: Message::SelectVersion(value),
            },
        })
        .collect();
    if let Some(editor) = app.installed_editor(app.product()) {
        // It has a Play and a Stop of its own, beside the game's.
        let state = app.launching.get(&model::editor_key(editor.product));
        let (label, value) = match state {
            Some(Launching::Running | Launching::Stopping) => (
                t!("Stop {editor}", editor = editor.name),
                Message::StopEditor(editor.product),
            ),
            _ => (
                t!("Launch {editor}", editor = editor.name),
                Message::StartEditor(editor.product),
            ),
        };
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Item { label, selected: false, value });
    }
    dropdown(app, Menu::Version, label, entries)
}

/// Whether the game showing has a version menu: for its versions, or for
/// the editor installed with it.
fn has_version_menu(app: &App, title: &Title) -> bool {
    title.variants.len() > 1 || app.installed_editor(app.product()).is_some()
}

/// A control showing the current choice, which opens a menu of all.
pub fn dropdown<'a>(
    app: &App,
    which: Menu,
    label: String,
    entries: Vec<MenuEntry<Message>>,
) -> Element<'a, Message> {
    let open = app.menu == Some(which);
    let control = button(
        row![
            container(text(label).size(12).wrapping(text::Wrapping::None))
                .width(Fill)
                .clip(true),
            icon(Icon::ChevronDown, 12, theme::TEXT_SOFT),
        ]
        .spacing(6)
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(CONTROL_HEIGHT)
    .padding([0, 8])
    .style(theme::control(open))
    .on_press(Message::ToggleMenu(which));
    let menu = open.then(|| menu(entries));
    popup(control, menu, Width::Anchor, Message::CloseMenu)
}

/// The big button, with the options attached to it.
fn play(app: &App) -> Element<'_, Message> {
    let installed = app.current_install();
    let primary = app.primary(app.product());
    let start = button(center(
        text(primary.label)
            // What a game sign-in says is longer.
            .size(if primary.label.len() > 16 { 13 } else { 18 })
            .font(bold())
            .wrapping(text::Wrapping::None),
    ).height(Fill))
        .width(Fill)
        .height(PLAY_HEIGHT)
        .padding(0)
        .on_press_maybe(primary.press.map(|press| press_message(press, app.product())));
    let mut actions = Vec::new();
    // An old version may still work, so openbnet does not stand in the way.
    if primary.press == Some(Press::Update) {
        actions.push((t!("Play without updating"), Message::Play(app.product())));
    }
    let stops = primary.press == Some(Press::Stop);
    if primary.press.is_some() && !stops && app.signs_in(app.product()) {
        actions.push((t!("Play without signing in"), Message::PlayWithoutLogin(app.product())));
    }
    if can_locate(app) {
        actions.push((t!("Locate the game…"), Message::Locate));
    }
    let entry = app.downloads.get(app.product());
    let is_there = matches!(installed, Some(Installed::Present { .. }));
    let anew = !is_there && primary.press.is_some() && app.installer_of(app.product()).is_some();
    if anew {
        actions.push((t!("Download again"), Message::InstallAfresh(app.product())));
    }
    if let Some(entry) = entry {
        let label = match entry.kind() {
            _ if entry.is_ahead() => t!("Cancel the download"),
            Kind::Install => t!("Cancel the installation"),
            Kind::Update => t!("Cancel the update"),
        };
        actions.push((label, Message::CancelDownload(app.product())));
    }
    if matches!(installed, Some(Installed::Present { .. })) {
        actions.push((t!("Game Settings"), Message::OpenGameSettings(app.product())));
    }
    // Looked for only while the menu is open.
    let log = (is_there && app.menu == Some(Menu::Options)).then(|| app.log()).flatten();
    if let Some(log) = log {
        actions.push((t!("View Log"), Message::OpenLog(log)));
    }
    if app.may_modify(app.product()) {
        actions.push((t!("Modify Install"), Message::Modify(app.product())));
    }
    let may_remove = app.may_remove(app.product());
    if may_remove {
        actions.push((t!("Remove Game…"), Message::AskRemove(app.product())));
    }
    // Locating a game that is not installed has a link below the button.
    let has_options = !actions.is_empty()
        && (entry.is_some() || anew || is_there || may_remove);
    let corners = Radius::default().left(2).right(if has_options { 0 } else { 2 });
    let start = start.style(theme::big_button(corners, stops));
    let hint = app.button_hint(app.product());
    let start = tip(start, hint, tooltip::Position::Top);
    if !has_options {
        return start;
    }
    let region = app.told_region();
    let entries = actions.into_iter().map(|(label, value)| {
        let entry = menu_item(label.to_owned(), false, Some(value));
        match region {
            // Over a plain entry, the list of regions closes.
            Some(_) => mouse_area(entry).on_enter(Message::RegionSubmenu(false)).into(),
            None => entry,
        }
    });
    let entries = column(entries).push(region.map(|region| regions(app, region)));
    let color = match primary.press {
        Some(Press::Stop) => theme::TEXT,
        Some(_) => theme::ON_ACCENT,
        None => theme::TEXT,
    };
    let options = button(center(icon(Icon::Gear, 17, color)))
        .width(32)
        .height(PLAY_HEIGHT)
        .padding(0)
        .style(theme::options_part(Radius::default().right(2), primary.press.is_some(), stops))
        .on_press(Message::ToggleMenu(Menu::Options));
    let options = tip(options, Some(t!("Options").to_owned()), tooltip::Position::Top);
    let open = app.menu == Some(Menu::Options);
    let menu = open.then(|| menu_of(entries));
    let options = popup(options, menu, Width::EndAligned(LEFT_WIDTH), Message::CloseMenu);
    let line = container(Space::new().width(1).height(PLAY_HEIGHT)).style(theme::part_line(stops));

    row![start, line, options].into()
}

/// The entry of the menu next to Play with the regions to choose from, for
/// the games that have them.
fn regions(app: &App, chosen: Region) -> Element<'_, Message> {
    let label = t!("Region: {region}", region = model::region_name(chosen));
    let entry = button(
        row![
            text(label).size(12).wrapping(text::Wrapping::None).width(Fill),
            icon(Icon::ChevronRight, 9, theme::TEXT_SOFT),
        ]
        .height(Fill)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .height(24)
    // As far in as the other entries, which have room for a mark.
    .padding(Padding::ZERO.left(8).right(8))
    .style(theme::menu_item(false))
    .on_press(Message::RegionSubmenu(true));
    let entry = mouse_area(entry).on_enter(Message::RegionSubmenu(true));
    let list = app.region_menu.then(|| {
        let entries = model::regions(app.product()).iter().map(|region| MenuEntry::Item {
            label: model::region_name(*region).to_owned(),
            selected: *region == chosen,
            value: Message::SelectRegion(*region),
        });
        menu(entries.collect())
    });
    popup(entry, list, Width::Right(REGIONS_WIDTH), Message::RegionSubmenu(false))
}

/// Not while a folder dialog is open or the game runs from its folder.
fn can_locate(app: &App) -> bool {
    let product = app.product();
    app.is_out(product)
        && !app.locating
        && !app.is_running(product)
        && app.downloads.get(product).is_none()
}

/// The line under the Play button.
fn status(app: &App) -> Element<'_, Message> {
    if !app.is_out(app.product()) {
        return text(t!("This game is not out yet."))
            .size(11)
            .color(theme::TEXT_SOFT)
            .into();
    }
    if app.is_signing_in(app.product()) {
        return row![
            text(t!("Use the window that opens.")).size(11).color(theme::TEXT_SOFT),
            button(text(t!("Cancel")).size(11))
                .padding(0)
                .style(theme::strong_link)
                .on_press(Message::CancelGameSignIn),
        ]
        .spacing(6)
        .into();
    }
    if let Some(entry) = app.downloads.get(app.product()) {
        return below_button(app, entry, app.product(), LEFT_WIDTH);
    }
    match app.current_install() {
        Some(Installed::Present { version, .. }) => {
            let words = |words: String| {
                text(words).size(11).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None)
            };
            let version = words(t!("Version: {version}", version = version));
            match app.told_region().map(model::region_name) {
                Some(region) => row![
                    words(t!("Region: {region}", region = region)),
                    container(Space::new().width(1).height(11)).style(theme::hairline),
                    version,
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                None => version.into(),
            }
        }
        // Empty, but as high as the line about to come.
        Some(Installed::Checking) => text(" ").size(11).into(),
        // Like the official client, which asks only those who have the game.
        Some(Installed::Missing { .. }) | None if app.starter().is_some() => {
            rating(app).unwrap_or_else(|| space().into())
        }
        Some(Installed::Missing { .. }) | None => {
            let label = if app.locating { t!("Locating…") } else { t!("Locate the game.") };
            row![
                text(t!("Already installed?")).size(11).color(theme::TEXT_SOFT),
                button(text(label).size(11))
                    .padding(0)
                    .style(theme::strong_link)
                    .on_press_maybe(can_locate(app).then_some(Message::Locate)),
            ]
            .spacing(6)
            .into()
        }
    }
}

/// The publisher's word on trouble with the game, in one line. All of it
/// shows under the pointer.
fn alert(words: &str, width: f32) -> Element<'_, Message> {
    const SIGN: f32 = 29.0;
    // As many letters as fit, by their usual width.
    let most = ((width - SIGN - 16.0) / 6.2).max(1.0) as usize;
    let line = text(strip::ellipsis(words, most)).size(12).font(semibold());
    let line = line.color(theme::ALERT_TEXT).wrapping(text::Wrapping::None);
    let sign = container(center(icon(Icon::Warning, 15, theme::ALERT_MARK)))
        .width(SIGN)
        .style(theme::alert_sign);
    let line = container(line).width(Fill).height(Fill).padding([0, 8]).clip(true);
    let bar = row![sign, line.align_y(Alignment::Center)].height(36);
    let bar = container(bar).width(width).style(theme::alert);
    let all = container(text(words).size(12)).padding([8, 12]).max_width(460).style(theme::menu);
    tooltip(bar, all, tooltip::Position::Bottom).gap(4).into()
}

/// Links, banner and cards in the space right of the controls.
fn right(app: &App, size: Size) -> Element<'_, Message> {
    let mut content = column![].spacing(12);
    // Leaves room for the scrollbar.
    let width = (size.width - 12.0).max(1.0);
    if let Some(words) = app.alert() {
        content = content.push(alert(words, width));
    }
    content = content.push(links(app));

    let message = |label: &'static str| text(label).size(13).color(theme::TEXT_MUTED);
    let body: Element<'_, Message> = match app.news() {
        News::Loading => center(message(t!("Loading news…"))).into(),
        News::Nothing => center(message(t!("There is no news for this game."))).into(),
        News::Failed => center(
            row![message(t!("Could not load news")), retry(Message::RetryNews)]
                .spacing(10)
                .align_y(Alignment::Center),
        )
        .into(),
        News::Page { page, stale } => {
            let mut news = column![].spacing(10).width(width);
            if stale {
                news = news.push(
                    row![
                        message(t!("Could not load news")).size(12),
                        retry(Message::RetryNews)
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                );
            }
            for (index, (heading, cards)) in page.features.iter().enumerate() {
                let top = if index == 0 { 0 } else { 12 };
                news = news.push(
                    container(text(heading).size(17).font(bold())).padding(Padding::ZERO.top(top)),
                );
                news = news.push(features(app, cards, width));
            }
            if !page.banners.is_empty() {
                news = news.push(banner(app, page, width));
            }
            if !page.featured.is_empty() {
                news = news.push(
                    container(text(t!("Featured")).size(17).font(bold()))
                        .padding(Padding::ZERO.top(if page.banners.is_empty() { 0 } else { 12 })),
                );
                news = news.push(cards(app, page, width));
            }
            for (index, (heading, videos)) in page.videos.iter().enumerate() {
                news = news.push(section(video_row(app, index, heading, videos, width)));
            }
            let offers = app::offers(page);
            if !offers.is_empty() {
                news = news.push(section(offer_row(app, offers, width)));
            }
            if !page.news.cards.is_empty() {
                news = news.push(section(articles(app, page, width)));
            }
            news = news.push(section(super::source_credit()));
            let list = scrollable(news.padding(Padding::ZERO.bottom(16)))
                .style(theme::scroll_bar)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(5).scroller_width(5),
                ))
                .id(app::NEWS_ID)
                .on_scroll(|view| Message::NewsScrolled(view.absolute_offset().y))
                .width(Fill)
                .height(Fill);
            // Every page starts at its top: with another key, it is another
            // list.
            let list = keyed_column([(app.product(), list.into())]).height(Fill);
            stack![list, (app.news_offset > 80.0).then(to_top)].into()
        }
    };
    content.push(body).into()
}

/// A part of the page with a heading, set off from what is above it.
fn section<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(content).padding(Padding::ZERO.top(14)).into()
}

/// The button in the corner that leads back to the top.
fn to_top<'a>() -> Element<'a, Message> {
    let button = button(center(icon(Icon::ChevronUp, 16, theme::TEXT)))
        .width(30)
        .height(30)
        .padding(0)
        .style(theme::to_top)
        .on_press(Message::NewsToTop);
    container(button)
        .width(Fill)
        .height(Fill)
        .padding(Padding::ZERO.right(34).bottom(18))
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .into()
}

/// The pictures of slides, as far as they are there, for the renderer.
pub fn to_keep<'a>(
    app: &'a App,
    images: impl Iterator<Item = (&'a Option<ImageRef>, Slot)>,
) -> Vec<iced::widget::image::Handle> {
    images
        .filter_map(|(image, slot)| match shown(app, image, slot)? {
            Picture::Raster { handle, .. } => Some(handle.clone()),
            Picture::Vector { .. } => None,
        })
        .collect()
}

/// The catalog's own icon for a link.
fn link_icon<'a>(app: &'a App, link: &Link, size: u32) -> Option<Element<'a, Message>> {
    let image = picture(shown(app, &link.icon, Slot::Icon)?, ContentFit::Contain, 1.0);
    Some(container(image).width(size).height(size).into())
}

/// Says that a link leads out of the client.
fn leaves<'a>(link: &Link) -> Option<Element<'a, Message>> {
    link.external.then(|| icon(Icon::External, 11, theme::TEXT_SOFT))
}

/// The buttons above the page; the other links are in a menu.
fn links(app: &App) -> Element<'_, Message> {
    let (shown, rest) = app.links();
    // At the right end, or in openbnet's own layout at the left.
    let mut bar = row![(!look::is_own()).then(space::horizontal)].spacing(7).height(24);
    if shown.is_empty() {
        return container(bar).into();
    }
    for link in shown {
        let color = if link.offer { theme::OFFER } else { theme::TEXT };
        let words = || {
            let words = text(&link.label).size(12).font(semibold()).color(color);
            words.wrapping(text::Wrapping::None)
        };
        let image = link_icon(app, link, 14);
        // One without an icon keeps its words.
        let bare = app.settings.icon_links && image.is_some();
        let content = if bare {
            row![image]
        } else {
            row![image, words(), leaves(link)].spacing(6)
        };
        let button = button(content.height(Fill).align_y(Alignment::Center))
            .height(Fill)
            .padding([0, if bare { 6 } else { 11 }])
            .style(theme::control(false))
            .on_press(match link.code {
                Some(_) => Message::ToggleMenu(Menu::Phone),
                None => Message::Follow(Target::Url(link.url.clone())),
            });
        if bare {
            let label = row![words(), leaves(link)].spacing(6).align_y(Alignment::Center);
            let label = container(label).padding([6, 10]).style(theme::menu);
            bar = bar.push(tooltip(button, label, tooltip::Position::Bottom).gap(4));
        } else {
            bar = bar.push(button);
        }
    }
    let open = app.menu == Some(Menu::Links);
    let more = button(center(icon(Icon::Dots, 14, theme::TEXT)))
        .width(26)
        .height(Fill)
        .padding(0)
        .style(theme::control(open))
        .on_press(Message::ToggleMenu(Menu::Links));
    let menu = open.then(|| links_menu(app, &rest));
    bar = bar.push(popup(more, menu, Width::EndAligned(170.0), Message::CloseMenu));
    container(bar).padding(Padding::ZERO.right(12)).into()
}

/// Over the window: a picture to scan with a phone.
pub fn phone<'a>(app: &'a App, code: &'a Code) -> Element<'a, Message> {
    let scrim = container(space())
        .width(Fill)
        .height(Fill)
        .style(theme::rounded(Radius::new(app.corner()), theme::scrim));
    let scrim = opaque(mouse_area(scrim).on_press(Message::CloseMenu));
    let close = button(center(icon(Icon::Close, 12, theme::TEXT_SOFT)))
        .width(26)
        .height(26)
        .padding(0)
        .style(theme::window_button)
        .on_press(Message::CloseMenu);
    let image = shown(app, &Some(code.image.clone()), Slot::Logo)
        .map(|image| picture(image, ContentFit::Contain, 1.0));
    let content = column![
        row![text(t!("Mobile Game")).size(16).font(bold()).width(Fill), close]
            .align_y(Alignment::Center),
        container(image.unwrap_or_else(|| space().into())).width(200).height(200),
        text(&code.text).size(12).color(theme::TEXT_SOFT).align_x(Alignment::Center),
    ]
    .spacing(16)
    .align_x(Alignment::Center);
    let card = opaque(container(content).width(320).padding(20).style(theme::menu));
    stack![scrim, center(card)].into()
}

fn links_menu<'a>(app: &'a App, rest: &[&'a Link]) -> Element<'a, Message> {
    let entry = |image: Option<Element<'a, Message>>, label: &'a str, end, message| {
        button(
            row![
                container(image.unwrap_or_else(|| space().into())).center_x(18),
                text(label).size(12).wrapping(text::Wrapping::None),
                space::horizontal(),
                end,
            ]
            .spacing(6)
            .height(Fill)
            .align_y(Alignment::Center),
        )
        .width(Fill)
        .height(27)
        .padding([0, 7])
        .style(theme::menu_item(false))
        .on_press(message)
    };
    let mut entries = column![].spacing(2);
    for link in rest {
        let follow = Message::Follow(Target::Url(link.url.clone()));
        entries = entries.push(entry(link_icon(app, link, 14), &link.label, leaves(link), follow));
    }
    if !rest.is_empty() {
        let line = container(Space::new().width(Fill).height(1)).style(theme::hairline);
        entries = entries.push(container(line).padding([5, 0]));
    }
    let (eye, label) = if app.settings.icon_links {
        (Icon::Eye, t!("Show Icons & Text"))
    } else {
        (Icon::EyeOff, t!("Show Icons Only"))
    };
    let eye = icon(eye, 15, theme::TEXT);
    entries = entries.push(entry(Some(eye), label, None, Message::ToggleIconLinks));
    container(entries.padding(7)).width(Fill).style(theme::menu).into()
}

fn banner<'a>(app: &'a App, page: &'a Page, width: f32) -> Element<'a, Message> {
    let count = page.banners.len();
    // The proportions of the official page, for which the pictures are made.
    let height = (width / 2.985).clamp(200.0, 400.0);
    let corners = Radius::new(theme::picture_round());
    let slide = |index: usize| -> Element<'a, Message> {
        let card = &page.banners[index];
        let text_width = width * if width < NARROW { 0.72 } else { 0.62 };
        if card.video {
            return video_banner(app, card, width, height);
        }
        // The blank shows until the picture is there.
        stack![
            blank(theme::rounded(corners, theme::banner_blank(theme::accent(app.title)))),
            shown(app, &card.image, Slot::Banner)
                .map(|image| rounded_picture(image, ContentFit::Cover, 1.0, corners)),
            blank(theme::rounded(corners, theme::banner_shade)),
            container(banner_text(app, card, width))
                .width(text_width)
                .height(Fill)
                .align_x(look::pick(Alignment::Start, Alignment::Center))
                .align_y(Alignment::Center),
        ]
        .width(Fill)
        .height(height)
        .clip(true)
        .into()
    };
    let images = page.banners.iter().flat_map(|card| {
        [(&card.image, Slot::Banner), (&card.logo, Slot::BannerLogo)]
    });
    let mut slides = slides(slide(app.carousel.current(count)), to_keep(app, images));
    let leaving = app.leaving.filter(|leaving| leaving.index < count);
    if let Some(leaving) = leaving {
        slides = slides.pushing(slide(leaving.index), leaving, Message::BannerArrived);
    }
    // Until another banner has taken its place.
    let current = leaving.map_or(app.carousel.current(count), |leaving| leaving.index);
    let mut layers = stack![slides].width(Fill).height(height);
    if count > 1 && app.carousel.hovered {
        let arrow = |symbol, turn| {
            button(center(icon(symbol, 12, theme::TEXT)))
                .width(24)
                .height(52)
                .padding(0)
                .style(theme::banner_arrow)
                .on_press(Message::Turn(turn))
        };
        layers = layers.push(
            row![
                arrow(Icon::ChevronLeft, Turn::Previous),
                space::horizontal(),
                arrow(Icon::ChevronRight, Turn::Next),
            ]
            .height(Fill)
            .padding([0, 16])
            .align_y(Alignment::Center),
        );
    }
    let area = mouse_area(layers)
        .on_enter(Message::Turn(Turn::Hover(true)))
        .on_exit(Message::Turn(Turn::Hover(false)));
    if count < 2 {
        return area.into();
    }

    let symbol = if app.carousel.paused { Icon::Play } else { Icon::Pause };
    let mut dashes = row![
        button(icon(symbol, 12, theme::TEXT_SOFT))
            .padding(4)
            .style(theme::link)
            .on_press(Message::Turn(Turn::TogglePause)),
        space().width(8),
    ]
    .align_y(Alignment::Center);
    // Narrower when there are many, so they always fit.
    let length = ((width - 60.0) / count as f32 - 7.0).clamp(4.0, 26.0);
    for index in 0..count {
        dashes = dashes.push(
            button(container(Space::new().width(length).height(4)).style(theme::dash(
                index == current,
            )))
            .padding([8.0, 3.5])
            .style(theme::link)
            .on_press(Message::Turn(Turn::To(index))),
        );
    }
    column![
        area,
        container(dashes).width(Fill).align_x(Alignment::Center),
    ]
    .spacing(6)
    .into()
}

/// A video: its picture on the left, and beside it what it is, with a button
/// to watch it.
fn video_banner<'a>(app: &'a App, card: &'a Card, width: f32, height: f32) -> Element<'a, Message> {
    let narrow = width < NARROW;
    let picture_width = (height * 16.0 / 9.0).min(width * 0.62);
    let picture = stack![
        blank(theme::banner_blank(theme::accent(app.title))),
        shown(app, &card.image, Slot::Banner).map(|image| picture(image, ContentFit::Cover, 1.0)),
    ]
    .width(picture_width)
    .height(Fill)
    .clip(true);
    let mut words = column![].spacing(if narrow { 5 } else { 8 });
    if let Some(category) = &card.category {
        let category = text(category.to_uppercase()).size(10).font(semibold());
        words = words.push(category.color(theme::TEXT_SOFT));
    }
    words = words.push(text(card.title.trim()).size(if narrow { 13 } else { 15 }).font(bold()));
    if !card.summary.is_empty() && !narrow {
        words = words.push(text(&card.summary).size(11).color(theme::TEXT_SOFT));
    }
    let watch = news::banner_buttons(&app.shelf, card).into_iter().next().map(|action| {
        let label = row![
            icon(Icon::Play, 11, theme::TEXT),
            text(&action.label).size(12).font(semibold()).wrapping(text::Wrapping::None),
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        button(center(label))
            .width(Fill)
            .height(32)
            .padding(0)
            .style(theme::banner_button)
            .on_press(Message::Follow(action.target.clone()))
    });
    let side = column![container(words).height(Fill).clip(true), watch]
        .spacing(10)
        .padding(if narrow { 14 } else { 22 });
    let side = container(side).width(Fill).height(Fill).style(theme::panel_card);
    row![picture, side].width(Fill).height(height).into()
}

/// Banners narrower than this set their text tighter.
const NARROW: f32 = 560.0;

fn banner_text<'a>(app: &'a App, card: &'a Card, width: f32) -> Element<'a, Message> {
    let narrow = width < NARROW;
    let align = look::pick(Alignment::Start, Alignment::Center);
    let (margin, logo_size) = if narrow {
        (24, (120, 62))
    } else {
        (46, (150, 86))
    };
    let mut content = column![]
        .spacing(if narrow { 8 } else { 12 })
        .padding([0, margin])
        .align_x(align);
    if let Some(logo) = shown(app, &card.logo, Slot::BannerLogo) {
        content = content.push(
            container(picture(logo, ContentFit::Contain, 1.0))
                .width(logo_size.0)
                .height(logo_size.1),
        );
    } else if let Some(category) = &card.category {
        content = content.push(
            text(category.to_uppercase())
                .size(11)
                .font(semibold())
                .color(theme::TEXT_SOFT),
        );
    }
    content = content.push(
        text(&card.title)
            .size(if narrow { 14 } else { 16 })
            .font(bold())
            .align_x(align),
    );
    if !card.summary.is_empty() {
        content = content.push(
            text(&card.summary)
                .size(if narrow { 11 } else { 12 })
                .color(theme::TEXT_SOFT)
                .align_x(align),
        );
    }
    let buttons = news::banner_buttons(&app.shelf, card);
    if !buttons.is_empty() {
        let buttons = buttons
            .into_iter()
            .enumerate()
            .map(|(index, action)| banner_button(action, index == 0, narrow));
        content = content.push(
            row(buttons)
                .spacing(if narrow { 8 } else { 12 })
                .wrap()
                .align_x(align),
        );
    }
    content.into()
}

fn banner_button(action: &CardAction, first: bool, narrow: bool) -> Element<'_, Message> {
    let label = text(&action.label)
        .size(13)
        .font(bold())
        .wrapping(text::Wrapping::None)
        .height(Fill)
        .align_y(Alignment::Center);
    let button = button(label)
        .height(34)
        .padding([0, if narrow { 14 } else { 22 }])
        .on_press(Message::Follow(action.target.clone()));
    if first {
        button.style(theme::primary).into()
    } else {
        button.style(theme::banner_button).into()
    }
}

const CARD_GAP: f32 = 13.0;
const CARD_TITLE_SIZE: f32 = 13.0;
const CARD_PADDING: (f32, f32) = (10.0, 13.0);

/// Height of the text of a card this wide, for titles of up to `lines`
/// lines under a category.
fn card_text_height(lines: usize) -> f32 {
    2.0 * CARD_PADDING.0 + 16.0 + lines as f32 * CARD_TITLE_SIZE * 1.3
}

fn cards<'a>(app: &'a App, page: &'a Page, width: f32) -> Element<'a, Message> {
    let mut rest = &page.featured[..page.featured.len().min(news::MAX_CARDS)];
    let mut rows = column![].spacing(CARD_GAP);
    for columns in news::card_rows(rest.len(), width) {
        let (cards, following) = rest.split_at(columns);
        rest = following;
        // One that is left over is as large as those above it.
        let columns = columns.max(2);
        let card_width = (width - CARD_GAP * (columns - 1) as f32) / columns as f32;
        // Bold letters are a little more than half as wide as they are high.
        let letters = (card_width - 2.0 * CARD_PADDING.1) / (CARD_TITLE_SIZE * 0.6);
        // The cards of a row are equally high.
        let lines = cards
            .iter()
            .map(|card| news::wrapped_lines(&card.title, letters as usize))
            .max()
            .unwrap_or(0)
            .clamp(2, 5);
        let height = card_text_height(lines);
        rows = rows.push(
            row(cards.iter().map(|card| news_card(app, card, card_width, height)))
                .spacing(CARD_GAP),
        );
    }
    rows.into()
}

/// The picture of a card, with the length if it is of a video.
fn thumbnail<'a>(
    app: &'a App,
    card: &'a Card,
    slot: Slot,
    width: f32,
    corners: Radius,
) -> Stack<'a, Message> {
    let mut art = stack![
        blank(theme::rounded(corners, theme::placeholder)),
        shown(app, &card.image, slot)
            .map(|image| rounded_picture(image, ContentFit::Cover, 1.0, corners)),
    ]
    .width(width)
    .height(width * 9.0 / 16.0)
    .clip(true);
    if let Some(duration) = &card.duration {
        let badge = row![
            icon(Icon::Play, 10, theme::TEXT),
            text(duration).size(11).font(semibold()),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        art = art.push(
            container(container(badge).padding([2, 8]).style(theme::duration))
                .width(Fill)
                .height(Fill)
                .padding(7)
                .align_x(Alignment::End)
                .align_y(Alignment::End),
        );
    }
    art
}

/// What a click on a card does.
fn card_message(app: &App, card: &Card) -> Option<Message> {
    news::card_target(&app.shelf, card).cloned().map(Message::Follow)
}

fn video_row<'a>(
    app: &'a App,
    index: usize,
    heading: &'a str,
    videos: &'a [Card],
    width: f32,
) -> Element<'a, Message> {
    let card_width = home::game_card_width(width);
    let now = app::unix_now();
    let cards = videos
        .iter()
        .take(news::MAX_VIDEOS)
        .map(|card| video(app, card, card_width, news::is_new(card, now)))
        .collect();
    sideways(app, app::GAME_ROWS + 1 + index, heading, None, cards, (card_width, width))
}

fn video<'a>(app: &'a App, card: &'a Card, width: f32, is_new: bool) -> Element<'a, Message> {
    let mut art = thumbnail(app, card, Slot::Tile, width, theme::picture_round().into());
    if is_new {
        let badge = text(t!("NEW")).size(9).font(semibold()).color(theme::SHOP);
        art = art.push(
            container(container(badge).padding([1, 6]).style(theme::new_badge)).padding(5),
        );
    }
    // Two lines.
    let letters = (width / (12.0 * 0.6)) as usize * 2;
    let words = column![
        text(strip::ellipsis(&card.title, letters)).size(12).font(bold()).color(theme::TEXT),
        card.views.map(|count| text(news::views(count)).size(11).color(theme::TEXT_SOFT)),
    ]
    .spacing(4);
    button(column![art, container(words).padding(Padding::ZERO.top(9)).height(62).clip(true)])
        .width(width)
        .height(Shrink)
        .padding(0)
        .style(theme::bare)
        .on_press_maybe(card_message(app, card))
        .into()
}

fn offer_row<'a>(app: &'a App, offers: &'a [HomeCard], width: f32) -> Element<'a, Message> {
    let visit = match app.shop_section() {
        Some(url) => Message::Follow(Target::Url(url)),
        None => Message::ShowPage(ShownPage::Web(WebPage::Shop)),
    };
    let card_width = home::game_card_width(width);
    let cards = offers.iter().map(|offer| offer_card(app, offer, card_width)).collect();
    sideways(app, app::GAME_ROWS, t!("Recommended"), Some(visit), cards, (card_width, width))
}

fn offer_card<'a>(app: &'a App, offer: &'a HomeCard, width: f32) -> Element<'a, Message> {
    let card = &offer.card;
    let inner = width - 2.0 * CARD_PADDING.1;
    // Two lines.
    let letters = (inner / (CARD_TITLE_SIZE * 0.6)) as usize * 2;
    // The account's own price, or what it has already, once that is known.
    let mine = app.mine.cards.get(&card.id);
    let general = card.action.as_ref().map(|action| action.label.as_str());
    let price = mine.and_then(|mine| mine.price.as_deref()).or(general);
    let label = match mine {
        Some(mine) if mine.owned => Some(t!("In Library")),
        _ => price,
    };
    let upgrade = mine.is_some_and(|mine| mine.upgrade && !mine.owned);
    let words = column![
        game_line(app, offer, inner),
        text(strip::ellipsis(&card.title, letters)).size(CARD_TITLE_SIZE).font(bold()),
        card.category.as_ref().map(|category| {
            text(category).size(10).color(theme::TEXT_SOFT).wrapping(text::Wrapping::None)
        }),
        space::vertical(),
        row![
            label.map(|label| text(label).size(13).font(semibold())),
            space::horizontal(),
            upgrade.then(|| text(t!("Upgrade")).size(11).color(theme::SHOP)),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(4);
    button(column![
        thumbnail(app, card, Slot::Tile, width, theme::picture_top()),
        container(words)
            .padding([CARD_PADDING.0, CARD_PADDING.1])
            .width(Fill)
            .height(122)
            .clip(true),
    ])
    .width(width)
    .height(Shrink)
    .padding(0)
    .style(theme::news_card)
    .on_press_maybe(card_message(app, card))
    .into()
}

/// The latest articles, one below the other.
fn articles<'a>(app: &'a App, page: &'a Page, width: f32) -> Element<'a, Message> {
    let width = width * 0.86;
    let mut list = column![text(t!("Latest News")).size(17).font(bold())].spacing(16).width(width);
    for card in &page.news.cards {
        list = list.push(article(app, card, width));
    }
    if page.news.next.is_some() {
        let more = app.more_news();
        let (label, message) = match more {
            More::Loading => (t!("Loading…"), None),
            _ => (t!("Load More"), Some(Message::LoadMoreNews)),
        };
        let failed = (more == More::Failed)
            .then(|| text(t!("Could not load more news")).size(12).color(theme::TEXT_MUTED));
        let button = button(text(label).size(13).font(bold()))
            .padding([6, 20])
            .style(theme::control(false))
            .on_press_maybe(message);
        list = list.push(
            container(column![failed, button].spacing(8).align_x(Alignment::Center))
                .width(Fill)
                .align_x(Alignment::Center),
        );
    }
    list.into()
}

fn article<'a>(app: &'a App, card: &'a Card, width: f32) -> Element<'a, Message> {
    let words = column![
        text(&card.title).size(16).font(bold()).color(theme::TEXT),
        (!card.summary.is_empty()).then(|| {
            text(strip::ellipsis(&card.summary, 600)).size(12).color(theme::TEXT_SOFT)
        }),
        card.published.map(|at| {
            container(text(news::long_date(at)).size(11).color(theme::TEXT_MUTED))
                .padding(Padding::ZERO.top(10))
        }),
    ]
    .spacing(4)
    .width(Fill);
    button(
        row![thumbnail(app, card, Slot::Tile, width / 3.0, theme::picture_round().into()), words]
            .spacing(16)
            .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding(0)
    .style(theme::bare)
    .on_press_maybe(card_message(app, card))
    .into()
}

/// The features of a game, from the shop's page of it: a picture, a name and
/// what it is about, in rows as the featured cards are.
fn features<'a>(app: &'a App, cards: &'a [Card], width: f32) -> Element<'a, Message> {
    let mut rest = cards;
    let mut rows = column![].spacing(CARD_GAP);
    for columns in news::card_rows(rest.len(), width) {
        let (row_cards, following) = rest.split_at(columns);
        rest = following;
        let columns = columns.max(2);
        let card_width = (width - CARD_GAP * (columns - 1) as f32) / columns as f32;
        let feature = |card: &'a Card| -> Element<'a, Message> {
            let words = column![
                text(&card.title).size(CARD_TITLE_SIZE).font(bold()),
                text(&card.summary).size(12).color(theme::TEXT_SOFT),
            ]
            .spacing(6);
            container(column![
                thumbnail(app, card, Slot::Card, card_width, theme::picture_top()),
                container(words).padding([CARD_PADDING.0, CARD_PADDING.1]).width(Fill),
            ])
            .width(card_width)
            .style(theme::feature_card)
            .into()
        };
        rows = rows.push(row(row_cards.iter().map(feature)).spacing(CARD_GAP));
    }
    rows.into()
}

fn news_card<'a>(
    app: &'a App,
    card: &'a Card,
    width: f32,
    text_height: f32,
) -> Element<'a, Message> {
    let mut words = column![].spacing(3);
    if let Some(category) = &card.category {
        let color = if news::is_offer(card) { theme::SHOP } else { theme::TEXT_SOFT };
        words = words.push(
            text(category.to_uppercase())
                .size(10)
                .font(semibold())
                .color(color)
                .wrapping(text::Wrapping::None),
        );
    }
    words = words.push(text(&card.title).size(CARD_TITLE_SIZE).font(bold()));

    button(column![
        thumbnail(app, card, Slot::Card, width, theme::picture_top()),
        container(words)
            .padding([CARD_PADDING.0, CARD_PADDING.1])
            .width(Fill)
            .height(text_height)
            .clip(true),
    ])
    .width(width)
    .height(Shrink)
    .padding(0)
    .style(theme::news_card)
    .on_press_maybe(card_message(app, card))
    .into()
}
