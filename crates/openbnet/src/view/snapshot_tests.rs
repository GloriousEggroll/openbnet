// SPDX-License-Identifier: GPL-3.0-or-later
//! Renders both windows headlessly for representative states.
//!
//! The renders always run, so a layout that panics fails the test. Set
//! `OPENBNET_SNAPSHOT_DIR` to also write the frames there as PNGs for
//! looking at; they are not compared against stored images, because text
//! rendering differs between machines. `OPENBNET_SNAPSHOT_LANGUAGE`, such as
//! `deDE`, draws them in another language; run only this module's tests then.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::{Event, Point, Size, mouse, window};
use iced_test::simulator::Simulator;
use openbnet_account::{Evidence, Library, License, Owned, Profile};
use openbnet_content::{self as content, Card, CardAction, Game, Home, HomeCard};
use openbnet_content::{ImageRef, Link, Presentation, Target};
use openbnet_core::ribbit::Region;
use openbnet_social::notifications::{Id, Notification};

use super::{LOGIN_SIZE, client, login};
use crate::home;
use crate::app::{self, App, Menu, Message, Page, Paths, Toast, WebPage};
use crate::backend::Presentations;
use crate::handoff::Handoff;
use crate::look::Layout;
use crate::media::{Key, Picture, Slot};
use crate::model::{AccountState, Installed, Launching, Live, Login, Phase, Tone};
use crate::news::{PageState, Turn};
use crate::notify::Notice;
use crate::settings::Settings;
use crate::shelf::{self, Collection};
use crate::theme;

/// The look to draw in: after the official client, unless
/// `OPENBNET_SNAPSHOT_LAYOUT=own` asks for openbnet's own. What these tests
/// click on is where the former has it; `own_look` has tests of the latter.
fn layout() -> Layout {
    match std::env::var("OPENBNET_SNAPSHOT_LAYOUT").as_deref() {
        Ok("own") => Layout::OpenBattlenet,
        _ => Layout::Official,
    }
}

/// With the page of the selected game, and nearly all games as favorites.
/// Battle.net's services are on, as for a user who chose them: most of what
/// is drawn here is theirs. `services_snapshots` has them off.
fn app(dir: &Path, mut settings: Settings) -> App {
    settings.client.online_services = true;
    settings.client.layout = layout();
    if let Ok(language) = std::env::var("OPENBNET_SNAPSHOT_LANGUAGE") {
        openbnet_core::locale::set(&language);
    }
    let titles = openbnet_core::catalog::TITLES.iter().take(14);
    settings.favorites = Some(titles.map(|title| title.id.to_owned()).collect());
    let mut app = App::new(
        settings,
        Paths {
            settings: dir.join("settings.json"),
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        },
    );
    app.page = Page::Game;
    // Whatever is installed here, the tabs explain themselves.
    app.shaders = Some(false);
    app
}

fn profile() -> Profile {
    Profile {
        account_id: Some(1234),
        battle_tag: Some("Example#1234".to_owned()),
    }
}

fn owned(title: Option<&str>, name: &str, status: Option<&str>, region: Option<&str>) -> Owned {
    Owned {
        title: title.map(str::to_owned),
        name: name.to_owned(),
        evidence: if title.is_some() {
            Evidence::GameAccount
        } else {
            Evidence::ClassicGame
        },
        status: status.map(str::to_owned),
        region: region.map(str::to_owned),
    }
}

/// Fictional library fetched five minutes ago.
fn library() -> Library {
    Library {
        fetched_at: app::unix_now() - 5 * 60,
        entries: vec![
            owned(Some("wow"), "World of Warcraft", Some("Active"), Some("Europe")),
            owned(Some("diablo4"), "Diablo IV", None, None),
            owned(Some("diablo2r"), "Diablo II: Resurrected", None, None),
            owned(Some("starcraft2"), "StarCraft II", None, None),
            owned(None, "Diablo II", None, None),
            owned(None, "Warcraft III: The Frozen Throne", None, None),
        ],
        skipped: Vec::new(),
        licenses: Vec::new(),
    }
}

fn signed_in() -> Option<AccountState> {
    Some(AccountState::new(profile(), Some(library())))
}

/// Just signed in: the library is still on its way, so ownership is
/// unknown.
fn library_loading() -> Option<AccountState> {
    let mut account = AccountState::new(profile(), None);
    account.begin_refresh();
    Some(account)
}

/// The Chats and Groups window as large as in the reference pictures.
const BIG_CHATS: Size = Size::new(830.0, 700.0);

fn render(app: &App, name: &str) {
    render_sized(app, name, Size::new(1280.0, 800.0));
}

fn render_sized(app: &App, name: &str, size: Size) {
    write(client(app), name, size);
}

fn render_login(state: &Login, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.spins = 9;
    write(login(&app, state), name, LOGIN_SIZE);
}

fn write(element: iced::Element<'_, Message>, name: &str, size: Size) {
    write_after(element, name, size, |_| {});
}

/// Puts the pointer somewhere and lets time pass.
fn rest_at(ui: &mut Simulator<'_, Message>, position: Point) {
    ui.point_at(position);
    ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
    let later = Instant::now() + Duration::from_secs(1);
    ui.simulate([Event::Window(window::Event::RedrawRequested(later))]);
}

/// The middle of the icon of a favorite.
fn tab_of(app: &App, id: &str) -> Point {
    let index = app.favorites().iter().position(|title| title.id == id).unwrap();
    // After the margin and the heading.
    Point::new(141.5 + shelf::TAB_WIDTH * index as f32, 90.0)
}

fn write_after(
    element: iced::Element<'_, Message>,
    name: &str,
    size: Size,
    act: impl Fn(&mut Simulator<'_, Message>),
) {
    let mut ui: Simulator<'_, Message> =
        Simulator::with_size(iced::Settings::default(), size, element);
    act(&mut ui);
    let snapshot = ui.snapshot(&theme::theme()).expect("snapshot");

    if let Some(dir) = std::env::var_os("OPENBNET_SNAPSHOT_DIR") {
        let path = PathBuf::from(dir).join(format!("{name}.png"));
        // `matches_image` writes the frame when no file exists yet.
        for stale in std::fs::read_dir(path.parent().unwrap()).into_iter().flatten().flatten() {
            if stale.file_name().to_string_lossy().starts_with(&format!("{name}-")) {
                std::fs::remove_file(stale.path()).unwrap();
            }
        }
        assert!(snapshot.matches_image(&path).expect("write snapshot"));
    }
}

fn wow_settings() -> Settings {
    Settings {
        region: Region::Eu,
        selected_title: Some("wow".to_owned()),
        ..Settings::default()
    }
}

#[test]
fn snapshots() {
    let dir = tempfile::tempdir().unwrap();

    // World of Warcraft installed, with a newer live build.
    let mut installed = app(dir.path(), wow_settings());
    installed.installs.insert(
        "wow".to_owned(),
        Installed::Present {
            root: PathBuf::from("/games/World of Warcraft"),
            version: "12.0.5.66102".to_owned(),
            unfinished: None,
        },
    );
    installed.live.insert(
        ("wow".to_owned(), Region::Eu),
        Live::Ready("12.0.7.66527".to_owned()),
    );
    installed.umu = Some(Ok("/usr/bin/umu-run (system)".to_owned()));
    installed.account = library_loading();
    render(&installed, "wow-update-available");

    // Same title, Classic variant not installed.
    let mut settings = wow_settings();
    settings
        .variants
        .insert("wow".to_owned(), "wow_classic".to_owned());
    // Migrated to the tab of its own.
    let mut classic = app(dir.path(), settings);
    assert_eq!(classic.title.id, "wow-classic");
    classic.live.insert(
        ("wow_classic".to_owned(), Region::Eu),
        Live::Ready("5.5.1.63538".to_owned()),
    );
    classic.umu = Some(Ok("bundled 1.2.9".to_owned()));
    classic.account = library_loading();
    render(&classic, "wow-classic-not-installed");

    // Single-variant title running, with a failed lookup and a banner.
    let mut running = app(
        dir.path(),
        Settings {
            selected_title: Some("diablo4".to_owned()),
            ..Settings::default()
        },
    );
    running.installs.insert(
        "fenris".to_owned(),
        Installed::Present {
            root: PathBuf::from("/games/Diablo IV"),
            version: "2.4.1.65042".to_owned(),
            unfinished: None,
        },
    );
    running.launching.insert("fenris".to_owned(), Launching::Running);
    running.live.insert(
        ("fenris".to_owned(), Region::Us),
        Live::Failed("request to https://version.example/products/fenris failed: timeout".to_owned()),
    );
    running.toasts = vec![
        Toast {
            id: 0,
            notice: Notice::about(
                "w3",
                "Warcraft III: Reforged".to_owned(),
                Tone::Warning,
                "Warcraft III: Reforged exited with status 1.",
            )
            .with_log(Some(PathBuf::from("/data/logs/warcraft3.log"))),
        },
        Toast {
            id: 1,
            notice: Notice::new(Tone::Error, "Games cannot be started: an example of an error."),
        },
    ];
    running.umu = Some(Err("internal error: task panicked".to_owned()));
    running.account = signed_in();
    render(&running, "diablo4-running");

    // The library, with its account unknown.
    let mut home = app(dir.path(), wow_settings());
    home.page = Page::Library;
    home.installs = installed.installs.clone();
    home.account = library_loading();
    render(&home, "library-loading");

    // Signed in: an owned title with its game account status and region.
    let mut owned = app(dir.path(), wow_settings());
    owned.installs = installed.installs.clone();
    owned.live = installed.live.clone();
    owned.umu = installed.umu.clone();
    owned.account = signed_in();
    render(&owned, "signed-in-owned");

    // Signed in: a title not in the library, while a refresh runs.
    let mut absent = app(
        dir.path(),
        Settings {
            selected_title: Some("warcraft3".to_owned()),
            ..Settings::default()
        },
    );
    absent.live.insert(
        ("w3".to_owned(), Region::Us),
        Live::Ready("2.0.3.23629".to_owned()),
    );
    absent.umu = installed.umu.clone();
    absent.account = signed_in();
    absent.account.as_mut().unwrap().refreshing = true;
    render(&absent, "signed-in-not-in-library");

    // Signed in: an installed free-to-play title, after a failed refresh.
    let mut free = app(
        dir.path(),
        Settings {
            selected_title: Some("overwatch".to_owned()),
            ..Settings::default()
        },
    );
    free.installs.insert(
        "pro".to_owned(),
        Installed::Present {
            root: PathBuf::from("/games/Overwatch"),
            version: "2.18.0.0.140142".to_owned(),
            unfinished: None,
        },
    );
    free.umu = installed.umu.clone();
    free.account = signed_in();
    render(&free, "signed-in-free-to-play");

    // The library of an account.
    let mut home_library = app(dir.path(), wow_settings());
    home_library.page = Page::Library;
    home_library.installs = free.installs.clone();
    home_library.installs.extend(installed.installs.clone());
    home_library.umu = installed.umu.clone();
    home_library.account = signed_in();
    render(&home_library, "library-mine");

    // Signing out: the client stays until the session is deleted.
    let mut signing_out = app(dir.path(), wow_settings());
    signing_out.installs = installed.installs.clone();
    signing_out.live = installed.live.clone();
    signing_out.umu = installed.umu.clone();
    signing_out.account = signed_in();
    signing_out.flow.phase = Phase::Client {
        signing_out: true,
    };
    render(&signing_out, "signing-out");

    // Deleting the session failed: the client stays, with a notice.
    // The session expired: the cached library stays.
    let mut expired = app(dir.path(), wow_settings());
    expired.account = signed_in();
    expired.account.as_mut().unwrap().needs_sign_in = true;
    render(&expired, "session-expired");

    let mut not_signed_out = app(dir.path(), wow_settings());
    not_signed_out.page = Page::Library;
    not_signed_out.installs = home_library.installs.clone();
    not_signed_out.umu = installed.umu.clone();
    let mut partial = library();
    partial.skipped = vec!["classic games: HTTP status 500".to_owned()];
    not_signed_out.account = Some(AccountState::new(profile(), Some(partial)));
    not_signed_out.flow.phase = Phase::Client {
        signing_out: false,
    };
    not_signed_out.toasts = vec![Toast {
        id: 0,
        notice: Notice::new(Tone::Error, "Could not sign out: Permission denied (os error 13)"),
    }];
    render(&not_signed_out, "sign-out-failed-incomplete-library");
}

#[test]
fn login_snapshots() {
    render_login(&Login::Checking, "login-checking");
    let error = "request to https://account.example/api failed: timeout".to_owned();
    render_login(&Login::CheckFailed { error }, "login-check-failed");
    let dir = tempfile::tempdir().unwrap();
    let mut settings = app(dir.path(), Settings::default());
    settings.settings_open = true;
    settings.protons = protons(&["GE-Proton11-25", "Proton 10.0"]);
    write(login(&settings, &Login::Checking), "login-settings", LOGIN_SIZE);

    let reason = "openbnet-webview was not found".to_owned();
    render_login(
        &Login::Unavailable {
            reason: reason.clone(),
        },
        "login-unavailable",
    );
    render_login(
        &Login::Waiting {
            reason: reason.clone(),
            cancelling: false,
        },
        "login-waiting",
    );
    render_login(
        &Login::Waiting {
            reason,
            cancelling: true,
        },
        "login-cancelling",
    );
    render_login(
        &Login::Failed {
            error: "request to https://account.example/oauth failed: timeout".to_owned(),
        },
        "login-failed",
    );
}

fn license(name: &str, region: &str, status: &str) -> License {
    License {
        program: "WoW".to_owned(),
        title: Some("wow".to_owned()),
        name: name.to_owned(),
        region: region.to_owned(),
        game: "Example: Example: Nightfall".to_owned(),
        status: Some(status.to_owned()),
        key: format!("{region}:{name}"),
    }
}

/// Signed in, with three game accounts and one for the test realms.
fn with_licenses() -> Option<AccountState> {
    let mut library = library();
    library.licenses = vec![
        license("EXAMPLE", "US", "Good"),
        license("WoW1", "EU", "Good"),
        license("WoW1", "PTR", "Good"),
        license("WoW3", "US", "Trial"),
    ];
    Some(AccountState::new(profile(), Some(library)))
}

fn image_ref(name: &str) -> Option<ImageRef> {
    Some(ImageRef::Web {
        url: format!("https://images.example/{name}"),
    })
}

/// A made-up picture: two colours blending, with circles of a third.
fn painting(width: u32, height: u32, from: [u8; 3], to: [u8; 3]) -> Picture {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let t = (x as f32 / width as f32 + y as f32 / height as f32) / 2.0;
            let step = height as f32 / 3.0;
            let (dx, dy) = (x as f32 % step - step / 2.0, y as f32 % step - step / 2.0);
            let light = if dx.hypot(dy) < step / 3.0 { 40.0 } else { 0.0 };
            for (a, b) in from.into_iter().zip(to) {
                let value = f32::from(a) + (f32::from(b) - f32::from(a)) * t + light;
                pixels.push(value.min(255.0) as u8);
            }
            pixels.push(255);
        }
    }
    Picture::Raster {
        handle: iced::widget::image::Handle::from_rgba(width, height, pixels),
        width,
        height,
    }
}

fn badge(color: &str, letter_path: &str, size: (u32, u32)) -> Picture {
    let drawing = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
        <rect x="2" y="2" width="{iw}" height="{ih}" rx="14" fill="{color}" stroke="#eee"
        stroke-width="3"/><path d="{letter_path}" stroke="white" stroke-width="5" fill="none"/>
        </svg>"##,
        w = size.0,
        h = size.1,
        iw = size.0 - 4,
        ih = size.1 - 4,
    );
    Picture::Vector {
        bytes: drawing.len(),
        handle: iced::widget::svg::Handle::from_memory(drawing.into_bytes()),
    }
}

fn add_picture(app: &mut App, name: &str, slot: Slot, picture: Picture) {
    let key = Key {
        image: image_ref(name).unwrap(),
        slot,
    };
    app.gallery.request(std::slice::from_ref(&key), 0);
    app.gallery.finish(&key, Some(picture), 0);
}

fn read(label: &str) -> CardAction {
    CardAction {
        label: label.to_owned(),
        target: Target::Url("https://news.example/story".to_owned()),
    }
}

fn card(id: &str, category: &str, title: &str) -> Card {
    Card {
        id: id.to_owned(),
        title: title.to_owned(),
        summary: String::new(),
        category: Some(category.to_owned()),
        image: image_ref(id),
        action: Some(read("Learn More")),
        ..Card::default()
    }
}

fn example_page() -> content::Page {
    let play = CardAction {
        label: "Play Now".to_owned(),
        target: Target::Play {
            product: Some("wowf".to_owned()),
        },
    };
    let first = Card {
        logo: image_ref("banner-logo"),
        more: vec![play],
        summary: "A made-up description of what the banner is about, as long as the \
                  publisher's usually are."
            .to_owned(),
        ..card("banner-1", "News", "A made-up headline that is long enough for two lines")
    };
    let video = Card {
        duration: Some("2:39".to_owned()),
        ..card("card-3", "Trailer", "Example trailer")
    };
    let videos = (0..6)
        .map(|index| Card {
            duration: Some("1:07:54".to_owned()),
            views: Some(102_000),
            published: (index == 0).then(app::unix_now),
            ..card("card-3", "Video", "An example of a video with quite a long name, in two lines")
        })
        .collect();
    let articles = [1, 5]
        .map(|length| Card {
            summary: "This says in a few more words what the article is about. ".repeat(length),
            published: Some(1_796_752_800),
            ..card("card-1", "News", "An article about the example")
        })
        .into();
    let offer = |index: usize| HomeCard {
        card: Card {
            action: Some(read("$20.00")),
            ..card("card-2", "Pets", if index == 1 { "Example Kitten" } else { "A costume" })
        },
        game: Some("Example Game".to_owned()),
        icon: image_ref("icon"),
    };
    content::Page {
        features: Vec::new(),
        banners: vec![first, card("banner-2", "Event", "Second example")],
        featured: vec![
            card("card-1", "Limited-Time Event", "The example festival has begun"),
            card(
                "card-2",
                "Shop Now",
                "A title so long that it needs three lines on a narrow card in the grid",
            ),
            video,
            // Its picture never arrives.
            card("missing", "News", "Card without a picture"),
            card("card-1", "News", "Example patch notes"),
        ],
        videos: vec![("Story Time".to_owned(), videos)],
        recommended: (0..4).map(offer).collect(),
        news: content::Feed {
            cards: articles,
            next: Some(12),
        },
    }
}

fn links(labels: &[&str]) -> Vec<Link> {
    labels
        .iter()
        .map(|label| Link {
            id: label.to_lowercase(),
            label: (*label).to_owned(),
            url: "https://links.example/".to_owned(),
            icon: image_ref("link"),
            external: *label == "Forums",
            offer: label.starts_with("Upgrade"),
            code: None,
        })
        .collect()
}

/// Gives `product` synthetic art, links and the example page.
fn with_content(app: &mut App, product: &'static str, name: &str) {
    let mut presentations: Presentations = app
        .presentations
        .take()
        .map_or_else(Presentations::default, Arc::unwrap_or_clone);
    for (index, title) in openbnet_core::catalog::TITLES.iter().enumerate() {
        // One title in four keeps its text mark.
        let icon = (index % 4 != 3).then(|| image_ref("icon")).flatten();
        presentations.products.insert(
            title.default.to_owned(),
            Presentation {
                editions: Vec::new(),
                icon,
                ..Presentation::default()
            },
        );
    }
    let shown = presentations.products.entry(product.to_owned()).or_default();
    shown.name = Some(name.to_owned());
    shown.logo = image_ref("logo");
    shown.background = image_ref("background");
    shown.content_id = Some("example".to_owned());
    shown.links = links(&["Shop", "Forums", "Patch Notes", "Support", "Account Settings"]);
    let realm = presentations.products.entry("wowt".to_owned()).or_default();
    realm.name = Some("PTR (Example 1.2.3)".to_owned());
    app.presentations = Some(Arc::new(presentations));
    with_sale(app);

    let mut page = PageState::default();
    page.fetch.begin(0);
    page.fetched(Some(example_page()), 0);
    app.pages.insert("example".to_owned(), page);

    let blue = ([24, 60, 120], [150, 90, 170]);
    let green = ([20, 70, 60], [190, 170, 90]);
    let red = ([120, 40, 20], [60, 20, 70]);
    for (name, slot, size, (from, to)) in [
        ("background", Slot::Background, (800, 600), blue),
        ("banner-1", Slot::Banner, (1200, 420), green),
        ("banner-2", Slot::Banner, (1200, 420), red),
        ("card-1", Slot::Card, (640, 360), green),
        // Not 16:9: cut off, not squeezed.
        ("card-2", Slot::Card, (400, 400), red),
        ("card-3", Slot::Card, (640, 360), blue),
    ] {
        add_picture(app, name, slot, painting(size.0, size.1, from, to));
    }
    add_picture(app, "background", Slot::Band, painting(800, 480, blue.0, blue.1));
    let cross = "M30 30L70 70M70 30L30 70";
    for (name, (from, to)) in [("card-1", green), ("card-2", red), ("card-3", blue)] {
        add_picture(app, name, Slot::Tile, painting(480, 270, from, to));
    }
    add_picture(app, "icon", Slot::Icon, badge("#2d7d6b", cross, (100, 100)));
    let wave = "M30 70Q90 10 150 70T270 70";
    add_picture(app, "logo", Slot::Logo, badge("#7d4a2d", wave, (300, 140)));
    add_picture(app, "banner-logo", Slot::BannerLogo, badge("#2d4a7d", wave, (300, 140)));
}

const SMALL: Size = Size::new(1024.0, 640.0);

