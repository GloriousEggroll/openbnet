// SPDX-License-Identifier: GPL-3.0-or-later
//! The web view: what it may do, what it reports, and what the launcher's
//! commands do to it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use glib::prelude::*;
use wpe_platform::{
    ClipboardContent, ClipboardExt, DisplayExt, Event, EventType, InputSource, Modifiers,
    ToplevelExt, ToplevelState, ViewExt,
};
use wpe_webkit::{
    Color, LoadEvent, NavigationAction, NavigationPolicyDecision, NetworkSession, OptionMenu,
    PermissionRequestExt, PolicyDecision, PolicyDecisionExt, PolicyDecisionType,
    ResponsePolicyDecision, ScriptDialogType, Settings, UserContentInjectedFrames,
    UserContentManager, UserScript, UserScriptInjectionTime, UserStyleLevel, UserStyleSheet,
    WebView, WebViewExt,
};

use openbnet_pane::policy::{self, TopLevel};
use openbnet_pane::shm::Writer;
use openbnet_pane::wire::{self, Command, Message, mods};
use openbnet_pane::{Cookie, Menu, MenuItem, Rect, Wish};

use crate::platform::{self, PaneDisplay, PaneToplevel};
use crate::send;

/// At most one page is handed to the user's browser in this time, so that a
/// page cannot flood it with windows.
const EXTERNAL_PAUSE: Duration = Duration::from_millis(700);

/// How far apart asking about a navigation and starting it can be.
const ASKED: Duration = Duration::from_secs(2);

/// The shop keeps dialogs, such as the one that asks for the user's age, in
/// its pages, invisible but with a blur of all that is behind them. WebKit
/// draws the blur nevertheless, so it is taken from those that are closed.
const CLOSED_DIALOGS: &str = "\
    blz-age-gate:not([visible]), blz-modal:not([visible]), [variant=dialog]:not([visible]) {\
        -webkit-backdrop-filter: none !important;\
        backdrop-filter: none !important;\
    }";

/// The publisher's home page and the pages that belong to it.
const CLIENT_PAGES: &str = "https://content-ui.battle.net/";
/// The shop's pages, which are told they are in a client too.
const SHOP_PATTERNS: [&str; 2] = ["https://shop.battle.net/*", "https://*.shop.battle.net/*"];
const CLIENT_PAGES_PATTERN: &str = "https://content-ui.battle.net/*";

/// These pages are see-through, for what the client draws behind them. The
/// small pictures below the banner take their width from their height and
/// their height from their width, which makes WebKit enlarge them for ever.
const CLIENT_STYLE: &str = "\
    html {\
        background: radial-gradient(52vw 24vw at 0 26vw, #122a3c, rgba(18, 42, 60, 0))\
            fixed, #151720 !important;\
    }\
    blz-tab-controls[variant=preview] > blz-card {\
        flex: 0 0 211px !important;\
        width: 211px !important;\
        min-width: 0 !important;\
    }";

/// The shop's own bar at the top and its footer, which repeat what the
/// launcher has around the page.
const SHOP_STYLE: &str = "blz-nav-battlenet, blz-nav-footer { display: none !important; }";

/// The client leaves room around the home page, but not around a video.
const HOME_STYLE: &str = "body { box-sizing: border-box; padding: 30px 24px 0 !important; }";
const HOME_PATTERN: &str = "https://content-ui.battle.net/*/phoenix/homepage*";

/// The patch notes scroll in a box with the same background as the page.
/// WebKit leaves parts of it black, so the page's has to do.
const NOTES_STYLE: &str = "#patchNotesContainer { background: none !important; }";
const NOTES_PATTERN: &str = "https://*.battle.net/playscreen/*";

/// Everything there is; it lives on the main thread only.
struct Pane {
    web: WebView,
    /// Set for good by the launcher.
    zoom: Option<f64>,
    view: wpe_platform::View,
    toplevel: PaneToplevel,
    display: PaneDisplay,
    main_loop: glib::MainLoop,
    menu: RefCell<Option<OptionMenu>>,
    /// Pointer buttons held, as event modifiers.
    buttons: Cell<Modifiers>,
    pointer: Cell<(f64, f64)>,
    /// Text the launcher put on the clipboard, which is not to be sent back.
    pasting: Cell<bool>,
    started: Instant,
}

