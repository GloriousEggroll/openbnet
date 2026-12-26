// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the real helper, hidden, against a small HTTP server on 127.0.0.1.
//! These need a display (Wayland or X11) and WebKitGTK 6.0.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Generous: the first start of WebKit's processes can be slow.
const STARTUP: Duration = Duration::from_secs(30);
const REPLY: Duration = Duration::from_secs(15);

struct Server {
    port: u16,
    /// Paths requested so far, with their raw request headers.
    seen: Arc<Mutex<Vec<(String, String)>>>,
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

    fn saw(&self, path: &str) -> bool {
        self.seen.lock().unwrap().iter().any(|(p, _)| p == path)
    }

    fn headers_for(&self, path: &str) -> Option<String> {
        self.seen.lock().unwrap().iter().find(|(p, _)| p == path).map(|(_, h)| h.clone())
    }
}

fn serve(mut stream: TcpStream, log: &Mutex<Vec<(String, String)>>) {
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let path = head.split_whitespace().nth(1).unwrap_or("").to_owned();
    log.lock().unwrap().push((path.clone(), head.to_string()));

    let page = |body: &str| (200, Vec::new(), format!("<!doctype html><title>t</title>{body}"));
    let (status, headers, body) = match path.as_str() {
        "/start" => (
            302,
            vec![
                "Location: /done",
                "Set-Cookie: sid=secret-one; Path=/; HttpOnly; Max-Age=3600",
                "Set-Cookie: pref=plain-two; Path=/",
            ],
            String::new(),
        ),
        "/done" | "/scripted" | "/stay" => page("<p>done</p>"),
        "/script" => page("<script>location.replace('/scripted')</script>"),
        "/to-file" => page("<script>location.replace('file:///etc/hostname')</script>"),
        "/to-grant" => (302, vec!["Location: http://localhost:0/?ST=EXAMPLE"], String::new()),
        // 192.0.2.0/24 is reserved for documentation: nothing answers there.
        "/to-remote" => (302, vec!["Location: http://192.0.2.1/x"], String::new()),
        // What was sent: who asks, how, and with which cookies.
        "/api/echo" | "/echo" => (200, vec!["Set-Cookie: fresh=three; Path=/"], head.to_string()),
        // Goes on loading, and then leaves by itself.
        "/busy" => page(
            "<img src='http://192.0.2.1/x'><img src='/never'>\
             <script>setTimeout(() => location.replace('/scripted'))</script>",
        ),
        "/framed" => page("<iframe src='/never'></iframe>"),
        "/never" => return thread::sleep(Duration::from_secs(20)),
        "/bytes" => (200, Vec::new(), "\u{e9}\0\n".to_owned()),
        "/to-echo" => (302, vec!["Location: /echo"], String::new()),
        _ => (404, Vec::new(), "not found".to_owned()),
    };
    let mut reply = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
         Connection: close\r\n",
        body.len()
    );
    for h in headers {
        reply.push_str(h);
        reply.push_str("\r\n");
    }
    reply.push_str("\r\n");
    reply.push_str(&body);
    let _ = stream.write_all(reply.as_bytes());
}

/// The running helper; dropping it kills it, so a failed test leaves
/// nothing behind.
struct Helper {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: u64,
}

impl Helper {
    fn start(url: &str) -> Helper {
        Helper::with(&["--url", url, "--hidden"])
    }

