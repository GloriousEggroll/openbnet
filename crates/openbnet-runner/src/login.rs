// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing a game in as it starts, the way the official client does: a
//! token and a few choices are left in the registry of the game's prefix.
//! Only a Windows program in that prefix can do it, so `openbnet-gamelogin`
//! is started in place of the game and starts the game itself.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Error, Launch};

/// File name of the helper program.
pub const HELPER: &str = "openbnet-gamelogin.exe";

/// Program code of the Battle.net app, whose launch options hold the address
/// of the login server for each region.
const APP: &str = "BNA";

/// The regions whose login server games may be sent to.
const REGIONS: [&str; 3] = ["US", "EU", "KR"];

/// What the official client keeps beside a game's login, and games read
/// where their own `CONNECTION_STRING` is empty, as it is: the address of the
/// login server of each region, under [`APP`]. Hearthstone stops at its
/// start without it.
fn shared() -> serde_json::Value {
    let servers: serde_json::Map<String, serde_json::Value> = REGIONS
        .iter()
        .map(|region| {
            let host = format!("{}.actual.battle.net", region.to_ascii_lowercase());
            (format!("CONNECTION_STRING_{region}"), host.into())
        })
        .collect();
    serde_json::json!({ APP: servers })
}

/// Names the helper explicitly, for development.
pub const HELPER_VARIABLE: &str = "OPENBNET_GAMELOGIN";

/// Puts a copy of the helper into `data_dir`, because umu's container does
/// not show programs the system's way (`/usr` is its own), and returns where.
/// `None` when openbnet was installed without it.
pub fn install_helper(data_dir: &Path) -> Option<PathBuf> {
    let named = std::env::var_os(HELPER_VARIABLE).map(PathBuf::from);
    let beside = std::env::current_exe().ok().into_iter().flat_map(|exe| {
        let dir = exe.parent().unwrap_or(Path::new("/")).to_path_buf();
        [dir.join(HELPER), dir.join("../libexec/openbnet").join(HELPER)]
    });
    let bytes = named.into_iter().chain(beside).find_map(|path| fs::read(path).ok())?;
    let dir = data_dir.join("launch");
    let target = dir.join(HELPER);
    if fs::read(&target).is_ok_and(|current| current == bytes) {
        return Some(target);
    }
    // Renamed into place: a running game may still be using the old one.
    let temp = dir.join(format!(".{HELPER}.{}", std::process::id()));
    fs::create_dir_all(&dir).ok()?;
    fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, &target)).ok()?;
    Some(target)
}

/// How far the clock that files are stamped by may be behind [`SystemTime::now`]:
/// a tick of the kernel, 10 ms at most.
const FILE_CLOCK_LAG: Duration = Duration::from_millis(10);

/// Whether World of Warcraft (`exe`), started at `since`, wrote that the
/// server did not accept its token and wanted a web sign-in instead.
pub fn wow_refused_login(exe: &Path, since: SystemTime) -> bool {
    let log = exe.with_file_name("Logs").join("Connection.log");
    let fresh = fs::metadata(&log)
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| modified + FILE_CLOCK_LAG >= since);
    fresh
        && fs::read(&log).is_ok_and(|bytes| {
            String::from_utf8_lossy(&bytes).contains("external challenge received")
        })
}

/// What to hand to the game.
#[derive(Clone)]
pub struct GameLogin {
    /// Where [`HELPER`] is.
    pub helper: PathBuf,
    /// Directory for the request file. It must be visible inside umu's
    /// container, so somewhere under the home directory.
    pub dir: PathBuf,
    /// Program code the game looks its login up by, such as `WoW`.
    pub program: String,
    /// The login token. Secret.
    pub token: String,
    /// Plain settings next to it, such as `REGION` and `GAME_ACCOUNT`.
    pub values: BTreeMap<String, String>,
}

impl fmt::Debug for GameLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameLogin")
            .field("helper", &self.helper)
            .field("program", &self.program)
            .finish_non_exhaustive()
    }
}