thread_local! {
    static PANE: RefCell<Option<Rc<Pane>>> = const { RefCell::new(None) };
    static LAST_EXTERNAL: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The navigations WebKit asked about since a page last started loading:
    /// the page's and its frames', which look the same.
    static ASKED_ABOUT: RefCell<Vec<(Instant, String)>> = const { RefCell::new(Vec::new()) };
}

fn pane() -> Option<Rc<Pane>> {
    PANE.with(|pane| pane.borrow().clone())
}

/// Sets everything up and starts loading the page of an `open` command.
pub fn open(writer: Writer, open: Command, main_loop: &glib::MainLoop) -> Result<(), String> {
    let Command::Open { url, width, height, scale, zoom, cookies, loopback } = open else {
        return Err("not an open command".to_owned());
    };
    let TopLevel::Stay = policy::top_level(&url, loopback) else {
        return Err(format!("refusing to open {}", policy::redact(&url)));
    };

    let display = platform::display(writer);
    // Ephemeral: cookies, cache and site data stay in memory.
    let session = NetworkSession::new_ephemeral();
    session.connect_download_started(|_, download| {
        eprintln!("openbnet-webpane: download cancelled");
        download.cancel();
    });
    let content = UserContentManager::new();
    content.add_style_sheet(&UserStyleSheet::new(
        CLOSED_DIALOGS,
        UserContentInjectedFrames::TopFrame,
        UserStyleLevel::User,
        &[],
        &[],
    ));
    content.add_script(&UserScript::new(
        include_str!("client.js"),
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &[CLIENT_PAGES_PATTERN],
        &[],
    ));
    content.add_script(&UserScript::new(
        include_str!("shop.js"),
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &SHOP_PATTERNS,
        &[],
    ));
    content.add_style_sheet(&UserStyleSheet::new(
        CLIENT_STYLE,
        UserContentInjectedFrames::TopFrame,
        UserStyleLevel::User,
        &[CLIENT_PAGES_PATTERN],
        &[],
    ));
    content.add_style_sheet(&UserStyleSheet::new(
        SHOP_STYLE,
        UserContentInjectedFrames::TopFrame,
        UserStyleLevel::User,
        &SHOP_PATTERNS,
        &[],
    ));
    content.add_style_sheet(&UserStyleSheet::new(
        HOME_STYLE,
        UserContentInjectedFrames::TopFrame,
        UserStyleLevel::User,
        &[HOME_PATTERN],
        &[],
    ));
    content.add_style_sheet(&UserStyleSheet::new(
        NOTES_STYLE,
        UserContentInjectedFrames::TopFrame,
        UserStyleLevel::User,
        &[NOTES_PATTERN],
        &[],
    ));
    content.register_script_message_handler("client", None);
    content.connect_script_message_received(Some("client"), |_, value| {
        wish(&value.to_str());
    });
    let web = WebView::builder()
        .display(&display)
        .user_content_manager(&content)
        .network_session(&session)
        .settings(&settings())
        .build();
    // Pages paint late; without this the pane flashes white first.
    web.set_background_color(&mut Color::new(0.082, 0.090, 0.118, 1.0)); // #15171e
    web.set_zoom_level(zoom.unwrap_or_else(|| policy::zoom(scale)));
    connect(&web, loopback);

    let view = web.wpe_view().ok_or("the web view has no platform view")?;
    let toplevel = platform::toplevel(&display);
    toplevel.scale_changed(scale);
    toplevel.resized(width as i32, height as i32);
    view.set_toplevel(Some(&toplevel));
    view.resized(width as i32, height as i32);
    view.map();

    let clipboard = display.clipboard().ok_or("the display has no clipboard")?;
    clipboard.connect_change_count_notify(|clipboard| {
        let text = clipboard.content().and_then(|content| content.text());
        if let (Some(pane), Some(text)) = (pane(), text)
            && !pane.pasting.get()
        {
            send(&Message::Copied { text: text.into() });
        }
    });

    let pane = Pane {
        web: web.clone(),
        zoom,
        view,
        toplevel,
        display,
        main_loop: main_loop.clone(),
        menu: RefCell::new(None),
        buttons: Cell::new(Modifiers::empty()),
        pointer: Cell::new((0.0, 0.0)),
        pasting: Cell::new(false),
        started: Instant::now(),
    };
    PANE.with(|slot| *slot.borrow_mut() = Some(Rc::new(pane)));
    send(&Message::Ready { engine: platform::engine() });

    set_cookies(&session, cookies, loopback, move || web.load_uri(&url));
    Ok(())
}

