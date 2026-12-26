// SPDX-License-Identifier: GPL-3.0-or-later
//! Requests the launcher asks for, made by the web view itself: it goes to
//! a page, or asks for data the way a page of that site does. There is no
//! window for it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use webkit6::prelude::*;
use webkit6::{
    LoadEvent, NetworkError, PolicyDecisionType, ResponsePolicyDecision, WebResource, WebView,
    glib, soup,
};

use crate::policy;
use crate::protocol::{Answer, Cookie};

/// How long to wait for the end of a load that is stopped.
const STOP: Duration = Duration::from_secs(1);

thread_local! {
    /// The status of the page that loads, which WebKit tells before any
    /// other sign of it.
    static STATUS: Cell<u32> = const { Cell::new(0) };
    /// The empty pages that ask for raw data, by site.
    static SITES: RefCell<HashMap<String, Site>> = RefCell::default();
}

/// A view of its own with an empty page of one site.
enum Site {
    Ready(WebView),
    /// Those who wait for it.
    Loading(Vec<oneshot::Sender<()>>),
}

/// Notes the status of each page `view` loads.
pub fn watch(view: &WebView) {
    view.connect_decide_policy(|_, decision, kind| {
        if kind == PolicyDecisionType::Response
            && let Some(decision) = decision.downcast_ref::<ResponsePolicyDecision>()
            && decision.is_main_frame_main_resource()
            && let Some(response) = decision.response()
        {
            STATUS.with(|status| status.set(response.status_code()));
        }
        false
    });
}

/// Makes `cookies` the only ones the view has.
pub async fn fill(view: &WebView, cookies: Vec<Cookie>) -> Result<(), String> {
    let manager = view
        .network_session()
        .and_then(|session| session.cookie_manager())
        .ok_or("the view has no cookie manager")?;
    let failed = |error: glib::Error| format!("cannot set the cookies: {}", error.message());
    for old in manager.all_cookies_future().await.map_err(failed)? {
        manager.delete_cookie_future(&old).await.map_err(failed)?;
    }
    let now = glib::DateTime::now_utc().map_or(0, |now| now.to_unix());
    for cookie in cookies {
        let age = match cookie.expires {
            None => -1,
            Some(expires) if expires <= now => continue,
            Some(expires) => i32::try_from(expires - now).unwrap_or(i32::MAX),
        };
        let path = if cookie.path.is_empty() { "/" } else { &cookie.path };
        let mut jar = soup::Cookie::new(&cookie.name, &cookie.value, &cookie.domain, path, age);
        jar.set_secure(cookie.secure);
        jar.set_http_only(cookie.http_only);
        match cookie.same_site.as_deref() {
            Some("none") => jar.set_same_site_policy(soup::SameSitePolicy::None),
            Some("lax") => jar.set_same_site_policy(soup::SameSitePolicy::Lax),
            Some("strict") => jar.set_same_site_policy(soup::SameSitePolicy::Strict),
            _ => {}
        }
        manager.add_cookie_future(&jar).await.map_err(failed)?;
    }
    Ok(())
}

/// Starts a load with `start` and waits until the page has begun, or with
/// `whole` until all of it is there.
async fn load(view: &WebView, whole: bool, start: impl FnOnce()) -> Result<(), String> {
    load_within(view, whole, None, start).await
}

/// [`load`], waiting no longer than `limit`, if there is one.
async fn load_within(
    view: &WebView,
    whole: bool,
    limit: Option<Duration>,
    start: impl FnOnce(),
) -> Result<(), String> {
    let (sender, done) = oneshot::channel();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let tell = move |result: Result<(), String>| {
        if let Some(sender) = sender.borrow_mut().take() {
            let _ = sender.send(result);
        }
    };
    let wanted = if whole { LoadEvent::Finished } else { LoadEvent::Committed };
    let changed = view.connect_load_changed({
        let tell = tell.clone();
        move |view, event| {
            // A load this one ended, or one the page started, finishes too:
            // the end is when nothing loads any more.
            if event == wanted && (event != LoadEvent::Finished || !view.is_loading()) {
                tell(Ok(()));
            }
        }
    });
    let failed = view.connect_load_failed(move |_, _, _, error| {
        // Most likely the load before, which this one ended, or this one,
        // ended by one the page started. Either way the end follows.
        if !error.matches(NetworkError::Cancelled) {
            tell(Err(error.message().to_owned()));
        }
        false
    });
    start();
    let done = async { done.await.unwrap_or_else(|_| Err("the page is gone".to_owned())) };
    let result = match limit {
        None => done.await,
        Some(limit) => glib::future_with_timeout(limit, Box::pin(done))
            .await
            .unwrap_or_else(|_| Err("the page took too long".to_owned())),
    };
    view.disconnect(changed);
    view.disconnect(failed);
    result
}