    fn with(args: &[&str]) -> Helper {
        let mut child = Command::new(env!("CARGO_BIN_EXE_openbnet-webview"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("start openbnet-webview");
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let mut helper = Helper { child, stdin, lines, next_id: 1 };
        let ready = helper.line(STARTUP).expect("ready line");
        assert_eq!(ready["ready"], true, "{ready}");
        assert!(ready["engine"].as_str().unwrap().starts_with("WebKitGTK "), "{ready}");
        helper
    }

    /// The next output line, which must be one JSON object.
    fn line(&mut self, timeout: Duration) -> Option<Value> {
        match self.lines.recv_timeout(timeout) {
            Ok(line) => Some(serde_json::from_str(&line).expect("stdout line is JSON")),
            Err(RecvTimeoutError::Timeout) => panic!("no output within {timeout:?}"),
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    fn write(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    fn ask(&mut self, cmd: &str) -> Value {
        self.tell(json!({"cmd": cmd}))
    }

    fn tell(&mut self, mut command: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        command["id"] = id.into();
        self.write(&command.to_string());
        let reply = self.line(REPLY).expect("reply");
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }

    fn url(&mut self) -> String {
        let reply = self.ask("urls");
        let urls = reply["urls"].as_array().expect("urls array");
        assert!(urls.len() <= 1, "{reply}");
        urls.first().and_then(Value::as_str).unwrap_or("").to_owned()
    }

    fn wait_for_url(&mut self, wanted: &str) {
        let deadline = Instant::now() + STARTUP;
        loop {
            let url = self.url();
            if url == wanted {
                return;
            }
            assert!(Instant::now() < deadline, "still at {url:?}, wanted {wanted:?}");
            thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "helper did not exit within {timeout:?}");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn redirect_sets_cookies() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/start"));
    helper.wait_for_url(&server.url("/done"));

    let reply = helper.ask("cookies");
    let mut cookies = reply["cookies"].as_array().expect("cookies array").clone();
    cookies.sort_by_key(|c| c["name"].as_str().unwrap().to_owned());
    assert_eq!(cookies.len(), 2, "{} cookies", cookies.len());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;

    let (pref, sid) = (&cookies[0], &cookies[1]);
    assert_eq!(pref["name"], "pref");
    assert_eq!(pref["value"], "plain-two");
    assert_eq!(pref["domain"], "127.0.0.1");
    assert_eq!(pref["path"], "/");
    assert_eq!(pref["secure"], false);
    assert_eq!(pref["http_only"], false);
    assert_eq!(pref["expires"], Value::Null);

    assert_eq!(sid["name"], "sid");
    assert_eq!(sid["value"], "secret-one");
    assert_eq!(sid["domain"], "127.0.0.1");
    assert_eq!(sid["path"], "/");
    assert_eq!(sid["secure"], false);
    assert_eq!(sid["http_only"], true);
    let expires = sid["expires"].as_i64().expect("expires is a number");
    assert!((expires - (now + 3600)).abs() < 120, "expires {expires}, now {now}");
}

/// Nothing listens at the address the token is sent to, so the page never
/// gets there; the launcher has to learn of it all the same.
#[test]
fn a_login_token_is_reported_though_its_page_cannot_load() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/to-grant"));
    let deadline = Instant::now() + REPLY;
    loop {
        let reply = helper.ask("urls");
        let urls = reply["urls"].as_array().unwrap();
        if urls.iter().any(|url| url == "http://localhost:0/?ST=EXAMPLE") {
            break;
        }
        assert!(Instant::now() < deadline, "{reply}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn script_navigation_is_followed() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/script"));
    helper.wait_for_url(&server.url("/scripted"));
}

#[test]
fn close_command() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/stay"));
    let reply = helper.ask("close");
    assert_eq!(reply["closed"], true, "{reply}");
    assert!(helper.wait_exit(REPLY).success());
}

#[test]
fn end_of_input_ends_the_helper() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/stay"));
    helper.stdin = None;
    let started = Instant::now();
    helper.wait_exit(Duration::from_secs(5));
    eprintln!("exited {:?} after end of input", started.elapsed());
}

#[test]
fn bad_lines_get_errors() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/stay"));

    helper.write("this is not json");
    let reply = helper.line(REPLY).unwrap();
    assert!(reply["error"].is_string() && reply.get("id").is_none(), "{reply}");

    helper.write(r#"{"id":99,"cmd":"teleport"}"#);
    let reply = helper.line(REPLY).unwrap();
    assert_eq!(reply["id"], 99, "{reply}");
    assert!(reply["error"].is_string(), "{reply}");

    helper.wait_for_url(&server.url("/stay"));
}

#[test]
fn blocked_start_url_is_refused() {
    for url in ["file:///etc/hostname", "http://192.0.2.1/", "data:text/html,hi"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_openbnet-webview"))
            .args(["--url", url, "--hidden"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + REPLY;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{url}: helper kept running");
            }
            thread::sleep(Duration::from_millis(20));
        };
        let mut out = String::new();
        child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
        assert!(!status.success(), "{url}");
        assert!(out.is_empty(), "{url}: {out}");
    }
}

#[test]
fn blocked_navigation_does_not_load() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/to-file"));
    // The script runs once the page has loaded; give it time to try.
    helper.wait_for_url(&server.url("/to-file"));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(helper.url(), server.url("/to-file"));

    let mut helper = Helper::start(&server.url("/to-remote"));
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        let url = helper.url();
        assert!(!url.contains("192.0.2.1"), "followed the redirect to {url}");
        thread::sleep(Duration::from_millis(100));
    }
    assert!(server.saw("/to-remote"));
}

#[test]
fn bad_arguments_print_usage() {
    for args in [&[][..], &["--url"][..], &["--bogus"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_openbnet-webview"))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"), "{args:?}");
    }
}

