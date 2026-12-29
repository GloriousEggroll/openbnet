// SPDX-License-Identifier: GPL-3.0-or-later
//! Drives the real helper through `openbnet-pane`, against a small HTTP
//! server on 127.0.0.1. These need WPE WebKit but no display.
//!
//! Pages report what they see in their title, which comes back as an event.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use openbnet_pane::{
    Button, Cookie, Damage, Event, Key, Modifiers, Options, Pane, Scroll,
};

/// Generous: the first start of WebKit's processes can be slow.
const PATIENCE: Duration = Duration::from_secs(20);
const NONE: Modifiers = Modifiers { control: false, shift: false, alt: false, logo: false };

struct Server {
    port: u16,
    /// Request heads so far.
    seen: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let log = log.clone();
                thread::spawn(move || serve(stream, &log));
            }
        });
        Server { port, seen }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn request(&self, path: &str) -> Option<String> {
        let start = format!("GET {path} ");
        self.seen.lock().unwrap().iter().find(|head| head.starts_with(&start)).cloned()
    }
}

/// Never resolves, so nothing a test does leaves this machine.
const ELSEWHERE: &str = "https://elsewhere.invalid/page?token=1";

fn page(path: &str) -> Option<String> {
    let body = match path {
        "/plain" => "<title>plain</title><body style='margin:0;background:#f00'>",
        "/second" => "<title>second</title>",
        "/tall" => {
            "<body style='margin:0;height:9000px;background:linear-gradient(red,blue)'>
             <script>onscroll=()=>document.title='at '+Math.round(scrollY)</script>"
        }
        "/pointer" => {
            "<title>pointer</title><body style='margin:0'>
             <button style='position:absolute;left:100px;top:50px;width:80px;height:40px;
                cursor:pointer'>x</button>
             <script>
                for (const type of ['click','dblclick','contextmenu'])
                    addEventListener(type, e => document.title =
                        [type, e.target.tagName, e.clientX, e.clientY, e.button, e.shiftKey]);
             </script>"
        }
        "/field" => {
            "<title>field</title><body style='margin:0'>
             <input id=i autofocus style='position:absolute;left:0;top:0;width:300px;height:40px'>
             <script>
                i.oninput = () => document.title = '=' + i.value;
                i.onkeydown = e => { if (e.key.length > 1) document.title = e.key + '/' + e.code };
             </script>"
        }
        "/select" => {
            "<title>select</title><body style='margin:0'>
             <select id=s style='position:absolute;left:10px;top:20px;width:200px;height:30px'>
             <option>one<option selected>two<optgroup label=more><option>three
             <option disabled>four</select>
             <script>s.onchange = () => document.title = '=' + s.value</script>"
        }
        "/link" => {
            "<title>link</title><body style='margin:0'>
             <a href='https://elsewhere.invalid/page?token=1'
             style='display:block;width:500px;height:300px;background:#eee'>x</a>"
        }
        "/popup" => {
            "<title>popup</title><body style='margin:0'><a target=_blank
             href='https://elsewhere.invalid/page?token=1'
             style='display:block;width:500px;height:300px;background:#eee'>x</a>"
        }
        "/open-away" => {
            "<title>open</title><body style='margin:0'
             onclick=\"window.open('https://elsewhere.invalid/page?token=1')\">
             <div style='width:500px;height:300px;background:#eee'>x</div>"
        }
        "/popup-here" => {
            "<title>popup</title><body style='margin:0' onclick=\"window.open('/second')\">
             <div style='width:500px;height:300px;background:#eee'>x</div>"
        }
        "/script-away" => {
            "<script>location.replace('https://elsewhere.invalid/page?token=1')</script>"
        }
        "/to-file" => "<title>still here</title><script>location = 'file:///etc/hostname'</script>",
        "/frame-away" => {
            "<iframe src='https://elsewhere.invalid/page?token=1'></iframe><iframe src='/second'>
             </iframe><script>onload=()=>document.title='loaded '+frames.length</script>"
        }
        "/ask" => {
            "<script>
             navigator.geolocation.getCurrentPosition(
                () => document.title = 'granted', () => document.title = 'denied');
             </script>"
        }
        "/agent" => "<script>document.title = navigator.userAgent</script>",
        "/cookies" => "<script>document.title = 'c:' + document.cookie</script>",
        "/frames" => {
            "<title>0</title><body><p id=p>0<script>
             let n = 0; const f = () => { p.textContent = ++n; requestAnimationFrame(f) }; f();
             </script>"
        }
        "/size" => {
            "<body><script>
             const f = () => document.title = [innerWidth, innerHeight, devicePixelRatio];
             onresize = f; f();
             </script>"
        }
        _ => return None,
    };
    Some(format!("<!doctype html>{body}"))
}