/// Lets go of the view before the program ends, so that its processes do.
pub fn shut() {
    PANE.with(|pane| pane.borrow_mut().take());
}

fn settings() -> Settings {
    let settings = Settings::new();
    settings.set_enable_developer_extras(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_javascript_can_access_clipboard(false);
    settings.set_enable_write_console_messages_to_stdout(false);
    settings.set_enable_webrtc(false);
    settings.set_enable_media_stream(false);
    // The pane is a part of a window, so there is nothing to fill a screen
    // with; pages then leave the button out.
    settings.set_enable_fullscreen(false);
    settings.set_enable_smooth_scrolling(true);
    // Scrolls for as long as a key is held, which makes a tap on Page Down
    // move the page by a few pixels instead of a page.
    let held = "EventHandlerDrivenSmoothKeyboardScrollingEnabled";
    if let Some(feature) = Settings::all_features().and_then(|features| features.find(held)) {
        settings.set_feature_enabled(&feature, false);
    }
    settings
}

/// Puts `cookies` in the jar, then calls `then`.
fn set_cookies(
    session: &NetworkSession,
    cookies: Vec<Cookie>,
    loopback: bool,
    then: impl FnOnce() + 'static,
) {
    /// Runs its function when the last clone goes.
    struct Last<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for Last<F> {
        fn drop(&mut self) {
            if let Some(then) = self.0.take() {
                then();
            }
        }
    }
    let last = Rc::new(Last(Some(then)));
    let Some(manager) = session.cookie_manager() else {
        eprintln!("openbnet-webpane: there is no cookie jar");
        return;
    };
    let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    for cookie in cookies {
        if !policy::cookie(&cookie, loopback) {
            eprintln!("openbnet-webpane: left out a cookie of another site");
            continue;
        }
        let age = match cookie.expires {
            None => -1,
            Some(expires) if expires <= now => continue,
            Some(expires) => i32::try_from(expires - now).unwrap_or(i32::MAX),
        };
        let path = if cookie.path.is_empty() { "/" } else { &cookie.path };
        let mut jar = soup::Cookie::new(&cookie.name, &cookie.value, &cookie.domain, path, age);
        jar.set_secure(cookie.secure);
        jar.set_http_only(cookie.http_only);
        let last = last.clone();
        manager.add_cookie(&jar, None::<&gio::Cancellable>, move |result| {
            if let Err(e) = result {
                eprintln!("openbnet-webpane: cannot set a cookie: {}", e.message());
            }
            drop(last);
        });
    }
}

fn connect(web: &WebView, loopback: bool) {
    web.connect_decide_policy(move |web, decision, kind| {
        decide_policy(web, decision, kind, loopback)
    });
    // Links that open a window are asked about above, `window.open` is not.
    // Connected by name because the crate's function for it cannot answer
    // "no window".
    web.connect_local("create", false, move |values| {
        let web = values.first().and_then(|web| web.get::<WebView>().ok());
        let url = values
            .get(1)
            .and_then(|action| action.get::<NavigationAction>().ok())
            .and_then(|mut action| action.request())
            .and_then(|request| request.uri());
        if let (Some(web), Some(url)) = (web, url) {
            popup(&web, &url, loopback);
        }
        Some(None::<WebView>.to_value())
    });
    web.connect_load_changed(move |web, event| load_changed(web, event, loopback));
    web.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    web.connect_run_file_chooser(|_, request| {
        request.cancel();
        true
    });
    web.connect_authenticate(|_, request| {
        request.cancel();
        true
    });
    // There is no menu of ours to show, and WebKit's has "Inspect" in it.
    web.connect_context_menu(|_, _, _| true);
    web.connect_script_dialog(|_, dialog| {
        // Nothing shows these, so questions get the careful answer; but a
        // page must not be able to keep the user from leaving it.
        if dialog.dialog_type() == ScriptDialogType::BeforeUnloadConfirm {
            dialog.confirm_set_confirmed(true);
        }
        true
    });
    web.connect_show_option_menu(|_, menu, area| {
        show_menu(menu, area);
        true
    });
    web.connect_load_failed(move |_, _, url, error| {
        // Cancelled by us or by the user: for another page, or to send the
        // page elsewhere.
        let ours = error.matches(wpe_webkit::NetworkError::Cancelled)
            || error.matches(wpe_webkit::PolicyError::FrameLoadInterruptedByPolicyChange);
        if ours {
            return true;
        }
        if let TopLevel::External(url) = policy::top_level(url, loopback) {
            // One that slipped past `load_changed`.
            external(url);
        } else {
            let text = format!("{}: {}", policy::redact(url), error.message());
            eprintln!("openbnet-webpane: cannot load {text}");
            send(&Message::Failed { text });
        }
        // Keeps WebKit's error page away; the launcher shows its own.
        true
    });
    web.connect_web_process_terminated(|_, reason| {
        eprintln!("openbnet-webpane: the web process ended ({reason:?})");
        send(&Message::Failed { text: "the page stopped working".to_owned() });
    });
    web.connect_title_notify(|web| {
        send(&Message::Title { title: web.title().map(String::from).unwrap_or_default() });
    });
    web.connect_uri_notify(|web| {
        if let Some(url) = web.uri().filter(|url| !url.is_empty()) {
            send(&Message::Url { url: url.into() });
        }
        send_history(web);
    });
    web.connect_is_loading_notify(|web| {
        send(&Message::Loading { on: web.is_loading() });
        send_history(web);
    });
}

fn send_history(web: &WebView) {
    thread_local! {
        static LAST: Cell<Option<(bool, bool)>> = const { Cell::new(None) };
    }
    let now = (web.can_go_back(), web.can_go_forward());
    if LAST.replace(Some(now)) != Some(now) {
        send(&Message::History { back: now.0, forward: now.1 });
    }
}

/// Returns true when the decision was taken here; false leaves WebKit's
/// default, which loads the page.
///
/// WebKit does not say whether a navigation is the page's own or that of a
/// frame in it, so HTTPS to other hosts has to be let through here.
/// [`load_changed`] stops it once it turns out to be the page's. Should that
/// miss one, [`decide_response`] has the last word: no answer from another
/// host is ever shown as the page.
fn decide_policy(
    web: &WebView,
    decision: &PolicyDecision,
    kind: PolicyDecisionType,
    loopback: bool,
) -> bool {
    if kind == PolicyDecisionType::Response {
        return decide_response(decision, loopback);
    }
    let Some(mut action) = decision
        .downcast_ref::<NavigationPolicyDecision>()
        .and_then(|decision| decision.navigation_action())
    else {
        return false;
    };
    let url = action.request().and_then(|r| r.uri()).map(String::from).unwrap_or_default();
    if kind == PolicyDecisionType::NewWindowAction {
        decision.ignore();
        popup(web, &url, loopback);
        return true;
    }
    if policy::frame(&url, loopback) {
        ASKED_ABOUT.with_borrow_mut(|asked| {
            asked.retain(|(when, _)| when.elapsed() < ASKED);
            asked.push((Instant::now(), url));
        });
        return false;
    }
    decision.ignore();
    match policy::top_level(&url, loopback) {
        // Plain HTTP. Frames cannot use it on an HTTPS page, so this is the
        // page's own doing.
        TopLevel::Upgrade(_) => load_soon(web, &url),
        TopLevel::External(url) if action.is_user_gesture() => external(url),
        _ => blocked(&url),
    }
    true
}

/// There is one page only: one of ours replaces it, except for a blank one,
/// which would wipe it for nothing.
fn popup(web: &WebView, url: &str, loopback: bool) {
    match policy::top_level(url, loopback) {
        TopLevel::Stay if url == "about:blank" => {}
        TopLevel::Stay | TopLevel::Upgrade(_) => load_soon(web, url),
        TopLevel::External(url) => external(url),
        TopLevel::Refuse => blocked(url),
    }
}

fn decide_response(decision: &PolicyDecision, loopback: bool) -> bool {
    let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
        return false;
    };
    if !response.is_mime_type_supported() {
        // The default would be a download.
        decision.ignore();
        return true;
    }
    if !response.is_main_frame_main_resource() {
        return false;
    }
    let url = response
        .response()
        .and_then(|response| response.uri())
        .or_else(|| response.request().and_then(|request| request.uri()))
        .map(String::from)
        .unwrap_or_default();
    match policy::top_level(&url, loopback) {
        TopLevel::Stay => false,
        TopLevel::External(url) => {
            decision.ignore();
            external(url);
            true
        }
        _ => {
            decision.ignore();
            blocked(&url);
            true
        }
    }
}