/// The requests are a WebKit page's own, with the cookies it was given.
#[test]
fn requests_without_a_window() {
    let server = Server::start();
    let mut helper = Helper::with(&["--requests"]);
    let cookie = |name: &str| {
        json!({"name": name, "value": "one", "domain": "127.0.0.1", "path": "/",
               "secure": false, "http_only": true, "expires": null})
    };
    let names = |helper: &mut Helper| {
        let reply = helper.ask("cookies");
        let cookies = reply["cookies"].as_array().unwrap().iter();
        let mut names: Vec<_> =
            cookies.map(|cookie| cookie["name"].as_str().unwrap().to_owned()).collect();
        names.sort();
        names
    };
    let body = |reply: &Value| {
        assert_eq!(reply["answer"]["status"], 200, "{reply}");
        reply["answer"]["body"].as_str().unwrap().to_owned()
    };
    assert_eq!(helper.tell(json!({"cmd": "fill", "cookies": [cookie("old")]}))["filled"], true);
    helper.tell(json!({"cmd": "fill", "cookies": [cookie("sid")]}));
    assert_eq!(names(&mut helper), ["sid"]);

    let reply = helper.tell(json!({"cmd": "visit", "url": server.url("/to-echo")}));
    let visit = body(&reply);
    assert!(visit.starts_with("GET /echo ") && visit.contains("sid=one"), "{visit}");
    assert_eq!(names(&mut helper), ["fresh", "sid"]);

    let echo = server.url("/api/echo");
    let fetch = body(&helper.tell(json!({"cmd": "fetch", "url": &echo})));
    assert!(fetch.starts_with("GET /api/echo ") && fetch.contains("fresh=three"), "{fetch}");
    for asked in [&visit, &fetch] {
        assert!(asked.contains("AppleWebKit") && !asked.contains("openb"), "{asked}");
    }
    let post = body(&helper.tell(json!({"cmd": "fetch", "url": &echo, "json": "{}"})));
    assert!(post.starts_with("POST ") && post.contains("application/json"), "{post}");

    // A page that is busy when it is left does not get in the way.
    for _ in 0..5 {
        body(&helper.tell(json!({"cmd": "visit", "url": server.url("/busy")})));
        body(&helper.tell(json!({"cmd": "fetch", "url": &echo})));
    }

    let missing = helper.tell(json!({"cmd": "fetch", "url": server.url("/none")}));
    assert_eq!(missing["answer"]["status"], 404);
    let long = helper.tell(json!({"cmd": "visit", "url": server.url("/echo"), "limit": 9}));
    assert!(long["error"].is_string(), "{long}");
    for url in ["file:///etc/hostname", "http://192.0.2.1/"] {
        for cmd in ["visit", "fetch"] {
            let refused = helper.tell(json!({"cmd": cmd, "url": url}));
            assert!(refused["error"].is_string(), "{refused}");
        }
    }
}