#[test]
fn content_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let umu = Some(Ok("/usr/bin/umu-run (system)".to_owned()));

    // Everything there, pickers closed.
    let mut wow = app(dir.path(), wow_settings());
    wow.settings.region = Region::Us;
    wow.umu = umu.clone();
    wow.account = with_licenses();
    wow.live
        .insert(("wow".to_owned(), Region::Us), Live::Ready("1.2.3.456".to_owned()));
    with_content(&mut wow, "wow", "World of Warcraft");
    render(&wow, "content-wow");
    // A video is shown beside its text.
    if let Some(page) = wow.pages.get_mut("example").and_then(|state| state.page.as_mut()) {
        page.banners[0] = Card {
            video: true,
            category: Some("Cinematic".to_owned()),
            summary: "A made-up description of the video. ".repeat(4),
            action: Some(read("Watch Now")),
            ..page.banners[0].clone()
        };
    }
    render(&wow, "content-video-banner");
    render_sized(&wow, "content-video-banner-small", SMALL);
    with_content(&mut wow, "wow", "World of Warcraft");
    render_sized(&wow, "content-wow-small", SMALL);
    render_sized(&wow, "content-wow-large", Size::new(1920.0, 1080.0));
    wow.news_offset = 100.0;
    render_sized(&wow, "content-wow-tall", Size::new(1280.0, 2200.0));
    wow.news_offset = 0.0;

    wow.menu = Some(Menu::Version);
    render(&wow, "content-menu-version");
    render_sized(&wow, "content-menu-version-small", SMALL);
    wow.menu = Some(Menu::License);
    render(&wow, "content-menu-license");
    let many: Vec<String> = (1..20).rev().map(|n| format!("GE-Proton11-{n}-x86_64")).collect();
    wow.protons = protons(&many.iter().map(String::as_str).collect::<Vec<_>>());
    wow.menu = None;
    wow.menu = Some(Menu::Options);
    render(&wow, "content-menu-options");
    wow.menu = Some(Menu::Links);
    wow.carousel.turn(Turn::Hover(true), 2);
    wow.carousel.turn(Turn::Next, 2);
    wow.carousel.turn(Turn::TogglePause, 2);
    render(&wow, "content-menu-links-second-banner");

    // Installed: Play signs it in.
    wow.menu = Some(Menu::Options);
    wow.installs.insert("wow".to_owned(), present("1.2.3.456"));
    render(&wow, "wow-play-options");
    wow.menu = None;
    let asked = Launching::SigningIn(Handoff::WorldOfWarcraft);
    wow.launching.insert("wow".to_owned(), asked);
    render(&wow, "wow-signing-in");
    let icon = tab_of(&wow, "wow");
    let full = Size::new(1280.0, 800.0);
    write_after(client(&wow), "wow-card-signing-in", full, |ui| rest_at(ui, icon));
    // Without the helper the account has to be picked in the game.
    wow.launching.clear();
    wow.has_helper = Some(false);
    render(&wow, "wow-no-helper");

    // Classic, installed and up to date; its labels have no edition.
    let mut settings = wow_settings();
    settings.selected_title = Some("wow-classic".to_owned());
    let mut classic = app(dir.path(), settings);
    classic.umu = umu.clone();
    classic.account = with_licenses();
    with_content(&mut classic, "wow_classic", "Mists of Pandaria Classic");
    classic.installs.insert(
        "wow_classic".to_owned(),
        Installed::Present {
            root: PathBuf::from("/games/World of Warcraft"),
            version: "1.2.3.456".to_owned(),
            unfinished: None,
        },
    );
    classic.live.insert(
        ("wow_classic".to_owned(), Region::Eu),
        Live::Ready("1.2.3.456".to_owned()),
    );
    // Its page could not be refreshed.
    let page = classic.pages.get_mut("example").unwrap();
    page.fetch.forget();
    page.fetch.begin(1);
    page.fetched(None, 1);
    render(&classic, "content-wow-classic-installed-stale");

    // No accounts to choose from: only the version.
    let single = Settings {
        selected_title: Some("diablo4".to_owned()),
        ..Settings::default()
    };
    let mut diablo = app(dir.path(), single.clone());
    diablo.umu = umu.clone();
    diablo.account = with_licenses();
    with_content(&mut diablo, "fenris", "Diablo IV");
    render(&diablo, "content-not-installed");

    // A catalog that does not know the game, and no catalog at all.
    let mut empty = app(dir.path(), single);
    empty.umu = umu;
    empty.account = with_licenses();
    empty.presentations = Some(Arc::default());
    render(&empty, "content-empty");
    render_sized(&empty, "content-empty-small", SMALL);
    empty.presentations = None;
    empty.catalog.begin(0);
    empty.catalog.finish(false, 0);
    render(&empty, "content-failed");
}

fn present(version: &str) -> Installed {
    Installed::Present {
        root: PathBuf::from("/games/example"),
        version: version.to_owned(),
        unfinished: None,
    }
}

/// Three games installed, one of them out of date, with Diablo IV showing.
fn with_installs(dir: &Path) -> App {
    let settings = Settings {
        selected_title: Some("diablo4".to_owned()),
        ..Settings::default()
    };
    let mut app = app(dir, settings);
    app.account = with_licenses();
    app.umu = Some(Ok("/usr/bin/umu-run (system)".to_owned()));
    with_content(&mut app, "fenris", "Diablo IV");
    for (product, installed, live) in [
        ("fenris", "2.5.1.100", "2.5.2.200"),
        ("wow", "1.2.3.456", "1.2.3.456"),
        ("wow_classic", "1.2.3.456", "1.2.3.456"),
    ] {
        app.installs.insert(product.to_owned(), present(installed));
        app.live
            .insert((product.to_owned(), Region::Us), Live::Ready(live.to_owned()));
    }
    app
}

fn protons(names: &[&str]) -> Option<Vec<openbnet_runner::proton::Proton>> {
    let found = names.iter().map(|name| openbnet_runner::proton::Proton {
        name: (*name).to_owned(),
        path: PathBuf::from("/protons").join(name),
    });
    Some(found.collect())
}

#[test]
fn client_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let size = Size::new(1280.0, 800.0);
    let mut app = with_installs(dir.path());
    render(&app, "main-update-available");
    render_sized(&app, "main-update-available-small", SMALL);
    app.menu = Some(Menu::Version);
    render(&app, "menu-version-diablo4");
    app.menu = Some(Menu::Options);
    render(&app, "menu-options-update");
    app.menu = Some(Menu::App);
    render(&app, "menu-app");
    app.menu = None;

    for (id, name) in [
        ("diablo4", "hover-update"),
        ("wow", "hover-play"),
        ("wow-classic", "hover-classic"),
        ("overwatch", "hover-not-installed"),
    ] {
        let tab = tab_of(&app, id);
        write_after(client(&app), name, size, |ui| rest_at(ui, tab));
    }

    let _ = app.update(Message::SelectTitle("wow"));
    app.launching.insert("wow".to_owned(), Launching::Starting);
    with_content(&mut app, "wow", "World of Warcraft");
    render(&app, "main-launching");
    app.launching.clear();
    render(&app, "main-installed");
    let _ = app.update(Message::SelectTitle("overwatch"));
    with_content(&mut app, "pro", "Overwatch");
    render(&app, "main-not-installed");
    let install = Point::new(120.0, 746.0);
    write_after(client(&app), "main-not-installed-tip", size, |ui| rest_at(ui, install));

    app.settings_open = true;
    app.settings_page = app::SettingsPage::GameSettings;
    render(&app, "settings-looking");
    app.protons = protons(&["GE-Proton11-25-x86_64", "GE-Proton11-19-x86_64", "Proton 10.0"]);
    render(&app, "settings");
    let many: Vec<String> = (1..20).rev().map(|n| format!("GE-Proton11-{n}")).collect();
    app.protons = protons(&many.iter().map(String::as_str).collect::<Vec<_>>());
    render(&app, "settings-many");
    render_sized(&app, "settings-small", SMALL);
    app.settings.proton = Some("GE-Proton9-1".to_owned());
    render(&app, "settings-proton-gone");
    game_settings(&mut app, many);
    app_page(&mut app);
    app.settings_page = app::SettingsPage::FriendsChat;
    render(&app, "settings-friends-chat");
    app.list_dialog = Some(app::ListDialog {
        kind: app::ListKind::Blocked,
        items: Some(Some(vec![(5, "Someone#1234".to_owned()), (6, "Other#5678".to_owned())])),
        selected: Some(5),
        notice: Some("Third#1111 is no longer blocked.".to_owned()),
    });
    render(&app, "settings-block-list");
    app.list_dialog = None;
    app.settings_page = app::SettingsPage::GameSettings;
    app.protons = protons(&[]);
    app.settings.proton = None;
    app.maximized = true;
    render(&app, "settings-no-proton-maximized");
    app.maximized = false;
    app.settings_page = app::SettingsPage::Privacy;
    render(&app, "settings-privacy");
    app.settings_page = app::SettingsPage::About;
    render(&app, "settings-about");
    app.maximized = true;

    app.settings_open = false;
    write_after(client(&app), "arrow-hovered", Size::new(1280.0, 800.0), |ui| {
        rest_at(ui, Point::new(106.0, 40.0));
    });
}

/// Friends in games: what each does in it under their name, and the game's
/// icon at the end of the row, as in the official client.
#[test]
fn friends_in_games_snapshots() {
    use crate::friends::{Friend, Status};
    use openbnet_social::presence::{Game, RichPresence};
    use sha2::Digest;
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    let program = |code: &[u8; 4]| u32::from_be_bytes(*code);
    let wow = program(b"\0WoW");
    let texts = "<Locale><e id=\"1\">Main Menu</e>\
        <e id=\"2\">A Very Long Place Name - With More After It</e>\
        <e id=\"3\">Playing {0} in {1}</e></Locale>";
    let handle = openbnet_social::resources::ContentHandle {
        region: 0,
        usage: program(b"exam"),
        hash: sha2::Sha256::digest(texts.as_bytes()).to_vec(),
        url: None,
    };
    let file = crate::rich_presence::File::new(wow, 5, &handle).unwrap();
    app.status_texts.found(file.clone());
    let table = crate::rich_presence::parse(texts.as_bytes()).unwrap();
    app.status_texts.loaded(&file, Ok(std::sync::Arc::new(table)));
    let friend = |tag: &str, status, game: Option<(u32, Option<u32>)>| Friend {
        id: tag.to_owned(),
        battle_tag: tag.to_owned(),
        status,
        activity: game.map(|_| "World of Warcraft".to_owned()),
        game: game.map(|(program, id)| Game {
            program,
            rich_presence: id.map(|id| RichPresence { program, stream: 5, id }),
            doing: None,
        }),
        favorite: false,
        since: None,
        note: None,
        real_id: false,
        full_name: None,
    };
    // The server's own line, which has what the game filled in.
    let mut told = friend("Told#1000", Status::Online, Some((wow, Some(1))));
    if let Some(game) = &mut told.game {
        game.doing = Some("Forever - PvP - A Place".to_owned());
    }
    let friends = vec![
        told,
        friend("Menu#1001", Status::Online, Some((wow, Some(1)))),
        friend("Far#1002", Status::Away(Some(5)), Some((wow, Some(2)))),
        // Its text wants values, which are not known: the game's name.
        friend("Open#1003", Status::Online, Some((wow, Some(3)))),
        // No text at all, and a game openbnet does not know.
        friend("Plain#1004", Status::Online, Some((wow, None))),
        friend("Other#1005", Status::Online, Some((program(b"ZZZZ"), None))),
        friend("Idle#1006", Status::Online, None),
        friend("Gone#1007", Status::Offline(None), None),
    ];
    let lines: Vec<String> =
        friends.iter().map(|friend| friend.line(0, app.doing(friend))).collect();
    assert_eq!(lines, [
        "Forever - PvP - A Place",
        "Main Menu",
        "A Very Long Place Name - With More After It",
        "World of Warcraft",
        "World of Warcraft",
        "World of Warcraft",
        "Online",
        "Offline",
    ]);
    let icons: Vec<bool> = friends.iter().map(|friend| app.game_of(friend).is_some()).collect();
    assert_eq!(icons, [true, true, true, true, true, false, false, false]);
    // The icons of their games are among the pictures to load.
    app.friends = Some(friends);
    let wanted = app.pictures();
    let title = openbnet_account::title_for_title_id(wow).unwrap();
    if let Some(icon) = app.icon(title) {
        assert!(wanted.contains(&icon));
    }
    render(&app, "friends-in-games");
    app.friend_card = Some(app::FriendCard { id: "Menu#1001".to_owned(), row: true, card: false });
    render(&app, "friends-in-games-card");
}