impl GameLogin {
    /// The login for any version of World of Warcraft. `account` is the name
    /// of the license to play on and `region` its region (`US`; `XX` for
    /// test realms). Start the game with [`wow_arguments`].
    pub fn world_of_warcraft(
        helper: PathBuf,
        data_dir: &Path,
        token: String,
        account: &str,
        region: &str,
    ) -> GameLogin {
        GameLogin::new("WoW", helper, data_dir, token, account, region)
    }

    /// The login for Diablo IV, which is the same in all regions and has one
    /// license only. Start the game with [`diablo4_arguments`] in addition
    /// to its own.
    pub fn diablo4(helper: PathBuf, data_dir: &Path, token: String) -> GameLogin {
        GameLogin::new("Fen", helper, data_dir, token, "", "GLOBAL")
    }

    /// The login for any other game, which looks it up by `program` (the
    /// license's code, such as `WTCG` for Hearthstone). Start it with
    /// [`game_arguments`] in addition to its own.
    pub fn game(
        program: &str,
        helper: PathBuf,
        data_dir: &Path,
        token: String,
        account: &str,
        region: &str,
    ) -> GameLogin {
        GameLogin::new(program, helper, data_dir, token, account, region)
    }

    fn new(
        program: &str,
        helper: PathBuf,
        data_dir: &Path,
        token: String,
        account: &str,
        region: &str,
    ) -> GameLogin {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
            .to_string();
        let values = [
            ("REGION", region),
            ("GAME_ACCOUNT", account),
            ("LOCALE", "enUS"),
            ("LOCALE_AUDIO", "enUS"),
            ("LAUNCH_64BIT", "false"),
            ("CONNECTION_STRING", ""),
            ("ACCOUNT_TS", now.as_str()),
        ];
        GameLogin {
            helper,
            dir: data_dir.join("launch"),
            program: program.to_owned(),
            token,
            values: values.map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
        }
    }

    /// The languages the game is installed in, written like `enUS`: what it
    /// shows and what it speaks. English until told.
    pub fn languages(mut self, text: &str, speech: &str) -> GameLogin {
        self.values.insert("LOCALE".to_owned(), text.to_owned());
        self.values.insert("LOCALE_AUDIO".to_owned(), speech.to_owned());
        self
    }

    /// Writes the request, readable by the owner only. The helper deletes
    /// it; one that never ran is replaced by the game's next launch.
    pub(crate) fn write_request(&self, launch: &Launch) -> Result<PathBuf, Error> {
        let exe = std::path::absolute(&launch.exe).unwrap_or_else(|_| launch.exe.clone());
        let args = [launch.args.as_slice(), &launch.options.args].concat();
        let request = serde_json::json!({
            "key": self.program,
            "values": self.values,
            "secrets": { "WEB_TOKEN": self.token },
            "shared": shared(),
            "exe": windows_path(&exe),
            "args": args,
        });
        let dir = std::path::absolute(&self.dir).unwrap_or_else(|_| self.dir.clone());
        let path = dir.join(format!("login-{}.json", launch.game_id));
        let write = || {
            fs::create_dir_all(&dir)?;
            match fs::remove_file(&path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)?
                .write_all(request.to_string().as_bytes())
        };
        match write() {
            Ok(()) => Ok(path),
            Err(source) => Err(Error::Prepare { path, source }),
        }
    }
}

/// What the official client adds to the arguments of World of Warcraft's
/// `product`.
pub fn wow_arguments(product: &str) -> Vec<String> {
    ["-launcherlogin", "-uid", product].map(str::to_owned).to_vec()
}

/// What the official client adds to the arguments of Diablo IV's `product`.
pub fn diablo4_arguments(product: &str) -> Vec<String> {
    ["-uid", product].map(str::to_owned).to_vec()
}

/// What the official client adds to the arguments of any other game's
/// `product`: which of its versions this is.
pub fn game_arguments(product: &str) -> Vec<String> {
    ["-uid", product].map(str::to_owned).to_vec()
}