/// What a page holds may never come. Many times and side by side, as it is a
/// matter of which of WebKit's messages is first.
#[test]
fn a_visit_does_not_wait_for_a_frame() {
    let server = Server::start();
    thread::scope(|scope| {
        for _ in 0..7 {
            scope.spawn(|| {
                let mut helper = Helper::with(&["--requests"]);
                for _ in 0..20 {
                    let reply = helper.tell(json!({"cmd": "visit", "url": server.url("/framed")}));
                    assert_eq!(reply["answer"]["status"], 200, "{reply}");
                }
            });
        }
    });
}

#[test]
fn the_sign_in_window_takes_no_requests() {
    let server = Server::start();
    let mut helper = Helper::start(&server.url("/stay"));
    let reply = helper.tell(json!({"cmd": "visit", "url": server.url("/done")}));
    assert!(reply["error"].is_string(), "{reply}");
}

/// Several at a time, of more than one site, and of what is not text.
#[test]
fn raw_requests_run_side_by_side() {
    let servers = [Server::start(), Server::start()];
    let mut helper = Helper::with(&["--requests"]);
    for id in 100..120 {
        let path = if id % 5 == 0 { "/none" } else { "/bytes" };
        let url = servers[id % 2].url(path);
        helper.write(&json!({"id": id, "cmd": "fetch", "url": url, "raw": true}).to_string());
    }
    let mut seen = Vec::new();
    for _ in 100..120 {
        let reply = helper.line(REPLY).unwrap();
        let id = reply["id"].as_u64().unwrap();
        let (status, body) = (&reply["answer"]["status"], &reply["answer"]["body"]);
        if id % 5 == 0 {
            assert_eq!(status, 404, "{reply}");
        } else {
            // 0xC3 0xA9 0x00 0x0A
            assert!(status == 200 && body == "w6kACg==", "{reply}");
        }
        seen.push(id);
    }
    seen.sort();
    assert_eq!(seen, (100..120).collect::<Vec<_>>());
    let page = helper.tell(json!({"cmd": "visit", "url": servers[0].url("/bytes"), "raw": true}));
    assert_eq!(page["answer"]["body"], "w6kACg==", "{page}");
    let refused = helper.tell(json!({"cmd": "fetch", "url": "file:///etc/hostname", "raw": true}));
    assert!(refused["error"].is_string(), "{refused}");
}

#[test]
fn wait_fills_cookies_before_loading_the_page() {
    let server = Server::start();
    let url = server.url("/echo");
    let mut helper = Helper::with(&["--url", &url, "--hidden", "--wait"]);
    assert!(!server.saw("/echo"), "page loaded before fill");

    let cookie = json!({
        "name": "seed",
        "value": "v1",
        "domain": "127.0.0.1",
        "path": "/",
        "secure": false,
        "http_only": false,
        "expires": null
    });
    let filled = helper.tell(json!({"cmd": "fill", "cookies": [cookie]}));
    assert_eq!(filled["filled"], true, "{filled}");

    // Only one fill is allowed in window mode.
    let again = helper.tell(json!({"cmd": "fill", "cookies": []}));
    assert!(again["error"].is_string(), "{again}");

    let deadline = Instant::now() + REPLY;
    while !server.saw("/echo") {
        assert!(Instant::now() < deadline, "/echo was never requested");
        thread::sleep(Duration::from_millis(25));
    }
    let headers = server.headers_for("/echo").unwrap();
    assert!(headers.contains("seed=v1"), "{headers}");
}