/// The friends panel: the account's menu, lists with friends, the card about
/// one, and the panel folded away.
#[test]
fn friends_snapshots() {
    use crate::friends::{Friend, Group, Presence, Status};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    render(&app, "friends-not-connected");
    app.menu = Some(Menu::Account);
    render(&app, "friends-account-menu");
    app.menu = None;

    let now = app::unix_now();
    let friend = |tag: &str, status, activity: Option<&str>, favorite| Friend {
        id: tag.to_owned(),
        battle_tag: tag.to_owned(),
        status,
        activity: activity.map(str::to_owned),
        game: None,
        favorite,
        since: Some(1_568_073_600),
        note: None,
        real_id: false,
        full_name: None,
    };
    app.friends = Some(vec![
        Friend {
            note: Some("Met in a raid".to_owned()),
            ..friend("Example#1861", Status::Away(Some(now - 180)), Some("Mobile"), false)
        },
        friend("Another#1786", Status::Offline(Some(now - 62 * 86_400)), None, false),
        friend("Playing#2001", Status::Online, Some("World of Warcraft"), false),
        friend("Busy#3003", Status::Busy, None, false),
        friend("Favorite#4004", Status::Online, None, true),
    ]);
    app.settings.presence = Presence::Away;
    render(&app, "friends-list");
    app.friend_card = Some(app::FriendCard { id: "Example#1861".to_owned(), row: true, card: false });
    render(&app, "friends-card");
    let kept = app.friends.replace(Vec::new());
    let card = app.friend_card.take();
    render(&app, "friends-empty");
    app.friends = kept.clone();
    app.menu = Some(app::Menu::FriendSettings);
    render(&app, "friends-settings-menu");
    app.menu = None;
    app.friends_window = Some(iced::window::Id::unique());
    render(&app, "client-friends-undocked");
    write(crate::view::friends_window(&app), "friends-undocked", crate::view::FRIENDS_WINDOW_SIZE);
    app.friends_window = None;
    let sent = app::SentRequests {
        window: iced::window::Id::unique(),
        items: Some(vec![crate::link::SentRequest {
            id: 1,
            to: "someone@example.org".to_owned(),
            created: Some(app::unix_now() - 20),
            from: Some("desktop app".to_owned()),
        }]),
    };
    write(crate::view::sent_requests(&app, &sent), "sent-requests", crate::view::SENT_REQUESTS_SIZE);
    app.friends = kept;
    app.friend_card = card;
    app.friend_menu = Some(app::FriendMenu {
        id: "Example#1861".to_owned(),
        card: true,
        sub: Some(app::FriendSub::Manage),
    });
    render(&app, "friends-menu");
    app.friend_menu = None;
    app.friend_card = None;
    app.friend_dialog = Some(app::FriendDialog::Remove {
        id: "Example#1861".to_owned(),
        name: "Example".to_owned(),
    });
    render(&app, "friends-remove");
    app.friend_dialog = Some(app::FriendDialog::Block {
        id: "Example#1861".to_owned(),
        name: "Example (Pat Example)".to_owned(),
    });
    render(&app, "friends-block");
    app.friend_dialog = Some(app::FriendDialog::SuggestNote {
        id: "Example#1861".to_owned(),
        name: "Example".to_owned(),
        group: 5,
        note: "Plays every night".to_owned(),
        busy: false,
        error: None,
    });
    render(&app, "friends-suggest-note");
    app.friend_dialog = None;
    app.report = Some(app::ReportDialog {
        account: 9,
        name: "Example".to_owned(),
        reason: None,
        picking: false,
        block: false,
        sending: false,
    });
    app.report_text = iced::widget::text_editor::Content::with_text(&"a".repeat(120));
    render(&app, "friends-report");
    app.report_text = iced::widget::text_editor::Content::new();
    app.report.as_mut().unwrap().picking = true;
    render(&app, "friends-report-reasons");
    app.report = None;
    app.settings.folded_groups.insert(Group::Favorites);
    app.friend_filter = "an".to_owned();
    render(&app, "friends-filtered");
    app.settings.social_collapsed = true;
    let notification = |id, title: &str, text: &str, time, read| Notification {
        id,
        title: title.to_owned(),
        text: text.to_owned(),
        time,
        read,
        count: 1,
        real_id: false,
    };
    let now = crate::app::unix_now();
    app.notifications.replace(vec![
        notification(Id::Whisper(4), "Robin#4321", "Sent you a message", now - 20, false),
        notification(Id::FriendRequest(1), "Pat#1234", "Wants to be your friend", now - 300, false),
        notification(Id::GroupInvite(7), "Pat invited you to join the group:", "test", now - 30, false),
        notification(Id::Whisper(2), "Lee#5678", "Sent you a message", now - 7200, false),
        notification(Id::FriendRequest(3), "Sam#9012", "Wants to be your friend", now - 90_000, false),
    ]);
    render(&app, "friends-collapsed");
    app.menu = Some(Menu::Notifications);
    render(&app, "notifications");
    // Seen: the number stays, white.
    app.notifications.mark_seen();
    app.notification_more = Some(Id::Whisper(4));
    render(&app, "notifications-seen");
    app.notification_more = None;

    use crate::chat::{Channel, Group as ChatGroup, Line, Member, Room};
    let now = crate::app::unix_now();
    let line = |author, name: &str, own, text: &str, time| Line {
        author,
        name: name.to_owned(),
        own,
        text: text.to_owned(),
        time,
        sending: false,
        gifs: Vec::new(),
    };
    app.chats.conversation_mut(1, "Pat#1234");
    app.chats.conversation_mut(2, "Lee#5678");
    app.chats.add(Room::Whisper(1), line(1, "Pat", false, "test", now - 90_000));
    app.chats.add(Room::Whisper(1), line(9, "Example", true, "hello there", now - 600));
    app.chats.add(Room::Whisper(1), line(9, "Example", true, "how are you?", now - 590));
    app.chats.add(Room::Whisper(1), line(1, "Pat", false, "good, you?", now - 60));
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "test".to_owned(),
        message: None,
        description: String::new(),
        role: 1,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
        channels: vec![Channel {
            id: 1,
            name: "General".to_owned(),
            description: "Plans for tonight".to_owned(),
            everyone: true,
            lines: vec![line(1, "Pat", false, "welcome!", now - 30)],
            unread: false,
            loaded: true,
            voice: true,
        }],
        members: vec![
            Member { account: 1, name: "Pat".to_owned(), battle_tag: "Pat#1234".to_owned(), online: true, role: 3, voice: None },
            Member { account: 1234, name: "Example".to_owned(), battle_tag: "Example#1234".to_owned(), online: true, role: 2, voice: None },
            Member { account: 7, name: "Someone With A Long Name".to_owned(), battle_tag: "Someone With A Long Name#1234".to_owned(), online: false, role: 1, voice: None },
        ],
    });
    app.chats.open = Some(Room::Whisper(1));
    write(crate::view::chats(&app), "chat-whisper", crate::view::CHATS_SIZE);
    let popout = crate::chat::Popout { window: iced::window::Id::unique(), peer: 1, maximized: false };
    write(crate::view::popout(&app, popout), "chat-popout", crate::view::POPOUT_SIZE);
    // GIFs: the list to choose from, a GIF sent and one chosen, and one
    // shown large. Made-up pictures stand in for GIPHY's.
    {
        use crate::giphy::{self, Attached, Found, Gif, Picker, Rendition, Showing, made_up};
        let media = |id: &str, name: &str| format!("https://media.giphy.com/media/{id}/{name}");
        let found = |id: &str, width: u32, height: u32| Found {
            id: id.to_owned(),
            title: format!("Made up {id}"),
            rating: "g".to_owned(),
            card: Rendition { url: media(id, "200.webp"), width, height },
            small: Rendition { url: media(id, "100.webp"), width: width / 2, height: height / 2 },
            original: media(id, "giphy.webp"),
        };
        let shades = [[120, 60, 30], [40, 90, 150], [140, 40, 90], [30, 120, 80], [90, 90, 40]];
        let mut picker = Picker::new(Room::Whisper(1));
        picker.loading = false;
        picker.total = 154;
        picker.found = vec![
            found("a", 356, 200),
            found("b", 200, 200),
            found("c", 480, 200),
            found("d", 267, 200),
            found("e", 356, 200),
            found("f", 200, 200),
        ];
        // The last one still loading.
        for (found, shade) in picker.found.iter().zip(shades) {
            let key = giphy::card_key(found);
            app.gifs.put(key.clone(), made_up(key.width, key.height, shade));
        }
        app.chats.gif = Some(picker.clone());
        write(crate::view::chats(&app), "chat-gif-list", crate::view::CHATS_SIZE);
        picker.showing = Showing::Search;
        picker.search = "nothing at all".to_owned();
        picker.searched = picker.search.clone();
        picker.found.clear();
        picker.total = 0;
        app.chats.gif = Some(picker);
        write(crate::view::chats(&app), "chat-gif-missing", crate::view::CHATS_SIZE);
        app.chats.gif = None;

        // Sent: the link, and the GIF the server's preview names under it.
        let sent = Gif {
            picture: media("g", "480w.gif"),
            original: media("g", "giphy.webp"),
            width: 333,
            height: 188,
        };
        let mut said = line(1, "Pat", false, &sent.original, now - 30);
        said.gifs = vec![sent.clone()];
        app.chats.add(Room::Whisper(1), said);
        app.gifs.put(giphy::line_key(&sent), made_up(333, 188, [60, 50, 120]));
        let chosen = Attached {
            small: Rendition { url: media("h", "100.webp"), width: 178, height: 100 },
            original: media("h", "giphy.webp"),
        };
        app.gifs.put(giphy::attached_key(&chosen), made_up(148, 83, [150, 80, 30]));
        app.chats.gif_drafts.insert(Room::Whisper(1), chosen);
        write(crate::view::chats(&app), "chat-gif-sent", crate::view::CHATS_SIZE);
        write(crate::view::popout(&app, popout), "chat-gif-popout", crate::view::POPOUT_SIZE);
        app.chats.lightbox = Some(sent);
        write(crate::view::chats(&app), "chat-gif-large", crate::view::CHATS_SIZE);
        app.chats.lightbox = None;
        app.chats.gif_drafts.clear();
        for conversation in &mut app.chats.conversations {
            conversation.lines.retain(|line| line.gifs.is_empty());
        }
    }
    // An invitation to a group, above the groups; folded, only its picture;
    // opened, Accept and Decline.
    app.chats.invitations.push(crate::chat::GroupInvitation {
        id: 9,
        group: 6,
        name: "Example".to_owned(),
        description: "Games on Friday nights.".to_owned(),
        members: 3,
        inviter: "Pat#1234".to_owned(),
        leaders: vec!["Pat#1234".to_owned(), "Example#5678".to_owned()],
        suggester: String::new(),
    });
    write(crate::view::chats(&app), "chat-rail-invite", crate::view::CHATS_SIZE);
    app.chats.expanded = !app.chats.expanded;
    write(crate::view::chats(&app), "chat-folded-invite", crate::view::CHATS_SIZE);
    app.chats.expanded = !app.chats.expanded;
    app.chats.dialog = Some(crate::chat::Dialog::Invitation { invitation: 9 });
    write(crate::view::chats(&app), "chat-invitation-dialog", crate::view::CHATS_SIZE);
    // A member's suggestion a leader took up: the member is named.
    app.chats.invitations[0].suggester = "Someone#1234".to_owned();
    write(crate::view::chats(&app), "chat-invitation-suggested", crate::view::CHATS_SIZE);
    app.chats.dialog = None;
    app.chats.invitations.clear();
    let mut add = crate::app::AddFriend {
        window: iced::window::Id::unique(),
        target: "someone@example.org".to_owned(),
        confirming: true,
        share_name: true,
        sending: false,
        result: None,
        filter: String::new(),
        open: [false; 2],
        suggestions: None,
        sent: Vec::new(),
        pending: Vec::new(),
    };
    write(crate::view::add_friend(&app, &add), "add-friend-confirm", crate::view::ADD_FRIEND_SIZE);
    add.confirming = false;
    add.result = Some(crate::app::AddFriendResult::Sent("someone@example.org".to_owned()));
    write(crate::view::add_friend(&app, &add), "add-friend-sent", crate::view::ADD_FRIEND_SIZE);
    let suggested = |account: u64, tag: &str, mutual: &[&str]| crate::link::Suggested {
        account,
        battle_tag: tag.to_owned(),
        mutual: mutual.iter().map(|name| (*name).to_owned()).collect(),
    };
    add.result = None;
    add.open = [true, false];
    add.sent = vec![31];
    add.suggestions = Some(crate::app::Suggestions {
        friends_of: Some(vec![
            suggested(30, "Alpha#1", &["Example"]),
            suggested(31, "Bravo#2", &["Example", "Pat"]),
            suggested(32, "Charlie#3", &["Pat"]),
        ]),
        recent: Some(Vec::new()),
    });
    write(crate::view::add_friend(&app, &add), "add-friend-suggested", crate::view::ADD_FRIEND_SIZE);
    app.chats.expanded = true;
    app.chats.open = Some(Room::Channel { group: 5, channel: 1 });
    write(crate::view::chats(&app), "chat-group", crate::view::CHATS_SIZE);
    // A new group: nothing said yet, and the member names shown.
    app.chats.groups[0].channels[0].lines.clear();
    app.chats.members_folded = false;
    write(crate::view::chats(&app), "chat-group-new", crate::view::CHATS_SIZE);
    app.chats.members_folded = true;
    let invite = |link_tab, link| crate::chat::Dialog::Invite {
        group: 5,
        link_tab,
        filter: String::new(),
        chosen: [1].into_iter().collect(),
        pending: Default::default(),
        link,
        options: false,
        life: crate::chat::LINK_LIFE_DEFAULT,
        uses: crate::chat::LINK_USES_DEFAULT,
        picking: None,
        busy: false,
    };
    // A friend in the group already, and one to invite, chosen.
    let all_friends = app.friends.replace(vec![
        Friend { id: "1".to_owned(), ..friend("Pat#1234", Status::Online, None, false) },
        Friend { id: "42".to_owned(), ..friend("Lee#5678", Status::Online, None, false) },
    ]);
    let mut direct = invite(false, crate::chat::InviteLink::Loading);
    if let crate::chat::Dialog::Invite { chosen, .. } = &mut direct {
        *chosen = [42].into_iter().collect();
    }
    app.chats.dialog = Some(direct);
    write(crate::view::chats(&app), "chat-invite-direct", crate::view::CHATS_SIZE);
    write(crate::view::chats(&app), "chat-invite-tall", BIG_CHATS);
    app.friends = all_friends;
    let ready = crate::chat::InviteLink::Ready {
        url: "https://launch.battle.net/invite/AbC123".to_owned(),
        expires: Some(app::unix_now() + 86_399),
        uses_left: Some(50),
    };
    app.chats.dialog = Some(invite(true, ready.clone()));
    write(crate::view::chats(&app), "chat-invite-link", crate::view::CHATS_SIZE);
    // Link Options open, and "Expires After" chosen from.
    let mut options = invite(true, ready);
    if let crate::chat::Dialog::Invite { options: open, picking, .. } = &mut options {
        *open = true;
        *picking = Some(crate::chat::LinkPick::Expires);
    }
    app.chats.dialog = Some(options);
    write(crate::view::chats(&app), "chat-invite-options", BIG_CHATS);
    // Group Settings, each page, in a window as large as the official one.
    let mut settings = crate::chat::GroupSettings {
        group: 5,
        name: "test".to_owned(),
        lists: Some(crate::chat::GroupLists {
            pending: vec!["Someone".to_owned()],
            banned: Vec::new(),
            links: vec![crate::chat::LinkRow {
                id: "AbC123".to_owned(),
                channel: None,
                creator: "Example".to_owned(),
                url: "https://launch.battle.net/invite/AbC123".to_owned(),
                expires: Some(app::unix_now() + 86_000),
                uses: 0,
                allowed: Some(50),
            }],
        }),
        ..Default::default()
    };
    app.dialog_text = iced::widget::text_editor::Content::with_text("A place to talk");
    let pages = [
        (crate::chat::Section::Profile, "chat-gs-profile"),
        (crate::chat::Section::Members, "chat-gs-members"),
        (crate::chat::Section::Permissions, "chat-gs-permissions"),
        (crate::chat::Section::InviteLinks, "chat-gs-links"),
    ];
    for (section, name) in pages {
        settings.section = section;
        app.chats.dialog = Some(crate::chat::Dialog::GroupSettings(Box::new(settings.clone())));
        write(crate::view::chats(&app), name, BIG_CHATS);
    }
    // A role chosen from, in the default window size.
    settings.section = crate::chat::Section::Members;
    settings.picking_role = Some(1);
    app.chats.dialog = Some(crate::chat::Dialog::GroupSettings(Box::new(settings.clone())));
    write(crate::view::chats(&app), "chat-gs-role-pick", crate::view::CHATS_SIZE);
    settings.picking_role = None;
    settings.list = crate::chat::MemberList::Pending;
    app.chats.dialog = Some(crate::chat::Dialog::GroupSettings(Box::new(settings)));
    write(crate::view::chats(&app), "chat-gs-pending", BIG_CHATS);
    // Members › Ban: each with the reason under the name, or the words
    // for none.
    if let Some(crate::chat::Dialog::GroupSettings(open)) = &mut app.chats.dialog {
        open.list = crate::chat::MemberList::Ban;
        if let Some(lists) = &mut open.lists {
            lists.banned = vec![
                crate::chat::BanRow { account: 42, name: "Someone".to_owned(), reason: "Spam in General".to_owned() },
                crate::chat::BanRow { account: 43, name: "Pat".to_owned(), reason: String::new() },
            ];
        }
    }
    write(crate::view::chats(&app), "chat-gs-ban", BIG_CHATS);
    // Members' suggestions: Name, Note, Invite and Deny; and the banner a
    // leader sees above the channels.
    let suggestion = |id, account, tag: &str, note: &str| crate::chat::Suggestion {
        id,
        account,
        battle_tag: tag.to_owned(),
        by: 1,
        by_battle_tag: "Pat#1234".to_owned(),
        note: note.to_owned(),
    };
    app.chats.suggestions.insert(
        5,
        vec![
            suggestion(1, 42, "Someone#1234", "Plays every night, knows the raid"),
            suggestion(2, 43, "Example#5678", ""),
        ],
    );
    if let Some(crate::chat::Dialog::GroupSettings(open)) = &mut app.chats.dialog {
        open.list = crate::chat::MemberList::Suggested;
    }
    write(crate::view::chats(&app), "chat-gs-suggested", BIG_CHATS);
    app.chats.dialog = None;
    write(crate::view::chats(&app), "chat-suggest-banner", crate::view::CHATS_SIZE);
    app.chats.suggestions.clear();
    // A plain member: "Suggest to Group" in the menu, then "Suggest a
    // Member" with a friend chosen, and "Add a Note".
    let role = app.chats.groups[0].role;
    app.chats.groups[0].role = 4;
    app.chats.group_menu = Some(5);
    write(crate::view::chats(&app), "chat-menu-member", crate::view::CHATS_SIZE);
    app.chats.group_menu = None;
    let all_friends = app.friends.replace(vec![
        Friend { id: "1".to_owned(), ..friend("Pat#1234", Status::Online, None, false) },
        Friend { id: "42".to_owned(), ..friend("Lee#5678", Status::Online, None, false) },
        Friend { id: "43".to_owned(), ..friend("Someone#1234", Status::Offline(None), None, false) },
    ]);
    app.chats.dialog = Some(crate::chat::Dialog::Suggest {
        group: 5,
        filter: String::new(),
        chosen: [42].into_iter().collect(),
        busy: false,
        error: None,
    });
    write(crate::view::chats(&app), "chat-suggest-members", crate::view::CHATS_SIZE);
    app.friends = all_friends;
    app.dialog_text = iced::widget::text_editor::Content::with_text("Plays every night");
    app.chats.dialog = Some(crate::chat::Dialog::SuggestNote {
        group: 5,
        account: 42,
        name: "Lee#5678".to_owned(),
        busy: false,
        error: None,
    });
    write(crate::view::chats(&app), "chat-suggest-note", crate::view::CHATS_SIZE);
    app.chats.groups[0].role = role;
    app.chats.dialog = Some(crate::chat::Dialog::DeleteGroup {
        group: 5,
        name: "test".to_owned(),
        typed: "DELETE".to_owned(),
        busy: false,
    });
    write(crate::view::chats(&app), "chat-gs-delete-group", BIG_CHATS);
    app.chats.dialog = Some(crate::chat::Dialog::CreateChannel {
        group: 5,
        name: String::new(),
        everyone: true,
        picking: false,
        busy: false,
    });
    write(crate::view::chats(&app), "chat-new-channel", crate::view::CHATS_SIZE);
    app.dialog_text = iced::widget::text_editor::Content::new();
    app.chats.dialog = Some(crate::chat::Dialog::ChannelSettings {
        group: 5,
        channel: 1,
        was: "General".to_owned(),
        name: "General".to_owned(),
        everyone: true,
        picking: false,
        busy: false,
        error: None,
    });
    write(crate::view::chats(&app), "chat-settings-channel", crate::view::CHATS_SIZE);
    // In a short window its empty room gives way, and the buttons stay.
    write(crate::view::chats(&app), "chat-short-settings", Size::new(760.0, 500.0));
    app.chats.dialog = Some(crate::chat::Dialog::MessageOfTheDay { group: 5, busy: false });
    write(crate::view::chats(&app), "chat-motd", crate::view::CHATS_SIZE);
    app.chats.dialog = Some(crate::chat::Dialog::DeleteChannel {
        group: 5,
        channel: 1,
        name: "General".to_owned(),
        busy: false,
        error: Some(
            "This is the only channel in this group, so it can\u{2019}t be deleted.".to_owned(),
        ),
    });
    write(crate::view::chats(&app), "chat-delete-channel", crate::view::CHATS_SIZE);
    app.chats.dialog = None;
    app.chats.channel_menu = Some((5, 1));
    write(crate::view::chats(&app), "chat-menu-channel", crate::view::CHATS_SIZE);
    app.chats.channel_menu = None;
    app.chats.group_menu = Some(5);
    write(crate::view::chats(&app), "chat-menu-group", crate::view::CHATS_SIZE);
    app.chats.group_menu = None;
    // The menu on a person in a group: the owner's on a member, a
    // moderator's on a member, a member's on the owner, on itself, and on
    // a message's author.
    {
        let saved = app.chats.groups.clone();
        let open = app.chats.open;
        app.chats.open = Some(Room::Channel { group: 5, channel: 1 });
        let set = |app: &mut App, own: u32, pat: u32| {
            let group = app.chats.groups.iter_mut().find(|g| g.id == 5).unwrap();
            group.role = own;
            for member in &mut group.members {
                member.role = match member.account {
                    1 => pat,
                    1234 => own,
                    _ => member.role,
                };
            }
        };
        let on = |account, line| Some(crate::chat::MemberMenu { group: 5, account, line });
        let cases = [
            (1, 4, 1, None, "chat-person-owner"),
            (3, 4, 1, None, "chat-person-moderator"),
            (4, 3, 7, None, "chat-person-member"),
            (1, 4, 1234, None, "chat-person-self"),
            (1, 4, 1, Some(1), "chat-person-message"),
        ];
        // A message of Pat's, for the menu on its author.
        let now = app::unix_now();
        app.chats.add(Room::Channel { group: 5, channel: 1 }, line(1, "Pat", false, "welcome!", now - 30));
        for (own, pat, account, line, name) in cases {
            set(&mut app, own, pat);
            app.chats.member_menu = on(account, line);
            write(crate::view::chats(&app), name, crate::view::CHATS_SIZE);
        }
        app.chats.member_menu = None;
        // What its entries ask first, and what the one removed is told.
        let dialogs = [
            (crate::chat::Dialog::RemoveMember { group: 5, account: 1, name: "Pat".to_owned(), busy: false, error: None }, "chat-remove-member"),
            (crate::chat::Dialog::BanMember { group: 5, account: 1, name: "Pat".to_owned(), busy: false, error: None }, "chat-ban-member"),
            (crate::chat::Dialog::Removed { group: "test".to_owned(), banned: false, chat: false }, "chat-kicked"),
            (crate::chat::Dialog::Removed { group: "test".to_owned(), banned: true, chat: false }, "chat-banned"),
        ];
        app.dialog_text = iced::widget::text_editor::Content::new();
        for (dialog, name) in dialogs {
            app.chats.dialog = Some(dialog);
            write(crate::view::chats(&app), name, crate::view::CHATS_SIZE);
        }
        app.chats.dialog = None;
        // "Block..." from the menu on Pat: the question, then the word that
        // it was done; then the channel with Pat blocked, and the menu
        // offering "Unblock".
        set(&mut app, 4, 4);
        app.chats.person_dialogs = true;
        let block = |busy, done| app::FriendDialog::BlockMember {
            account: 1,
            name: "Pat".to_owned(),
            busy,
            done,
            error: None,
        };
        app.friend_dialog = Some(block(false, false));
        write(crate::view::chats(&app), "chat-blocking-ask", crate::view::CHATS_SIZE);
        app.friend_dialog = Some(block(false, true));
        write(crate::view::chats(&app), "chat-blocking-done", crate::view::CHATS_SIZE);
        app.friend_dialog = None;
        app.chats.person_dialogs = false;
        app.blocked = vec![(1, "Pat#1234".to_owned())];
        let folded = app.chats.members_folded;
        app.chats.members_folded = false;
        write(crate::view::chats(&app), "chat-blocked-channel", crate::view::CHATS_SIZE);
        app.chats.member_menu = on(1, None);
        write(crate::view::chats(&app), "chat-blocked-menu", crate::view::CHATS_SIZE);
        app.chats.member_menu = None;
        app.chats.members_folded = folded;
        app.blocked.clear();
        app.chats.groups = saved;
        app.chats.open = open;
    }
    // The bell's choices, for a channel set to mentions only.
    let mut mentions = crate::chat::Notifications::default();
    mentions.channels.insert(1, crate::chat::Notify::Mentions);
    app.chats.notifications.insert(5, mentions);
    app.chats.bell_menu = Some((5, 1));
    write(crate::view::chats(&app), "chat-bell-menu", crate::view::CHATS_SIZE);
    app.chats.bell_menu = None;
    app.chats.notifications.clear();
    let mut settings = crate::chat::Notifications::default();
    settings.channels.insert(1, crate::chat::Notify::Mentions);
    app.chats.dialog = Some(crate::chat::Dialog::Notifications { group: 5, settings, busy: false });
    write(crate::view::chats(&app), "chat-notify", crate::view::CHATS_SIZE);
    app.chats.dialog = Some(crate::chat::Dialog::Privacy { group: 5, saved: true });
    write(crate::view::chats(&app), "chat-privacy", crate::view::CHATS_SIZE);
    app.chats.dialog = Some(crate::chat::Dialog::Report {
        group: 5,
        name: "test".to_owned(),
        reason: None,
        picking: false,
        sending: false,
    });
    write(crate::view::chats(&app), "chat-report", crate::view::CHATS_SIZE);
    if let Some(crate::chat::Dialog::Report { picking, .. }) = &mut app.chats.dialog {
        *picking = true;
    }
    write(crate::view::chats(&app), "chat-reasons", crate::view::CHATS_SIZE);
    app.chats.dialog = Some(crate::chat::Dialog::LeaveOwner { group: 5 });
    write(crate::view::chats(&app), "chat-leave-owner", crate::view::CHATS_SIZE);
    app.chats.dialog = Some(crate::chat::Dialog::TransferOwner {
        group: 5,
        filter: String::new(),
        chosen: Some(1),
        busy: false,
    });
    write(crate::view::chats(&app), "chat-transfer", crate::view::CHATS_SIZE);
    app.chats.dialog =
        Some(crate::chat::Dialog::Leave { group: 5, name: "test".to_owned(), busy: false });
    write(crate::view::chats(&app), "chat-leave-member", crate::view::CHATS_SIZE);
    app.chats.dialog = None;
    app.chats.dialog = Some(crate::chat::Dialog::Create {
        joining: false,
        name: String::new(),
        link: String::new(),
        busy: false,
        error: None,
    });
    app.chats.open = None;
    write(crate::view::chats(&app), "chat-new-group", crate::view::CHATS_SIZE);
    app.chats.dialog = None;
    write(crate::view::chats(&app), "chat-empty", crate::view::CHATS_SIZE);
    let mut profile = crate::app::ProfileWindow::new(
        iced::window::Id::unique(),
        Some("Example#1861".to_owned()),
    );
    write(crate::view::profile(&app, &profile), "profile", crate::view::PROFILE_SIZE);
    profile.menu = true;
    write(crate::view::profile(&app, &profile), "profile-menu", crate::view::PROFILE_SIZE);
    profile.menu = false;
    profile.note = Some("Met in a raid".to_owned());
    write(crate::view::profile(&app, &profile), "profile-note", crate::view::PROFILE_SIZE);
    // A Real ID friend with no note, and a friend in common: the real name
    // under the BattleTag and in the note's hint, and "Mutual Friends".
    let before = app.friends.clone();
    if let Some(friends) = &mut app.friends {
        let first = &mut friends[0];
        first.note = None;
        first.real_id = true;
        first.full_name = Some("Pat Example".to_owned());
        friends.push(crate::friends::Friend {
            id: "21".to_owned(),
            battle_tag: "Wanderer#2121".to_owned(),
            note: None,
            real_id: false,
            full_name: None,
            ..friends[1].clone()
        });
    }
    profile.note = None;
    profile.their_friends = Some(vec![
        (21, "Wanderer#2121".to_owned()),
        (22, "Stranger#2222".to_owned()),
    ]);
    let size = crate::view::PROFILE_SIZE;
    write(crate::view::profile(&app, &profile), "mutual-friends-profile", size);
    app.settings.social.hide_real_id = true;
    write(crate::view::profile(&app, &profile), "hidden-real-name-profile", size);
    app.settings.social.hide_real_id = false;
    app.friends = before;
    let of = crate::app::FriendsOf {
        window: iced::window::Id::unique(),
        friend: "Example#1861".to_owned(),
        name: "Example".to_owned(),
        friends: Some(Some(vec![
            (11, "Someone#1111".to_owned()),
            (12, "Another#1786".to_owned()),
            (13, "Third#3333".to_owned()),
        ])),
        filter: String::new(),
        mutual: true,
        sent: vec![13],
        pending: Vec::new(),
    };
    write(crate::view::friends_of(&app, &of), "friends-of", crate::view::FRIENDS_OF_SIZE);
}

