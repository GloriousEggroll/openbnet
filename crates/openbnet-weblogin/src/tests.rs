// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the public API. The ones that start real browsers are ignored by
//! default; run them with `cargo test -p openbnet-weblogin -- --ignored`.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;

use super::*;

/// Writes an executable shell script.
///
/// The executable itself is written by `cp`, not by this process: a file
/// this process has open for writing can be inherited for a moment by a
/// child another test thread is forking, and exec refuses ("text file
/// busy") a file that is open for writing anywhere.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let draft = dir.join(format!(".{name}.draft"));
    fs::write(&draft, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&draft, fs::Permissions::from_mode(0o755)).unwrap();
    let status = Command::new("cp").arg(&draft).arg(&path).status().unwrap();
    assert!(status.success());
    fs::remove_file(&draft).unwrap();
    path
}

#[test]
fn classifies_unfamiliar_programs_by_their_version() {
    let dir = tempfile::tempdir().unwrap();
    let fork = script(dir.path(), "mybrowser", "echo 'Helium 0.20.1.1 (Chromium 156.0.8078.47)'");
    let browser = Browser::from_program(&fork).unwrap();
    assert_eq!(browser.family, Family::Chromium);
    assert_eq!(browser.name, "Helium");
    assert_eq!(browser.program, fork);

    let other = script(dir.path(), "web", "echo 'Web 46.0'");
    assert!(matches!(Browser::from_program(&other), Err(Error::Unsupported(path)) if path == other));
}

#[test]
fn known_names_need_no_version_query() {
    let dir = tempfile::tempdir().unwrap();
    // Would be classified as unsupported if it were run.
    let firefox = script(dir.path(), "librewolf", "exit 1");
    let browser = Browser::from_program(&firefox).unwrap();
    assert_eq!((browser.name.as_str(), browser.family), ("LibreWolf", Family::Firefox));
}

#[test]
fn missing_programs_are_errors() {
    assert!(matches!(
        Browser::from_program(Path::new("/nonexistent/firefox")),
        Err(Error::Launch { .. })
    ));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().as_os_str();
    assert!(matches!(
        Browser::from_variable(OsStr::new("firefox"), Some(path)),
        Err(Error::Launch { .. })
    ));
    let firefox = script(dir.path(), "firefox", "exit 1");
    assert_eq!(
        Browser::from_variable(OsStr::new("firefox"), Some(path)).unwrap().program,
        firefox
    );
    assert_eq!(
        Browser::from_variable(firefox.as_os_str(), None).unwrap().program,
        firefox
    );
}

#[test]
fn cookie_debug_output_hides_the_value() {
    let cookie = Cookie {
        name: "session".into(),
        value: "very-secret".into(),
        domain: "example.test".into(),
        path: "/".into(),
        secure: true,
        http_only: true,
        expires: None,
        same_site: None,
    };
    assert!(!format!("{cookie:?}").contains("very-secret"));
}

#[test]
fn urls_that_look_like_flags_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let browser = Browser {
        name: "Firefox".into(),
        family: Family::Firefox,
        program: PathBuf::from("/nonexistent/firefox"),
    };
    let options = OpenOptions {
        url: "--remote-allow-hosts=*".into(),
        profile_dir: dir.path().join("profile"),
        headless: true,
        title: None,
        cookies: Vec::new(),
        device_id: None,
    };
    assert!(matches!(browser.open(&options), Err(Error::Launch { .. })));
    assert!(!options.profile_dir.exists());
}