/// Loads one of our pages once WebKit is done asking about another: from
/// within the question, it would be dropped.
fn load_soon(web: &WebView, url: &str) {
    let url = match policy::top_level(url, true) {
        TopLevel::Upgrade(url) => url,
        _ => url.to_owned(),
    };
    let web = web.clone();
    glib::idle_add_local_once(move || web.load_uri(&url));
}

/// These events are about the page itself, never about frames in it.
fn load_changed(web: &WebView, event: LoadEvent, loopback: bool) {
    let url = match event {
        // `uri` is still the old page's, so this has to be put together
        // from what was asked before. If frames were on the move too there
        // is no telling which it was, and the check of the answer decides.
        LoadEvent::Started => {
            let mut asked = ASKED_ABOUT.take();
            asked.retain(|(when, _)| when.elapsed() < ASKED);
            asked.dedup_by(|a, b| a.1 == b.1);
            if asked.len() != 1 {
                return;
            }
            asked.remove(0).1
        }
        LoadEvent::Redirected => web.uri().map(String::from).unwrap_or_default(),
        LoadEvent::Finished => {
            fit_again(web);
            return send_history(web);
        }
        // The list of visited pages changes when one is committed to.
        _ => return send_history(web),
    };
    match policy::top_level(&url, loopback) {
        TopLevel::Stay => {}
        TopLevel::External(url) => {
            web.stop_loading();
            external(url);
        }
        _ => {
            web.stop_loading();
            blocked(&url);
        }
    }
}

