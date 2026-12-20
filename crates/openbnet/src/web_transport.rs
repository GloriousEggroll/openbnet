// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the launcher's pictures, news and pages come from: asked for by a
//! WebKit view without a window, the `openbnet-webview` program, as a browser
//! that shows them would. Versions, the catalog's files and games are not
//! what a browser asks for; those stay openbnet's own requests.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use openbnet_core::transport::{HttpTransport, Transport};
use openbnet_core::{Error, Result};
use openbnet_weblogin::SharedRequests;

/// Hosts of what browsers are shown too.
const HOSTS: &[&str] = &[
    "api.blizzard.com",
    "breaking-news.support.blizzard.com",
    "shop.battle.net",
    "us.shop.battle.net",
    "blz-contentstack-images.akamaized.net",
    "blz-contentstack-assets.akamaized.net",
    "images.blz-contentstack.com",
    "bnetcmsus-a.akamaihd.net",
    "blzprofile.akamaized.net",
];

/// How long one answer may take.
const PATIENCE: Duration = Duration::from_secs(60);
/// How many are asked for at a time.
const AT_ONCE: usize = 8;
/// The view goes when nothing was asked for this long.
const IDLE: Duration = Duration::from_secs(30);

/// Cheap to clone; clones share the view.
#[derive(Clone)]
pub struct WebTransport(Arc<Inner>);

struct Inner {
    plain: HttpTransport,
    view: Mutex<View>,
    running: Mutex<usize>,
    ended: Condvar,
}

#[derive(Default)]
struct View {
    requests: Option<Arc<SharedRequests>>,
    /// The program is not there, or does not start.
    missing: bool,
    used: Option<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a browser is who usually asks for `url`.
fn is_for_browsers(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    HOSTS.contains(&host)
}

/// One of [`AT_ONCE`].
struct Turn<'a>(&'a Inner);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *lock(&self.0.running) -= 1;
        self.0.ended.notify_one();
        lock(&self.0.view).used = Some(Instant::now());
    }
}

impl WebTransport {
    /// Nothing starts before the first request. `plain` is for what is not
    /// a browser's, and for everything where the program is missing.
    pub fn new(plain: HttpTransport) -> WebTransport {
        WebTransport(Arc::new(Inner {
            plain,
            view: Mutex::default(),
            running: Mutex::default(),
            ended: Condvar::new(),
        }))
    }

    fn turn(&self) -> Turn<'_> {
        let running = lock(&self.0.running);
        let full = |running: &mut usize| *running >= AT_ONCE;
        let running = self.0.ended.wait_while(running, full);
        *running.unwrap_or_else(PoisonError::into_inner) += 1;
        Turn(&self.0)
    }

    /// The view, started if need be. `None` if it cannot be.
    fn view(&self) -> Option<Arc<SharedRequests>> {
        let mut view = lock(&self.0.view);
        view.used = Some(Instant::now());
        if view.missing || view.requests.is_some() {
            return view.requests.clone();
        }
        match SharedRequests::start() {
            Ok(requests) => {
                view.requests = Some(Arc::new(requests));
                let inner = Arc::downgrade(&self.0);
                // Lets go of the view some time after the last request.
                thread::spawn(move || {
                    loop {
                        thread::sleep(IDLE / 3);
                        let Some(inner) = inner.upgrade() else { return };
                        let busy = *lock(&inner.running) > 0;
                        let mut view = lock(&inner.view);
                        let idle = view.used.is_none_or(|used| used.elapsed() >= IDLE);
                        if view.requests.is_none() || (idle && !busy) {
                            let requests = view.requests.take();
                            drop(view);
                            drop(requests);
                            return;
                        }
                    }
                });
            }
            Err(error) => {
                eprintln!("openbnet: loading pictures and news without WebKit: {error}");
                view.missing = true;
            }
        }
        view.requests.clone()
    }

    /// Lets go of a view that ended by itself, unless another has replaced
    /// it already.
    fn gone(&self, requests: &Arc<SharedRequests>) {
        let mut view = lock(&self.0.view);
        if view.requests.as_ref().is_some_and(|now| Arc::ptr_eq(now, requests)) {
            view.requests = None;
        }
    }

    /// `None` without a view.
    fn ask(&self, url: &str, limit: u64, page: bool) -> Option<Result<Vec<u8>>> {
        let _turn = self.turn();
        let failed = |message: String| Error::Http { url: url.to_owned(), message };
        let mut again = true;
        loop {
            let view = self.view()?;
            let answer = if page {
                view.visit(url, limit, PATIENCE)
            } else {
                view.fetch(url, limit, PATIENCE)
            };
            return Some(match answer {
                Ok((200, body)) => Ok(body),
                Ok((status, _)) => Err(failed(format!("http status: {status}"))),
                Err(openbnet_weblogin::Error::Closed) if again => {
                    again = false;
                    self.gone(&view);
                    continue;
                }
                Err(openbnet_weblogin::Error::Protocol(message)) => Err(failed(message)),
                Err(error) => Err(failed(error.to_string())),
            });
        }
    }
}