fn serve(mut stream: TcpStream, log: &Mutex<Vec<String>>) {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split_whitespace().nth(1).unwrap_or("").to_owned();
    log.lock().unwrap().push(head);
    let (status, extra, body) = match path.as_str() {
        "/redirect-away" => (302, format!("Location: {ELSEWHERE}\r\n"), String::new()),
        "/download" => {
            (200, "Content-Disposition: attachment; filename=x.bin\r\n".into(), "data".into())
        }
        path => match page(path) {
            Some(body) => (200, String::new(), body),
            None => (404, String::new(), "not found".to_owned()),
        },
    };
    let kind = if path == "/download" { "application/octet-stream" } else { "text/html" };
    let reply = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n{extra}\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

struct Fixture {
    server: Server,
    pane: Pane,
    events: Receiver<Event>,
    /// Everything received, frames left out.
    log: Vec<Event>,
}

impl Fixture {
    fn open(path: &str) -> Fixture {
        Fixture::with(path, |_| {})
    }

    fn with(path: &str, change: impl FnOnce(&mut Options)) -> Fixture {
        let server = Server::start();
        let mut options = Options::new(server.url(path), (600, 400));
        options.program = Some(env!("CARGO_BIN_EXE_openbnet-webpane").into());
        options.allow_loopback = true;
        options.verbose = true;
        change(&mut options);
        let (pane, events) = Pane::open(options).unwrap();
        pane.focus(true);
        Fixture { server, pane, events, log: Vec::new() }
    }

    /// The first event `pick` accepts from now on.
    fn wait<T>(&mut self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(event) => {
                    let picked = pick(&event);
                    // Frames have to be looked at for more to come.
                    match event {
                        Event::Frame => drop(self.pane.frame()),
                        event => self.log.push(event),
                    }
                    if let Some(picked) = picked {
                        return picked;
                    }
                }
                Err(_) => panic!("no {what}; so far {:?}", self.log),
            }
        }
    }

    fn title(&mut self, wanted: &str) {
        self.wait(wanted, |event| (*event == Event::Title(wanted.to_owned())).then_some(()));
    }

    fn loaded(&mut self) {
        self.wait("end of loading", |event| (*event == Event::Loading(false)).then_some(()));
        // The page may take a moment longer to be ready for input.
        self.quiet(Duration::from_millis(300));
    }

    /// Collects events for a while and returns how many frames came.
    fn quiet(&mut self, time: Duration) -> usize {
        let deadline = Instant::now() + time;
        let mut frames = 0;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(Event::Frame) => {
                    frames += 1;
                    drop(self.pane.frame());
                }
                Ok(event) => self.log.push(event),
                Err(RecvTimeoutError::Timeout) => return frames,
                Err(RecvTimeoutError::Disconnected) => panic!("gone: {:?}", self.log),
            }
        }
    }

    fn click(&mut self, at: (f64, f64)) {
        self.pane.pointer_moved(at.0, at.1, NONE);
        self.pane.pointer_button(Button::Left, true, at, NONE);
        self.pane.pointer_button(Button::Left, false, at, NONE);
    }

    fn press(&mut self, key: &str, code: &str, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.pane.key(Key::from_names(pressed, key, code, modifiers).unwrap());
        }
    }

    /// Waits until that is what was last said about the history.
    fn history(&mut self, back: bool, forward: bool) {
        let history = |event: &Event| matches!(event, Event::History { .. });
        let wanted = Event::History { back, forward };
        while self.log.iter().rev().find(|event| history(event)) != Some(&wanted) {
            self.wait("history", |event| history(event).then_some(()));
        }
    }

    fn external(&mut self) -> String {
        self.wait("external page", |event| match event {
            Event::External(url) => Some(url.clone()),
            _ => None,
        })
    }
}