#[test]
fn profile_dir_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let browser = Browser {
        name: "Firefox".into(),
        family: Family::Firefox,
        program: PathBuf::from("/nonexistent/firefox"),
    };
    let options = OpenOptions {
        url: "http://127.0.0.1/".into(),
        profile_dir: dir.path().join("profile"),
        headless: true,
        title: None,
        cookies: Vec::new(),
        device_id: None,
    };
    assert!(matches!(browser.open(&options), Err(Error::Launch { .. })));
    let mode = fs::metadata(&options.profile_dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

// ---- The sign-in window, against a fake helper ----

/// Answers commands the way the protocol says, from a shell loop. The id
/// is cut out of the command with `sed`; key order does not matter to it.
const ANSWER: &str = r#"
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"cmd":"urls"'*)
      # A stale reply first, which must be skipped.
      printf '{"id":%s,"urls":[]}\n' "$((id + 1000))"
      printf '{"progress":"no id, ignored"}\n'
      printf '{"id":%s,"urls":["%s","about:blank"],"title":"x"}\n' "$id" "$url" ;;
    *'"cmd":"cookies"'*)
      persist='"name":"persist","value":"kept-4f1c","domain":"127.0.0.1","path":"/"'
      persist="$persist"',"secure":false,"http_only":true,"expires":1797000000'
      sess='"name":"sess","value":"session-9b2e","domain":"127.0.0.1","path":"/"'
      sess="$sess"',"secure":true,"http_only":false,"expires":null'
      printf '{"id":%s,"cookies":[{%s},{%s}]}\n' "$id" "$persist" "$sess" ;;
    *'"cmd":"close"'*)
      printf '{"id":%s,"closed":true}\n' "$id"
      exit 0 ;;
    *)
      printf '{"id":%s,"error":"unknown command"}\n' "$id" ;;
  esac
done
"#;

/// A fake `openbnet-webview` in `dir` that records its arguments in
/// `dir/args` and its pid in `dir/pid`, then runs `body`.
fn fake_helper(dir: &Path, body: &str) -> Browser {
    let preamble = format!(
        "printf '%s\\n' \"$@\" > '{dir}/args'\necho $$ > '{dir}/pid'\nurl=$2\n",
        dir = dir.display()
    );
    Browser {
        name: "fake sign-in window".into(),
        family: Family::Embedded,
        program: script(dir, "openbnet-webview", &format!("{preamble}{body}")),
    }
}

const READY: &str = "echo '{\"ready\":true,\"engine\":\"fake 1.0\"}'";

fn embedded_options(dir: &Path) -> OpenOptions {
    OpenOptions {
        url: "http://127.0.0.1:9/start?code=x".into(),
        profile_dir: dir.join("profile"),
        headless: true,
        title: None,
        cookies: Vec::new(),
        device_id: None,
    }
}

fn helper_pid(dir: &Path) -> u32 {
    fs::read_to_string(dir.join("pid")).unwrap().trim().parse().unwrap()
}

/// Whether anything is left of the process group `pid` led.
/// Whether a process of the group is still running. One that has ended and
/// that nothing reaps counts as gone: in a container whose first process
/// does not reap, it stays a zombie.
fn group_alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks; the group is one a test started.
    if unsafe { libc::killpg(pid as libc::pid_t, 0) } != 0 {
        return false;
    }
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    processes.filter_map(|process| state(&process.path())).any(|(state, group)| {
        state != 'Z' && group == pid
    })
}

/// The state and the process group of the process at `/proc/<pid>`.
fn state(process: &Path) -> Option<(char, u32)> {
    let stat = fs::read_to_string(process.join("stat")).ok()?;
    // After the name, which may hold anything: state, parent, group.
    let mut fields = stat.get(stat.rfind(')')? + 1..)?.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let group = fields.nth(1)?.parse().ok()?;
    Some((state, group))
}

fn assert_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let running = |pid: u32| {
        state(Path::new(&format!("/proc/{pid}"))).is_some_and(|(state, _)| state != 'Z')
    };
    while group_alive(pid) || running(pid) {
        assert!(Instant::now() < deadline, "helper {pid} or its group still exists");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn embedded_window_answers_urls_and_cookies() {
    let dir = tempfile::tempdir().unwrap();
    let noise = "echo 'Gtk-Message: starting' >&2\necho '{\"loading\":true}'\n";
    let browser = fake_helper(dir.path(), &format!("{noise}{READY}\n{ANSWER}"));
    let options = embedded_options(dir.path());
    let mut window = browser.open(&options).unwrap();
    assert!(!options.profile_dir.exists(), "the sign-in window gets no profile");
    let args = fs::read_to_string(dir.path().join("args")).unwrap();
    assert_eq!(args, "--url\nhttp://127.0.0.1:9/start?code=x\n--hidden\n");

    assert_eq!(window.urls().unwrap(), ["http://127.0.0.1:9/start?code=x", "about:blank"]);
    let cookies = window.cookies().unwrap();
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[0].name, "persist");
    assert_eq!(cookies[0].value, "kept-4f1c");
    assert!(cookies[0].http_only && !cookies[0].secure);
    assert_eq!(cookies[0].expires, Some(1797000000));
    assert_eq!(cookies[1].name, "sess");
    assert!(cookies[1].secure && !cookies[1].http_only);
    assert_eq!(cookies[1].expires, None);
    // Ids keep counting; replies still match.
    assert_eq!(window.urls().unwrap().len(), 2);

    let pid = window.process.id();
    let start = Instant::now();
    window.close().unwrap();
    assert!(start.elapsed() < CLOSE_GRACE, "close waited for the grace period");
    assert_gone(pid);
}