impl Transport for WebTransport {
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let answer = if is_for_browsers(url) { self.ask(url, limit, false) } else { None };
        answer.unwrap_or_else(|| self.0.plain.get(url, limit))
    }

    fn get_range(&self, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.0.plain.get_range(url, offset, len)
    }

    fn get_page(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let answer = if is_for_browsers(url) { self.ask(url, limit, true) } else { None };
        answer.unwrap_or_else(|| self.0.plain.get_page(url, limit))
    }

    fn get_with_cookie(&self, url: &str, cookie: &str, limit: u64) -> Result<Vec<u8>> {
        self.0.plain.get_with_cookie(url, cookie, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_browsers_show_is_asked_for_by_one() {
        for url in [
            "https://api.blizzard.com/content-api/v4/x",
            "https://blzprofile.akamaized.net/static/avatar/account/manifest.json",
            "https://shop.battle.net?x=1",
        ] {
            assert!(is_for_browsers(url), "{url}");
        }
        for url in [
            "https://us.version.battle.net/v2/products/wow/versions",
            "https://us.cdn.blizzard.com/tpr/configs/data/aa/bb/aabb",
            "https://prod.depot.battle.net/aabb.exam",
            "http://api.blizzard.com/x",
            "https://api.blizzard.com.example.com/x",
            "https://api.giphy.com/v1/gifs",
        ] {
            assert!(!is_for_browsers(url), "{url}");
        }
    }

    fn pictures(home: &openbnet_content::Home) -> Vec<openbnet_content::ImageRef> {
        let rows = home.sections.iter().flat_map(|(_, cards)| cards);
        let all = home.heroes.iter().chain(&home.recommended).chain(rows);
        all.flat_map(|card| card.card.image.clone().into_iter().chain(card.icon.clone())).collect()
    }

    /// Everything the launcher shows of its own accord, both ways. Set
    /// `OPENBNET_WEBVIEW` to the helper.
    #[test]
    #[ignore = "needs network"]
    fn the_view_gets_the_same_as_openbnet() {
        use openbnet_content::{Content, Image};
        let web = WebTransport::new(HttpTransport::new());
        let start = Instant::now();
        let urls = [
            "https://api.blizzard.com/content-api/v4/layoutTemplates/blt387258f1fd825b72",
            "https://blzprofile.akamaized.net/static/avatar/account/manifest.json",
        ];
        for url in urls {
            // Some of these want parameters: the same refusal will do.
            let (a, b) = (web.get(url, 1 << 24), HttpTransport::new().get(url, 1 << 24));
            let len = |body: Result<Vec<u8>>| body.map(|body| body.len()).ok();
            println!("{url}: {:?} {:?}", len(a), len(b));
        }
        assert!(lock(&web.0.view).requests.is_some(), "not by WebKit");
        println!("the first after {:?}", start.elapsed());

        let load = |transport: Arc<dyn Transport>, name: &str| {
            let dir = tempfile::tempdir().unwrap();
            let content = Content::with_transport(dir.path(), transport);
            let start = Instant::now();
            let home = content.home().unwrap();
            let images = pictures(&home);
            let kinds: Vec<String> = thread::scope(|scope| {
                let jobs: Vec<_> = images
                    .iter()
                    .map(|image| scope.spawn(|| match content.image(image) {
                        Ok(Image::Svg(bytes)) => format!("svg {}", bytes.len()),
                        Ok(Image::Raster(bytes)) => format!("{:?} {}", &bytes[..3], bytes.len()),
                        Err(error) => format!("{error}"),
                    }))
                    .collect();
                jobs.into_iter().map(|job| job.join().unwrap()).collect()
            });
            println!("{name}: {} pictures in {:?}", kinds.len(), start.elapsed());
            kinds
        };
        let ours = load(Arc::new(HttpTransport::new()), "openbnet");
        let theirs = load(Arc::new(web.clone()), "WebKit");
        assert!(!ours.is_empty());
        assert_eq!(ours, theirs);
    }
}
