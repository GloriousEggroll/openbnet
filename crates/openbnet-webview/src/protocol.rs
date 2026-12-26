// SPDX-License-Identifier: GPL-3.0-or-later
//! The pure half of the helper: command-line arguments and the JSON lines
//! exchanged with the launcher.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const DEFAULT_TITLE: &str = "Sign in — openbnet";

pub const USAGE: &str = "usage: openbnet-webview --url URL [--title TITLE] [--hidden] [--wait]
       openbnet-webview --requests";

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub url: String,
    pub title: String,
    pub hidden: bool,
    /// Wait for one `fill` command before showing and loading the page.
    pub wait: bool,
    /// No window: the launcher says what the view asks for.
    pub requests: bool,
}

/// `Ok(None)` means `--help` was asked for.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Option<Args>, String> {
    let mut url = None;
    let mut title = None;
    let mut hidden = false;
    let mut wait = false;
    let mut requests = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--url" => url = Some(args.next().ok_or("--url needs a value")?),
            "--title" => title = Some(args.next().ok_or("--title needs a value")?),
            "--hidden" => hidden = true,
            "--wait" => wait = true,
            "--requests" => requests = true,
            "--help" | "-h" => return Ok(None),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    if requests && wait {
        return Err("--requests takes no --wait".to_owned());
    }
    let url = match url {
        None if requests => "about:blank".to_owned(),
        Some(_) if requests => return Err("--requests takes no --url".to_owned()),
        url => url.ok_or("--url is required")?,
    };
    let title = title.unwrap_or_else(|| DEFAULT_TITLE.to_owned());
    Ok(Some(Args { url, title, hidden, wait, requests }))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cmd {
    Urls,
    Cookies,
    Close,
    /// These cookies and no others. With `--requests` only, as the next two.
    Fill { cookies: Vec<Cookie>, device_id: Option<String> },
    /// Goes to a page, and answers with it.
    /// `raw`: with the body in Base64, for what is not text.
    Visit { url: String, limit: usize, raw: bool },
    /// Asks for something as a page of the same site does.
    /// With `raw` as for `Visit`, and then as many at a time as are asked.
    Fetch { url: String, json: Option<String>, limit: usize, raw: bool },
}

#[derive(Deserialize)]
struct Request {
    id: Option<u64>,
    cmd: Option<String>,
    url: Option<String>,
    json: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    raw: bool,
    cookies: Option<Vec<Cookie>>,
    #[serde(default)]
    device_id: Option<String>,
}

/// A line the helper cannot act on, and the reply it gets.
#[derive(Debug, PartialEq, Eq)]
pub struct Rejected(pub String);

/// Decodes one input line into a command and its id.
pub fn decode(line: &str) -> Result<(u64, Cmd), Rejected> {
    let request: Request = serde_json::from_str(line)
        .map_err(|_| Rejected(error(None, "malformed command line")))?;
    let Some(id) = request.id else {
        return Err(Rejected(error(None, "command without an id")));
    };
    let cmd = match request.cmd.as_deref() {
        Some("urls") => Cmd::Urls,
        Some("cookies") => Cmd::Cookies,
        Some("close") => Cmd::Close,
        Some("fill") => Cmd::Fill {
            cookies: request.cookies.unwrap_or_default(),
            device_id: request.device_id,
        },
        Some(cmd @ ("visit" | "fetch")) => {
            let limit = request.limit.unwrap_or(usize::MAX);
            let raw = request.raw;
            match request.url {
                Some(url) if cmd == "visit" => Cmd::Visit { url, limit, raw },
                Some(url) => Cmd::Fetch { url, json: request.json, limit, raw },
                None => return Err(Rejected(error(Some(id), "command without a url"))),
            }
        }
        Some(_) => return Err(Rejected(error(Some(id), "unknown command"))),
        None => return Err(Rejected(error(Some(id), "command without a cmd"))),
    };
    Ok((id, cmd))
}

pub fn ready(engine: &str) -> String {
    json!({"ready": true, "engine": engine}).to_string()
}

pub fn urls(id: u64, urls: &[String]) -> String {
    json!({"id": id, "urls": urls}).to_string()
}

pub fn cookies(id: u64, cookies: &[Cookie], remember: bool) -> String {
    json!({"id": id, "cookies": cookies, "remember": remember}).to_string()
}

pub fn closed(id: u64) -> String {
    json!({"id": id, "closed": true}).to_string()
}

pub fn filled(id: u64) -> String {
    json!({"id": id, "filled": true}).to_string()
}

/// What a site answered.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Answer {
    pub status: u32,
    pub content_type: Option<String>,
    pub body: String,
}