/// An empty page that belongs to the site of `base`, from which nothing is
/// loaded.
async fn empty_page(view: &WebView, base: &str) -> Result<(), String> {
    load(view, true, || view.load_html("<!doctype html>", Some(base))).await
}

/// Goes to `url`, through whatever redirects, and answers with the page at
/// the end. Its pictures and scripts are not waited for.
pub async fn visit(
    view: &WebView,
    url: &str,
    limit: usize,
    raw: bool,
) -> Result<Answer, String> {
    check(url)?;
    // The resources that have ended, well or not, noted from the start: the
    // page itself can end before it is known which one it is.
    let ended: Rc<RefCell<Vec<WebResource>>> = Rc::default();
    let started = view.connect_resource_load_started({
        let ended = Rc::downgrade(&ended);
        move |_, resource, _| {
            let ended = ended.clone();
            resource.connect_finished(move |resource| {
                if let Some(ended) = ended.upgrade() {
                    ended.borrow_mut().push(resource.clone());
                }
            });
        }
    });
    let begun = load(view, false, || view.load_uri(url)).await;
    view.disconnect(started);
    begun?;
    let status = STATUS.with(Cell::get);
    let page = view.main_resource().ok_or("the page is gone")?;
    let content_type = page.response().and_then(|response| response.mime_type()).map(String::from);
    let (sender, done) = oneshot::channel();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let tell = move || {
        if let Some(sender) = sender.borrow_mut().take() {
            let _ = sender.send(());
        }
    };
    if !view.is_loading() || ended.borrow().contains(&page) {
        tell();
    }
    // The page itself, or all of it. Either comes after a failure too.
    let finished = page.connect_finished({
        let tell = tell.clone();
        move |_| tell()
    });
    let all = view.connect_load_changed(move |_, event| {
        if event == LoadEvent::Finished {
            tell();
        }
    });
    let _ = done.await;
    page.disconnect(finished);
    view.disconnect(all);
    let body = page.data_future().await;
    // The end of this load must not be taken for that of the next. WebKit
    // does not always tell it, though.
    if view.is_loading() {
        let _ = load_within(view, true, Some(STOP), || view.stop_loading()).await;
    }
    // So that the page does no more.
    let _ = empty_page(view, "about:blank").await;
    let body = body.map_err(|error| error.message().to_owned())?;
    if body.len() > limit {
        return Err("the answer is too long".to_owned());
    }
    let body = if raw {
        glib::base64_encode(&body).into()
    } else {
        String::from_utf8_lossy(&body).into_owned()
    };
    Ok(Answer { status, content_type, body })
}

/// The address of the site of `url`.
fn site_of(url: &str) -> Result<String, String> {
    check(url)?;
    let parsed = glib::Uri::parse(url, glib::UriFlags::NONE).map_err(|_| "not an address")?;
    let port = match parsed.port() {
        -1 => String::new(),
        port => format!(":{port}"),
    };
    Ok(format!("{}://{}{port}/", parsed.scheme(), parsed.host().unwrap_or_default()))
}