/// The card opens after a moment, stays while the pointer goes to its
/// button, and starts the game of its tab, not of the page.
#[test]
fn the_button_of_a_hover_card_can_be_reached() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_installs(dir.path());
    let size = Size::new(1280.0, 800.0);
    let tab = tab_of(&app, "wow");
    let card = Point::new(tab.x, 175.0);
    let messages = |act: &dyn Fn(&mut Simulator<'_, Message>)| -> Vec<Message> {
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(&app));
        act(&mut ui);
        // Lists say where they are when they show first.
        let scrolled = |message: &Message| {
            matches!(message, Message::NewsScrolled(_) | Message::RowScrolled(..))
        };
        ui.into_messages().filter(|message| !scrolled(message)).collect()
    };
    let move_to = |ui: &mut Simulator<'_, Message>, position: Point| {
        ui.point_at(position);
        ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
    };

    let pressed = messages(&|ui| {
        rest_at(ui, tab);
        move_to(ui, Point::new(tab.x, 118.0));
        move_to(ui, card);
        ui.click("Account:").unwrap();
        // Below the two lines on it.
        ui.point_at(Point::new(tab.x, 217.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(matches!(pressed[..], [Message::Play("wow")]), "{pressed:?}");

    // Not without waiting, nor after the pointer was elsewhere.
    for act in [
        &(|ui: &mut Simulator<'_, Message>| move_to(ui, tab)) as &dyn Fn(&mut Simulator<'_, _>),
        &|ui| {
            rest_at(ui, tab);
            move_to(ui, Point::new(700.0, 600.0));
        },
    ] {
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(&app));
        act(&mut ui);
        assert!(ui.find("Account:").is_err());
    }
}

#[test]
fn the_window_is_moved_and_closed_by_its_top() {
    let dir = tempfile::tempdir().unwrap();
    let app = with_installs(dir.path());
    let size = Size::new(1280.0, 800.0);
    let at = |position: Point, to: Option<Point>| -> Vec<Message> {
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(&app));
        ui.point_at(position);
        match to {
            None => {
                ui.simulate(iced_test::simulator::click());
            }
            Some(position) => {
                let pressed = mouse::Event::ButtonPressed(mouse::Button::Left);
                ui.simulate([Event::Mouse(pressed)]);
                ui.point_at(position);
                ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            }
        }
        ui.into_messages().collect()
    };
    let dragged = at(Point::new(600.0, 30.0), Some(Point::new(630.0, 60.0)));
    assert!(matches!(dragged[..], [Message::DragWindow(_)]), "{dragged:?}");
    let closed = at(Point::new(1259.0, 16.0), None);
    assert!(matches!(closed[..], [Message::CloseWindow(_)]), "{closed:?}");
    let maximized = at(Point::new(1227.0, 16.0), None);
    assert!(matches!(maximized[..], [Message::ToggleMaximize(_)]), "{maximized:?}");
    let resized = at(Point::new(1279.0, 400.0), None);
    assert!(matches!(resized[..], [Message::Resize(_)]), "{resized:?}");
}

/// Every game of openbnet's catalog and a few that only the publisher's has.
fn with_games(app: &mut App) {
    with_content(app, "fenris", "Diablo IV");
    let mut all = Arc::unwrap_or_clone(app.presentations.take().unwrap());
    let made_up = [
        ("EXA", "Example Quest", "exa", "Adventure"),
        ("EXB", "A Very Long Example of the Name of a Game", "exb", "Action, Shooter"),
        ("SOON", "Announced Game", "", ""),
    ];
    let known = openbnet_core::catalog::TITLES
        .iter()
        .map(|title| (title.id, title.name, title.default, "Example Genre"));
    all.games = made_up
        .into_iter()
        .chain(known)
        .enumerate()
        .map(|(index, (id, name, product, genre))| Game {
            id: id.to_owned(),
            name: name.to_owned(),
            genre: (!genre.is_empty()).then(|| genre.to_owned()),
            products: (!product.is_empty()).then(|| product.to_owned()).into_iter().collect(),
            key_art: (index % 3 != 2)
                .then(|| ["cover-1", "cover-2"][index % 2])
                .and_then(image_ref),
            free_to_start: index % 4 == 0,
            handheld: index % 2 == 0,
            mobile: index == 1,
            macos: index % 5 == 0,
            ..Game::default()
        })
        .collect();
    let soon = all.games[2].clone();
    all.products.insert(shelf::outside_id("SOON"), shelf::announced(&soon));
    let region = app.settings.region;
    let result = Ok(Arc::new(all));
    let _ = app.update(Message::CatalogLoaded { region, result });
    add_picture(app, "cover-1", Slot::Cover, painting(336, 448, [20, 70, 60], [190, 170, 90]));
    add_picture(app, "cover-2", Slot::Cover, painting(600, 448, [120, 40, 20], [60, 20, 70]));
}

fn home_card(id: &str, category: &str, title: &str) -> HomeCard {
    HomeCard {
        card: card(id, category, title),
        game: Some("Example Quest".to_owned()),
        icon: image_ref("icon"),
    }
}

/// A sale is on, with a row of it on the home page, as in the official
/// client at the time of writing.
fn with_sale(app: &mut App) {
    let mut presentations: Presentations = app
        .presentations
        .take()
        .map_or_else(Presentations::default, Arc::unwrap_or_clone);
    let always = vec![openbnet_content::Period { from: 0, until: u64::MAX }];
    let sale = openbnet_content::Promotion {
        id: "sale".to_owned(),
        periods: always.clone(),
        tag: Some("anniversary_sale_30".to_owned()),
    };
    presentations.events = crate::events::events(&[sale], &[], 0);
    presentations.sales_section = always;
    app.presentations = Some(Arc::new(presentations));
}

fn with_home(app: &mut App) {
    let slide = |id, category| {
        let mut slide = home_card(id, category, "A made-up headline for a festival");
        slide.card.summary = "Some words on what there is to see, long enough to need a few \
            lines next to the picture, and cut off where they would need too many of them, \
            whatever the publisher writes."
            .to_owned();
        slide.card.logo = image_ref("banner-logo");
        slide
    };
    let row = |count: usize| {
        (0..count)
            .map(|index| match index % 3 {
                0 => home_card("card-1", "Event", "The example festival has begun"),
                1 => home_card(
                    "card-3",
                    "News",
                    "A title so long that it needs three lines on a narrow card in the row, and \
                     is cut off",
                ),
                _ => home_card("missing", "Trailer", "Without a picture"),
            })
            .collect::<Vec<_>>()
    };
    let home = Home {
        heroes: vec![
            slide("banner-1", "Limited-Time Event"),
            slide("banner-2", "New Season"),
            slide("banner-1", "Out Now"),
            slide("banner-2", "A Label That Is Too Long"),
        ],
        recommended: row(8),
        on_sale: (0..6)
            .map(|index| {
                let mut card = home_card(
                    ["card-1", "card-3", "missing"][index % 3],
                    "",
                    "An example game on sale, Deluxe Edition",
                );
                card.card.category = None;
                card.card.action = Some(read(["$24.99  -50%", "$9.99  -75%"][index % 2]));
                card
            })
            .collect(),
        sections: vec![("What's Happening".to_owned(), row(5)), ("Few".to_owned(), row(2))],
    };
    let _ = app.update(Message::HomeLoaded(Ok(home)));
    let green = painting(1500, 500, [20, 70, 60], [190, 170, 90]);
    let red = painting(1500, 500, [120, 40, 20], [60, 20, 70]);
    for slot in [Slot::Hero, Slot::Tile] {
        add_picture(app, "banner-1", slot, green.clone());
        add_picture(app, "banner-2", slot, red.clone());
    }
    let wave = "M30 70Q90 10 150 70T270 70";
    add_picture(app, "banner-logo", Slot::HeroLogo, badge("#2d4a7d", wave, (300, 140)));
    add_picture(app, "card-1", Slot::Tile, green);
    add_picture(app, "card-3", Slot::Tile, red);
}

const NORMAL: Size = Size::new(1280.0, 800.0);

/// The messages of what a user does in a window of the usual size.
fn messages(app: &App, act: impl Fn(&mut Simulator<'_, Message>)) -> Vec<Message> {
    let mut ui = Simulator::with_size(iced::Settings::default(), NORMAL, client(app));
    act(&mut ui);
    ui.into_messages()
        // A row says where it is when it first shows.
        .filter(|message| !matches!(message, Message::RowScrolled(..)))
        .collect()
}

fn click_at(ui: &mut Simulator<'_, Message>, position: Point) {
    ui.point_at(position);
    ui.simulate(iced_test::simulator::click());
}

#[test]
fn page_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    app.page = Page::Home;
    render(&app, "home-loading");
    let _ = app.update(Message::HomeLoaded(Err("offline".to_owned())));
    render(&app, "home-failed");
    with_home(&mut app);
    app.heroes.clock.passed = home::STAY.mul_f32(0.6);
    render(&app, "home-page");
    with_sale(&mut app);
    render(&app, "home-sale");
    let _ = app.update(Message::TurnHero(Turn::To(1)));
    if let Some(leaving) = &mut app.heroes.leaving {
        leaving.since -= crate::slides::SLIDING / 3;
    }
    render(&app, "home-sliding");
    let _ = app.update(Message::HeroArrived);
    let _ = app.update(Message::TurnHero(Turn::To(0)));
    let _ = app.update(Message::HeroArrived);
    render_sized(&app, "home-small", SMALL);
    render_sized(&app, "home-tall", Size::new(1280.0, 1700.0));
    render_sized(&app, "home-large", Size::new(1920.0, 1080.0));
    let _ = app.update(Message::HomeLoaded(Err("offline".to_owned())));
    render(&app, "home-stale");

    for (collection, name) in [
        (Collection::Mine, "games-mine"),
        (Collection::Installed, "games-installed"),
        (Collection::All, "games-all"),
    ] {
        let _ = app.update(Message::ShowCollection(collection));
        render(&app, name);
    }
    render_sized(&app, "games-all-small", SMALL);
    app.menu = Some(Menu::Sort);
    render(&app, "games-sort");
    app.menu = None;
    let _ = app.update(Message::Search("example".to_owned()));
    render(&app, "games-search");
    let _ = app.update(Message::Search("nothing like it".to_owned()));
    render(&app, "games-search-nothing");
    let favorites = app.settings.favorites.replace(Vec::new());
    let _ = app.update(Message::ShowCollection(Collection::Favorites));
    render(&app, "games-no-favorites");
    app.settings.favorites = favorites;

    let _ = app.update(Message::ShowPage(Page::Web(WebPage::Shop)));
    render(&app, "web-shop");
    let _ = app.update(Message::SelectTitle("bnet-exa"));
    render(&app, "game-outside");
    let _ = app.update(Message::SelectTitle("bnet-soon"));
    render(&app, "game-announced");

    // The favorites bar.
    app.menu = Some(Menu::AddFavorite);
    render(&app, "bar-add");
    render_sized(&app, "bar-add-small", SMALL);
    app.menu = Some(Menu::Favorite("diablo4"));
    render(&app, "bar-remove");
    app.menu = None;
    render_sized(&app, "bar-overflow-small", SMALL);
    app.bar_open = true;
    render_sized(&app, "bar-open-small", SMALL);
}

#[test]
fn panel_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    with_home(&mut app);
    app.page = Page::Home;
    for (menu, name) in [
        (Menu::WhatsNew, "panel-loading-news"),
        (Menu::Notifications, "panel-no-notifications"),
        (Menu::Downloads, "panel-downloads"),
    ] {
        app.menu = Some(menu);
        render(&app, name);
    }
    app.menu = None;
    let cards = vec![
        home_card("card-1", "", "Look back at a made-up history and earn some made-up rewards!"),
        home_card("card-3", "", "Forge your own example"),
    ];
    let _ = app.update(Message::WhatsNewLoaded(Ok(cards)));
    render_sized(&app, "panel-dots-small", SMALL);
    for (menu, name) in [
        (Menu::WhatsNew, "panel-news"),
        (Menu::Notifications, "panel-notifications"),
    ] {
        app.menu = Some(menu);
        render(&app, name);
    }
    render_sized(&app, "panel-notifications-small", SMALL);
    app.installs.clear();
    app.menu = Some(Menu::Downloads);
    render(&app, "panel-downloads-none");
}

/// Diablo IV being updated, as far as `progress` says.
fn with_download(dir: &Path, progress: openbnet_install::Progress) -> App {
    let mut app = with_installs(dir);
    let _ = app.update(Message::Update("fenris"));
    app.downloads.fakes[0].1.set(progress);
    let _ = app.update(Message::TurnDownloads);
    app
}

#[test]
fn download_snapshots() {
    use crate::downloads::tests::loading;
    use openbnet_install::{Progress, State};
    let dir = tempfile::tempdir().unwrap();
    let state = |state| Progress { state, ..loading() };
    let empty = Progress {
        state: State::Preparing,
        downloaded: 0,
        download_total: 0,
        written: 0,
        write_total: 0,
        ..loading()
    };
    // About as wide as numbers get.
    let wide = Progress {
        downloaded: 37_243_170_000,
        download_total: 147_230_000_000,
        written: 243_170_000,
        write_total: 147_230_000_000,
        ..loading()
    };
    let failed = State::Failed("The drive is full: 3.20 GB more are needed.".to_owned());
    for (progress, name) in [
        (empty, "download-preparing"),
        (wide, "download-running"),
        (state(failed), "download-failed"),
    ] {
        let mut app = with_download(dir.path(), progress);
        render(&app, &format!("page-{name}"));
        app.menu = Some(Menu::Downloads);
        app.live.insert(("wow".to_owned(), Region::Us), Live::Ready("2.0".to_owned()));
        render(&app, name);
        if name == "download-running" {
            let _ = app.update(Message::Update("wow"));
            render(&app, "download-waiting");
            let _ = app.update(Message::RemoveDownload("fenris"));
            app.menu = None;
            render(&app, "download-remove-asked");
            let _ = app.update(Message::ConfirmRemoveDownload(false));
            app.menu = Some(Menu::Downloads);
            let _ = app.update(Message::PauseDownload("fenris"));
            app.downloads.fakes[0].1.state(State::Paused);
            let _ = app.update(Message::TurnDownloads);
            render(&app, "download-paused");
            app.menu = None;
            render(&app, "page-download-paused");
        }
    }
}

#[test]
fn install_snapshots() {
    use crate::installer::{Holds, Place};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    app.installs.remove("fenris");
    render(&app, "install-button");
    let _ = app.update(Message::Install("fenris"));
    render(&app, "install-asking");
    let result = Ok(crate::installer::tests::facts(false));
    let _ = app.update(Message::InstallFacts { product: "fenris", result });
    let dialog = app.install.as_mut().unwrap();
    dialog.folder = "/home/someone/Games/Example Game".into();
    dialog.place = Some(Place { free: Some(652_000_000_000), holds: Holds::Nothing });
    assert!(dialog.counting, "its files are counted");
    app.spins = 20;
    render(&app, "install-counting");
    let _ = app.update(Message::GameSize("fenris", Some(41_500_000_000)));
    render(&app, "install-ready");
    app.install.as_mut().unwrap().packs.choices = vec![crate::installer::Choice {
        pack: crate::installer::tests::pack(true),
        had: false,
        wanted: true,
        owned: false,
    }];
    let _ = app.update(Message::PackSizes { product: "fenris", sizes: Some(vec![75_894_674_367]) });
    render_sized(&app, "install-packs", SMALL);
    app.menu = Some(Menu::Language);
    render(&app, "install-language");
    app.menu = None;
    let start = messages(&app, |ui| press(ui, "Start Install"));
    assert!(matches!(start[..], [Message::StartInstall]), "{start:?}");
    let place = Place { free: Some(3_000_000_000), holds: Holds::Other };
    app.install.as_mut().unwrap().place = Some(place);
    render_sized(&app, "install-tight", SMALL);
}

/// Diablo II with its CD key.
#[test]
fn classic_snapshots() {
    use crate::installer::{Facts, Holds, Place};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_content(&mut app, "osi", "Diablo II: Resurrected");
    let _ = app.update(Message::SelectTitle("diablo2r"));
    render(&app, "classic-remaster");
    let _ = app.update(Message::SelectVersion("d2"));
    let library = app.account.as_mut().unwrap().library.as_mut().unwrap();
    let owned = std::mem::take(&mut library.entries);
    render(&app, "classic-not-owned");
    let keys = messages(&app, |ui| press(ui, "Show my keys"));
    let page = |url: &str| url.starts_with("https://account.battle.net/games");
    assert!(matches!(&keys[..], [Message::Follow(Target::Url(url))] if page(url)), "{keys:?}");
    app.account.as_mut().unwrap().library.as_mut().unwrap().entries = owned;
    render(&app, "classic-page");
    app.menu = Some(Menu::Version);
    render(&app, "classic-versions");
    app.menu = None;
    let _ = app.update(Message::Install("d2"));
    let facts = Facts::classic(openbnet_core::classic::find("d2").unwrap());
    let _ = app.update(Message::InstallFacts { product: "d2", result: Ok(facts) });
    let dialog = app.install.as_mut().unwrap();
    dialog.folder = "/home/someone/Games/Battle.net/Diablo II".into();
    dialog.place = Some(Place { free: Some(652_000_000_000), holds: Holds::Nothing });
    render_sized(&app, "classic-install", SMALL);
    app.install = None;
    let typed = "2468BC-DFGHJK".to_owned();
    app.key_dialog = Some(crate::installer::KeyDialog { product: "d2", typed, wrong: true });
    render_sized(&app, "classic-key", SMALL);
    let close = messages(&app, |ui| press(ui, "Cancel"));
    assert!(matches!(close[..], [Message::CloseKey]), "{close:?}");
    app.key_dialog = None;
    app.installs.insert("d2".to_owned(), present("1.14.1.68"));
    let _ = app.update(Message::OpenGameSettings("d2"));
    let _ = app.update(Message::UseLaunchOptions("d2", true));
    render(&app, "classic-settings");
    app.settings_open = false;
    let log = crate::model::log_path(&app.paths.data_dir, app.title);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, "example").unwrap();
    app.menu = Some(Menu::Options);
    render(&app, "game-options");
    let view = messages(&app, |ui| press(ui, "View Log"));
    assert!(matches!(&view[..], [Message::OpenLog(shown)] if *shown == log), "{view:?}");
}

/// What Warcraft II: Battle.net Edition needs to be played online.
#[test]
fn warcraft_ii_says_how_to_play_online() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    app.installs.insert("w2bn".to_owned(), present("2.0.2"));
    let _ = app.update(Message::SelectTitle("bnet-w2"));
    render(&app, "warcraft-2-note");
    let words = "Auto-login: Not used";
    let _ = messages(&app, |ui| drop(ui.find(words).expect(words)));
    // Nothing more to say of those without accounts.
    let _ = app.update(Message::SelectTitle("bnet-w1"));
    render(&app, "warcraft-1-note");
    let _ = messages(&app, |ui| {
        assert!(ui.find("Auto-login: Not used").is_ok());
        assert!(ui.find("A single-player game: there is nothing to sign in to.").is_ok());
    });
}

/// The regions of Diablo II: Resurrected, in the menu next to Play.
#[test]
fn the_region_is_chosen_next_to_play() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    app.account = signed_in();
    app.settings.client.online_services = true;
    app.settings.region = Region::Us;
    let mut license = crate::handoff::tests::license("OSI", "", "GLOBAL");
    license.title = Some("diablo2r".to_owned());
    let library = openbnet_account::Library {
        fetched_at: 1,
        entries: Vec::new(),
        skipped: Vec::new(),
        licenses: vec![license],
    };
    app.account.as_mut().unwrap().library = Some(library);
    app.installs.insert("osi".to_owned(), present("3.4.95032"));
    let _ = app.update(Message::SelectTitle("diablo2r"));
    let _ = app.update(Message::ToggleMenu(Menu::Options));
    if !crate::look::is_own() {
        // Also in the line below Play, which a look for the words finds first.
        let entry = Point::new(100.0, 694.0);
        let entered = messages(&app, |ui| click_at(ui, entry));
        let opens = |message: &Message| matches!(message, Message::RegionSubmenu(true));
        assert!(entered.iter().any(opens), "{entered:?}");
    }
    let _ = app.update(Message::RegionSubmenu(true));
    render(&app, "menu-regions");
    let chosen = messages(&app, |ui| press(ui, "Europe"));
    let is_chosen = |message: &Message| matches!(message, Message::SelectRegion(Region::Eu));
    assert!(chosen.iter().any(is_chosen), "{chosen:?}");
    let _ = app.update(Message::SelectRegion(Region::Eu));
    assert!(app.menu.is_none());
    render(&app, "region-chosen");
}

fn press(ui: &mut Simulator<'_, Message>, label: &str) {
    ui.click(label).expect("a control with this label");
}

/// The buttons of the download manager.
#[test]
fn downloads_are_paused_and_started_by_their_buttons() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_download(dir.path(), crate::downloads::tests::loading());
    app.menu = Some(Menu::Downloads);
    for product in ["wow", "wow_classic"] {
        let saved = crate::downloads::tests::saved(product, crate::downloads::Kind::Update);
        app.downloads.add(saved);
    }
    render(&app, "panel-downloads-queue");
    let pause = messages(&app, |ui| press(ui, "Pause all"));
    assert!(matches!(pause[..], [Message::PauseDownloads]), "{pause:?}");
    let _ = app.update(Message::PauseDownloads);
    let start = messages(&app, |ui| press(ui, "Start all"));
    assert!(matches!(start[..], [Message::StartDownloads]), "{start:?}");
}

#[test]
fn the_panels_open_from_the_top() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    let cards = vec![home_card("card-1", "", "Something new")];
    let _ = app.update(Message::WhatsNewLoaded(Ok(cards)));
    let x = NORMAL.width - 218.0 - 18.0 - 13.0;
    for (left, menu) in [
        (56.0, Menu::Downloads),
        (28.0, Menu::WhatsNew),
        (0.0, Menu::Notifications),
    ] {
        let opened = messages(&app, |ui| click_at(ui, Point::new(x - left, 41.0)));
        assert!(matches!(opened[..], [Message::ToggleMenu(open)] if open == menu), "{opened:?}");
    }
    app.menu = Some(Menu::Downloads);
    let game = messages(&app, |ui| {
        // Below the heading; the same name is on the page.
        click_at(ui, Point::new(x - 180.0, 41.0 + 13.0 + 4.0 + 90.0));
    });
    assert!(matches!(game[..], [Message::SelectVersion("fenris")]), "{game:?}");
}

/// The download manager and What's New show only while they have something;
/// the bell is always there, where the last of them was.
#[test]
fn empty_panels_hide_their_icons() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    app.installs.clear();
    let x = NORMAL.width - 218.0 - 18.0 - 13.0;
    let at = |app: &App, left: f32| messages(app, |ui| click_at(ui, Point::new(x - left, 41.0)));
    let bell = at(&app, 0.0);
    assert!(matches!(bell[..], [Message::ToggleMenu(Menu::Notifications)]), "{bell:?}");
    assert!(at(&app, 28.0).is_empty(), "no What's New, no download manager");

    let cards = vec![home_card("card-1", "", "Something new")];
    let _ = app.update(Message::WhatsNewLoaded(Ok(cards)));
    let news = at(&app, 28.0);
    assert!(matches!(news[..], [Message::ToggleMenu(Menu::WhatsNew)]), "{news:?}");
    app.menu = Some(Menu::WhatsNew);
    let _ = app.update(Message::ClearWhatsNew);
    assert_eq!(app.menu, None, "its panel goes with it");
    assert!(at(&app, 28.0).is_empty());
}

/// "View" opens the chat and takes the notification off; reading it does not.
#[test]
fn the_bell_keeps_a_chat_until_it_is_viewed_or_dismissed() {
    use openbnet_social::notifications::Change;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let chat = |time| Notification {
        id: Id::Whisper(7),
        title: "Lee#5678".to_owned(),
        text: "hi".to_owned(),
        time,
        read: false,
        count: 1,
        real_id: false,
    };
    app.notifications.apply([Change::Added(chat(100))]);
    let _ = app.update(Message::ToggleMenu(Menu::Notifications));
    assert_eq!(app.notifications.list().len(), 1, "seen, not gone");
    assert_eq!(app.notifications.unread_count(), 0);
    let _ = app.update(Message::ViewNotification(Id::Whisper(7)));
    assert!(app.notifications.list().is_empty());
    assert_eq!(app.chats.open, Some(crate::chat::Room::Whisper(7)));
    assert_eq!(app.menu, None);
    assert_eq!(app.settings.notification_marks.get("whisper:7"), Some(&(100, 100)));
}