#[test]
fn a_visible_window_is_not_asked_to_hide() {
    let dir = tempfile::tempdir().unwrap();
    let browser = fake_helper(dir.path(), &format!("{READY}\n{ANSWER}"));
    let options = OpenOptions {
        headless: false,
        title: None,
        ..embedded_options(dir.path())
    };
    browser.open(&options).unwrap().close().unwrap();
    let args = fs::read_to_string(dir.path().join("args")).unwrap();
    assert_eq!(args, "--url\nhttp://127.0.0.1:9/start?code=x\n");
}

#[test]
fn embedded_open_sends_initial_cookies_before_returning() {
    let dir = tempfile::tempdir().unwrap();
    let fill_branch = format!(
        r#"*'"cmd":"fill"'*)
      printf '%s\n' "$line" > '{}/fill'
      printf '{{"id":%s,"filled":true}}\n' "$id" ;;
    *'"cmd":"close"'*)"#,
        dir.path().display()
    );
    let answer = ANSWER.replace(r#"*'"cmd":"close"'*)"#, &fill_branch);
    let browser = fake_helper(dir.path(), &format!("{READY}\n{answer}"));
    let mut options = embedded_options(dir.path());
    options.cookies.push(Cookie {
        name: "bnet.pam".into(),
        value: "secret-pam".into(),
        domain: ".battle.net".into(),
        path: "/login".into(),
        secure: true,
        http_only: true,
        expires: None,
        same_site: None,
    });
    browser.open(&options).unwrap().close().unwrap();
    let args = fs::read_to_string(dir.path().join("args")).unwrap();
    assert!(args.contains("--wait\n"), "{args}");
    let fill = fs::read_to_string(dir.path().join("fill")).unwrap();
    assert!(fill.contains("\"cmd\":\"fill\"") && fill.contains("bnet.pam"), "{fill}");
}

#[test]
fn embedded_error_replies_are_protocol_errors() {
    let dir = tempfile::tempdir().unwrap();
    let answer = ANSWER.replace(
        r#"*'"cmd":"cookies"'*)"#,
        r#"*'"cmd":"cookies"'*) printf '{"id":%s,"error":"no cookie\\tstore"}\n' "$id" ;;
    *'"cmd":"unused"'*)"#,
    );
    let browser = fake_helper(dir.path(), &format!("{READY}\n{answer}"));
    let mut window = browser.open(&embedded_options(dir.path())).unwrap();
    match window.cookies() {
        Err(Error::Protocol(text)) => assert_eq!(text, "cookies: no cookie store"),
        other => panic!("{other:?}"),
    }
    // The window is still usable.
    assert_eq!(window.urls().unwrap().len(), 2);
}

#[test]
fn a_helper_that_fails_to_start_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let body = "echo 'Gtk-Message: early noise' >&2\n\
                for n in 1 2 3 4 5 6; do echo \"line $n\" >&2; done\n\
                printf 'Failed to open display: :99' >&2\n\
                exit 1";
    let browser = fake_helper(dir.path(), body);
    let options = embedded_options(dir.path());
    match browser.open(&options) {
        Err(Error::Connect(text)) => {
            assert_eq!(text, "line 4; line 5; line 6; Failed to open display: :99")
        }
        other => panic!("{:?}", other.map(|_| "a window")),
    }
    assert!(!options.profile_dir.exists());
    assert_gone(helper_pid(dir.path()));

    let dir = tempfile::tempdir().unwrap();
    let browser = fake_helper(dir.path(), "exit 3");
    match browser.open(&embedded_options(dir.path())) {
        Err(Error::Connect(text)) => assert!(text.contains("exited during start-up"), "{text}"),
        other => panic!("{:?}", other.map(|_| "a window")),
    }
}