/// The view for raw data of `site`, next to `view`.
async fn site_view(view: &WebView, site: &str) -> Result<WebView, String> {
    loop {
        let wait = SITES.with(|sites| match sites.borrow_mut().get_mut(site) {
            Some(Site::Ready(ready)) => Some(Ok(ready.clone())),
            Some(Site::Loading(waiting)) => {
                let (sender, done) = oneshot::channel();
                waiting.push(sender);
                Some(Err(done))
            }
            None => None,
        });
        match wait {
            Some(Ok(ready)) => return Ok(ready),
            // It may have failed: then this one tries.
            Some(Err(done)) => _ = done.await,
            None => break,
        }
    }
    let put = |entry: Option<Site>| {
        SITES.with(|sites| {
            let mut sites = sites.borrow_mut();
            let old = sites.remove(site);
            if let Some(entry) = entry {
                sites.insert(site.to_owned(), entry);
            }
            old
        })
    };
    put(Some(Site::Loading(Vec::new())));
    let mut builder = WebView::builder();
    if let Some(session) = view.network_session() {
        builder = builder.network_session(&session);
    }
    let new = builder.build();
    let result = empty_page(&new, site).await;
    // Dropping the others' senders wakes them.
    drop(put(result.is_ok().then(|| Site::Ready(new.clone()))));
    result.map(|()| new)
}

/// Asks for `url` as a page of its site does, whatever it is. Several may
/// run at once.
pub async fn fetch_raw(view: &WebView, url: &str, limit: usize) -> Result<Answer, String> {
    let site = site_of(url)?;
    let view = site_view(view, &site).await?;
    let ask = serde_json::json!({ "url": url, "limit": limit });
    let script = format!(
        r#"const ask = {ask};
        const answer = await fetch(ask.url);
        const bytes = new Uint8Array(await answer.arrayBuffer());
        if (bytes.length > ask.limit) throw new Error("the answer is too long");
        let text = "";
        for (let at = 0; at < bytes.length; at += 32768)
            text += String.fromCharCode(...bytes.subarray(at, at + 32768));
        return JSON.stringify({{ status: answer.status,
            content_type: answer.headers.get("content-type"), body: btoa(text) }});"#
    );
    let answer = view
        .call_async_javascript_function_future(&script, None, Some("openbnet"), None)
        .await;
    match answer {
        Ok(answer) => {
            serde_json::from_str(&answer.to_str()).map_err(|_| "no usable answer".to_owned())
        }
        Err(error) => Err(error.message().to_owned()),
    }
}

/// Asks for `url` as a page of the same site does with `fetch`; with `json`,
/// sends that.
pub async fn fetch(
    view: &WebView,
    url: &str,
    json: Option<&str>,
    limit: usize,
) -> Result<Answer, String> {
    let site = site_of(url)?;
    let ask = serde_json::json!({ "url": url, "site": site, "json": json, "limit": limit });
    let script = format!(
        r#"const ask = {ask};
        if (location.href !== ask.site) return "";
        const options = {{ credentials: "include", cache: "no-store",
            headers: {{ "Accept": "application/json" }} }};
        if (ask.json !== null) {{
            options.method = "POST";
            options.body = ask.json;
            options.headers["Content-Type"] = "application/json";
        }}
        const answer = await fetch(ask.url, options);
        const body = await answer.text();
        if (body.length > ask.limit) throw new Error("the answer is too long");
        return JSON.stringify({{ status: answer.status,
            content_type: answer.headers.get("content-type"), body }});"#
    );
    // Nothing is asked from anywhere but the site's own empty page.
    for _ in 0..3 {
        if view.uri().is_none_or(|uri| uri != site) {
            empty_page(view, &site).await?;
        }
        let answer = view
            .call_async_javascript_function_future(&script, None, Some("openbnet"), None)
            .await
            .map_err(|error| error.message().to_owned())?
            .to_str();
        if !answer.is_empty() {
            return serde_json::from_str(&answer).map_err(|_| "no usable answer".to_owned());
        }
        empty_page(view, "about:blank").await?;
    }
    Err("the empty page did not load".to_owned())
}

fn check(url: &str) -> Result<(), String> {
    let web = url.starts_with("https://") || url.starts_with("http://");
    if web && policy::allowed(url) { Ok(()) } else { Err("refused to go there".to_owned()) }
}