/// "Leave Group" asks the owner to give the group away first, or to end it
/// when no one else is in it; and the headings of "Notification Settings"
/// set every channel, only while notifications are enabled.
#[test]
fn the_group_menu_leads_to_the_right_dialog() {
    use crate::chat::{Channel, Dialog, Group as ChatGroup, Member, Notify};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let member = |account, role| Member { account, name: "Pat".to_owned(), battle_tag: "Pat#1234".to_owned(), online: true, role, voice: None };
    let channel = |id| Channel {
        id,
        name: "General".to_owned(),
        description: String::new(),
        everyone: true,
        lines: Vec::new(),
        unread: false,
        loaded: true,
        voice: true,
    };
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: String::new(),
        channels: vec![channel(1), channel(2)],
        members: vec![member(1, 1), member(2, 4)],
        role: 1,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    });
    app.chats.group_menu = Some(5);
    let _ = app.update(Message::LeaveGroup(5));
    assert_eq!(app.chats.group_menu, None);
    assert_eq!(app.chats.dialog, Some(Dialog::LeaveOwner { group: 5 }));
    let _ = app.update(Message::TransferOwnership);
    let _ = app.update(Message::TransferChoose(2));
    assert!(matches!(app.chats.dialog, Some(Dialog::TransferOwner { chosen: Some(2), .. })));
    let _ = app.update(Message::Social(crate::link::Update::OwnerAssigned { group: 5, done: true }));
    assert!(matches!(&app.chats.dialog, Some(Dialog::Leave { name, .. }) if name == "Example"));
    app.chats.groups[0].members.truncate(1);
    let _ = app.update(Message::LeaveGroup(5));
    assert!(matches!(app.chats.dialog, Some(Dialog::LeaveAndDelete { .. })));
    app.chats.groups[0].role = 4;
    let _ = app.update(Message::LeaveGroup(5));
    assert!(matches!(app.chats.dialog, Some(Dialog::Leave { .. })));
    app.chats.open = Some(crate::chat::Room::Channel { group: 5, channel: 1 });
    let _ = app.update(Message::Social(crate::link::Update::GroupLeft { group: 5, done: true }));
    assert_eq!((app.chats.dialog.clone(), app.chats.open), (None, None));

    let _ = app.update(Message::OpenNotifications(5));
    let _ = app.update(Message::ChannelNotify(None, Notify::Nothing));
    let _ = app.update(Message::NotificationsEnabled(false));
    let _ = app.update(Message::ChannelNotify(Some(1), Notify::Mentions));
    let Some(Dialog::Notifications { settings, .. }) = &app.chats.dialog else { panic!() };
    assert!(!settings.enabled);
    assert_eq!((settings.of(1), settings.of(2)), (Notify::Nothing, Notify::Nothing));
}

/// A plain member's Add People and menu lead to "Suggest a Member"; one
/// friend goes on to "Add a Note"; leaders, moderators and owners invite.
#[test]
fn a_member_suggests_and_those_who_run_the_group_invite() {
    use crate::chat::{Channel, Dialog, Group as ChatGroup, Member};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.friends = Some(vec![crate::friends::Friend {
        id: "42".to_owned(),
        battle_tag: "Lee#5678".to_owned(),
        status: crate::friends::Status::Online,
        activity: None,
        game: None,
        favorite: false,
        since: None,
        note: None,
        real_id: false,
        full_name: None,
    }]);
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: String::new(),
        channels: vec![Channel {
            id: 1,
            name: "General".to_owned(),
            description: String::new(),
            everyone: true,
            lines: Vec::new(),
            unread: false,
            loaded: true,
            voice: true,
        }],
        members: vec![Member { account: 1, name: "Pat".to_owned(), battle_tag: "Pat#1234".to_owned(), online: true, role: 4, voice: None }],
        role: 4,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    });
    let _ = app.update(Message::InviteMembers(5));
    assert!(matches!(app.chats.dialog, Some(Dialog::Suggest { group: 5, .. })));
    let _ = app.update(Message::SendSuggestions);
    assert!(matches!(app.chats.dialog, Some(Dialog::Suggest { .. })), "nothing chosen");
    let _ = app.update(Message::SuggestToggle(42));
    let _ = app.update(Message::SendSuggestions);
    let Some(Dialog::SuggestNote { account: 42, name, .. }) = &app.chats.dialog else {
        panic!("no note: {:?}", app.chats.dialog)
    };
    assert_eq!(name, "Lee#5678");
    // The note holds 100 characters; Enter sends it.
    let paste = iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
        std::sync::Arc::new("x".repeat(150)),
    ));
    let _ = app.update(Message::DialogEdit(paste));
    assert_eq!(app.dialog_text.text().trim_end().chars().count(), crate::chat::NOTE_LIMIT);
    let enter = iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Enter);
    let _ = app.update(Message::DialogEdit(enter));
    assert!(matches!(app.chats.dialog, Some(Dialog::SuggestNote { busy: true, .. })));
    let refused = Err("You already suggested this person to this group.".to_owned());
    let _ = app.update(Message::Social(crate::link::Update::Suggested(refused)));
    assert!(matches!(&app.chats.dialog, Some(Dialog::SuggestNote { busy: false, error: Some(_), .. })));
    let _ = app.update(Message::SubmitSuggestNote);
    let _ = app.update(Message::Social(crate::link::Update::Suggested(Ok(()))));
    assert_eq!(app.chats.dialog, None);
    // The menu says so too.
    let _ = app.update(Message::SuggestMembers(5));
    assert!(matches!(app.chats.dialog, Some(Dialog::Suggest { .. })));
    for role in [1, 2, 3] {
        app.chats.dialog = None;
        app.chats.groups[0].role = role;
        let _ = app.update(Message::InviteMembers(5));
        assert!(matches!(app.chats.dialog, Some(Dialog::Invite { .. })), "role {role} invites");
    }
    // A leader's banner opens Members › Suggested.
    app.chats.groups[0].role = 2;
    let _ = app.update(Message::ReviewSuggestions(5));
    let Some(Dialog::GroupSettings(settings)) = &app.chats.dialog else { panic!() };
    assert_eq!(
        (settings.section, settings.list),
        (crate::chat::Section::Members, crate::chat::MemberList::Suggested)
    );
}

/// A choice under a channel's bell sets that channel only, at once, and
/// closes the menu; "Manage group notifications" opens the whole dialog.
#[test]
fn the_bell_sets_its_channel_at_once() {
    use crate::chat::{Channel, Dialog, Group as ChatGroup, Notifications, Notify};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let channel = |id| Channel {
        id,
        name: "General".to_owned(),
        description: String::new(),
        everyone: true,
        lines: Vec::new(),
        unread: false,
        loaded: true,
        voice: true,
    };
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: String::new(),
        channels: vec![channel(1), channel(2)],
        members: Vec::new(),
        role: 4,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    });
    let mut before = Notifications { enabled: false, ..Notifications::default() };
    before.channels.insert(2, Notify::Mentions);
    app.chats.notifications.insert(5, before.clone());

    let _ = app.update(Message::BellMenu(Some((5, 1))));
    assert_eq!(app.chats.bell_menu, Some((5, 1)));
    let _ = app.update(Message::BellNotify(5, 1, Notify::Nothing));
    assert_eq!(app.chats.bell_menu, None);
    let after = &app.chats.notifications[&5];
    assert_eq!((after.enabled, after.of(1), after.of(2)), (false, Notify::Nothing, Notify::Mentions));
    assert!(after.silent(1) && before.silent(2));
    // "All" stays listed, so that the server undoes the earlier choice.
    let undone = after.with(1, Notify::All);
    assert_eq!(undone.channels.get(&1), Some(&Notify::All));
    let sent = crate::link::club_settings(&undone);
    assert!(sent.streams.contains(&(1, openbnet_social::club::filter::NONE)));

    let _ = app.update(Message::BellMenu(Some((5, 1))));
    let _ = app.update(Message::OpenNotifications(5));
    assert_eq!(app.chats.bell_menu, None);
    assert!(matches!(app.chats.dialog, Some(Dialog::Notifications { group: 5, .. })));
}

/// The star of a cover makes it a favorite, the rest of it opens its page.
#[test]
fn a_cover_and_its_star_are_two_buttons() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    let _ = app.update(Message::ShowCollection(Collection::All));
    let id = app.covers()[0].title.id;
    // The corner of the first cover.
    let (x, y) = (173.0, 68.0 + 47.0 + 50.0);
    let star = messages(&app, |ui| click_at(ui, Point::new(x + 12.0, y + 12.0)));
    assert!(matches!(star[..], [Message::ToggleFavorite(star)] if star == id), "{star:?}");
    let cover = messages(&app, |ui| click_at(ui, Point::new(x + 90.0, y + 100.0)));
    assert!(matches!(cover[..], [Message::SelectTitle(cover)] if cover == id), "{cover:?}");
}

#[test]
fn the_favorites_bar_is_edited() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    let [first, second, third] = [0, 1, 2].map(|index| app.favorites()[index].id);
    let (from, to) = (tab_of(&app, first), tab_of(&app, third));

    // A right click opens the menu, whose entry removes it.
    let right = mouse::Button::Right;
    let opened = messages(&app, |ui| {
        ui.point_at(from);
        ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(right))]);
    });
    assert!(matches!(opened[..], [Message::ToggleMenu(Menu::Favorite(id))] if id == first));
    app.menu = Some(Menu::Favorite(first));
    let removed = messages(&app, |ui| {
        ui.click("Remove from Favorites").unwrap();
    });
    assert!(matches!(removed[..], [Message::ToggleFavorite(id)] if id == first));
    app.menu = None;

    // Dragged over another: moved, and not clicked. A little shake is a
    // click.
    let drag = |to: Point| {
        messages(&app, move |ui| {
            ui.point_at(from);
            ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
            ui.point_at(to);
            ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: to })]);
            ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        })
    };
    let moved = drag(Point::new(to.x - 5.0, to.y));
    assert!(
        matches!(moved[..], [Message::MoveFavorite { id, before }]
            if id == first && before == Some(third)),
        "{moved:?}, {second}"
    );
    let clicked = drag(Point::new(from.x + 3.0, from.y));
    assert!(matches!(clicked[..], [Message::SelectTitle(id)] if id == first), "{clicked:?}");
    // Dropped where it was, or back on itself: nothing.
    assert!(drag(Point::new(from.x + 20.0, from.y)).is_empty());

    // The button at the end.
    app.menu = Some(Menu::AddFavorite);
    let added = messages(&app, |ui| {
        ui.click("Announced Game").unwrap();
    });
    assert!(matches!(added[..], [Message::ToggleFavorite("bnet-soon")]), "{added:?}");
    let all = messages(&app, |ui| {
        ui.click("Manage All Favorites").unwrap();
    });
    assert!(matches!(all[..], [Message::ShowCollection(Collection::All)]), "{all:?}");
}

/// The bar opens over the page: a click on it does not reach what is below.
#[test]
fn favorites_that_do_not_fit_show_over_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    let all = app.shelf.entries().iter().map(|entry| entry.title.id.to_owned());
    app.settings.favorites = Some(all.collect());
    let fit = shelf::fitting(app.favorites().len(), 1020.0 - 36.0);
    let hidden = app.favorites().len() - fit;
    assert!(hidden > 1);
    let opened = messages(&app, |ui| {
        ui.click(format!("+{hidden}").as_str()).unwrap();
    });
    assert!(matches!(opened[..], [Message::ToggleBar]), "{opened:?}");
    let _ = app.update(Message::ToggleBar);
    let below = Point::new(141.5 + shelf::TAB_WIDTH, 90.0 + 47.0);
    let id = app.favorites()[fit + 1].id;
    let clicked = messages(&app, |ui| click_at(ui, below));
    assert!(matches!(clicked[..], [Message::SelectTitle(chosen)] if chosen == id), "{clicked:?}");
    let beside = messages(&app, |ui| click_at(ui, Point::new(900.0, 137.0)));
    assert!(beside.is_empty(), "{beside:?}");
    render(&app, "bar-open-wide");
}

#[test]
fn the_home_page_turns_scrolls_and_follows() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    with_home(&mut app);
    app.page = Page::Home;
    let of = |act: &dyn Fn(&mut Simulator<'_, Message>)| -> Vec<Message> {
        let hover = |message: &Message| matches!(message, Message::HoverHero(..));
        messages(&app, act).into_iter().filter(|message| !hover(message)).collect()
    };
    let turned = of(&|ui| {
        ui.click("Out Now").unwrap();
    });
    assert!(matches!(turned[..], [Message::TurnHero(Turn::To(2))]), "{turned:?}");
    let followed = of(&|ui| {
        ui.click("Learn More").unwrap();
    });
    assert!(matches!(followed[..], [Message::Follow(_)]), "{followed:?}");
    let shop = of(&|ui| {
        ui.click("Visit Shop").unwrap();
    });
    // The first is that of "Recommended on Sale", while a sale is on.
    let sale = "https://shop.battle.net/sale?autoRegion=true";
    assert!(
        matches!(&shop[..], [Message::Follow(Target::Url(url))] if url == sale),
        "{shop:?}"
    );
}

/// Clicks through the menus the way a user does.
#[test]
fn menus_open_choose_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), wow_settings());
    app.account = with_licenses();
    with_content(&mut app, "wow", "Example version");

    let messages = |app: &App, act: &dyn Fn(&mut Simulator<'_, Message>)| -> Vec<Message> {
        let size = Size::new(1280.0, 800.0);
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(app));
        act(&mut ui);
        ui.into_messages().collect()
    };
    let apply = |app: &mut App, messages: Vec<Message>| {
        for message in messages {
            let _ = app.update(message);
        }
    };

    let opened = messages(&app, &|ui| {
        ui.click("Example version").unwrap();
    });
    assert!(matches!(opened[..], [Message::ToggleMenu(Menu::Version)]), "{opened:?}");
    apply(&mut app, opened);

    // Escape and a click elsewhere close it, and do nothing else.
    let escape = messages(&app, &|ui| {
        ui.tap_key(iced::keyboard::key::Named::Escape);
    });
    assert!(matches!(escape[..], [Message::CloseMenu]), "{escape:?}");
    let outside = messages(&app, &|ui| {
        ui.point_at(Point::new(1150.0, 600.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(matches!(outside[..], [Message::CloseMenu]), "{outside:?}");

    // A version of another tab.
    let chosen = messages(&app, &|ui| {
        ui.click("Burning Crusade Anniversary").unwrap();
    });
    assert!(matches!(chosen[..], [Message::SelectVersion("wow_anniversary")]), "{chosen:?}");
    apply(&mut app, chosen);
    assert_eq!(app.menu, None);
    assert_eq!(app.title.id, "wow-classic");
    assert_eq!(app.product(), "wow_anniversary");
}

/// The page of Diablo II made from the shop's real pages, without and with
/// its expansion, and its cover. As [`live_content`] needs.
#[test]
#[ignore = "needs network"]
fn live_classic_page() {
    let dir = PathBuf::from(std::env::var_os("OPENBNET_SNAPSHOT_DIR").expect("a directory"));
    let content = openbnet_content::Content::new(&dir.join("live-cache"));
    let settings = Settings { selected_title: Some("diablo2".to_owned()), ..Settings::default() };
    let mut app = app(&dir.join("live-classic-settings"), settings);
    app.account = with_licenses();
    app.page = Page::Game;
    for classic in &openbnet_core::classic::ALL {
        let slug = classic.page.trim_start_matches("shop:");
        let result = content.shop_product(slug, Region::Us).map_err(|error| error.to_string());
        let product = classic.product;
        let _ = app.update(Message::ShopProductLoaded { product, result, cached: false });
    }
    let load_pictures = |app: &mut App| loop {
        let keys = app.gallery.request(&app.pictures(), 0);
        if keys.is_empty() {
            break;
        }
        for key in keys {
            let picture = crate::backend::picture(&content, &key);
            app.gallery.finish(&key, picture.ok(), 0);
        }
    };
    app.installs.insert("d2".to_owned(), crate::model::Installed::Present {
        root: "/games/Diablo II".into(),
        version: "1.14.3".to_owned(),
        unfinished: None,
    });
    load_pictures(&mut app);
    render(&app, "live-diablo-ii");
    app.installs.insert("d2lod".to_owned(), app.installs["d2"].clone());
    load_pictures(&mut app);
    render(&app, "live-diablo-ii-lod");
    app.page = Page::Library;
    load_pictures(&mut app);
    render(&app, "live-diablo-ii-library");
}

/// Shows the publisher's real content, for checking the layout against it.
/// Needs the network and `OPENBNET_SNAPSHOT_DIR`, where the pictures stay:
/// they must not be added to the repository. Set `ICED_TEST_BACKEND` to
/// `tiny-skia`: wgpu uploads large pictures only after the first frame.
#[test]
#[ignore = "needs network"]
fn live_content() {
    let dir = PathBuf::from(std::env::var_os("OPENBNET_SNAPSHOT_DIR").expect("a directory"));
    let content = openbnet_content::Content::new(&dir.join("live-cache"));
    let presentations =
        Arc::new(crate::backend::fetch_presentations(&content, Region::Us).expect("catalog"));
    let start = |selected: &str| {
        let settings = Settings {
            selected_title: Some(selected.to_owned()),
            ..Settings::default()
        };
        let mut app = app(&dir.join("live-settings"), settings);
        app.account = with_licenses();
        let region = app.settings.region;
        let result = Ok(presentations.clone());
        let _ = app.update(Message::CatalogLoaded { region, result });
        app.page = Page::Game;
        app
    };
    let load_pictures = |app: &mut App, name: &str| loop {
        let keys = app.gallery.request(&app.pictures(), 0);
        if keys.is_empty() {
            break;
        }
        for key in keys {
            let picture = crate::backend::picture(&content, &key);
            match &picture {
                Ok(Picture::Raster { .. }) => {}
                Ok(Picture::Vector { .. }) => eprintln!("{name}: {:?} svg", key.slot),
                Err(error) => eprintln!("{name}: {:?}: {error}", key.slot),
            }
            app.gallery.finish(&key, picture.ok(), 0);
        }
    };

    let mut app = start("wow");
    let home = crate::backend::fetch_home(&content, None).expect("home page");
    let _ = app.update(Message::HomeLoaded(Ok(home)));
    app.installs.insert("wow".to_owned(), present("1.2.3"));
    app.page = Page::Home;
    load_pictures(&mut app, "home");
    app.heroes.clock.passed = home::STAY.mul_f32(0.6);
    render(&app, "live-home-first");
    render_sized(&app, "live-home-small", SMALL);
    render_sized(&app, "live-home-tall", Size::new(1280.0, 2400.0));
    for slide in 1..app.home.heroes() {
        let _ = app.update(Message::TurnHero(Turn::To(slide)));
        let _ = app.update(Message::HeroArrived);
        render(&app, &format!("live-home-slide-{slide}"));
    }
    app.settings.last_played.insert("wow".to_owned(), 1);
    let _ = app.update(Message::ShowCollection(Collection::All));
    load_pictures(&mut app, "games");
    render(&app, "live-games-first");
    render_sized(&app, "live-games-small", SMALL);
    render_sized(&app, "live-games-tall", Size::new(1280.0, 2400.0));
    app.menu = Some(Menu::AddFavorite);
    render(&app, "live-add-favorite");
    app.menu = None;
    app.settings.favorites =
        Some(app.shelf.entries().iter().map(|entry| entry.title.id.to_owned()).collect());
    app.bar_open = true;
    load_pictures(&mut app, "bar");
    render(&app, "live-bar-open");
    for collection in Collection::OWN.into_iter().chain(Collection::GENERAL) {
        eprintln!("{}: {}", collection.name(), app.collection(collection).len());
    }

    for id in [
        "wow", "wow-forever", "wow-classic", "diablo4", "overwatch", "warcraft3", "arcade",
        "bnet-auks", "bnet-drac", "bnet-w2", "bnet-aqua",
    ] {
        let mut app = start("wow");
        let _ = app.update(Message::SelectTitle(
            app.shelf.title(id).unwrap_or_else(|| panic!("no {id}")).id,
        ));
        let product = app.product();
        let id_of_page = app.presentation(product).and_then(|shown| shown.content_id.clone());
        if let Some(id) = id_of_page {
            let mut page = PageState::default();
            page.fetch.begin(0);
            match content.page(&id) {
                Ok(fetched) => page.fetched(Some(fetched), 0),
                Err(error) => eprintln!("{product}: {error}"),
            }
            app.pages.insert(id, page);
        }
        load_pictures(&mut app, product);
        render(&app, &format!("live-page-{id}"));
    }
}

/// The window opens on the Groups and Chats page the first time, with
/// nothing chosen; closed and opened again, it shows what was chosen last.
#[test]
fn chats_open_where_they_were_left() {
    use crate::chat::Room;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.chats.conversation_mut(9, "Pat#1234");
    let _ = app.update(Message::OpenChats);
    assert_eq!(app.chats.open, None, "nothing chosen the first time");
    let _ = app.update(Message::OpenRoom(Room::Whisper(9)));
    if let Some(id) = app.chats.window {
        let _ = app.update(Message::WindowClosed(id));
    }
    let _ = app.update(Message::OpenChats);
    assert_eq!(app.chats.open, Some(Room::Whisper(9)));
}

/// A moderator opens Group Settings on its profile, which they may only
/// read, and may change the message of the day; a plain member may do
/// neither.
#[test]
fn moderators_manage_members_but_not_the_profile() {
    use crate::chat::{Dialog, Group as ChatGroup, Section};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let group = |role| ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: "Games on Friday nights.".to_owned(),
        channels: Vec::new(),
        members: Vec::new(),
        role,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    };
    app.chats.groups.push(group(3));
    let _ = app.update(Message::OpenGroupSettings(5));
    let Some(Dialog::GroupSettings(settings)) = &app.chats.dialog else { panic!("no settings") };
    assert_eq!(settings.section, Section::Profile);
    write(crate::view::chats(&app), "chat-gs-moderator", BIG_CHATS);
    let _ = app.update(Message::EditMessageOfTheDay(5));
    assert!(matches!(app.chats.dialog, Some(Dialog::MessageOfTheDay { .. })));
    app.chats.dialog = None;
    app.chats.groups[0] = group(4);
    let _ = app.update(Message::OpenGroupSettings(5));
    let _ = app.update(Message::EditMessageOfTheDay(5));
    assert!(app.chats.dialog.is_none());
}

/// "Take Tour": its three steps, each lighting one part of the window, and
/// the card under the menu's icon at the end.
#[test]
fn tour_snapshots() {
    use crate::tour::{Action, Tour};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    // From a page without the favorites bar, it starts on the home page.
    let _ = app.update(Message::ShowPage(Page::Web(WebPage::Shop)));
    app.menu = Some(Menu::App);
    let _ = app.update(Message::Tour(Action::Start));
    assert_eq!((app.tour, app.menu, app.page), (Some(Tour::Step(0)), None, Page::Home));
    with_home(&mut app);
    app.heroes.clock.passed = home::STAY.mul_f32(0.6);
    for name in ["tour-nav", "tour-favorites", "tour-social"] {
        render(&app, name);
        // Nothing under the dim takes a click; the card's buttons do.
        let dimmed = messages(&app, |ui| click_at(ui, Point::new(600.0, 500.0)));
        assert!(dimmed.is_empty(), "{dimmed:?}");
        let next = messages(&app, |ui| press(ui, "Next"));
        assert!(matches!(next[..], [Message::Tour(Action::Next)]), "{next:?}");
        let _ = app.update(Message::Tour(Action::Next));
    }
    assert_eq!(app.tour, Some(Tour::Conclusion));
    render(&app, "tour-conclusion");
    // The page takes clicks again.
    let menu = messages(&app, |ui| click_at(ui, Point::new(40.0, 40.0)));
    assert!(matches!(menu[..], [Message::ToggleMenu(Menu::App)]), "{menu:?}");
    let _ = app.update(Message::Escape);
    assert_eq!(app.tour, None);

    // Skipped, or ended by Escape, it ends on the same card.
    let _ = app.update(Message::Tour(Action::Start));
    let skip = messages(&app, |ui| press(ui, "Skip Tour"));
    assert!(matches!(skip[..], [Message::Tour(Action::Skip)]), "{skip:?}");
    let _ = app.update(Message::Escape);
    assert_eq!(app.tour, Some(Tour::Conclusion));
    let done = messages(&app, |ui| press(ui, "Got it"));
    assert!(matches!(done[..], [Message::Tour(Action::Dismiss)]), "{done:?}");

    // The menu with its links to the mobile app and BlizzCon and the tour.
    app.tour = None;
    app.menu = Some(Menu::App);
    render(&app, "menu-app-full");
    let tour = messages(&app, |ui| press(ui, "Take Tour"));
    assert!(matches!(tour[..], [Message::Tour(Action::Start)]), "{tour:?}");
    let blizzcon = messages(&app, |ui| press(ui, "BlizzCon"));
    assert!(matches!(blizzcon[..], [Message::OpenBlizzCon]), "{blizzcon:?}");
    let mobile = messages(&app, |ui| press(ui, "Mobile App"));
    assert!(
        matches!(&mobile[..], [Message::Follow(Target::Url(url))]
            if url == "https://nydus.battle.net/App/enUS/client/mobile?targetRegion=US"),
        "{mobile:?}"
    );
}

/// Remove and Ban ask first, then close once the server took them; one
/// removed is told why, with the group's name.
#[test]
fn removing_and_banning_ask_first() {
    use crate::chat::{Dialog, Group as ChatGroup, MemberEntry, MemberMenu, Member};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let member = |account, role| Member { account, name: "Pat".to_owned(), battle_tag: "Pat#1234".to_owned(), online: true, role, voice: None };
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: String::new(),
        channels: Vec::new(),
        members: vec![member(1, 4)],
        role: 3,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    });
    let here = MemberMenu { group: 5, account: 1, line: None };
    let _ = app.update(Message::MemberMenu(Some(here)));
    // A moderator may not ban.
    let _ = app.update(Message::MemberDo(here, MemberEntry::Ban));
    assert_eq!((app.chats.member_menu, app.chats.dialog.clone()), (None, None));
    let _ = app.update(Message::MemberDo(here, MemberEntry::Remove));
    assert!(matches!(&app.chats.dialog, Some(Dialog::RemoveMember { account: 1, name, .. }) if name == "Pat"));
    let _ = app.update(Message::ConfirmRemoveMember);
    assert!(matches!(app.chats.dialog, Some(Dialog::RemoveMember { busy: true, .. })));
    let _ = app.update(Message::Social(crate::link::Update::MemberRemoved(Err(None))));
    assert!(matches!(app.chats.dialog, Some(Dialog::RemoveMember { busy: false, error: Some(_), .. })));
    let _ = app.update(Message::Social(crate::link::Update::MemberRemoved(Ok(()))));
    assert_eq!(app.chats.dialog, None);
    // A leader bans, with a reason of at most 200 characters.
    app.chats.groups[0].role = 2;
    let _ = app.update(Message::MemberDo(here, MemberEntry::Ban));
    assert!(matches!(app.chats.dialog, Some(Dialog::BanMember { .. })));
    let paste = iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
        std::sync::Arc::new("x".repeat(250)),
    ));
    let _ = app.update(Message::DialogEdit(paste));
    assert_eq!(app.dialog_text.text().trim_end().chars().count(), crate::chat::BAN_REASON_LIMIT);
    // Removed by a moderator: told, with the group's name.
    let _ = app.update(Message::Social(crate::link::Update::RemovedFromGroup { group: 5, banned: true }));
    assert_eq!(app.chats.dialog, Some(Dialog::Removed { group: "Example".to_owned(), banned: true, chat: false }));
    // A report asked for from the group's window shows over it.
    let _ = app.update(Message::MemberDo(here, MemberEntry::Report));
    assert!(app.chats.person_dialogs && app.report.is_some());
}