#[test]
fn a_missing_helper_cannot_be_launched() {
    let dir = tempfile::tempdir().unwrap();
    let browser = Browser {
        name: "missing".into(),
        family: Family::Embedded,
        program: dir.path().join("openbnet-webview"),
    };
    assert!(matches!(browser.open(&embedded_options(dir.path())), Err(Error::Launch { .. })));
}

#[test]
fn a_helper_that_never_gets_ready_is_given_up_and_killed() {
    let dir = tempfile::tempdir().unwrap();
    let browser = fake_helper(dir.path(), "echo 'still loading' >&2\nexec sleep 30");
    let start = Instant::now();
    let short = Duration::from_millis(400);
    match browser.open_embedded(&embedded_options(dir.path()), short) {
        Err(Error::Connect(text)) => {
            assert!(text.contains("did not start"), "{text}");
            assert!(text.contains("still loading"), "{text}");
        }
        other => panic!("{:?}", other.map(|_| "a window")),
    }
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_gone(helper_pid(dir.path()));
}

#[test]
fn closing_the_window_is_reported_as_closed() {
    let dir = tempfile::tempdir().unwrap();
    // Replies to nothing and exits a moment later, as when the user closes
    // the window while a command is under way.
    let browser = fake_helper(dir.path(), &format!("{READY}\nsleep 0.3\nexit 0"));
    let mut window = browser.open(&embedded_options(dir.path())).unwrap();
    assert!(matches!(window.urls(), Err(Error::Closed)));
    assert!(matches!(window.cookies(), Err(Error::Closed)));
    assert!(matches!(window.urls(), Err(Error::Closed)));
    window.close().unwrap();
}

#[test]
fn an_exit_is_noticed_while_a_child_holds_the_output_open() {
    let dir = tempfile::tempdir().unwrap();
    // Like a web engine's own processes outliving the helper for a while.
    let browser = fake_helper(dir.path(), &format!("{READY}\nsleep 30 &\nsleep 0.2\nexit 0"));
    let mut window = browser.open(&embedded_options(dir.path())).unwrap();
    let pid = window.process.id();
    let start = Instant::now();
    assert!(matches!(window.urls(), Err(Error::Closed)));
    assert!(matches!(window.cookies(), Err(Error::Closed)));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(group_alive(pid), "the background child is still there");
    drop(window);
    assert_gone(pid);
}

#[test]
fn a_silent_helper_times_out_as_a_protocol_error() {
    let dir = tempfile::tempdir().unwrap();
    let browser = fake_helper(dir.path(), &format!("{READY}\nwhile read -r line; do :; done"));
    let mut window = browser.open(&embedded_options(dir.path())).unwrap();
    window.command_timeout = Duration::from_millis(300);
    match window.urls() {
        Err(Error::Protocol(text)) => assert!(text.contains("no answer to urls"), "{text}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn dropping_the_window_kills_a_helper_that_ignores_close() {
    let dir = tempfile::tempdir().unwrap();
    let body = format!("trap '' TERM HUP INT\n{READY}\nexec sleep 30");
    let browser = fake_helper(dir.path(), &body);
    let window = browser.open(&embedded_options(dir.path())).unwrap();
    let pid = window.process.id();
    assert!(group_alive(pid));
    drop(window);
    assert_gone(pid);
}

// ---- End-to-end tests against real browsers ----

const FIREFOX: &str = "/usr/bin/firefox";
const HELIUM: &str = "/usr/bin/helium";

const PERSISTENT_VALUE: &str = "kept-4f1c";
const SESSION_VALUE: &str = "session-9b2e";

/// A web server on 127.0.0.1 whose `/start` sets two cookies and moves on
/// to `/done` by script, like a sign-in page does.
fn serve() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || respond(stream));
        }
    });
    address
}