#[test]
fn shows_the_page() {
    let mut f = Fixture::open("/plain");
    f.title("plain");
    let deadline = Instant::now() + PATIENCE;
    loop {
        f.quiet(Duration::from_millis(50));
        let frame = f.pane.frame();
        if let Some(frame) = frame
            && frame.rgba().chunks_exact(4).all(|pixel| pixel == [255, 0, 0, 255])
        {
            assert_eq!(frame.size(), (600, 400));
            assert_eq!(frame.damage_since(0), Damage::Full);
            break;
        }
        assert!(Instant::now() < deadline, "the page never turned red");
    }
    // Nothing moves, so nothing is sent, once the page has been made to fit
    // itself to the window again.
    f.quiet(Duration::from_millis(1500));
    assert_eq!(f.quiet(Duration::from_secs(1)), 0);
}

#[test]
fn pages_are_small_on_a_scaled_display() {
    let mut f = Fixture::with("/size", |options| options.scale = 1.5);
    // 600 by 400 at two thirds of the size.
    f.wait("a small page", |event| match event {
        Event::Title(title) => title.starts_with("900,600,").then_some(()),
        _ => None,
    });
}

#[test]
fn size_and_scale() {
    let mut f = Fixture::with("/size", |options| {
        options.scale = 2.0;
        options.zoom = Some(1.0);
    });
    f.title("600,400,2");
    f.pane.resize((500, 301), 1.5);
    f.title("500,301,1.5");
    f.quiet(Duration::from_millis(500));
    // Half a pixel is dropped.
    assert_eq!(f.pane.frame().unwrap().size(), (750, 451));
}

#[test]
fn pointer() {
    let mut f = Fixture::open("/pointer");
    f.loaded();
    f.click((120.0, 60.0));
    f.title("click,BUTTON,120,60,0,false");
    assert!(f.log.contains(&Event::Cursor(openbnet_pane::Cursor::Pointer)), "{:?}", f.log);
    f.click((120.0, 60.0));
    f.title("dblclick,BUTTON,120,60,0,false");
    let shift = Modifiers { shift: true, ..NONE };
    f.pane.pointer_button(Button::Right, true, (10.0, 12.0), shift);
    f.pane.pointer_button(Button::Right, false, (10.0, 12.0), shift);
    f.title("contextmenu,HTML,10,12,2,true");
}

#[test]
fn scrolling() {
    let mut f = Fixture::open("/tall");
    f.loaded();
    let at = (300.0, 200.0);
    let position = |event: &Event| match event {
        Event::Title(title) => title.strip_prefix("at ").and_then(|at| at.parse::<i32>().ok()),
        _ => None,
    };
    f.pane.scroll(Scroll::Lines { x: 0.0, y: -3.0 }, at, NONE);
    f.wait("scroll by wheel", |event| position(event).filter(|&y| y > 50));
    f.quiet(Duration::from_millis(500));
    f.pane.scroll(Scroll::Pixels { x: 0.0, y: 4000.0 }, at, NONE);
    f.pane.scroll(Scroll::End, at, NONE);
    f.wait("scroll by touchpad", |event| position(event).filter(|&y| y == 0));
    f.quiet(Duration::from_secs(1));
    let mut key = Key::from_names(true, "PageDown", "PageDown", NONE).unwrap();
    f.pane.key(key);
    f.quiet(Duration::from_millis(100));
    key.pressed = false;
    f.pane.key(key);
    f.quiet(Duration::from_secs(1));
    let end = f.log.iter().rev().find_map(position).unwrap();
    assert!(end > 100, "{end}");
}

#[test]
fn typing() {
    let mut f = Fixture::open("/field");
    f.loaded();
    for (key, code) in [("a", "KeyA"), ("é", "Digit2"), ("€", "KeyE")] {
        f.press(key, code, NONE);
    }
    f.title("=aé€");
    f.press("Backspace", "Backspace", NONE);
    f.title("=aé");
    f.press("ArrowLeft", "ArrowLeft", NONE);
    f.title("ArrowLeft/ArrowLeft");
    f.pane.preedit("に", 0);
    f.title("=aにé");
    f.pane.commit_text("日本");
    f.title("=a日本é");
    // Where the text goes, for an input method; WebKit tells it in its own
    // time, which can be after the title.
    let placed = |event: &Event| matches!(event, Event::TextInput(Some(_)));
    if !f.log.iter().any(placed) {
        f.wait("the place of the text", |event| placed(event).then_some(()));
    }
}