pub fn answer(id: u64, answer: &Answer) -> String {
    json!({"id": id, "answer": answer}).to_string()
}

/// The text must never contain a cookie value.
pub fn error(id: Option<u64>, text: &str) -> String {
    let mut reply = json!({"error": text});
    if let Some(id) = id {
        reply["id"] = Value::from(id);
    }
    reply.to_string()
}

/// Keeps the value out of messages.
impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cookie({})", self.name)
    }
}

/// A cookie in the shape `openbnet-weblogin`'s `Cookie` reads.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Option<Args>, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments() {
        let (url, title) = ("https://x/".into(), DEFAULT_TITLE.into());
        let expected = Args { url, title, hidden: true, wait: false, requests: false };
        assert_eq!(args(&["--url", "https://x/", "--hidden"]), Ok(Some(expected)));
        assert!(args(&["--url", "https://x/", "--wait"]).unwrap().unwrap().wait);
        assert!(args(&["--requests"]).unwrap().unwrap().requests);
        assert!(args(&["--requests", "--wait"]).is_err());
        assert!(args(&["--requests", "--url", "https://x/"]).is_err());
        let a = args(&["--title", "T", "--url", "u"]).unwrap().unwrap();
        assert_eq!((a.title.as_str(), a.hidden), ("T", false));
        assert_eq!(args(&["--help"]), Ok(None));
        assert!(args(&[]).is_err());
        assert!(args(&["--url"]).is_err());
        assert!(args(&["--url", "u", "--title"]).is_err());
        assert!(args(&["--url", "u", "extra"]).is_err());
    }

    #[test]
    fn commands() {
        assert_eq!(decode(r#"{"id":1,"cmd":"urls"}"#), Ok((1, Cmd::Urls)));
        assert_eq!(decode(r#"{"cmd":"cookies","id":7}"#), Ok((7, Cmd::Cookies)));
        assert_eq!(decode(r#"{"id":3,"cmd":"close"}"#), Ok((3, Cmd::Close)));
        assert_eq!(
            decode(r#"{"id":4,"cmd":"fetch","url":"https://x/","json":"{}","limit":9}"#),
            Ok((
                4,
                Cmd::Fetch {
                    url: "https://x/".into(),
                    json: Some("{}".into()),
                    limit: 9,
                    raw: false
                }
            ))
        );
        assert_eq!(
            decode(r#"{"id":6,"cmd":"fill","cookies":[],"device_id":"00000000-0000-4000-8000-000000000001"}"#),
            Ok((
                6,
                Cmd::Fill {
                    cookies: Vec::new(),
                    device_id: Some("00000000-0000-4000-8000-000000000001".into()),
                }
            ))
        );
        assert_eq!(
            decode(r#"{"id":7,"cmd":"fill","cookies":[]}"#),
            Ok((7, Cmd::Fill { cookies: Vec::new(), device_id: None }))
        );
        assert!(decode(r#"{"id":5,"cmd":"visit"}"#).is_err());
    }

    #[test]
    fn rejected_lines() {
        let reply = |line| serde_json::from_str::<Value>(&decode(line).unwrap_err().0).unwrap();
        let r = reply(r#"{"id":4,"cmd":"fly"}"#);
        assert_eq!(r["id"], 4);
        assert!(r["error"].is_string());
        for line in ["not json", "[1]", r#"{"cmd":"urls"}"#, r#"{"id":"x","cmd":"urls"}"#, ""] {
            let r = reply(line);
            assert!(r.get("id").is_none(), "{line}");
            assert!(r["error"].is_string(), "{line}");
        }
        assert_eq!(reply(r#"{"id":5}"#)["id"], 5);
    }

    #[test]
    fn replies() {
        let parse = |s: String| {
            assert!(!s.contains('\n'));
            serde_json::from_str::<Value>(&s).unwrap()
        };
        assert_eq!(parse(ready("WebKitGTK 2")), json!({"ready": true, "engine": "WebKitGTK 2"}));
        let reply = parse(urls(1, &["https://a/".into()]));
        assert_eq!(reply, json!({"id": 1, "urls": ["https://a/"]}));
        assert_eq!(parse(closed(3)), json!({"id": 3, "closed": true}));
        let c = Cookie {
            name: "n".into(),
            value: "v".into(),
            domain: ".example.com".into(),
            path: "/".into(),
            secure: true,
            http_only: false,
            expires: None,
            same_site: None,
        };
        let v = parse(cookies(2, &[c], true));
        assert_eq!(
            v,
            json!({"id": 2, "cookies": [{"name": "n", "value": "v", "domain": ".example.com",
                "path": "/", "secure": true, "http_only": false, "expires": null}], "remember": true})
        );
    }
}