fn respond(mut stream: TcpStream) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) | Err(_) => break,
            Ok(_) if header == "\r\n" || header == "\n" => break,
            Ok(_) => {}
        }
    }
    let path = request_line.split_whitespace().nth(1).unwrap_or("/");
    let (status, headers, body) = match path {
        "/start" => (
            "200 OK",
            format!(
                "Set-Cookie: persist={PERSISTENT_VALUE}; Max-Age=3600; Path=/; HttpOnly\r\n\
                 Set-Cookie: sess={SESSION_VALUE}; Path=/\r\n"
            ),
            "<!doctype html><title>start</title><script>location.href = '/done';</script>",
        ),
        "/done" => ("200 OK", String::new(), "<!doctype html><title>done</title>signed in"),
        _ => ("404 Not Found", String::new(), "not found"),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n{headers}\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn open(program: &str, profile_dir: &Path, url: String) -> Window {
    let browser = Browser::from_program(Path::new(program)).unwrap();
    let options = OpenOptions {
        url,
        profile_dir: profile_dir.to_path_buf(),
        headless: true,
        title: None,
        cookies: Vec::new(),
        device_id: None,
    };
    browser.open(&options).unwrap()
}

/// Polls `urls()` until a page is at `url`.
fn wait_for_page(window: &mut Window, url: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let urls = window.urls().unwrap();
        if urls.iter().any(|page| page == url) {
            return;
        }
        assert!(Instant::now() < deadline, "no page reached {url}; pages: {urls:?}");
        thread::sleep(Duration::from_millis(200));
    }
}

/// Processes whose command line mentions `needle`.
fn processes_mentioning(needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Ok(cmdline) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let cmdline = String::from_utf8_lossy(&cmdline).replace('\0', " ");
        if cmdline.contains(needle) {
            found.push(format!("{}: {cmdline}", entry.file_name().to_string_lossy()));
        }
    }
    found
}