/// "Block..." from the menu on someone in a group asks, says when it was
/// done and closes itself; the channel then shows them blocked, and
/// "Unblock" takes that back at once.
#[test]
fn blocking_from_a_channel() {
    use crate::app::FriendDialog;
    use crate::chat::{Group as ChatGroup, Member, MemberEntry, MemberMenu};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    let pat = Member { account: 1, name: "Pat".to_owned(), battle_tag: "Pat#1234".to_owned(), online: true, role: 4, voice: None };
    app.chats.groups.push(ChatGroup {
        id: 5,
        name: "Example".to_owned(),
        message: None,
        description: String::new(),
        channels: Vec::new(),
        members: vec![pat],
        role: 4,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
    });
    let here = MemberMenu { group: 5, account: 1, line: None };
    let _ = app.update(Message::MemberMenu(Some(here)));
    let _ = app.update(Message::MemberDo(here, MemberEntry::Block));
    assert!(app.chats.person_dialogs);
    assert!(matches!(&app.friend_dialog, Some(FriendDialog::BlockMember { account: 1, busy: false, done: false, .. })));
    // Not connected in a test: it says so and stays.
    let _ = app.update(Message::ConfirmFriendDialog);
    assert!(matches!(&app.friend_dialog, Some(FriendDialog::BlockMember { busy: false, error: Some(_), .. })));
    app.friend_dialog = Some(FriendDialog::BlockMember {
        account: 1,
        name: "Pat".to_owned(),
        busy: true,
        done: false,
        error: None,
    });
    let _ = app.update(Message::Social(crate::link::Update::Blocked { account: 1, done: false }));
    assert!(matches!(&app.friend_dialog, Some(FriendDialog::BlockMember { busy: false, done: false, error: Some(_), .. })));
    assert!(app.blocked.is_empty());
    let _ = app.update(Message::Social(crate::link::Update::Blocked { account: 1, done: true }));
    assert!(matches!(&app.friend_dialog, Some(FriendDialog::BlockMember { done: true, .. })));
    assert_eq!(app.blocked, vec![(1, "Pat#1234".to_owned())]);
    // Another's closing does nothing; its own closes it.
    let _ = app.update(Message::BlockShown(2));
    assert!(app.friend_dialog.is_some());
    let _ = app.update(Message::BlockShown(1));
    assert!(app.friend_dialog.is_none());
    // Unblock: at once, and kept so when the server agrees.
    let _ = app.update(Message::MemberDo(here, MemberEntry::Unblock));
    assert!(app.blocked.is_empty());
    let _ = app.update(Message::Social(crate::link::Update::Unblocked {
        battle_tag: "Pat#1234".to_owned(),
        done: true,
    }));
    assert!(app.blocked.is_empty());
}

/// A chat of several friends, as two accounts of the reference recording
/// showed one: the account (1234) and two friends, one renamed and one
/// named after its members.
fn with_multichat(app: &mut App, named: &str) {
    use crate::chat::{Channel, Group as ChatGroup, Member};
    let friend = |id: &str, tag: &str, full: Option<&str>| crate::friends::Friend {
        id: id.to_owned(),
        battle_tag: tag.to_owned(),
        status: crate::friends::Status::Online,
        activity: None,
        game: None,
        favorite: false,
        since: None,
        note: None,
        real_id: full.is_some(),
        full_name: full.map(str::to_owned),
    };
    app.account = signed_in();
    app.friends = Some(vec![
        friend("1", "Pat#1234", Some("Pat Example")),
        friend("2", "Lee#5678", None),
        friend("3", "Sam#9012", None),
    ]);
    let member = |account, name: &str, online| Member {
        account,
        name: name.to_owned(),
        battle_tag: format!("{name}#1111"),
        online,
        role: 4,
        voice: None,
    };
    app.chats.groups.push(ChatGroup {
        id: 9,
        name: String::new(),
        message: None,
        description: String::new(),
        channels: vec![Channel {
            id: 3,
            name: named.to_owned(),
            description: String::new(),
            everyone: true,
            lines: Vec::new(),
            unread: false,
            loaded: true,
            voice: true,
        }],
        members: vec![member(1, "Pat", true), member(1234, "Example", true), member(2, "Lee", false)],
        role: 4,
        privacy: crate::chat::Privacy::default(),
        multichat: true,
        invited: Vec::new(),
    });
    app.chats.conversation_mut(3, "Sam#9012");
    app.chats.expanded = true;
}

#[test]
fn multichat_snapshots() {
    use crate::chat::{Dialog, MemberMenu, Room};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    with_multichat(&mut app, "");
    write(crate::view::chats(&app), "mchat-rail", BIG_CHATS);
    app.chats.open = Some(Room::Channel { group: 9, channel: 3 });
    write(crate::view::chats(&app), "mchat-view", BIG_CHATS);
    app.chats.group_menu = Some(9);
    write(crate::view::chats(&app), "mchat-dropdown", BIG_CHATS);
    app.chats.group_menu = None;
    app.chats.bell_menu = Some((9, 3));
    write(crate::view::chats(&app), "mchat-bellmenu", BIG_CHATS);
    app.chats.bell_menu = None;
    app.chats.member_menu = Some(MemberMenu { group: 9, account: 2, line: None });
    write(crate::view::chats(&app), "mchat-person", BIG_CHATS);
    app.chats.member_menu = None;
    let _ = app.update(Message::RenameChat(9));
    let _ = app.update(Message::ChatNameEdit("booger".to_owned()));
    write(crate::view::chats(&app), "mchat-rename", BIG_CHATS);
    let _ = app.update(Message::LeaveGroup(9));
    write(crate::view::chats(&app), "mchat-leave", BIG_CHATS);
    let _ = app.update(Message::AddPeopleTo(9));
    write(crate::view::chats(&app), "mchat-add", BIG_CHATS);
    app.chats.open = Some(Room::Whisper(3));
    let _ = app.update(Message::AddPeopleWith(3));
    let _ = app.update(Message::AddPeopleToggle(2));
    write(crate::view::chats(&app), "mchat-fromwhisper", BIG_CHATS);
    let _ = app.update(Message::NewChat);
    let _ = app.update(Message::StartChatToggle(1));
    let _ = app.update(Message::StartChatToggle(2));
    write(crate::view::chats(&app), "mchat-start", BIG_CHATS);
    app.chats.dialog = Some(Dialog::Removed { group: "Pat, Lee, Example".to_owned(), banned: false, chat: true });
    write(crate::view::chats(&app), "mchat-kicked", BIG_CHATS);
    app.chats.dialog = None;
    // Renamed: its name in place of everyone's.
    app.chats.groups.clear();
    with_multichat(&mut app, "booger");
    app.chats.open = Some(Room::Channel { group: 9, channel: 3 });
    write(crate::view::chats(&app), "mchat-given-name", BIG_CHATS);
}

/// What the dialogs of a chat of several friends ask the connection for.
#[test]
fn a_chat_of_several_friends_is_made_renamed_and_left() {
    use crate::chat::Dialog;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    with_multichat(&mut app, "");
    let group = &app.chats.groups[0];
    let own = app.own_account();
    assert_eq!(group.chat_name(own), "Pat, Lee, Example", "the account last");
    assert_eq!(group.chat_compact_name(own), "Pat, Lee, +1");
    assert_eq!(crate::chat::chat_count_words(group.chat_count()), "3 members");
    // Several friends make a chat; one, a conversation.
    let _ = app.update(Message::NewChat);
    let _ = app.update(Message::StartChatToggle(1));
    let _ = app.update(Message::StartChosen);
    assert_eq!(app.chats.dialog, None);
    assert_eq!(app.chats.open, Some(crate::chat::Room::Whisper(1)));
    let _ = app.update(Message::NewChat);
    let _ = app.update(Message::StartChatToggle(1));
    let _ = app.update(Message::StartChatToggle(2));
    let _ = app.update(Message::StartChosen);
    assert!(matches!(app.chats.dialog, Some(Dialog::StartChat { busy: true, .. })));
    let _ = app.update(Message::Social(crate::link::Update::ChatMade(Ok(9))));
    assert_eq!((app.chats.dialog.clone(), app.chats.open), (None, Some(crate::chat::Room::Channel { group: 9, channel: 3 })));
    // Those in it already are not counted.
    let _ = app.update(Message::AddPeopleTo(9));
    let _ = app.update(Message::AddPeopleToggle(3));
    let _ = app.update(Message::SendAddPeople);
    assert!(matches!(app.chats.dialog, Some(Dialog::AddPeople { busy: true, .. })));
    let _ = app.update(Message::Social(crate::link::Update::ChatInvited(Ok(()))));
    assert_eq!(app.chats.dialog, None);
    // "Reset Name" saves an empty name; "Save" refuses one.
    let _ = app.update(Message::RenameChat(9));
    let _ = app.update(Message::SaveChatName(false));
    assert!(matches!(app.chats.dialog, Some(Dialog::RenameChat { busy: false, .. })));
    let _ = app.update(Message::SaveChatName(true));
    assert!(matches!(app.chats.dialog, Some(Dialog::RenameChat { busy: true, .. })));
    let _ = app.update(Message::Social(crate::link::Update::ChannelSaved(Ok(()))));
    // "Leave Chat" asks, then leaves.
    let _ = app.update(Message::LeaveGroup(9));
    assert_eq!(app.chats.dialog, Some(Dialog::LeaveChat { group: 9, busy: false }));
    let _ = app.update(Message::ConfirmLeave);
    let _ = app.update(Message::Social(crate::link::Update::GroupLeft { group: 9, done: true }));
    assert_eq!((app.chats.dialog.clone(), app.chats.open), (None, None));
    // Removed by a member.
    let _ = app.update(Message::Social(crate::link::Update::RemovedFromGroup { group: 9, banned: false }));
    assert!(matches!(&app.chats.dialog, Some(Dialog::Removed { chat: true, group, .. }) if group == "Pat, Lee, Example"));
    // The person menu: no roles, "Remove from Chat".
    let group = &app.chats.groups[0];
    let lee = group.members[2].clone();
    let entries = crate::chat::member_menu(group, &lee, false, true, false, false);
    use crate::chat::MemberEntry::*;
    assert_eq!(
        entries,
        vec![Some(StartChat), Some(WishList), None, Some(InviteToGroup), None, Some(RemoveFromChat), None, Some(Report), Some(Block)]
    );
}

fn render_voice_page(app: &mut App, name: &str) {
    app.settings_open = true;
    app.settings_page = app::SettingsPage::VoiceChat;
    // Down to the keys, at the end.
    write_after(client(app), name, NORMAL, |ui| {
        ui.point_at(Point::new(NORMAL.width * 0.55, NORMAL.height * 0.6));
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -2000.0 };
        ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta })]);
    });
    app.settings_open = false;
}

/// Settings › Voice Chat, with made-up devices and no sound server: the
/// page, a microphone test, the lists open, a key awaited and set, push to
/// talk, and the questions over the page.
#[test]
fn voice_snapshots() {
    use crate::audio::{Device, Devices};
    use crate::voice::{Binding, Conflict, List, Transmission};

    let device = |name: &str, label: &str| Device { name: name.to_owned(), label: label.to_owned() };
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), wow_settings());
    app.settings_open = true;
    app.settings_page = app::SettingsPage::VoiceChat;
    app.voice.devices = Some(Ok(Devices {
        inputs: vec![
            device("alsa_input.usb-headset", "USB Headset Mono"),
            device("alsa_input.pci-analog", "Built-in Audio Analog Stereo"),
        ],
        outputs: vec![
            device("alsa_output.usb-headset", "USB Headset Analog Stereo"),
            device("alsa_output.pci-hdmi", "Navi HDMI / DisplayPort 2 Output"),
            device("alsa_output.pci-analog", "Built-in Audio Analog Stereo"),
        ],
    }));
    render(&app, "voice-page");
    app.voice.testing = true;
    app.voice.level = 0.02;
    render(&app, "voice-testing");
    app.voice.testing = false;
    app.voice.open = Some(List::Output);
    render(&app, "voice-outputs");
    app.voice.open = Some(List::Input);
    app.settings.voice.input_device = Some("alsa_input.usb-headset".to_owned());
    render(&app, "voice-inputs");
    app.voice.open = None;
    app.voice.listening = Some(Binding::ToggleMute);
    render(&app, "voice-listening");
    app.voice.listening = None;
    app.settings.voice.toggle_mute_key = Some("Escape".to_owned());
    app.saved_shown = Some(1);
    render(&app, "voice-bound");
    app.saved_shown = None;
    app.settings.voice.transmission = Transmission::PushToTalk;
    app.voice.open = Some(List::Transmission);
    render(&app, "voice-ptt");
    app.voice.open = None;
    app.voice.asking_reset = true;
    render(&app, "voice-reset-ask");
    app.voice.asking_reset = false;
    app.voice.conflict = Some(Conflict { key: "Escape".to_owned(), wanted: Binding::PushToTalk });
    render(&app, "voice-conflict");
    app.voice.conflict = None;
    app.voice.devices = Some(Err("No sound server was found.".to_owned()));
    app.settings.voice.microphone_off = true;
    render(&app, "voice-no-server");
}

/// Settings › Notifications, in the states of the official recording:
/// the top, toasts off, "Reset to Defaults" asking, and the categories
/// scrolled to.
/// Battle.net's services off, as at first: what says so, and the way to
/// switch them on.
#[test]
fn services_snapshots() {
    use crate::app::ClientOption;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), wow_settings());
    app.settings.client.online_services = false;
    app.account = with_licenses();
    app.installs.insert(
        "wow".to_owned(),
        Installed::Present {
            root: PathBuf::from("/games/World of Warcraft"),
            version: "12.0.5.66102".to_owned(),
            unfinished: None,
        },
    );
    app.live.insert(("wow".to_owned(), Region::Eu), Live::Ready("12.0.5.66102".to_owned()));
    app.umu = Some(Ok("/usr/bin/umu-run (system)".to_owned()));
    // The game's page says that it asks for the login itself, and the
    // panel that there is nobody to list.
    assert!(app.could_sign_in("wow") && !app.signs_in("wow"));
    render(&app, "services-off");
    let says = |app: &App, words| drop(messages(app, |ui| drop(ui.find(words).expect(words))));
    says(&app, "Auto-login: Optional");
    let open = messages(&app, |ui| press(ui, t!("Open Settings")));
    assert!(matches!(&open[..], [Message::OpenAppSettings]), "{open:?}");
    let chats = messages(&app, |ui| press(ui, t!("Chats and Groups")));
    assert!(chats.is_empty(), "{chats:?}");

    let _ = app.update(Message::OpenAppSettings);
    assert!(app.settings_open && app.settings_page == app::SettingsPage::App);
    render(&app, "services-setting");
    let tick = t!("Connect to Battle.net's social and login services");
    let asked = messages(&app, |ui| press(ui, tick));
    let on = Message::ClientOption(ClientOption::OnlineServices(true));
    assert!(matches!(&asked[..], [Message::ClientOption(ClientOption::OnlineServices(true))]), "{asked:?}");
    let _ = app.update(on);
    assert!(app.services_asked && !app.settings.client.online_services);
    render(&app, "services-ask");
    let answer = messages(&app, |ui| press(ui, "I Understand, Turn On"));
    assert!(matches!(&answer[..], [Message::ConfirmServices(true)]), "{answer:?}");
    let _ = app.update(Message::ConfirmServices(true));
    assert!(app.settings.client.online_services);
    render(&app, "services-on");

    // On, but the login server has no login of the account yet.
    let _ = app.update(Message::CloseSettings);
    render(&app, "auto-login");
    says(&app, "OpenBattlenet signs you in when you press Play. You can also log in in-game.");
    let _ = app.update(Message::Social(crate::link::Update::SignedOut));
    render(&app, "services-sign-in-again");
    let again = messages(&app, |ui| press(ui, "Sign in again"));
    assert!(matches!(&again[..], [Message::SignInAgain]), "{again:?}");

    // The account signed in somewhere else: asked, then left offline.
    app.friends_need_sign_in = false;
    let _ = app.update(Message::Social(crate::link::Update::SignedInElsewhere));
    render(&app, "signed-in-elsewhere");
    let back = messages(&app, |ui| press(ui, "Reconnect"));
    assert!(matches!(&back[..], [Message::GoOnline]), "{back:?}");
    let stay = messages(&app, |ui| press(ui, "Stay Offline"));
    assert!(matches!(&stay[..], [Message::StayOffline]), "{stay:?}");
    let _ = app.update(Message::StayOffline);
    render(&app, "signed-in-elsewhere-offline");
    let online = messages(&app, |ui| press(ui, "Go Online"));
    assert!(matches!(&online[..], [Message::GoOnline]), "{online:?}");
}