/// The shop fits its menu to the window before its fonts have come, and then
/// only when the window gets another width and keeps it for 50 ms: so the page
/// is a pixel narrower for a moment.
fn fit_again(web: &WebView) {
    let script = "document.fonts.ready.then(() => setTimeout(() => {
        const page = document.documentElement.style;
        page.paddingRight = '1px';
        setTimeout(() => { page.paddingRight = ''; }, 150);
    }, 600)); 0";
    web.evaluate_javascript(script, None, None, None::<&gio::Cancellable>, |_| {});
}

fn external(url: String) {
    let now = Instant::now();
    let soon = |last: Instant| now.duration_since(last) < EXTERNAL_PAUSE;
    if LAST_EXTERNAL.get().is_some_and(soon) {
        return;
    }
    LAST_EXTERNAL.set(Some(now));
    send(&Message::External { url });
}

/// What the script for the home page passes on. Any page could call it, but
/// only that one is listened to.
fn wish(message: &str) {
    let at = pane().and_then(|pane| pane.web.uri());
    let from_home = at.as_ref().is_some_and(|url| url.starts_with(CLIENT_PAGES));
    let from_shop = at.as_ref().is_some_and(|url| is_shop(url));
    let now = Instant::now();
    let soon = |last: Instant| now.duration_since(last) < EXTERNAL_PAUSE;
    if !(from_home || from_shop) || message.len() > 8192 {
        return;
    }
    match wire::decode(message.as_bytes()) {
        // The shop only ever asks for a game.
        Some(wish @ (Wish::Game { .. } | Wish::OpenSignedIn(_))) if from_shop => {
            send(&Message::Wish { wish });
        }
        _ if from_shop => {}
        // Comes right before what it was asked for.
        Some(Wish::OfAge) => send(&Message::Wish { wish: Wish::OfAge }),
        Some(wish) if !LAST_EXTERNAL.get().is_some_and(soon) => {
            LAST_EXTERNAL.set(Some(now));
            send(&Message::Wish { wish });
        }
        _ => {}
    }
}

