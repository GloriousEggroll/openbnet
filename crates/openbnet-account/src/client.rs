// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing in once for everything, as the official client does. The sign-in
//! page of the client ends with a token, here called the login. The login
//! server takes it, any number of times, and hands out further tokens that
//! work once: one opens the account site, others sign games in.

use openbnet_weblogin::Cookie;

use crate::bgs::{self, Verdict};
use crate::game_token::GameToken;
use crate::http::Http;
use crate::parse::ApiState;
use crate::store::Store;
use crate::{Error, LOGIN_URL, site};

/// What the client is called, and what its login is stored under.
pub(crate) const PROGRAM: &str = "App";
/// Opens the sites of Battle.net to a browser that has a token.
const SSO_URL: &str = "https://us.account.battle.net/login/sso";
const PAGE_LIMIT: u64 = 8 * 1024 * 1024;

/// Shows the user a page the server wants seen, and returns the token that
/// it ends with.
pub(crate) type Check<'a> = &'a mut dyn FnMut(String) -> Result<GameToken, Error>;

/// Tokens the login server handed out.
pub(crate) struct Tokens {
    /// The number of the account.
    pub account: Option<u64>,
    /// In the order they were asked for.
    pub tokens: Vec<GameToken>,
}

/// A trait so that its users are tested without a network.
pub(crate) trait LoginServer {
    /// Whether it is asked at all: not while the user has what it is for
    /// switched off.
    fn in_use(&self) -> bool {
        true
    }

    /// A token for `program` without signing in, from a connection that is
    /// open already. `None` if there is none, or it has none to give.
    fn open_token(&self, _program: &str) -> Option<Result<GameToken, String>> {
        None
    }

    /// Whether signing in is to wait for the user, see [`crate::Account::hold_off`].
    fn held_off(&self) -> bool {
        false
    }

    /// Completes a checkpoint page the login server asked to see, returning
    /// the renewed login token.
    fn checkpoint(&self, _page: String) -> Result<GameToken, Error> {
        Err(Error::SessionExpired)
    }

    /// Signs in with `login` and gets a token for each of `programs`.
    /// [`Error::SessionExpired`] if the server no longer takes the login.
    fn tokens(&self, login: &GameToken, programs: &[&str], check: Check)
    -> Result<Tokens, Error>;
}

/// The real one.
pub(crate) struct Online;

impl LoginServer for Online {
    fn tokens(
        &self,
        login: &GameToken,
        programs: &[&str],
        check: Check,
    ) -> Result<Tokens, Error> {
        let mut connection = bgs::Connection::open("us")?;
        let mut verdict = connection.sign_in(login)?;
        // How it went, for finding out why a session ended: never the page,
        // which can hold a token, nor any token.
        if let Verdict::Checkpoint(page) = verdict {
            eprintln!("openbnet: the login server asked for a checkpoint; showing it");
            let failed =
                |error: &Error| eprintln!("openbnet: the checkpoint was not completed: {error}");
            let renewed = check(page).inspect_err(failed)?;
            verdict = connection.sign_in_after_checkpoint("us", &renewed)?;
            let after = match verdict {
                Verdict::SignedIn(_) => "took the new login",
                Verdict::Refused => "refused the new login",
                Verdict::Checkpoint(_) => "asked for another checkpoint",
            };
            eprintln!("openbnet: after the checkpoint, the login server {after}");
        }
        let Verdict::SignedIn(account) = verdict else {
            return Err(Error::SessionExpired);
        };
        let tokens = programs.iter().map(|program| connection.game_token(program));
        Ok(Tokens { account, tokens: tokens.collect::<Result<_, _>>()? })
    }
}

/// In place of the login server while the user has not chosen to use it:
/// nothing is sent anywhere.
pub(crate) struct Unused;

impl LoginServer for Unused {
    fn in_use(&self) -> bool {
        false
    }

    fn tokens(&self, _: &GameToken, _: &[&str], _: Check) -> Result<Tokens, Error> {
        Err(Error::ServicesOff)
    }
}

/// For when there is no window to show a page in: the user signs in again.
#[cfg(test)]
pub(crate) fn no_check(_page: String) -> Result<GameToken, Error> {
    Err(Error::SessionExpired)
}

pub(crate) fn login(store: &Store) -> Result<Option<GameToken>, Error> {
    Ok(store.game_tokens()?.remove(PROGRAM).map(GameToken::new))
}

pub(crate) fn save_login(store: &Store, login: &GameToken) -> Result<(), Error> {
    let only = [(PROGRAM.to_owned(), login.secret().to_owned())];
    store.save_game_tokens(&only.into())
}