#[test]
fn clipboard() {
    let mut f = Fixture::open("/field");
    f.loaded();
    f.pane.paste("from outside");
    f.title("=from outside");
    f.pane.select_all();
    f.pane.copy();
    let copied = Event::Copied("from outside".to_owned());
    f.wait("copy", |event| (*event == copied).then_some(()));
    let copies = |f: &Fixture| f.log.iter().filter(|e| matches!(e, Event::Copied(_))).count();
    assert_eq!(copies(&f), 1);
    f.press("x", "KeyX", Modifiers { control: true, ..NONE });
    f.title("=");
    f.quiet(Duration::from_millis(200));
    assert_eq!(copies(&f), 2);
}

#[test]
fn drop_down_lists() {
    let mut f = Fixture::open("/select");
    f.loaded();
    f.click((50.0, 35.0));
    let menu = f.wait("menu", |event| match event {
        Event::Menu(menu) => Some(menu.clone()),
        _ => None,
    });
    let items: Vec<_> = menu
        .items
        .iter()
        .map(|item| (item.label.trim(), item.enabled, item.selected, item.heading))
        .collect();
    assert_eq!(
        items,
        [
            ("one", true, false, false),
            ("two", true, true, false),
            ("more", false, false, true),
            ("three", true, false, false),
            ("four", false, false, false),
        ]
    );
    assert_eq!(menu.area.x, 10);
    f.pane.choose(Some(3));
    f.title("=three");
    assert!(!f.log.contains(&Event::MenuClosed));
    // And without a choice.
    f.click((50.0, 35.0));
    f.wait("menu", |event| matches!(event, Event::Menu(_)).then_some(()));
    f.pane.choose(None);
    f.click((50.0, 35.0));
    f.wait("menu", |event| matches!(event, Event::Menu(_)).then_some(()));
}

#[test]
fn history() {
    let mut f = Fixture::open("/plain");
    f.loaded();
    f.pane.navigate(&f.server.url("/second")).unwrap();
    f.title("second");
    f.history(true, false);
    f.pane.back();
    f.title("plain");
    f.history(false, true);
    f.pane.forward();
    f.title("second");
    f.quiet(Duration::from_millis(300));
    f.pane.reload();
    f.title("second");
    for bad in ["javascript:document.title=1", "https://example.com/", "file:///etc/hostname"] {
        assert!(f.pane.navigate(bad).is_err(), "{bad}");
    }
}

#[test]
fn pages_elsewhere_go_to_the_browser() {
    for path in ["/link", "/popup", "/open-away", "/redirect-away", "/script-away"] {
        let direct = matches!(path, "/redirect-away" | "/script-away");
        let mut f = Fixture::open(if direct { "/plain" } else { path });
        f.loaded();
        if direct {
            f.pane.navigate(&f.server.url(path)).unwrap();
        } else {
            f.click((100.0, 100.0));
        }
        assert_eq!(f.external(), ELSEWHERE, "{path}");
        f.quiet(Duration::from_millis(500));
        let count = f.log.iter().filter(|event| matches!(event, Event::External(_))).count();
        assert_eq!(count, 1, "{path}: {:?}", f.log);
        // The page that was there still is, and nothing looks like a fault.
        assert!(!f.log.iter().any(|event| matches!(event, Event::Failed(_))), "{:?}", f.log);
        f.pane.navigate(&f.server.url("/second")).unwrap();
        f.title("second");
    }
}

#[test]
fn popups_of_our_own_replace_the_page() {
    let mut f = Fixture::open("/popup-here");
    f.loaded();
    f.click((100.0, 100.0));
    f.title("second");
}

#[test]
fn frames_elsewhere_are_the_pages_business() {
    let mut f = Fixture::open("/frame-away");
    f.title("loaded 2");
    f.quiet(Duration::from_millis(500));
    assert!(!f.log.iter().any(|e| matches!(e, Event::External(_) | Event::Failed(_))));
}