/// Whether `url` is a page of the shop, over HTTPS.
fn is_shop(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    host == "shop.battle.net" || host.ends_with(".shop.battle.net")
}

fn blocked(url: &str) {
    eprintln!("openbnet-webpane: blocked {}", policy::redact(url));
}

fn show_menu(menu: &OptionMenu, area: &wpe_webkit::Rectangle) {
    let length = |value: i32| u32::try_from(value).unwrap_or(0);
    let (x, y, width, height) = area.geometry();
    let area = Rect { x: length(x), y: length(y), width: length(width), height: length(height) };
    let items = (0..menu.n_items())
        .filter_map(|index| menu.item(index))
        .map(|mut item| MenuItem {
            label: item.label().map(String::from).unwrap_or_default(),
            enabled: item.is_enabled(),
            selected: item.is_selected(),
            heading: item.is_group_label(),
        })
        .collect();
    menu.connect_close(|_| {
        if let Some(pane) = pane()
            && pane.menu.borrow_mut().take().is_some()
        {
            send(&Message::MenuClosed);
        }
    });
    if let Some(pane) = pane() {
        pane.menu.replace(Some(menu.clone()));
        send(&Message::Menu { menu: Menu { area, items } });
    }
}

pub fn quit() {
    if let Some(pane) = pane() {
        pane.main_loop.quit();
    }
}

pub fn handle(command: Command) {
    if let Some(pane) = pane() {
        pane.handle(command);
    }
}