pub(crate) fn forget_login(store: &Store) -> Result<(), Error> {
    if store.game_tokens()?.is_empty() {
        return Ok(());
    }
    store.save_game_tokens(&Default::default())
}

/// One token for `program`: from the open connection if it can, since the
/// server ends that one when the client signs in on another; else with the
/// stored login. `None` if there is no login, or none the server takes, which
/// is then forgotten.
pub(crate) fn token(
    store: &Store,
    server: &dyn LoginServer,
    program: &str,
) -> Result<Option<GameToken>, Error> {
    // Not asked, and the login stays for when the user switches it on.
    if !server.in_use() {
        return Ok(None);
    }
    let Some(login) = login(store)? else { return Ok(None) };
    // Signing in beside it would end that connection, and can cost the login.
    if let Some(answer) = server.open_token(program) {
        return answer.map(Some).map_err(Error::LoginServer);
    }
    if server.held_off() {
        return Err(Error::LoginServer("the account is in use somewhere else".to_owned()));
    }
    let mut renewed = None;
    let mut check = |page: String| {
        let token = server.checkpoint(page)?;
        renewed = Some(token.clone());
        Ok(token)
    };
    match server.tokens(&login, &[program], &mut check) {
        Ok(mut found) => {
            if let Some(renewed) = renewed
                && let Err(error) = save_login(store, &renewed)
            {
                eprintln!("openbnet: could not save the renewed login: {error}");
            }
            Ok(found.tokens.pop())
        }
        Err(Error::SessionExpired) => {
            forget_login(store)?;
            Ok(None)
        }
        Err(Error::NoWindow(_) | Error::BrowserClosed | Error::Cancelled) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Signs in to the account site with a token for the client. `cookies` are
/// the new session's afterwards.
pub(crate) fn open_site(
    http: &dyn Http,
    token: &GameToken,
    cookies: &mut Vec<Cookie>,
) -> Result<ApiState, Error> {
    let mut jar = Vec::new();
    let url = sso_address(token, LOGIN_URL);
    // The address holds the token, so its own error is not passed on.
    http.get(&url, &mut jar, PAGE_LIMIT).map_err(|_| Error::Http {
        url: SSO_URL.to_owned(),
        message: "no usable answer".to_owned(),
    })?;
    let state = site::check(http, &mut jar)?;
    if !state.authenticated {
        return Err(Error::SessionExpired);
    }
    // Keep only non-login account-site cookies from /login/sso so SSO never
    // overwrites the sign-in window's bnet.extra, bnet.pam, web.id or
    // deviceTrackingId.
    let mut merged: Vec<Cookie> =
        jar.into_iter().filter(|c| !crate::cookies::is_login_cookie(c)).collect();
    merged.extend(cookies.iter().filter(|c| crate::cookies::is_login_cookie(c)).cloned());
    *cookies = crate::cookies::keep(merged, crate::http::unix_now());
    Ok(state)
}

/// Makes sure that `cookies` are a session the account site accepts, if need
/// be a new one from the stored login. [`Error::SessionExpired`] when the
/// user has to sign in again.
pub(crate) fn ensure_session(
    store: &Store,
    http: &dyn Http,
    server: &dyn LoginServer,
    cookies: &mut Vec<Cookie>,
) -> Result<ApiState, Error> {
    let saved_login: Vec<Cookie> =
        cookies.iter().filter(|c| crate::cookies::is_login_cookie(c)).cloned().collect();
    match site::ensure_session(http, cookies) {
        Err(Error::SessionExpired) => {}
        result => return result,
    }
    let token = token(store, server, PROGRAM)?.ok_or(Error::SessionExpired)?;
    *cookies = saved_login;
    open_site(http, &token, cookies)
}

/// The address that signs a browser in with `token` and then shows `next`,
/// a page of Battle.net. It holds the token: never log or show it.
pub(crate) fn sso_address(token: &GameToken, next: &str) -> String {
    format!("{SSO_URL}?token={}&ref={}", token.secret(), escaped(next))
}

/// `text` as the value of a parameter.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::http::Reply;
    use crate::site::tests::cookie;

    const LOGIN: &str = "US-0123456789abcdef0123456789abcdef-1";

    /// Takes `LOGIN` only, and gives every program a token of its own.
    #[derive(Default)]
    pub(crate) struct FakeServer {
        pub asked: RefCell<Vec<String>>,
        pub down: bool,
        /// Whether a connection is open that gives tokens.
        pub open: bool,
        pub held_off: bool,
    }

    impl LoginServer for FakeServer {
        fn held_off(&self) -> bool {
            self.held_off
        }

        fn open_token(&self, program: &str) -> Option<Result<GameToken, String>> {
            self.open.then(|| match program {
                "refused" => Err("refused with code 3".to_owned()),
                _ => Ok(GameToken::new(format!("token-{program}"))),
            })
        }

        fn tokens(
            &self,
            login: &GameToken,
            programs: &[&str],
            _: Check,
        ) -> Result<Tokens, Error> {
            if self.down {
                return Err(Error::LoginServer("down".to_owned()));
            }
            if login.secret() != LOGIN {
                return Err(Error::SessionExpired);
            }
            self.asked.borrow_mut().extend(programs.iter().map(|name| (*name).to_owned()));
            let tokens = programs.iter().map(|name| GameToken::new(format!("token-{name}")));
            Ok(Tokens { account: Some(77), tokens: tokens.collect() })
        }
    }

    /// A site that knows no session until it is shown the client's token.
    struct FakeSite;

    impl Http for FakeSite {
        fn send(
            &self,
            url: &str,
            _: Option<&str>,
            cookies: &mut Vec<Cookie>,
            _: u64,
        ) -> Result<Reply, Error> {
            if url.starts_with(SSO_URL) {
                assert!(url.contains("?token=token-App&ref=https%3A%2F%2Faccount.battle.net%2F"));
                assert!(cookies.is_empty(), "the old session is of no use");
                cookies.push(cookie("new"));
            }
            let known = cookies.iter().any(|cookie| cookie.name == "new");
            Ok(Reply {
                status: 200,
                content_type: Some("application/json".to_owned()),
                body: format!(r#"{{"authenticated":{known},"accountId":77}}"#).into_bytes(),
            })
        }
    }

    fn store(dir: &std::path::Path, login: &str) -> Store {
        let store = Store::files(dir.join("account"));
        save_login(&store, &GameToken::new(login.to_owned())).unwrap();
        store
    }

    #[test]
    fn checkpoint_saves_the_renewed_login_and_returns_the_token() {
        struct CheckpointServer;
        impl LoginServer for CheckpointServer {
            fn checkpoint(&self, _page: String) -> Result<GameToken, Error> {
                Ok(GameToken::new("US-renewed-login-token".to_owned()))
            }
            fn tokens(
                &self,
                _login: &GameToken,
                programs: &[&str],
                check: Check,
            ) -> Result<Tokens, Error> {
                let page = "https://us.account.battle.net/login/challenge/test";
                let _renewed = check(page.to_owned())?;
                let token = |name: &&str| GameToken::new(format!("token-{name}"));
                let tokens = programs.iter().map(token).collect();
                Ok(Tokens { account: Some(77), tokens })
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let game = token(&store, &CheckpointServer, "WoW").unwrap().unwrap();
        assert_eq!(game.secret(), "token-WoW");
        assert_eq!(login(&store).unwrap().unwrap().secret(), "US-renewed-login-token");
    }

    #[test]
    fn cancelled_checkpoint_keeps_the_stored_login() {
        struct CancelledServer;
        impl LoginServer for CancelledServer {
            fn checkpoint(&self, _page: String) -> Result<GameToken, Error> {
                Err(Error::BrowserClosed)
            }
            fn tokens(
                &self,
                _login: &GameToken,
                _programs: &[&str],
                check: Check,
            ) -> Result<Tokens, Error> {
                let _ = check("https://us.account.battle.net/login/challenge/test".to_owned())?;
                unreachable!()
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        assert!(token(&store, &CancelledServer, "WoW").unwrap().is_none());
        assert_eq!(login(&store).unwrap().unwrap().secret(), LOGIN);
    }

    #[test]
    fn every_launch_gets_a_token_of_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let server = FakeServer::default();
        for _ in 0..2 {
            let token = token(&store, &server, "WoW").unwrap().unwrap();
            assert_eq!(token.secret(), "token-WoW");
        }
        assert_eq!(*server.asked.borrow(), ["WoW", "WoW"]);
        assert!(login(&store).unwrap().is_some(), "the login itself is kept");
    }

    #[test]
    fn nothing_signs_in_again_while_a_connection_is_open() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let server = FakeServer { open: true, ..FakeServer::default() };
        let game = token(&store, &server, "WoW").unwrap().unwrap();
        assert_eq!(game.secret(), "token-WoW");
        let page = "https://account.blizzard.com/overview";
        assert!(crate::signed_in_address(&store, &server, page).unwrap().is_some());
        ensure_session(&store, &FakeSite, &server, &mut vec![cookie("old")]).unwrap();
        // Also not when the open one has none to give: that says nothing
        // about the login.
        assert!(token(&store, &server, "refused").unwrap_err().is_refusal());
        assert!(!Error::LoginServer("no answer".to_owned()).is_refusal());
        assert!(login(&store).unwrap().is_some());
        assert!(server.asked.borrow().is_empty(), "not signed in for any of them");
        // Signed out, the connection is not asked either.
        forget_login(&store).unwrap();
        assert_eq!(token(&store, &server, "WoW").unwrap(), None);
    }

    #[test]
    fn nothing_signs_in_by_itself_while_the_account_is_in_use_elsewhere() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let server = FakeServer { held_off: true, ..FakeServer::default() };
        assert!(matches!(token(&store, &server, "WoW"), Err(Error::LoginServer(_))));
        // Says nothing about the session: the user need not sign in again.
        let lapsed = ensure_session(&store, &FakeSite, &server, &mut vec![cookie("old")]);
        assert!(matches!(lapsed, Err(Error::LoginServer(_))));
        assert!(server.asked.borrow().is_empty());
        assert!(login(&store).unwrap().is_some(), "the login is kept");
    }

    #[test]
    fn the_browser_is_signed_in_with_a_token_of_its_own() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let server = FakeServer::default();
        let page = "https://account.blizzard.com/overview";
        let address = crate::signed_in_address(&store, &server, page).unwrap().unwrap();
        assert_eq!(
            address,
            "https://us.account.battle.net/login/sso?token=token-App\
             &ref=https%3A%2F%2Faccount.blizzard.com%2Foverview"
        );
        assert_eq!(*server.asked.borrow(), [PROGRAM]);
        // Without a login there is nothing to sign in with.
        forget_login(&store).unwrap();
        assert_eq!(crate::signed_in_address(&store, &server, page).unwrap(), None);
    }

    #[test]
    fn a_login_server_that_is_not_used_is_not_asked() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        assert_eq!(token(&store, &Unused, "WoW").unwrap(), None);
        let page = "https://account.blizzard.com/overview";
        assert_eq!(crate::signed_in_address(&store, &Unused, page).unwrap(), None);
        // A session the site no longer takes is then one to sign in again for.
        let mut cookies = vec![cookie("old")];
        let expired = ensure_session(&store, &FakeSite, &Unused, &mut cookies);
        assert!(matches!(expired, Err(Error::SessionExpired)));
        assert!(login(&store).unwrap().is_some(), "kept for when it is switched on");
        let stored = login(&store).unwrap().unwrap();
        let tokens = Unused.tokens(&stored, &["WoW"], &mut no_check);
        assert!(matches!(tokens, Err(Error::ServicesOff)));
    }

    #[test]
    fn only_a_refused_login_is_forgotten() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), "old");
        let down = FakeServer { down: true, ..FakeServer::default() };
        assert!(matches!(token(&store, &down, "WoW"), Err(Error::LoginServer(_))));
        assert!(login(&store).unwrap().is_some());
        assert_eq!(token(&store, &FakeServer::default(), "WoW").unwrap(), None);
        assert_eq!(login(&store).unwrap(), None);
    }

    #[test]
    fn the_login_opens_the_site_again() {
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let mut cookies = vec![cookie("old")];
        let server = FakeServer::default();
        let state = ensure_session(&store, &FakeSite, &server, &mut cookies).unwrap();
        assert_eq!((state.account_id, cookies[0].name.as_str()), (Some(77), "new"));

        let mut cookies = vec![
            cookie("old"),
            Cookie {
                name: "bnet.pam".to_owned(),
                value: "secret-pam".to_owned(),
                domain: ".battle.net".to_owned(),
                path: "/login".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: None,
            },
            Cookie {
                name: "bnet.extra".to_owned(),
                value: "secret-extra".to_owned(),
                domain: ".battle.net".to_owned(),
                path: "/login".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: None,
            },
            Cookie {
                name: "BA-tassadar".to_owned(),
                value: "secret-tass".to_owned(),
                domain: "us.account.battle.net".to_owned(),
                path: "/".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: None,
            },
        ];
        open_site(&FakeSite, &GameToken::new("token-App".to_owned()), &mut cookies).unwrap();
        let names: Vec<_> = cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["new", "bnet.pam", "bnet.extra", "BA-tassadar"]);

        forget_login(&store).unwrap();
        let mut cookies = vec![cookie("old")];
        let expired = ensure_session(&store, &FakeSite, &server, &mut cookies);
        assert!(matches!(expired, Err(Error::SessionExpired)));
    }

    #[test]
    fn open_site_and_ensure_session_preserve_original_login_cookies() {
        struct OverwritingSite;
        impl Http for OverwritingSite {
            fn send(
                &self,
                url: &str,
                _: Option<&str>,
                cookies: &mut Vec<Cookie>,
                _: u64,
            ) -> Result<Reply, Error> {
                if url.starts_with(SSO_URL) {
                    cookies.push(cookie("new"));
                    cookies.push(Cookie {
                        name: "bnet.extra".to_owned(),
                        value: "sso-extra".to_owned(),
                        domain: ".battle.net".to_owned(),
                        path: "/login".to_owned(),
                        secure: true,
                        http_only: true,
                        expires: None,
                        same_site: Some("none".to_owned()),
                    });
                    cookies.push(Cookie {
                        name: "deviceTrackingId".to_owned(),
                        value: "sso-device".to_owned(),
                        domain: ".battle.net".to_owned(),
                        path: "/".to_owned(),
                        secure: true,
                        http_only: true,
                        expires: None,
                        same_site: Some("none".to_owned()),
                    });
                } else if url == LOGIN_URL {
                    // Simulate failed oauth2 redirect clearing bnet.extra and altering bnet.pam.
                    cookies.retain(|c| c.name != "bnet.extra");
                    if let Some(pam) = cookies.iter_mut().find(|c| c.name == "bnet.pam") {
                        pam.same_site = Some("strict".to_owned());
                    }
                }
                let known = cookies.iter().any(|c| c.name == "new");
                Ok(Reply {
                    status: 200,
                    content_type: Some("application/json".to_owned()),
                    body: format!(r#"{{"authenticated":{known},"accountId":77}}"#).into_bytes(),
                })
            }
        }

        // Empty jar: /login/sso login cookies are not kept.
        let mut empty = Vec::new();
        open_site(&OverwritingSite, &GameToken::new("token-App".to_owned()), &mut empty).unwrap();
        let names: Vec<_> = empty.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["new"]);

        // Full ensure_session renewal: original login cookies survive both LOGIN_URL and /login/sso.
        let temp = tempfile::tempdir().unwrap();
        let store = store(temp.path(), LOGIN);
        let server = FakeServer::default();
        let mut cookies = vec![
            cookie("old"),
            Cookie {
                name: "bnet.extra".to_owned(),
                value: "orig-extra".to_owned(),
                domain: ".battle.net".to_owned(),
                path: "/login".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: Some("none".to_owned()),
            },
            Cookie {
                name: "bnet.pam".to_owned(),
                value: "orig-pam".to_owned(),
                domain: ".battle.net".to_owned(),
                path: "/login".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: Some("lax".to_owned()),
            },
            Cookie {
                name: "deviceTrackingId".to_owned(),
                value: "orig-device".to_owned(),
                domain: ".battle.net".to_owned(),
                path: "/".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: Some("lax".to_owned()),
            },
        ];
        ensure_session(&store, &OverwritingSite, &server, &mut cookies).unwrap();
        assert_eq!(
            cookies.iter().find(|c| c.name == "bnet.extra").unwrap().value,
            "orig-extra"
        );
        assert_eq!(
            cookies.iter().find(|c| c.name == "bnet.pam").unwrap().same_site.as_deref(),
            Some("lax")
        );
        assert_eq!(
            cookies.iter().find(|c| c.name == "deviceTrackingId").unwrap().value,
            "orig-device"
        );
    }

    /// With the login that openbnet stored for whoever runs this. Changes
    /// nothing that is stored.
    #[test]
    #[ignore = "uses the account openbnet is signed in with"]
    fn the_stored_login_is_enough_for_everything() {
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
        let dir = home.join(".local/share/openbnet/account");
        let store = Store::with_vault(dir.clone(), crate::keyring::Keyring::new(&dir));
        let login = login(&store).unwrap().expect("a stored login");
        for _ in 0..2 {
            let mut found =
                Online.tokens(&login, &[PROGRAM, "WoW", "Fen"], &mut no_check).unwrap();
            assert_eq!(found.tokens.len(), 3);
            let mut cookies = Vec::new();
            let http = &crate::http::Web::default();
            let state = open_site(http, &found.tokens.remove(0), &mut cookies).unwrap();
            assert!(state.account_id.is_some() && state.account_id == found.account);
        }
    }
}