/// Whether Diablo IV (`exe`), started at `since`, reached its server and was
/// disconnected without having been signed in.
pub fn diablo4_refused_login(exe: &Path, since: SystemTime) -> bool {
    let log = exe.with_file_name("FenrisDebug.txt");
    let fresh = fs::metadata(&log)
        .and_then(|meta| meta.modified())
        .is_ok_and(|modified| modified + FILE_CLOCK_LAG >= since);
    fresh
        && fs::read(&log).is_ok_and(|bytes| {
            let text = String::from_utf8_lossy(&bytes);
            text.contains("CAuthSession] OnConnectComplete")
                && text.contains("CAuthSession] OnDisconnectComplete")
                && !text.contains("CAuthSession] OnLogonCompleted")
        })
}

/// An absolute path as Windows programs under Wine see it.
pub fn windows_path(path: &Path) -> String {
    format!("Z:{}", path.to_string_lossy().replace('/', "\\"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_request_is_private_and_complete() {
        let dir = tempfile::tempdir().unwrap();
        let login = GameLogin {
            helper: "/opt/openbnet-gamelogin.exe".into(),
            dir: dir.path().join("launch"),
            program: "WoW".into(),
            token: "EXAMPLE-TOKEN".into(),
            values: BTreeMap::from([("REGION".into(), "US".into())]),
        };
        let launch = Launch {
            exe: "/games/World of Warcraft/Wow.exe".into(),
            args: vec!["-launcherlogin".into()],
            proton: "GE-Proton".into(),
            game_id: "umu-wowf".into(),
            prefix: None,
            log: None,
            options: crate::options::Options::parse("A=1 %command% -windowed").unwrap(),
        };
        // Twice: a request left by a launch that failed is replaced.
        login.write_request(&launch).unwrap();
        let path = login.write_request(&launch).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["exe"], r"Z:\games\World of Warcraft\Wow.exe");
        assert_eq!(value["key"], "WoW");
        assert_eq!(value["values"]["REGION"], "US");
        assert_eq!(value["secrets"]["WEB_TOKEN"], "EXAMPLE-TOKEN");
        assert_eq!(value["shared"]["BNA"]["CONNECTION_STRING_US"], "us.actual.battle.net");
        assert_eq!(value["shared"]["BNA"]["CONNECTION_STRING_KR"], "kr.actual.battle.net");
        assert_eq!(value["args"], serde_json::json!(["-launcherlogin", "-windowed"]));
        assert!(!format!("{login:?}").contains("EXAMPLE"));
    }

    #[test]
    fn diablo4_says_whether_it_was_signed_in() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Diablo IV.exe");
        let start = SystemTime::now() - std::time::Duration::from_secs(60);
        assert!(!diablo4_refused_login(&exe, start));
        let log = dir.path().join("FenrisDebug.txt");
        // Without a network it never got that far.
        fs::write(&log, "[Online.Systems.CAuthSession] Login | x").unwrap();
        assert!(!diablo4_refused_login(&exe, start));
        let connected = "[Online.Systems.CAuthSession] OnConnectComplete | x\n\
             [Online.Systems.CAuthSession] OnDisconnectComplete | x\n";
        fs::write(&log, connected).unwrap();
        assert!(diablo4_refused_login(&exe, start));
        let done = format!("{connected}[Online.Systems.CAuthSession] OnLogonCompleted | x");
        fs::write(&log, done).unwrap();
        assert!(!diablo4_refused_login(&exe, start));
    }

    #[test]
    fn a_refused_login_is_seen_in_a_fresh_log_only() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Wow.exe");
        let start = SystemTime::now() - std::time::Duration::from_secs(60);
        assert!(!wow_refused_login(&exe, start));
        fs::create_dir(dir.path().join("Logs")).unwrap();
        let log = dir.path().join("Logs/Connection.log");
        fs::write(&log, "Battle.net logon completed result=\"ERROR_OK (0)\"").unwrap();
        assert!(!wow_refused_login(&exe, start));
        fs::write(&log, "x Battle.net external challenge received usedSSO=\"true\"").unwrap();
        assert!(wow_refused_login(&exe, start));
        assert!(!wow_refused_login(&exe, SystemTime::now() + std::time::Duration::from_secs(60)));
    }
}