impl Pane {
    fn handle(&self, command: Command) {
        match command {
            Command::Open { .. } => eprintln!("openbnet-webpane: there is a page already"),
            Command::Resize { width, height, scale } => {
                if self.zoom.is_none() {
                    self.web.set_zoom_level(policy::zoom(scale));
                }
                self.toplevel.scale_changed(scale);
                self.toplevel.resized(width as i32, height as i32);
                self.view.resized(width as i32, height as i32);
            }
            Command::Move { x, y, mods } => {
                let (old_x, old_y) = self.pointer.replace((x, y));
                self.motion(EventType::PointerMove, (x, y), (x - old_x, y - old_y), mods);
            }
            Command::Leave => {
                // Outside, so that nothing stays highlighted.
                self.pointer.set((-1.0, -1.0));
                self.motion(EventType::PointerLeave, (-1.0, -1.0), (0.0, 0.0), 0);
            }
            Command::Button { pressed, button, x, y, mods } => {
                self.button(pressed, button, (x, y), mods);
            }
            Command::Scroll { x, y, dx, dy, precise, stop, mods } => {
                let source = if precise { InputSource::Touchpad } else { InputSource::Mouse };
                self.view.event(&Event::scroll_new(
                    &self.view,
                    source,
                    self.time(),
                    self.modifiers(mods),
                    dx,
                    dy,
                    precise,
                    stop,
                    x,
                    y,
                ));
            }
            Command::Key { pressed, keysym, code, mods } => {
                let kind =
                    if pressed { EventType::KeyboardKeyDown } else { EventType::KeyboardKeyUp };
                self.view.event(&Event::keyboard_new(
                    kind,
                    &self.view,
                    InputSource::Keyboard,
                    self.time(),
                    self.modifiers(mods),
                    code,
                    keysym,
                ));
            }
            Command::Commit { text } => platform::commit(&text),
            Command::Preedit { text, cursor } => platform::preedit(&text, cursor),
            Command::Focus { on: true } => {
                self.toplevel.state_changed(ToplevelState::ACTIVE);
                self.view.focus_in();
            }
            Command::Focus { on: false } => {
                self.view.focus_out();
                self.toplevel.state_changed(ToplevelState::empty());
            }
            Command::Navigate { url } => self.web.load_uri(&url),
            Command::Back => self.web.go_back(),
            Command::Forward => self.web.go_forward(),
            Command::Reload => self.web.reload(),
            Command::Stop => self.web.stop_loading(),
            Command::Copy => self.web.execute_editing_command("Copy"),
            Command::Cut => self.web.execute_editing_command("Cut"),
            Command::SelectAll => self.web.execute_editing_command("SelectAll"),
            Command::Paste { text } => self.paste(&text),
            Command::Choose { index } => {
                // Taken first: closing the menu reports back otherwise.
                if let Some(menu) = self.menu.take() {
                    if let Some(index) = index.filter(|&index| index < menu.n_items()) {
                        menu.activate_item(index);
                    }
                    menu.close();
                }
            }
            // The view's "mapped" follows its visibility, and WebKit stops
            // painting and slows timers for a view that is not mapped.
            Command::Visible { on } => self.view.set_visible(on),
            Command::Close => self.main_loop.quit(),
        }
    }

    /// Input events carry a time in milliseconds from any fixed point.
    fn time(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }

    fn modifiers(&self, mods: u32) -> Modifiers {
        [
            (mods::CONTROL, Modifiers::KEYBOARD_CONTROL),
            (mods::SHIFT, Modifiers::KEYBOARD_SHIFT),
            (mods::ALT, Modifiers::KEYBOARD_ALT),
            (mods::SUPER, Modifiers::KEYBOARD_META),
            (mods::CAPS_LOCK, Modifiers::KEYBOARD_CAPS_LOCK),
        ]
        .iter()
        .filter(|(bit, _)| mods & bit != 0)
        .fold(self.buttons.get(), |all, (_, modifier)| all | *modifier)
    }

    fn motion(&self, kind: EventType, at: (f64, f64), by: (f64, f64), mods: u32) {
        self.view.event(&Event::pointer_move_new(
            kind,
            &self.view,
            InputSource::Mouse,
            self.time(),
            self.modifiers(mods),
            at.0,
            at.1,
            by.0,
            by.1,
        ));
    }

    fn button(&self, pressed: bool, button: u32, (x, y): (f64, f64), mods: u32) {
        let held = match button {
            1 => Modifiers::POINTER_BUTTON1,
            2 => Modifiers::POINTER_BUTTON2,
            3 => Modifiers::POINTER_BUTTON3,
            _ => return,
        };
        let time = self.time();
        let (kind, count) = if pressed {
            self.buttons.set(self.buttons.get() | held);
            let count = self.view.compute_press_count(x, y, button, time);
            (EventType::PointerDown, count)
        } else {
            self.buttons.set(self.buttons.get() & !held);
            (EventType::PointerUp, 0)
        };
        self.view.event(&Event::pointer_button_new(
            kind,
            &self.view,
            InputSource::Mouse,
            time,
            self.modifiers(mods),
            button,
            x,
            y,
            count,
        ));
    }

    fn paste(&self, text: &str) {
        let Some(clipboard) = self.display.clipboard() else { return };
        let content = ClipboardContent::new();
        content.set_text(text);
        self.pasting.set(true);
        clipboard.set_content(Some(&content));
        self.pasting.set(false);
        self.web.execute_editing_command("Paste");
    }
}