#[test]
fn notify_settings_snapshots() {
    use crate::alerts::Section;
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), wow_settings());
    app.account = signed_in();
    app.settings_open = true;
    app.settings_page = app::SettingsPage::Notifications;
    render(&app, "notify-top");
    app.settings.notify.toasts = false;
    app.saved_shown = Some(1);
    render(&app, "notify-toasts-off");
    app.settings.notify.toasts = true;
    app.saved_shown = None;
    app.reset_asked = true;
    render(&app, "notify-reset");
    app.reset_asked = false;

    // Scrolled down to the categories, as the recording shows them.
    let scrolled = |app: &App, name: &str, lines: f32| {
        write_after(client(app), name, Size::new(1280.0, 800.0), |ui| {
            let position = Point::new(700.0, 400.0);
            ui.point_at(position);
            ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -lines },
            })]);
        });
    };
    scrolled(&app, "notify-friends", 260.0);
    app.notify_open = [Section::Chats, Section::Voice, Section::Mention].into();
    scrolled(&app, "notify-chats", 330.0);
    scrolled(&app, "notify-voice-mention", 2000.0);
    app.notify_open.clear();
    scrolled(&app, "notify-folded", 2000.0);
}

/// A channel with messages not read: no dot on its group in the rail (a
/// chat of several friends beside it has one), the orange dot and a bold
/// white name on the channel in the list, and its notification under the
/// bell, in CHATS, with its "…" menu.
#[test]
fn unread_channel_snapshots() {
    use crate::chat::{Channel, Group as ChatGroup, Member, Room};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    with_multichat(&mut app, "");
    let channel = |id, name: &str, unread| Channel {
        id,
        name: name.to_owned(),
        description: String::new(),
        everyone: true,
        lines: Vec::new(),
        unread,
        loaded: true,
        voice: true,
    };
    app.chats.groups.insert(0, ChatGroup {
        id: 5,
        name: "Raiders".to_owned(),
        message: None,
        description: String::new(),
        role: 1,
        privacy: crate::chat::Privacy::default(),
        multichat: false,
        invited: Vec::new(),
        channels: vec![channel(1, "General", false), channel(2, "toots", true)],
        members: vec![Member {
            account: 1,
            name: "Pat".to_owned(),
            battle_tag: "Pat#1234".to_owned(),
            online: true,
            role: 1,
            voice: None,
        }],
    });
    if let Some(chat) = app.chats.groups.iter_mut().find(|group| group.multichat) {
        chat.channels[0].unread = true;
    }
    app.chats.open = Some(Room::Channel { group: 5, channel: 1 });
    write(crate::view::chats(&app), "unread-channel-rail", BIG_CHATS);

    let now = crate::app::unix_now();
    app.notifications.replace(vec![
        openbnet_social::notifications::from_channel(5, 2, "Raiders", "toots", now - 20),
        Notification {
            id: Id::Whisper(2),
            title: "Lee#5678".to_owned(),
            text: "Sent you a message".to_owned(),
            time: now - 600,
            read: false,
            count: 1,
            real_id: false,
        },
    ]);
    app.menu = Some(Menu::Notifications);
    render(&app, "bell-channel-card");
    app.notification_more = Some(Id::Channel { group: 5, channel: 2 });
    render(&app, "bell-more-channel");
}

/// Settings › Game Settings, with two games installed.
fn game_settings(app: &mut App, protons: Vec<String>) {
    use crate::app::SettingList;
    use openbnet_core::install::Languages;
    let offered = ["enUS", "deDE", "esES", "esMX", "frFR", "ptBR", "zhTW"].map(str::to_owned);
    for product in ["wow", "fenris"] {
        app.installs.insert(product.to_owned(), present("1.2.3.456"));
        let known = crate::backend::GameLanguages {
            installed: Some(Languages { text: "deDE".into(), speech: "enUS".into() }),
            offered: offered.to_vec(),
            packs: vec![(crate::installer::tests::pack(true), true)],
            shared: product == "wow",
        };
        app.game_languages.insert(product.to_owned(), known);
    }
    app.settings.proton = None;
    app.settings_page = app::SettingsPage::GameSettings;
    render(app, "game-settings-folded");
    app.games_open.insert("wow");
    let line = "PROTON_ENABLE_WAYLAND=1 mangohud %command% -windowed";
    app.settings.launch_options.insert("wow".to_owned(), line.to_owned());
    app.settings.proton_overrides.insert("wow".to_owned(), protons[2].clone());
    app.games_open.insert("fenris");
    render_sized(app, "game-settings-open", Size::new(1280.0, 1000.0));
    app.games_open.remove("fenris");
    app.games_open.remove("wow");
    app.games_open.insert("wow");
    app.menu = Some(Menu::Setting(SettingList::Text("wow")));
    render(app, "game-settings-languages");
    app.menu = Some(Menu::Setting(SettingList::Proton("wow")));
    render(app, "game-settings-protons");
    app.menu = None;
    app.settings.launch_options.insert("wow".to_owned(), "PROTON_ENABLE_WAYLAND=1".to_owned());
    app.settings.proton_overrides.insert("wow".to_owned(), "GE-Proton9-1".to_owned());
    render(app, "game-settings-wrong");
    let _ = app.update(Message::Modify("fenris"));
    render_sized(app, "modify-install", SMALL);
    let chosen = messages(app, |ui| press(ui, "Detailed Example Textures"));
    assert!(matches!(chosen[..], [Message::ChoosePack(0, false)]), "{chosen:?}");
    let _ = app.update(Message::ChoosePack(0, false));
    let _ = app.update(Message::PackSizes { product: "fenris", sizes: Some(vec![75_894_674_367]) });
    render(app, "modify-install-changed");
    let start = messages(app, |ui| press(ui, "Apply Changes"));
    assert!(matches!(start[..], [Message::StartModify]), "{start:?}");
    app.modify.as_mut().unwrap().shared = true;
    app.menu = Some(Menu::ModifyText);
    render_sized(app, "modify-install-shared", SMALL);
    let _ = app.update(Message::CloseModify);
    let _ = app.update(Message::AskRemove("fenris"));
    render_sized(app, "remove-game", SMALL);
    let _ = app.update(Message::DeleteFiles(true));
    render_sized(app, "remove-game-files", SMALL);
    let remove = messages(app, |ui| press(ui, "Delete Game"));
    assert!(matches!(remove[..], [Message::Remove]), "{remove:?}");
    app.remove = None;
}

/// Settings › App.
fn app_page(app: &mut App) {
    use crate::app::SettingList;
    use crate::settings::{OnClose, OnLaunch};
    app.settings_page = app::SettingsPage::App;
    render(app, "app-settings-first");
    app.menu = Some(Menu::Setting(SettingList::Language));
    render(app, "app-settings-languages");
    app.menu = Some(Menu::Setting(SettingList::OnLaunch));
    render(app, "app-settings-launch");
    app.menu = Some(Menu::Setting(SettingList::Size));
    render(app, "app-settings-sizes");
    app.menu = None;
    app.settings.client.language = Some("deDE".to_owned());
    app.settings.client.on_launch = OnLaunch::Exit;
    app.settings.client.on_close = OnClose::Tray;
    app.has_tray = false;
    render_sized(app, "app-settings-changed", Size::new(1280.0, 1000.0));
    app.settings.client = Default::default();
    app.has_tray = true;
    app.settings_open = false;
    app.closing = Some(4);
    render(app, "app-closing");
    app.closing = None;
    app.settings_open = true;
}

/// Voice in the three kinds of chat, as the official client shows it, with
/// what the buttons do and the sounds that go with it.
#[test]
fn voice_chat_snapshots() {
    use crate::app::calling::{Current, Event, Place};
    use crate::chat::Room;
    use crate::cues::Cue;
    use crate::link::Update;
    use openbnet_social::club::{InVoice, MemberNow};
    use openbnet_social::voice::{Access, Call, Credentials, Side};
    use openbnet_voice::wire::{self, Person};

    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.settings.client.online_services = true;
    with_multichat(&mut app, "");
    let chat = Room::Channel { group: 9, channel: 3 };
    app.chats.open = Some(chat);

    // Not switched on: the headset asks first, and changes nothing.
    let _ = app.update(Message::Call(Event::Turn(chat)));
    assert_eq!(app.calling.asked, Some(Place::Chats));
    assert!(app.calling.current.is_none() && !app.settings.voice.enabled);
    write(crate::view::chats(&app), "vchat-ask", BIG_CHATS);
    let _ = app.update(Message::Call(Event::Network { offline: true }));
    write(crate::view::chats(&app), "vchat-ask-offline", BIG_CHATS);
    let _ = app.update(Message::Call(Event::Network { offline: false }));
    let _ = app.update(Message::Call(Event::Answer(true)));
    let _ = app.update(Message::Call(Event::Loaded(5 << 20)));
    write(crate::view::chats(&app), "vchat-download", BIG_CHATS);
    let failed = openbnet_voice::library::Error::Offline("no route to host".to_owned());
    let _ = app.update(Message::Call(Event::Installed(Err(failed))));
    assert!(!app.settings.voice.enabled && app.calling.asked.is_some());
    write(crate::view::chats(&app), "vchat-no-network", BIG_CHATS);
    let _ = app.update(Message::Call(Event::Answer(false)));
    app.settings_open = true;
    app.settings_page = app::SettingsPage::VoiceChat;
    render(&app, "vchat-setting-off");
    let _ = app.update(Message::Call(Event::Network { offline: true }));
    render(&app, "vchat-setting-offline");
    let _ = app.update(Message::Call(Event::Ask(Place::Settings)));
    render(&app, "vchat-setting-ask");
    let _ = app.update(Message::Call(Event::Answer(false)));

    // On, with a file as large as the library in its place.
    let library = openbnet_voice::library::path(dir.path());
    let library = if library.starts_with(&app.paths.data_dir) {
        library
    } else {
        openbnet_voice::library::path(&app.paths.data_dir)
    };
    std::fs::create_dir_all(library.parent().unwrap()).unwrap();
    std::fs::File::create(&library).unwrap().set_len(20_225_496).unwrap();
    app.calling.offline = false;
    // Nobody waits for it any more: it goes again.
    let _ = app.update(Message::Call(Event::Installed(Ok(()))));
    assert!(!app.settings.voice.enabled && !library.exists());
    std::fs::create_dir_all(library.parent().unwrap()).unwrap();
    std::fs::File::create(&library).unwrap().set_len(20_225_496).unwrap();
    let _ = app.update(Message::Call(Event::Ask(Place::Settings)));
    let _ = app.update(Message::Call(Event::Answer(true)));
    assert!(app.settings.voice.enabled && app.calling.asked.is_none());
    render(&app, "vchat-setting-on");
    app.settings_open = false;

    let credentials = || Credentials {
        account: ".own.".to_owned(),
        token: "t".to_owned(),
        url: "https://voice.example".to_owned(),
        muted: false,
    };
    let access = || Ok((credentials(), Access { uri: "sip:x@y".to_owned(), credentials: credentials() }));
    let joined = |app: &mut App, room: Room, number: u64| {
        let _ = app.update(Message::Call(Event::Turn(room)));
        assert!(app.calling.is_in(room));
        let _ = app.update(Message::Social(Update::VoiceAccess { room, access: access() }));
        let there = wire::Event::Joined { number };
        let _ = app.update(Message::Call(Event::Helper(0, Some(there))));
    };
    let last = |app: &App| app.cues.last().map(|(cue, _)| *cue);
    let voice = |account, stream: Option<u64>, muted| MemberNow {
        account,
        active: None,
        voice: Some(stream.map(|stream| InVoice { id: format!("bnet_id.{account}"), stream, muted })),
    };
    let person = |account: u64, speaking| Person {
        uri: format!("sip:.x.bnet_id.{account}.@y"),
        account: format!(".x.bnet_id.{account}."),
        own: account == 1234,
        speaking,
    };

    // A chat of several friends: one is there already, which shows before
    // the account joins, and with no sound.
    let _ = app.update(Message::Social(Update::MembersNow { group: 9, states: vec![voice(2, Some(3), false)] }));
    write(crate::view::chats(&app), "vchat-several-outside", BIG_CHATS);
    assert!(app.cues.is_empty());
    joined(&mut app, chat, 1);
    assert_eq!(last(&app), Some(Cue::Join));
    let people = vec![person(1234, false), person(2, true)];
    let _ = app.update(Message::Call(Event::Helper(0, Some(wire::Event::People { people }))));
    assert!(app.speaks(2) && !app.speaks(1));
    write(crate::view::chats(&app), "vchat-several-inside", BIG_CHATS);
    // Another joins and leaves.
    let _ = app.update(Message::Social(Update::MembersNow { group: 9, states: vec![voice(1, Some(3), true)] }));
    assert_eq!(last(&app), Some(Cue::OtherJoins));
    let _ = app.update(Message::Call(Event::Mute));
    assert!(app.calling.muted);
    assert_eq!(last(&app), Some(Cue::MicrophoneOff));
    let _ = app.update(Message::Call(Event::MuteOther(2)));
    assert_eq!(last(&app), Some(Cue::OtherMuted));
    write(crate::view::chats(&app), "vchat-several-muted", BIG_CHATS);
    let _ = app.update(Message::Call(Event::Mute));
    assert_eq!(last(&app), Some(Cue::MicrophoneOn));
    let _ = app.update(Message::Social(Update::MembersNow { group: 9, states: vec![voice(1, None, false)] }));
    assert_eq!(last(&app), Some(Cue::OtherLeaves));
    render(&app, "vchat-top");

    // To a friend: one voice at a time.
    app.chats.open = Some(Room::Whisper(3));
    joined(&mut app, Room::Whisper(3), 2);
    assert!(!app.calling.is_in(chat) && app.calling.unheard.is_empty());
    let active = Side { active: true, muted: false };
    let calls = |call| Message::Social(Update::Calls(std::collections::BTreeMap::from([(3, call)])));
    let _ = app.update(calls(Call { own: active, ringing: true, ..Call::default() }));
    write(crate::view::chats(&app), "vchat-friend-ringing", BIG_CHATS);
    let _ = app.update(calls(Call { own: active, theirs: active, ..Call::default() }));
    assert_eq!(last(&app), Some(Cue::OtherJoins));
    let _ = app.update(Message::Call(Event::Helper(
        0,
        Some(wire::Event::People { people: vec![person(1234, true), person(3, false)] }),
    )));
    write(crate::view::chats(&app), "vchat-friend-inside", BIG_CHATS);
    let _ = app.update(Message::Call(Event::Turn(Room::Whisper(3))));
    assert_eq!((app.calling.current, last(&app)), (None::<Current>, Some(Cue::Leave)));

    // And from a friend: told of once, however often it rings.
    let _ = app.update(calls(Call::default()));
    let told = app.alerted.len();
    let incoming = Call { theirs: active, incoming: true, ..Call::default() };
    let _ = app.update(calls(incoming));
    let _ = app.update(calls(incoming));
    assert_eq!(app.alerted.len(), told + 1);
    assert_eq!(app.alerted.last().unwrap().0, crate::alerts::Category::WhisperVoice);
    write(crate::view::chats(&app), "vchat-friend-rings", BIG_CHATS);

    // A group's channel.
    let mut group = app.chats.groups[0].clone();
    group.id = 5;
    group.name = "Raiders".to_owned();
    group.multichat = false;
    group.channels[0].name = "General".to_owned();
    for member in &mut group.members {
        member.voice = Some(InVoice { id: String::new(), stream: 3, muted: member.account == 2 });
    }
    app.chats.groups.push(group);
    let channel = Room::Channel { group: 5, channel: 3 };
    app.chats.open = Some(channel);
    write(crate::view::chats(&app), "vchat-group-outside", BIG_CHATS);
    // The headset of a channel's row: under the pointer only, and it joins
    // without opening the channel.
    let headset = Point::new(BIG_CHATS.width * 0.387, 115.0);
    write_after(crate::view::chats(&app), "vchat-group-pointed", BIG_CHATS, |ui| {
        rest_at(ui, Point::new(headset.x - 70.0, headset.y));
    });
    let pressed = |app: &App| {
        let chats = crate::view::chats(app);
        let mut ui = Simulator::with_size(iced::Settings::default(), BIG_CHATS, chats);
        click_at(&mut ui, headset);
        ui.into_messages().collect::<Vec<_>>()
    };
    let found = pressed(&app);
    assert!(
        matches!(found[..], [Message::Call(Event::Turn(room))] if room == channel),
        "{found:?}"
    );
    joined(&mut app, channel, 3);
    write(crate::view::chats(&app), "vchat-group-inside", BIG_CHATS);

    // The keys, told by the desktop while a game is in front.
    use crate::shortcuts::Event as Told;
    use crate::voice::{Binding, Transmission};
    use iced::keyboard::{Key, Modifiers, key::Named};
    assert_eq!(app.shortcuts(true), None);
    app.settings.voice.transmission = Transmission::PushToTalk;
    app.settings.voice.push_to_talk_key = Some("F8".to_owned());
    app.settings.voice.toggle_mute_key = Some("F9".to_owned());
    assert_eq!(app.shortcuts(false).map(|wanted| wanted.len()), Some(2));
    app.voice.listening = Some(Binding::ToggleMute);
    assert_eq!(app.shortcuts(true), None);
    app.voice.listening = None;
    let tell = |app: &mut App, told: Told| {
        let _ = app.update(Message::Call(Event::Keys(told)));
    };
    let press = |app: &mut App, key: Named| {
        let _ = app.update(Message::Call(Event::Pressed(Key::Named(key), Modifiers::empty())));
    };
    // A question closed without an answer does not come back with every
    // voice, but in the settings, and for another key.
    tell(&mut app, Told::Unanswered);
    assert_eq!(app.shortcuts(false), None);
    assert!(app.shortcuts(true).is_some());
    app.settings.voice.toggle_mute_key = Some("F10".to_owned());
    assert!(app.shortcuts(false).is_some());
    app.settings.voice.toggle_mute_key = Some("F9".to_owned());
    tell(&mut app, Told::Refused);
    render_voice_page(&mut app, "voice-keys-here-only");
    tell(&mut app, Told::Unknown);
    render_voice_page(&mut app, "voice-keys-unknown");
    // Without the desktop the window's own keyboard does it.
    press(&mut app, Named::F9);
    assert!(app.calling.muted);
    press(&mut app, Named::F9);
    assert!(!app.calling.muted);
    let keys = [(Binding::PushToTalk, "F8".to_owned()), (Binding::ToggleMute, String::new())];
    tell(&mut app, Told::Given(keys.into(), None));
    render_voice_page(&mut app, "voice-keys-one-given");
    // With it, the same press does not count twice.
    press(&mut app, Named::F8);
    assert_ne!(last(&app), Some(Cue::TalkOn));
    tell(&mut app, Told::Down(Binding::PushToTalk));
    assert_eq!(last(&app), Some(Cue::TalkOn));
    tell(&mut app, Told::Up(Binding::PushToTalk));
    assert_eq!(last(&app), Some(Cue::TalkOff));
    // Nobody stays on the air when the desktop stops telling.
    tell(&mut app, Told::Down(Binding::PushToTalk));
    tell(&mut app, Told::Asked);
    assert_eq!(last(&app), Some(Cue::TalkOff));
    let keys = [(Binding::PushToTalk, "F8".to_owned()), (Binding::ToggleMute, String::new())];
    tell(&mut app, Told::Given(keys.into(), None));
    // Turned off in the desktop's settings while held.
    tell(&mut app, Told::Down(Binding::PushToTalk));
    tell(&mut app, Told::Given([(Binding::ToggleMute, String::new())].into(), None));
    assert_eq!(last(&app), Some(Cue::TalkOff));
    // Bound by the user without the desktop saying so.
    tell(&mut app, Told::Down(Binding::ToggleMute));
    assert!(app.calling.muted);
    press(&mut app, Named::F9);
    assert!(app.calling.muted);
    tell(&mut app, Told::Down(Binding::ToggleMute));
    assert!(!app.calling.muted);

    // A refusal leaves, with the sound for it.
    let refused = wire::Event::Failed { number: 3, step: wire::Step::Channel, code: 1 };
    let _ = app.update(Message::Call(Event::Helper(0, Some(refused))));
    assert_eq!((app.calling.current, last(&app)), (None, Some(Cue::Error)));

    // Switched off, the library is gone.
    let _ = app.update(Message::Call(Event::Off));
    assert!(!app.settings.voice.enabled && !library.exists());
}

/// openbnet's own layout, which is the one shown unless the user chooses
/// otherwise. The friends list is where it is in the official one.
mod own_look {
    use super::*;
    use crate::look;
    use crate::settings::ClientSettings;

    /// `app` in its own look.
    fn own(mut app: App) -> App {
        app.settings.client.layout = Layout::OpenBattlenet;
        look::set(Layout::OpenBattlenet);
        app
    }

