// SPDX-License-Identifier: GPL-3.0-or-later
//! openbnet's sign-in window.
//!
//! Shows one page in an embedded WebKitGTK view and answers the launcher's
//! questions about it over standard input and output. The protocol is
//! specified in `openbnet-weblogin`'s `embedded` module, which is the other
//! end of it.

mod chrome;
mod policy;
mod protocol;
mod requests;

use std::cell::{Cell, RefCell};
use std::io::{BufRead, Write};
use std::process::ExitCode;

use webkit6::prelude::*;
use webkit6::{
    NavigationPolicyDecision, NetworkSession, PolicyDecisionType, Settings,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime,
    UserStyleLevel, UserStyleSheet, WebView, gdk, gio, glib, gtk,
};

use protocol::{Cmd, Rejected};

/// What the main loop needs to answer commands; it lives on the GTK thread
/// only, and commands from the input thread reach it through
/// `MainContext::invoke`.
struct Ui {
    view: WebView,
    main_loop: glib::MainLoop,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
    /// The last address that carried a login token. Pages pass through it
    /// too quickly for the launcher's polling to be sure to see it.
    static GRANT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Whether this is the view without a window, which does as it is told.
    static REQUESTS: Cell<bool> = const { Cell::new(false) };
    /// The state of "Keep me logged in".
    static REMEMBER: Cell<bool> = const { Cell::new(true) };
    /// With `--wait`, the window and page held back until the first `fill`.
    static PENDING: RefCell<Option<(gtk::Window, String, bool)>> = const { RefCell::new(None) };
}

/// Of the official client's login window.
const SIZE: (f64, f64) = (322.0, 570.0);
/// How large that window draws the page.
const PAGE_ZOOM: f64 = 5.0 / 6.0;

/// The page scrolls, but without a bar.
/// The login page lets the window's colour through.
const STYLE: &str = "
::-webkit-scrollbar { display: none !important; }
html.bnet-next, html.bnet-next body { background: transparent !important; }
";

/// Reports the state of "Keep me logged in" to the launcher.
///
/// The page of the official login now shows its own "Keep me logged in", so
/// openbnet binds to that one and reports its state: this leaves the page as
/// the official client sees it and avoids a second box. Only when the page
/// offers none of its own does openbnet add one below the button, where the
/// official client has it; that injected box has no name, so the page does
/// not send it, and it is about openbnet only.
const SCRIPT: &str = r#"
window.addEventListener("load", () => {
  const report = (checked) => {
    window.webkit.messageHandlers.remember.postMessage(checked);
  };
  let own = null;        // the host of the box openbnet injected, if any
  let usingPage = false; // true once bound to the page's own box

  const inject = (submit) => {
    const key = "openbnet-remember";
    // In a tree of its own, where the styles of the page do not apply: they
    // hide check boxes.
    own = document.createElement("div");
    own.style.cssText = "display:block;margin:20px 0 0";
    const root = own.attachShadow({ mode: "open" });
    root.innerHTML = `<style>
      label { display: flex; align-items: center; gap: 10px; cursor: pointer;
        font: 500 14px "Noto Sans", sans-serif; color: #e6e8ee; text-align: left; }
      input { appearance: none; box-sizing: border-box; flex: none; width: 20px; height: 20px;
        margin: 0; border: 1px solid #8b8f9b; border-radius: 3px; cursor: pointer;
        background: center / 14px no-repeat; }
      input:checked { background-image: url('data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M2 7.5l3.5 3.5L12 3.5" fill="none" stroke="%234fa3ff" stroke-width="2"/></svg>'); }
      input:focus-visible { outline: 2px solid #4fa3ff; outline-offset: 1px; }
    </style><label><input type="checkbox">Keep me logged in</label>`;
    const box = root.querySelector("input");
    box.checked = sessionStorage.getItem(key) !== "no";
    submit.insertAdjacentElement("afterend", own);
    box.addEventListener("change", () => {
      sessionStorage.setItem(key, box.checked ? "yes" : "no");
      report(box.checked);
    });
    return box;
  };

  // The page's own "Keep me logged in", if it has rendered one: any check box
  // it shows on the sign-in form. Our injected box lives in a shadow tree, so
  // it is not among these.
  const native = () =>
    [...document.querySelectorAll("input[type=checkbox]")].find(
      (el) => el.offsetParent !== null
    );

  const bindPage = (box) => {
    usingPage = true;
    if (own) { own.remove(); own = null; }
    report(box.checked);
    box.addEventListener("change", () => report(box.checked));
  };

  // Succeeds for good once bound to the page's own box. Until then it injects
  // ours once and keeps looking, dropping ours if the page adds its own, so
  // there are never two.
  const setup = () => {
    if (usingPage) return true;
    const password = document.querySelector("input[type=password]");
    const submit = document.getElementById("submit");
    if (!password || !password.offsetParent || !submit) return false;
    const page = native();
    if (page) {
      bindPage(page);
      return true;
    }
    if (!own) report(inject(submit).checked);
    return false; // using ours for now; keep watching for the page's own box
  };

  if (!setup()) {
    const observer = new MutationObserver(() => {
      if (setup()) observer.disconnect();
    });
    observer.observe(document.documentElement, { childList: true, subtree: true });
  }
});
"#;