fn assert_no_processes(profile: &Path) {
    let needle = profile.to_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = processes_mentioning(needle);
        if left.is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "processes left behind: {left:?}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// The cookies [`serve`]'s `/start` sets, as the browser must report them.
fn check_served_cookies(cookies: &[Cookie]) {
    let persistent = cookies
        .iter()
        .find(|cookie| cookie.name == "persist")
        .expect("persistent cookie");
    assert_eq!(persistent.value, PERSISTENT_VALUE);
    assert_eq!(persistent.domain, "127.0.0.1");
    assert_eq!(persistent.path, "/");
    assert!(persistent.http_only);
    assert!(!persistent.secure);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let expires = persistent.expires.expect("persistent cookie has an expiry");
    assert!((now + 3500..=now + 3700).contains(&expires), "expires {expires}, now {now}");

    let session = cookies.iter().find(|cookie| cookie.name == "sess").expect("session cookie");
    assert_eq!(session.value, SESSION_VALUE);
    assert_eq!(session.domain, "127.0.0.1");
    assert_eq!(session.path, "/");
    assert!(!session.http_only);
    assert_eq!(session.expires, None);
}

fn reads_pages_and_cookies(program: &str) {
    let server = serve();
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");

    let mut window = open(program, &profile, format!("http://{server}/start"));
    let pid = window.process.id();
    wait_for_page(&mut window, &format!("http://{server}/done"));

    let cookies = window.cookies().unwrap();
    eprintln!("{program}: cookies {cookies:?}");
    check_served_cookies(&cookies);

    window.close().unwrap();
    assert!(!Path::new(&format!("/proc/{pid}")).exists(), "browser {pid} still exists");
    assert_no_processes(&profile);
    assert!(profile.is_dir(), "the profile belongs to the caller");

    // The same profile again: the lock is released, and the cookie the
    // browser was asked to keep is still there.
    let mut window = open(program, &profile, format!("http://{server}/done"));
    wait_for_page(&mut window, &format!("http://{server}/done"));
    let cookies = window.cookies().unwrap();
    assert!(
        cookies.iter().any(|cookie| cookie.name == "persist" && cookie.value == PERSISTENT_VALUE),
        "persistent cookie lost across restarts: {cookies:?}"
    );
    window.close().unwrap();
    assert_no_processes(&profile);
}

fn notices_a_killed_browser(program: &str) {
    let server = serve();
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");

    let mut window = open(program, &profile, format!("http://{server}/done"));
    wait_for_page(&mut window, &format!("http://{server}/done"));
    let pid = window.process.id();
    // SAFETY: plain system call on the browser this test started.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) }, 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    let error = loop {
        match window.urls() {
            Ok(_) => {
                assert!(Instant::now() < deadline, "urls() still answers after the kill");
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => break error,
        }
    };
    assert!(matches!(error, Error::Closed), "got {error:?}");
    assert!(matches!(window.cookies(), Err(Error::Closed)));
    drop(window);
    assert_no_processes(&profile);
}

#[test]
#[ignore = "needs a browser"]
fn firefox_reads_pages_and_cookies() {
    reads_pages_and_cookies(FIREFOX);
}

#[test]
#[ignore = "needs a browser"]
fn chromium_reads_pages_and_cookies() {
    reads_pages_and_cookies(HELIUM);
}

#[test]
#[ignore = "needs a browser"]
fn firefox_reports_closed_when_killed() {
    notices_a_killed_browser(FIREFOX);
}

#[test]
#[ignore = "needs a browser"]
fn chromium_reports_closed_when_killed() {
    notices_a_killed_browser(HELIUM);
}

#[test]
#[ignore = "needs a browser"]
fn detects_this_machines_browser() {
    let browser = Browser::detect().unwrap();
    eprintln!("detected: {browser:?}");
}

// ---- End-to-end tests against the real sign-in window ----

/// The installed helper, or `None` (and a note) when there is none.
fn real_helper() -> Option<Browser> {
    match Browser::embedded() {
        Ok(browser) => Some(browser),
        Err(Error::NoWebview) => {
            eprintln!(
                "SKIPPED: openbnet-webview is not installed; build it with \
                 `cargo build -p openbnet-webview` or set {}",
                embedded::WEBVIEW_VARIABLE
            );
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn open_real(browser: &Browser, dir: &Path, url: String) -> Window {
    let options = OpenOptions {
        url,
        profile_dir: dir.join("profile"),
        headless: true,
        title: None,
        cookies: Vec::new(),
        device_id: None,
    };
    let window = browser.open(&options).unwrap();
    assert!(!options.profile_dir.exists(), "the sign-in window gets no profile");
    window
}

#[test]
#[ignore = "needs the openbnet-webview helper and a display"]
fn embedded_reads_pages_and_cookies() {
    let Some(browser) = real_helper() else { return };
    eprintln!("helper: {}", browser.program.display());
    let server = serve();
    let dir = tempfile::tempdir().unwrap();

    let mut window = open_real(&browser, dir.path(), format!("http://{server}/start"));
    let pid = window.process.id();
    wait_for_page(&mut window, &format!("http://{server}/done"));
    let cookies = window.cookies().unwrap();
    eprintln!("cookies {cookies:?}");
    check_served_cookies(&cookies);
    window.close().unwrap();
    assert_gone(pid);

    // The view keeps nothing on disk: a new window starts without cookies.
    let mut window = open_real(&browser, dir.path(), format!("http://{server}/done"));
    let pid = window.process.id();
    wait_for_page(&mut window, &format!("http://{server}/done"));
    let cookies = window.cookies().unwrap();
    assert!(cookies.is_empty(), "cookies survived the window: {cookies:?}");
    window.close().unwrap();
    assert_gone(pid);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "files left behind");
}

#[test]
#[ignore = "needs the openbnet-webview helper and a display"]
fn embedded_reports_closed_when_the_helper_ends() {
    let Some(browser) = real_helper() else { return };
    let server = serve();
    let dir = tempfile::tempdir().unwrap();

    let mut window = open_real(&browser, dir.path(), format!("http://{server}/done"));
    wait_for_page(&mut window, &format!("http://{server}/done"));
    let pid = window.process.id();
    // What closing the window amounts to, as far as the launcher can tell.
    // SAFETY: plain system call on the helper this test started.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) }, 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    let error = loop {
        match window.urls() {
            Ok(_) => {
                assert!(Instant::now() < deadline, "urls() still answers after SIGTERM");
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => break error,
        }
    };
    assert!(matches!(error, Error::Closed), "got {error:?}");
    assert!(matches!(window.cookies(), Err(Error::Closed)));
    drop(window);
    assert_gone(pid);
}