    fn at(app: &App, words: &str) -> Point {
        let size = Size::new(1280.0, 800.0);
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(app));
        ui.find(words).unwrap().bounds().center()
    }

    #[test]
    fn it_is_the_one_shown_at_first() {
        assert_eq!(ClientSettings::default().layout, Layout::OpenBattlenet);
        // Also after an update, with settings from before there were two.
        let old: ClientSettings = serde_json::from_str(r#"{"countdown":true}"#).unwrap();
        assert_eq!(old.layout, Layout::OpenBattlenet);
        let chosen = ClientSettings { layout: Layout::Official, ..old };
        let kept = serde_json::to_string(&chosen).unwrap();
        assert_eq!(serde_json::from_str::<ClientSettings>(&kept).unwrap(), chosen);
    }

    #[test]
    fn its_pages_fit() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = own(with_installs(dir.path()));
        with_games(&mut app);
        with_home(&mut app);
        let small = Size::new(1024.0, 640.0);
        for (page, name) in [(Page::Home, "home"), (Page::Library, "games"), (Page::Game, "game")] {
            app.page = page;
            render(&app, &format!("own-{name}"));
            render_sized(&app, &format!("own-{name}-small"), small);
            render_sized(&app, &format!("own-{name}-large"), Size::new(1920.0, 1080.0));
        }
        app.settings_open = true;
        render(&app, "own-settings");
        app.settings_open = false;
        app.settings.social_collapsed = true;
        render_sized(&app, "own-collapsed", small);
        app.settings.side_collapsed = true;
        render_sized(&app, "own-both-collapsed", small);
        app.settings.social_collapsed = false;
        render(&app, "own-side-collapsed");
        app.page = Page::Home;
        write_after(client(&app), "own-side-pointed", Size::new(1280.0, 800.0), |ui| {
            rest_at(ui, Point::new(30.0, 112.0));
        });
        app.menu = Some(Menu::App);
        render(&app, "own-side-menu");
        app.menu = None;
        app.tour = Some(crate::tour::Tour::Step(1));
        render(&app, "own-side-tour");
    }

    #[test]
    fn the_friends_stay_and_the_rest_moves() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = with_installs(dir.path());
        app.settings.client.layout = Layout::Official;
        look::set(Layout::Official);
        let friends = ["Chats and Groups", "Friends"].map(|words| at(&app, words));
        let play = at(&app, "Update");
        let app = own(app);
        assert_eq!(friends, ["Chats and Groups", "Friends"].map(|words| at(&app, words)));
        assert!(at(&app, "Update").distance(play) > 200.0);
    }

    #[test]
    fn its_side_bar_leads_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = own(with_installs(dir.path()));
        let click = |app: &App, words: &str| messages(app, |ui| { ui.click(words).unwrap(); });
        // Only the name of a favorite that is not the page's is there once.
        let pressed = click(&app, "Hearthstone");
        assert!(matches!(pressed[..], [Message::SelectTitle("hearthstone")]), "{pressed:?}");
        let pressed = click(&app, "Games");
        assert!(matches!(pressed[..], [Message::ShowPage(Page::Library)]), "{pressed:?}");
        let pressed = click(&app, "Shop");
        assert!(matches!(pressed[..], [Message::ShowPage(Page::Web(WebPage::Shop))]), "{pressed:?}");
        let pressed = click(&app, "Update");
        assert!(matches!(pressed[..], [Message::Update(_)]), "{pressed:?}");
        let pressed = click(&app, "OpenBattlenet");
        assert!(matches!(pressed[..], [Message::ToggleMenu(Menu::App)]), "{pressed:?}");
        app.menu = Some(Menu::AddFavorite);
        let pressed = click(&app, "Manage All Favorites");
        assert!(matches!(pressed[..], [Message::ShowCollection(Collection::All)]), "{pressed:?}");
    }

    #[test]
    fn its_side_bar_folds_to_icons() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = own(with_installs(dir.path()));
        let wide = at(&app, "Update").x;
        // In the corner at the bottom, as the friends' at the other side.
        let pressed = messages(&app, |ui| click_at(ui, Point::new(196.0, 774.0)));
        assert!(matches!(pressed[..], [Message::ToggleSide]), "{pressed:?}");
        app.settings.side_collapsed = true;
        let mut ui = Simulator::with_size(
            iced::Settings::default(), Size::new(1280.0, 800.0), client(&app),
        );
        assert!(ui.find("Hearthstone").is_err() && ui.find("Games").is_err());
        drop(ui);
        assert_eq!(at(&app, "Update").x, wide, "what is at the right stays there");
        let pressed = messages(&app, |ui| click_at(ui, Point::new(30.0, 774.0)));
        assert!(matches!(pressed[..], [Message::ToggleSide]), "{pressed:?}");
        let pressed = messages(&app, |ui| click_at(ui, Point::new(30.0, 120.0)));
        assert!(matches!(pressed[..], [Message::ShowPage(Page::Library)]), "{pressed:?}");
    }

    #[test]
    fn a_favorite_is_dragged_up_and_down() {
        let dir = tempfile::tempdir().unwrap();
        let app = own(with_installs(dir.path()));
        let ids: Vec<_> = app.favorites().iter().map(|title| title.id).collect();
        let from = at(&app, app.shelf.name_of(app.favorites()[1]));
        let to = at(&app, app.shelf.name_of(app.favorites()[4]));
        let moved = messages(&app, |ui| {
            ui.point_at(from);
            ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
            // Below the middle of the one it goes after.
            let to = Point::new(from.x, to.y + 5.0);
            ui.point_at(to);
            ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: to })]);
            ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        });
        assert!(
            matches!(moved[..], [Message::MoveFavorite { id, before }]
                if id == ids[1] && before == Some(ids[5])),
            "{moved:?}"
        );
    }

    /// Also where the list has been scrolled, which moves the rows but not
    /// where the pointer is said to be.
    #[test]
    fn a_favorite_is_dragged_in_a_scrolled_list() {
        let dir = tempfile::tempdir().unwrap();
        let app = own(with_installs(dir.path()));
        let ids: Vec<_> = app.favorites().iter().map(|title| title.id).collect();
        let name = app.shelf.name_of(app.favorites()[0]);
        let size = Size::new(1280.0, 520.0);
        let mut ui = Simulator::with_size(iced::Settings::default(), size, client(&app));
        let first = ui.find(name).unwrap().bounds().center();
        // Scrolled by one row, so that the second row is where the first was.
        ui.point_at(first);
        let down = mouse::ScrollDelta::Pixels { x: 0.0, y: -crate::view::side::FAVORITE };
        ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta: down })]);
        let row = |index: usize| {
            Point::new(first.x, first.y + (index as f32 - 1.0) * crate::view::side::FAVORITE)
        };
        let (from, to) = (row(4), row(2));
        assert!(from.y < size.height - 60.0 && ids.len() * 38 > 260, "{ids:?}");
        ui.point_at(from);
        ui.simulate([Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))]);
        // Above the middle of the one it goes before.
        let to = Point::new(from.x, to.y - 5.0);
        ui.point_at(to);
        ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position: to })]);
        ui.simulate([Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))]);
        let moved: Vec<_> = ui
            .into_messages()
            .filter(|message| matches!(message, Message::MoveFavorite { .. }))
            .collect();
        assert!(
            matches!(moved[..], [Message::MoveFavorite { id, before }]
                if id == ids[4] && before == Some(ids[2])),
            "{moved:?}"
        );
    }

    /// The card right of a favorite is reached from it, and starts the game.
    #[test]
    fn the_card_of_a_favorite_can_be_reached() {
        let dir = tempfile::tempdir().unwrap();
        let app = own(with_installs(dir.path()));
        let name = at(&app, "World of Warcraft");
        let pressed = messages(&app, |ui| {
                rest_at(ui, name);
            for x in [215.0, 224.0, 260.0] {
                let position = Point::new(x, name.y);
                ui.point_at(position);
                ui.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            }
            let line = ui.find("Account:").unwrap().bounds().center();
            ui.point_at(Point::new(line.x + 20.0, line.y + 30.0));
            ui.simulate(iced_test::simulator::click());
        });
        // Lists say where they are when they show first.
        let pressed: Vec<_> = pressed
            .into_iter()
            .filter(|message| !matches!(message, Message::NewsScrolled(_)))
            .collect();
        assert!(matches!(pressed[..], [Message::Play("wow")]), "{pressed:?}");
    }
}

/// Scenery for the pictures of the layouts: a sky with a sun, and hills.
fn scenery((width, height): (u32, u32), sky: [[u8; 3]; 2], hill: [u8; 3], fades: bool) -> Picture {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let (w, h) = (width as f32, height as f32);
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (x as f32 / w, y as f32 / h);
            let sun = ((u - 0.68) * w / h).hypot(v - 0.36);
            let glow = (1.0 - sun / 0.7).max(0.0).powi(2) * 110.0 + if sun < 0.09 { 70.0 } else { 0.0 };
            let mut color = [0, 1, 2].map(|i| {
                f32::from(sky[0][i]) + (f32::from(sky[1][i]) - f32::from(sky[0][i])) * v + glow
            });
            for (layer, shade) in [(0.0, 1.0), (1.0, 0.68), (2.0, 0.4)] {
                let line = 0.56 + layer * 0.14
                    + (u * (7.0 + layer * 3.0) + layer * 2.0).sin() * 0.07
                    + (u * (19.0 - layer * 4.0)).sin() * 0.025;
                if v > line {
                    color = hill.map(|part| f32::from(part) * shade);
                }
            }
            pixels.extend(color.map(|part| part.clamp(0.0, 255.0) as u8));
            // As the publisher's does in the band.
            let end = if fades { ((1.0 - u) / 0.4).min(1.0) } else { 1.0 };
            pixels.push((end * 255.0) as u8);
        }
    }
    let handle = iced::widget::image::Handle::from_rgba(width, height, pixels);
    Picture::Raster { handle, width, height }
}

/// The pictures of the layouts in the questions of the first start. After a
/// change of how the client looks, make them anew, here and in `assets`:
/// `OPENBNET_SNAPSHOT_DIR=<folder> cargo test -p openbnet previews`, then
/// `magick layout-….png -resize 800x -quality 90 assets/layout-….webp`.
/// Over 2 MB in memory they would be missing from the first frame.
#[test]
fn previews() {
    use crate::friends::{Friend, Status};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    let dusk = [[30, 34, 78], [196, 116, 110]];
    let day = [[38, 92, 130], [190, 206, 190]];
    let night = [[14, 22, 48], [70, 96, 140]];
    for (name, slot, size, sky, hill) in [
        ("background", Slot::Background, (600, 780), dusk, [58, 48, 92]),
        ("background", Slot::Band, (900, 540), dusk, [58, 48, 92]),
        ("banner-1", Slot::Banner, (1200, 420), day, [44, 92, 84]),
        ("banner-2", Slot::Banner, (1200, 420), night, [30, 52, 84]),
        ("card-1", Slot::Card, (640, 360), night, [34, 62, 92]),
        ("card-2", Slot::Card, (640, 360), dusk, [86, 50, 74]),
        ("card-3", Slot::Card, (640, 360), day, [58, 96, 66]),
    ] {
        add_picture(&mut app, name, slot, scenery(size, sky, hill, slot == Slot::Band));
    }
    // Without pictures the games have letters of openbnet's own.
    let mut pages = Arc::unwrap_or_clone(app.presentations.take().unwrap());
    for page in pages.products.values_mut() {
        page.icon = None;
        page.logo = None;
    }
    app.presentations = Some(Arc::new(pages));
    let friend = |name: &str, status| Friend {
        id: name.to_owned(),
        battle_tag: format!("{name}#1000"),
        status,
        activity: None,
        game: None,
        favorite: false,
        since: None,
        note: None,
        real_id: false,
        full_name: None,
    };
    app.friends = Some(vec![
        friend("Alex", Status::Online),
        friend("Kim", Status::Online),
        friend("Robin", Status::Online),
        friend("Sam", Status::Offline(None)),
    ].into());
    for (look, name) in [(Layout::OpenBattlenet, "openbattlenet"), (Layout::Official, "official")] {
        app.settings.client.layout = look;
        crate::look::set(look);
        render(&app, &format!("layout-{name}"));
    }
}

/// Settings › Downloads, with all its parts, and "Scan for Games".
#[test]
fn downloads_page() {
    use crate::app::downloading::{Change, Event as Downloading, ScanDialog};
    use crate::settings::{AutoUpdates, Hours, RateLimit};
    let dir = tempfile::tempdir().unwrap();
    let mut app = with_installs(dir.path());
    with_games(&mut app);
    app.settings_open = true;
    app.settings_page = app::SettingsPage::Downloads;
    app.settings.downloading.folder = Some("/home/me/Games/Battle.net".into());
    let down = |app: &App, name: &str, down: f32| {
        write_after(client(app), name, NORMAL, |ui| {
            ui.point_at(Point::new(NORMAL.width * 0.55, NORMAL.height * 0.6));
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -down };
            ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        });
    };
    render(&app, "settings-downloads");
    down(&app, "settings-downloads-updates", 200.0);
    down(&app, "settings-downloads-limits", 9000.0);
    let settings = &mut app.settings.downloading;
    settings.limit = RateLimit { on: true, rate: Some(2500) };
    settings.hours = Hours { on: true, from: 23 * 60, to: 0 };
    settings.updates = AutoUpdates::PerGame;
    down(&app, "settings-downloads-limited", 9000.0);

    let pressed = messages(&app, |ui| press(ui, t!("Scan for Games")));
    assert!(matches!(pressed[..], [Message::Downloading(Downloading::Scan)]), "{pressed:?}");
    let pressed = messages(&app, |ui| press(ui, t!("Pause downloads and updates when I launch a game")));
    assert!(
        matches!(pressed[..], [Message::Downloading(Downloading::Change(Change::PauseInGame(false)))]),
        "{pressed:?}"
    );
    app.scan_dialog = Some(ScanDialog::Searching);
    render(&app, "scan-searching");
    app.scan_dialog = Some(ScanDialog::Done);
    render(&app, "scan-done");
    app.installs.clear();
    render(&app, "scan-nothing");
    app.scan_dialog = None;

    let mut app = with_installs(dir.path());
    with_games(&mut app);
    app.settings.downloading.updates = AutoUpdates::PerGame;
    app.settings_open = true;
    app.settings_page = app::SettingsPage::GameSettings;
    app.games_open.insert("fenris");
    down(&app, "settings-game-updates", 300.0);
}

/// Settings › Safety, down to the end of the guide.
#[test]
fn safety_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.settings_open = true;
    app.settings_page = app::SettingsPage::Safety;
    render(&app, "settings-safety");
    // Below the short version.
    let online = messages(&app, |ui| {
        ui.point_at(Point::new(NORMAL.width * 0.55, NORMAL.height * 0.6));
        let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -320.0 };
        ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        press(ui, t!("Open in browser"));
    });
    assert!(matches!(online[..], [Message::Setup(crate::setup::Event::Safety)]), "{online:?}");
    for (name, down) in [("guide", 320.0), ("starting", 1500.0), ("table", 2000.0), ("end", 90000.0)] {
        write_after(client(&app), &format!("settings-safety-{name}"), NORMAL, |ui| {
            ui.point_at(Point::new(NORMAL.width * 0.55, NORMAL.height * 0.6));
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -down };
            ui.simulate([Event::Mouse(mouse::Event::WheelScrolled { delta })]);
        });
    }

    let web = crate::setup::SAFETY;
    let address = super::safety::address;
    assert_eq!(address("#the-honest-part"), format!("{web}#the-honest-part"));
    assert_eq!(address("PRIVACY.md"), web.replace("ACCOUNT-SAFETY", "PRIVACY"));
    assert_eq!(address("https://example.com/a"), "https://example.com/a");
}

/// The questions of the first start, as they are answered.
#[test]
fn setup_snapshots() {
    use crate::setup::{Event as Ask, Setup, Step};
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.settings.client.layout = Layout::OpenBattlenet;
    crate::look::set(Layout::OpenBattlenet);
    let fresh = Setup::new(&Settings::default());
    let draw = |app: &App, setup: &Setup, name: &str| {
        write(super::setup(app, setup), &format!("setup-{name}"), super::SETUP_SIZE);
    };
    let mut setup = fresh.clone();
    draw(&app, &setup, "services");
    setup.update(Ask::Services(true), false);
    setup.update(Ask::ServicesUnderstood(true), false);
    draw(&app, &setup, "services-yes");
    setup.update(Ask::Next, false);
    draw(&app, &setup, "voice");
    setup.update(Ask::Voice(true), false);
    app.calling.offline = true;
    draw(&app, &setup, "voice-offline");
    app.calling.offline = false;
    setup.update(Ask::VoiceUnderstood(true), false);
    draw(&app, &setup, "voice-yes");
    setup.update(Ask::Next, false);
    assert_eq!(setup.step, Step::Layout);
    draw(&app, &setup, "layout");
    setup.update(Ask::Layout(Layout::Official), false);
    crate::look::set(Layout::Official);
    draw(&app, &setup, "layout-official");
    crate::look::set(Layout::OpenBattlenet);
    let mut off = fresh;
    off.update(Ask::Services(false), false);
    off.update(Ask::ServicesUnderstood(true), false);
    off.update(Ask::Next, false);
    draw(&app, &off, "voice-impossible");
}

/// "Next" is only there for who chose and ticked the box.
#[test]
fn the_first_question_needs_its_box() {
    use crate::setup::{Event as Ask, Setup};
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path(), Settings::default());
    let mut setup = Setup::new(&Settings::default());
    let click = |setup: &Setup, words: &str| -> Vec<Message> {
        let element = super::setup(&app, setup);
        let mut ui = Simulator::with_size(iced::Settings::default(), super::SETUP_SIZE, element);
        ui.click(words).unwrap();
        ui.into_messages().collect()
    };
    assert!(click(&setup, "Next").is_empty());
    let chosen = click(&setup, "Yes, turn them on");
    assert!(matches!(chosen[..], [Message::Setup(Ask::Services(true))]), "{chosen:?}");
    setup.update(Ask::Services(true), false);
    assert!(click(&setup, "Next").is_empty());
    setup.update(Ask::ServicesUnderstood(true), false);
    let next = click(&setup, "Next");
    assert!(matches!(next[..], [Message::Setup(Ask::Next)]), "{next:?}");
    let safety = click(&setup, "Read the account safety guide");
    assert!(matches!(safety[..], [Message::Setup(Ask::Safety)]), "{safety:?}");
}

/// How the band looks with the publisher's own art, which is not in this
/// repository: `OPENBNET_ART_DIR` is a folder with pictures from openbnet's
/// cache.
#[test]
#[ignore = "needs OPENBNET_ART_DIR"]
fn art_in_the_band() {
    let folder = std::env::var_os("OPENBNET_ART_DIR").expect("OPENBNET_ART_DIR");
    let dir = tempfile::tempdir().unwrap();
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        let mut app = with_installs(dir.path());
        app.settings.client.layout = Layout::OpenBattlenet;
        crate::look::set(Layout::OpenBattlenet);
        let image = openbnet_content::Image::Raster(std::fs::read(file.path()).unwrap());
        let picture = crate::media::decode(image, Slot::Band).unwrap();
        add_picture(&mut app, "background", Slot::Band, picture);
        let name = format!("art-{}", file.file_name().to_string_lossy());
        render_sized(&app, &name, Size::new(1280.0, 800.0));
    }
}

/// A round avatar of one colour, as the avatars come.
fn avatar_handle(color: [u8; 3]) -> iced::widget::image::Handle {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    let mut bytes = std::io::Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb(color)))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    let size = crate::avatars::SIZE;
    iced::widget::image::Handle::from_rgba(
        size,
        size,
        crate::avatars::round(bytes.get_ref(), size).unwrap(),
    )
}

#[test]
fn avatar_picker_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.account = signed_in();
    // With `OPENBNET_SNAPSHOT_AVATARS` naming openbnet's avatar cache, the
    // real ones, for a look by eye: they stay out of the repository.
    let real = std::env::var_os("OPENBNET_SNAPSHOT_AVATARS").map(std::path::PathBuf::from);
    let manifest = match &real {
        Some(dir) => {
            let transport = openbnet_core::transport::MemoryTransport::new();
            crate::avatars::load_manifest(dir, &transport, std::time::SystemTime::now()).unwrap()
        }
        None => {
            let hash = |n: u32| format!("{n:032x}");
            let ids: Vec<u32> = (2..=31).collect();
            let hashes = ids.iter().map(|id| format!("\"{id}\":\"{}\"", hash(*id)));
            let list = |ids: &[u32]| {
                ids.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>().join(",")
            };
            let json = format!(
                r#"{{"avatarUrl":"/static/avatar/hashed/{{avatarId}}.jpg",
                "avatarHashes":{{"1":"{}",{}}},"avatarMetaData":{{"5":{{"name":"Made up"}}}},
                "avatarCollection":{{"app":["1"],"bnet":["2"],"wow":[{}],"d3":[{}]}}}}"#,
                hash(1),
                hashes.collect::<Vec<_>>().join(","),
                list(&ids[1..16]),
                list(&ids[16..]),
            );
            crate::avatars::Manifest::parse(json.as_bytes()).unwrap()
        }
    };
    let manifest = std::sync::Arc::new(manifest);
    app.avatars.manifest_loaded(Ok(manifest.clone()));
    let own = profile().account_id.unwrap();
    let mut accounts = std::collections::BTreeMap::new();
    accounts.insert(own, 5);
    app.avatars.set_accounts(accounts);
    let mut games = app.avatar_games();
    games.insert(0, crate::app::AvatarGame { code: String::new(), name: "All Games".to_owned() });
    app.avatar_picker =
        Some(crate::app::AvatarPicker { window: iced::window::Id::unique(), game: None, games });
    for (n, id) in app.avatars_to_choose().into_iter().enumerate() {
        let picture = match &real {
            Some(dir) => crate::avatars::load_picture(
                dir,
                &openbnet_core::transport::MemoryTransport::new(),
                &manifest,
                id,
            ),
            None => Ok(avatar_handle([(40 * n % 255) as u8, 90, 200 - (5 * n % 150) as u8])),
        };
        // One still loading shows its place.
        if n != 7 && id != crate::avatars::DEFAULT {
            app.avatars.picture_loaded(id, picture);
        }
    }
    let picker = app.avatar_picker.clone().unwrap();
    let size = crate::view::AVATAR_PICKER_SIZE;
    write(crate::view::avatar_picker(&app, &picker), "avatar-picker", size);
    let mut filtered = picker.clone();
    filtered.game = Some("d3".to_owned());
    app.avatar_picker = Some(filtered.clone());
    write(
        crate::view::avatar_picker(&app, &filtered),
        "avatar-picker-filtered",
        crate::view::AVATAR_PICKER_SIZE,
    );
}

#[test]
fn game_pass_line_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path(), Settings::default());
    app.account = signed_in();
    let game = openbnet_content::Game {
        id: "ARK".to_owned(),
        name: "An Outside Game".to_owned(),
        products: vec!["ark".to_owned()],
        game_pass: true,
        ..Default::default()
    };
    app.shelf.update(&[game], |_| None);
    let id = crate::shelf::intern(&crate::shelf::outside_id("ARK"));
    let _ = app.update(Message::SelectTitle(id));
    let _ = app.update(Message::GamePassChecked(id, crate::app::GamePass::Given));
    assert!(app.only_through_game_pass("ark"));
    render(&app, "game-pass-words");
    // With `OPENBNET_SNAPSHOT_GAME_PASS_LOGO` naming a copy of the real logo,
    // that one, for a look by eye: it stays out of the repository.
    let logo = match std::env::var_os("OPENBNET_SNAPSHOT_GAME_PASS_LOGO") {
        Some(path) => std::fs::read(path).unwrap(),
        None => concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 189 32">"#,
            r#"<circle cx="16" cy="16" r="16" fill="currentColor"/>"#,
            r#"<rect x="40" y="6" width="149" height="20" fill="currentColor"/></svg>"#,
        )
        .as_bytes()
        .to_vec(),
    };
    let key = Key {
        image: ImageRef::Web { url: openbnet_content::GAME_PASS_LOGO.to_owned() },
        slot: Slot::Mark,
    };
    let picture = crate::media::decode(openbnet_content::Image::Svg(logo), Slot::Mark).unwrap();
    app.gallery.request(std::slice::from_ref(&key), 0);
    app.gallery.finish(&key, Some(picture), 0);
    render(&app, "game-pass-logo");
}