/// Whether `id` can stand in a script: hexadecimal digits and hyphens only.
fn is_safe_device_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// Gives Battle.net's sign-in pages `id` as the one they know this device by.
/// They make up a random one where there is none, which here is every time, as
/// the view keeps nothing; checkpoints then take each window for a new device.
fn seed_device_id(view: &WebView, id: &str) {
    if !is_safe_device_id(id) {
        return;
    }
    let Some(content) = view.user_content_manager() else {
        return;
    };
    let script = format!(
        r#"(() => {{
  if (/^(?:[a-z]{{2}}\.)?account\.battle\.net$/.test(location.hostname)) {{
    try {{ window.localStorage.setItem("BDP.global", "{id}"); }} catch (_) {{}}
  }}
}})();"#
    );
    content.add_script(&UserScript::new(
        &script,
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &["https://*.battle.net/*"],
        &[],
    ));
}

fn main() -> ExitCode {
    let args = match protocol::parse_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            eprintln!("{}", protocol::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("openbnet-webview: {e}\n{}", protocol::USAGE);
            return ExitCode::from(2);
        }
    };
    if !policy::allowed(&args.url) {
        eprintln!("openbnet-webview: refusing to open {}", policy::redact(&args.url));
        return ExitCode::from(2);
    }
    // Names the window to the compositor (the Wayland app id).
    glib::set_prgname(Some("openbnet-webview"));
    glib::set_application_name("openbnet sign-in");
    if let Err(e) = gtk::init() {
        eprintln!("openbnet-webview: cannot open the display: {e}");
        return ExitCode::FAILURE;
    }

    let main_loop = glib::MainLoop::new(None, false);
    let view = build_view(&args.title);
    if args.requests {
        requests::watch(&view);
        UI.with(|ui| *ui.borrow_mut() = Some(Ui { view, main_loop: main_loop.clone() }));
        REQUESTS.with(|requests| requests.set(true));
        send(&protocol::ready(&engine()));
        std::thread::spawn(read_commands);
        main_loop.run();
        return ExitCode::SUCCESS;
    }
    // The official client draws its login without regard to the desktop's
    // scale, and so does openbnet with all pages.
    let scaled = gdk::Display::default()
        .and_then(|display| display.monitors().item(0))
        .and_downcast::<gdk::Monitor>()
        .is_some_and(|monitor| monitor.scale_factor() > 1);
    let zoom = if scaled { 2.0 / 3.0 } else { 1.0 };
    view.set_zoom_level(PAGE_ZOOM * zoom);
    let window = gtk::Window::builder()
        .title(&args.title)
        .default_width((SIZE.0 * zoom).round() as i32)
        .default_height((SIZE.1 * zoom).round() as i32)
        .resizable(true)
        .build();
    chrome::install(&window, &view);
    window.connect_close_request(|_| {
        quit();
        glib::Propagation::Proceed
    });
    UI.with(|ui| *ui.borrow_mut() = Some(Ui { view: view.clone(), main_loop: main_loop.clone() }));

    if args.wait {
        PENDING.with(|pending| *pending.borrow_mut() = Some((window, args.url, args.hidden)));
    } else {
        if !args.hidden {
            window.present();
            view.grab_focus();
        }
        view.load_uri(&args.url);
    }
    send(&protocol::ready(&engine()));

    std::thread::spawn(read_commands);
    main_loop.run();
    ExitCode::SUCCESS
}