#[test]
fn files_and_downloads_stay_away() {
    let mut f = Fixture::open("/to-file");
    f.loaded();
    f.pane.navigate(&f.server.url("/download")).unwrap();
    f.quiet(Duration::from_secs(1));
    let title = f.log.iter().rev().find_map(|event| match event {
        Event::Title(title) => Some(title.clone()),
        _ => None,
    });
    assert_eq!(title.as_deref(), Some("still here"));
    assert!(f.server.request("/download").is_some());
}

#[test]
fn permissions_are_denied() {
    Fixture::open("/ask").title("denied");
}

#[test]
fn is_webkit_and_nothing_else() {
    let mut f = Fixture::open("/agent");
    let agent = f.wait("user agent", |event| match event {
        Event::Title(title) if title.contains("AppleWebKit") => Some(title.clone()),
        _ => None,
    });
    assert!(!agent.contains("openb") && !agent.contains("Battle.net"), "{agent}");
}

#[test]
fn cookies_are_there_for_the_first_request() {
    let cookie = |name: &str, domain: &str, http_only| Cookie {
        name: name.into(),
        value: format!("{name}-value"),
        domain: domain.into(),
        path: "/".into(),
        secure: false,
        http_only,
        expires: None,
    };
    let mut f = Fixture::with("/cookies", |options| {
        options.cookies = vec![
            cookie("open", "127.0.0.1", false),
            cookie("hidden", "127.0.0.1", true),
            Cookie { expires: Some(1), ..cookie("old", "127.0.0.1", false) },
            cookie("foreign", "example.com", false),
        ];
    });
    f.title("c:open=open-value");
    let head = f.server.request("/cookies").unwrap();
    assert!(head.contains("open=open-value") && head.contains("hidden=hidden-value"), "{head}");
    assert!(!head.contains("old") && !head.contains("foreign"), "{head}");

    // Neither the address nor a cookie is where other programs can see it.
    let proc = format!("/proc/{}", f.pane.process_id().unwrap());
    for file in ["cmdline", "environ"] {
        let text = std::fs::read(format!("{proc}/{file}")).unwrap();
        let text = String::from_utf8_lossy(&text);
        assert!(!text.contains("open-value") && !text.contains("/cookies"), "{file}");
    }
}

#[test]
fn hidden_panes_rest() {
    let mut f = Fixture::open("/frames");
    f.loaded();
    assert!(f.quiet(Duration::from_secs(1)) > 30);
    f.pane.set_visible(false);
    f.quiet(Duration::from_millis(300));
    assert_eq!(f.quiet(Duration::from_secs(1)), 0);
    f.pane.set_visible(true);
    f.quiet(Duration::from_millis(300));
    assert!(f.quiet(Duration::from_secs(1)) > 30);
}

#[test]
fn unseen_panes_rest_too() {
    let mut f = Fixture::open("/frames");
    f.loaded();
    // Nobody takes frames, as when the window is minimised.
    thread::sleep(Duration::from_secs(1));
    let before = f.pane.frame().unwrap().sequence();
    thread::sleep(Duration::from_secs(2));
    let after = f.pane.frame().unwrap().sequence();
    assert!(after - before < 45, "{} frames", after - before);
    assert!(f.quiet(Duration::from_secs(1)) > 30);
}

#[test]
fn a_page_that_cannot_load_is_reported() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut f = Fixture::open("/plain");
    f.loaded();
    f.pane.navigate(&format!("http://127.0.0.1:{closed}/x?secret")).unwrap();
    let text = f.wait("failure", |event| match event {
        Event::Failed(text) => Some(text.clone()),
        _ => None,
    });
    assert!(text.contains("/x") && !text.contains("secret"), "{text}");
    f.pane.navigate(&f.server.url("/second")).unwrap();
    f.title("second");
}

#[test]
fn closing_leaves_nothing_behind() {
    let f = Fixture::open("/plain");
    let id = f.pane.process_id().unwrap();
    let Fixture { pane, events, .. } = f;
    let started = Instant::now();
    drop(pane);
    assert!(started.elapsed() < Duration::from_millis(50), "dropping it waited");
    assert_eq!(events.iter().last(), Some(Event::Closed));
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::path::Path::new(&format!("/proc/{id}")).exists() {
        assert!(Instant::now() < deadline, "the helper is still there");
        thread::sleep(Duration::from_millis(50));
    }
}