fn build_view(base_title: &str) -> WebView {
    // Ephemeral: cookies, cache and site data stay in memory.
    let session = NetworkSession::new_ephemeral();
    session.connect_download_started(|_, download| {
        eprintln!("openbnet-webview: download cancelled");
        download.cancel();
    });

    let settings = Settings::new();
    settings.set_enable_developer_extras(false);
    settings.set_javascript_can_open_windows_automatically(false);

    let content = UserContentManager::new();
    content.add_style_sheet(&UserStyleSheet::new(
        STYLE,
        UserContentInjectedFrames::AllFrames,
        UserStyleLevel::User,
        &[],
        &[],
    ));
    // Only on the sign-in site. All it can say is yes or no.
    content.add_script(&UserScript::new(
        SCRIPT,
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &["https://*.battle.net/*", "http://127.0.0.1/*"],
        &[],
    ));
    content.register_script_message_handler("remember", None);
    content.connect_script_message_received(Some("remember"), |_, value| {
        REMEMBER.with(|remember| remember.set(value.to_boolean()));
    });

    let view = WebView::builder()
        .network_session(&session)
        .settings(&settings)
        .user_content_manager(&content)
        .build();
    // The page paints late; without this the window flashes white first.
    view.set_background_color(&gdk::RGBA::new(0.090, 0.102, 0.145, 1.0)); // #171a25

    view.connect_decide_policy(decide_policy);
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    let base_title = base_title.to_owned();
    view.connect_uri_notify(move |view| {
        let title = policy::title(&base_title, view.uri().as_deref());
        if let Some(window) = view.root().and_downcast::<gtk::Window>() {
            window.set_title(Some(&title));
        }
    });
    view.connect_load_failed(|_, _, url, error| {
        eprintln!("openbnet-webview: {} failed: {}", policy::redact(url), error.message());
        false
    });
    view.connect_web_process_terminated(|_, reason| {
        eprintln!("openbnet-webview: the web process ended ({reason:?})");
    });
    view
}

/// Returns true when the decision was taken here; false leaves WebKit's
/// default, which loads the page.
fn decide_policy(
    view: &WebView,
    decision: &webkit6::PolicyDecision,
    kind: PolicyDecisionType,
) -> bool {
    let new_window = match kind {
        PolicyDecisionType::NavigationAction => false,
        PolicyDecisionType::NewWindowAction => true,
        _ => return false,
    };
    let Some(navigation) = decision.downcast_ref::<NavigationPolicyDecision>() else {
        return false;
    };
    let url = navigation
        .navigation_action()
        .and_then(|action| action.request())
        .and_then(|request| request.uri())
        .map(String::from)
        .unwrap_or_default();
    if !policy::allowed(&url) {
        eprintln!("openbnet-webview: blocked {}", policy::redact(&url));
        decision.ignore();
        return true;
    }
    if policy::is_grant(&url) {
        GRANT.with(|grant| *grant.borrow_mut() = Some(url.clone()));
    }
    if policy::is_dead_end(&url) {
        // Where the login for a game ends. Only the address matters.
        decision.ignore();
        return true;
    }
    if new_window {
        // One window only: the target replaces the page, except a blank
        // popup, which would wipe the sign-in page for nothing.
        decision.ignore();
        if url.starts_with("http") {
            view.load_uri(&url);
        }
        return true;
    }
    false
}

fn read_commands() {
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let input = protocol::decode(line.trim());
        glib::MainContext::default().invoke(move || handle(input));
    }
    // The launcher is gone; a sign-in window must not outlive it.
    glib::MainContext::default().invoke(quit);
}

fn handle(input: Result<(u64, Cmd), Rejected>) {
    let (id, cmd) = match input {
        Ok(command) => command,
        Err(Rejected(reply)) => return send(&reply),
    };
    let Some(view) = UI.with(|ui| ui.borrow().as_ref().map(|ui| ui.view.clone())) else {
        return;
    };
    match cmd {
        Cmd::Urls => {
            // Not one that is blocked: during a redirect there, the view
            // can name it for a moment before the policy has turned it down.
            let shown = view.uri().filter(|u| !u.is_empty() && policy::allowed(u));
            let mut urls: Vec<String> = shown.map(String::from).into_iter().collect();
            if let Some(grant) = GRANT.with(|grant| grant.borrow().clone())
                && !urls.contains(&grant)
            {
                urls.push(grant);
            }
            send(&protocol::urls(id, &urls));
        }
        Cmd::Cookies => send_cookies(&view, id),
        Cmd::Close => {
            send(&protocol::closed(id));
            quit();
        }
        Cmd::Fill { cookies, device_id } if !REQUESTS.with(Cell::get) => {
            let Some((window, url, hidden)) = PENDING.with(|pending| pending.borrow_mut().take())
            else {
                send(&protocol::error(Some(id), "not without --requests"));
                return;
            };
            if let Some(ref id) = device_id {
                seed_device_id(&view, id);
            }
            glib::spawn_future_local(async move {
                match requests::fill(&view, cookies).await {
                    Ok(()) => {
                        if !hidden {
                            window.present();
                            view.grab_focus();
                        }
                        view.load_uri(&url);
                        send(&protocol::filled(id));
                    }
                    Err(error) => send(&protocol::error(Some(id), &error)),
                }
            });
        }
        // Nothing but the user moves the sign-in window.
        _ if !REQUESTS.with(Cell::get) => {
            send(&protocol::error(Some(id), "not without --requests"));
        }
        cmd => {
            glib::spawn_future_local(async move {
                let reply = match cmd {
                    Cmd::Fill { cookies, .. } => {
                        requests::fill(&view, cookies).await.map(|()| protocol::filled(id))
                    }
                    Cmd::Visit { url, limit, raw } => requests::visit(&view, &url, limit, raw)
                        .await
                        .map(|answer| protocol::answer(id, &answer)),
                    Cmd::Fetch { url, limit, raw: true, .. } => {
                        requests::fetch_raw(&view, &url, limit)
                            .await
                            .map(|answer| protocol::answer(id, &answer))
                    }
                    Cmd::Fetch { url, json, limit, raw: false } => {
                        requests::fetch(&view, &url, json.as_deref(), limit)
                            .await
                            .map(|answer| protocol::answer(id, &answer))
                    }
                    Cmd::Urls | Cmd::Cookies | Cmd::Close => return,
                };
                send(&reply.unwrap_or_else(|error| protocol::error(Some(id), &error)));
            });
        }
    }
}

fn send_cookies(view: &WebView, id: u64) {
    let Some(manager) = view.network_session().and_then(|s| s.cookie_manager()) else {
        return send(&protocol::error(Some(id), "the view has no cookie manager"));
    };
    manager.all_cookies(None::<&gio::Cancellable>, move |result| match result {
        Ok(mut list) => {
            let cookies: Vec<_> = list.iter_mut().map(policy::cookie).collect();
            let remember = REMEMBER.with(Cell::get);
            send(&protocol::cookies(id, &cookies, remember));
        }
        Err(e) => {
            let text = format!("cannot read cookies: {}", e.message());
            send(&protocol::error(Some(id), &text));
        }
    });
}

fn quit() {
    UI.with(|ui| {
        if let Some(ui) = ui.borrow().as_ref() {
            ui.main_loop.quit();
        }
    });
}

/// Writes one whole protocol line. If the launcher stopped reading there is
/// nobody left to sign in for.
fn send(line: &str) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        eprintln!("openbnet-webview: standard output closed");
        std::process::exit(1);
    }
}

fn engine() -> String {
    use webkit6::functions::{major_version, micro_version, minor_version};
    format!("WebKitGTK {}.{}.{}", major_version(), minor_version(), micro_version())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_id_cannot_leave_its_string() {
        assert!(is_safe_device_id("00000000-0000-4000-8000-000000000001"));
        for id in ["", "\"); alert(1); (\"", "0\n0", &"0".repeat(65)] {
            assert!(!is_safe_device_id(id), "{id:?}");
        }
    }
}
