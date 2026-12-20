// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads what a program left in a Wine prefix. Nothing is changed there.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::{Launch, STORE};

impl Launch {
    /// The prefix for a game that is kept [`Launch::apart`], where umu has
    /// those without a store: `~/Games/umu/<id>`. `None` if the user wants
    /// another one.
    pub(crate) fn own_prefix(&self) -> Option<PathBuf> {
        self.own_prefix_with(|name| std::env::var_os(name))
    }

    fn own_prefix_with(&self, inherited: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        let is_set = |wanted| self.options.env.iter().any(|(name, _)| name == wanted);
        let is_elsewhere = is_set("WINEPREFIX")
            || is_set("STORE")
            || inherited("WINEPREFIX").is_some_and(|prefix| !prefix.is_empty());
        if !self.apart || is_elsewhere {
            return None;
        }
        Some(PathBuf::from(inherited("HOME")?).join("Games/umu").join(&self.game_id))
    }

    /// The prefix of this: its own, `WINEPREFIX` if there is one, else umu's
    /// `~/Games/<store>`, or `~/Games/umu/<id>` without a store.
    pub fn prefix(&self) -> Option<PathBuf> {
        self.prefix_with(|name| std::env::var_os(name))
    }

    fn prefix_with(&self, inherited: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
        if let Some(own) = self.own_prefix_with(&inherited) {
            return Some(own);
        }
        let variable = |wanted: &str| {
            let own = self.options.env.iter().rev().find(|(name, _)| name == wanted);
            own.map(|(_, value)| value.into())
                .or_else(|| inherited(wanted))
                .filter(|value| !value.is_empty())
        };
        let home = || variable("HOME").map(PathBuf::from);
        match variable("WINEPREFIX").map(PathBuf::from) {
            Some(prefix) => match prefix.strip_prefix("~") {
                Ok(rest) => Some(home()?.join(rest)),
                Err(_) => Some(prefix),
            },
            None => {
                let own = |wanted: &str| {
                    let mut set = self.options.env.iter().rev();
                    set.find(|(name, _)| name == wanted).map(|(_, value)| value.as_str())
                };
                let folder = match own("STORE").unwrap_or(STORE) {
                    "" => Path::new("umu").join(own("GAMEID").unwrap_or(&self.game_id)),
                    store => PathBuf::from(store),
                };
                Some(home()?.join("Games").join(folder))
            }
        }
    }
}

/// Whether programs run in a prefix: its Wine server then holds a lock on a
/// file in a folder named after the prefix.
pub fn is_in_use(prefix: &Path) -> bool {
    let servers = format!("/tmp/.wine-{}", rustix::process::getuid().as_raw());
    is_served(prefix, Path::new(&servers))
}

fn is_served(prefix: &Path, servers: &Path) -> bool {
    use rustix::process::{Flock, FlockType, fcntl_getlk};
    // Proton has Wine's own folder in `pfx`, which umu makes a link.
    let Ok(wine) = fs::metadata(prefix.join("pfx")).or_else(|_| fs::metadata(prefix)) else {
        return false;
    };
    let server = servers.join(format!("server-{:x}-{:x}", wine.dev(), wine.ino()));
    let Ok(lock) = fs::File::open(server.join("lock")) else {
        return false;
    };
    matches!(fcntl_getlk(&lock, &Flock::from(FlockType::WriteLock)), Ok(Some(_)))
}

/// The texts called `name` under `key` in the prefix's registry, a 32-bit
/// program's first. `key` is below `Software`.
pub fn registry_texts(prefix: &Path, key: &str, name: &str) -> Vec<String> {
    let places = [
        ("system.reg", format!("Software\\Wow6432Node\\{key}")),
        ("system.reg", format!("Software\\{key}")),
        ("user.reg", format!("Software\\{key}")),
    ];
    let read = |(file, key): &(&str, String)| {
        let bytes = fs::read(prefix.join(file)).ok()?;
        text_in(&String::from_utf8_lossy(&bytes), key, name)
    };
    places.iter().filter_map(read).collect()
}

fn text_in(registry: &str, key: &str, name: &str) -> Option<String> {
    let is_key = |line: &str| {
        let rest = line.strip_prefix('[')?;
        let (found, _) = rest.rsplit_once(']')?;
        Some(unescaped(found).0.eq_ignore_ascii_case(key))
    };
    let mut lines = registry.lines();
    lines.find(|line| is_key(line) == Some(true))?;
    lines.take_while(|line| !line.starts_with('[')).find_map(|line| {
        let (found, rest) = unescaped(line.strip_prefix('"')?);
        if !found.eq_ignore_ascii_case(name) {
            return None;
        }
        let rest = rest.strip_prefix('=')?;
        // One with `%variables%` in it is written as `str(2):"…"`.
        let (_, value) = rest.split_once('"')?;
        Some(unescaped(value).0)
    })
}

/// `text` up to its first quotation mark, as Wine means it, and what follows
/// that.
fn unescaped(text: &str) -> (String, &str) {
    let mut read = String::new();
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match c {
            '"' => break,
            '\\' => match rest.next() {
                Some('x') => {
                    let digits = rest.as_str();
                    let end = digits.bytes().take(4).take_while(u8::is_ascii_hexdigit).count();
                    let code = u32::from_str_radix(&digits[..end], 16).ok();
                    read.extend(code.and_then(char::from_u32));
                    rest = digits[end..].chars();
                }
                // What ends each of several texts, as `\0` or `\000`.
                Some('0') => {
                    let more = rest.as_str();
                    let zeros = more.bytes().take(2).take_while(|digit| *digit == b'0').count();
                    let written = if zeros == 2 { 2 } else { 0 };
                    read.push('\0');
                    rest = more[written..].chars();
                }
                Some(c) => read.push(c),
                None => break,
            },
            c => read.push(c),
        }
    }
    (read, rest.as_str())
}

/// Where `path`, such as `C:\Games\Example`, is outside of Wine. `None` if
/// there is no such thing.
pub fn outside(prefix: &Path, path: &str) -> Option<PathBuf> {
    let (drive, rest) = path.split_once(':')?;
    if drive.len() != 1 || !drive.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let drive = format!("{}:", drive.to_ascii_lowercase());
    let mut place = fs::canonicalize(prefix.join("dosdevices").join(drive)).ok()?;
    for part in rest.split(['\\', '/']).filter(|part| !part.is_empty() && *part != ".") {
        if part == ".." {
            return None;
        }
        let exact = place.join(part);
        place = if exact.exists() {
            exact
        } else {
            let wanted = part.to_lowercase();
            let entries = fs::read_dir(&place).ok()?.flatten();
            entries
                .map(|entry| entry.path())
                .find(|path| {
                    path.file_name().is_some_and(|it| it.to_string_lossy().to_lowercase() == wanted)
                })?
        };
    }
    Some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = r#"WINE REGISTRY Version 2

[Software\\Wow6432Node\\Example Co] 1700000000
"InstallPath"="C:\\Wrong"

[Software\\Wow6432Node\\Example Co\\A Game] 1700000000
#time=1dc0000000000
"Other"=dword:00000001
"InstallPath"="C:\\Spi\x00e9le\\A \"Game\""
"Wide"=str(2):"D:\\x"
"Many"=str(7):"2000\00001\0x.example\08\0Global\0"

[Software\\Wow6432Node\\Example Co\\B] 1700000000
"Last"="x"
"#;

    #[test]
    fn a_text_is_read_from_the_registry() {
        let dir = tempfile::tempdir().unwrap();
        let read = |key, name| registry_texts(dir.path(), key, name);
        assert!(read("Example Co\\A Game", "InstallPath").is_empty());
        fs::write(dir.path().join("system.reg"), REGISTRY).unwrap();
        assert_eq!(read("Example Co\\A Game", "InstallPath"), ["C:\\Spiéle\\A \"Game\""]);
        assert_eq!(read("example co\\a game", "wide"), ["D:\\x"]);
        let many = ["2000\x0001\0x.example\x008\0Global\0"];
        assert_eq!(read("Example Co\\A Game", "Many"), many);
        assert!(read("Example Co\\A Game", "Last").is_empty());
        assert!(read("Example Co\\A Game", "Other").is_empty());
    }

    #[test]
    fn a_windows_path_leads_outside() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("drive_c/Program Files (x86)/A Game");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir(dir.path().join("dosdevices")).unwrap();
        std::os::unix::fs::symlink("../drive_c", dir.path().join("dosdevices/c:")).unwrap();
        let game = fs::canonicalize(game).unwrap();
        let find = |path| outside(dir.path(), path);
        assert_eq!(find("C:\\Program Files (x86)\\A Game\\"), Some(game.clone()));
        assert_eq!(find("c:\\PROGRAM FILES (X86)\\a game"), Some(game));
        for path in ["C:\\Nothing", "D:\\x", "C:\\..\\x", "x", ""] {
            assert_eq!(find(path), None, "{path}");
        }
    }

    #[test]
    fn a_prefix_is_in_use_while_its_server_holds_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let (prefix, servers) = (dir.path().join("prefix"), dir.path().join("servers"));
        fs::create_dir(&prefix).unwrap();
        assert!(!is_served(&prefix, &servers));
        let wine = fs::metadata(&prefix).unwrap();
        let server = servers.join(format!("server-{:x}-{:x}", wine.dev(), wine.ino()));
        fs::create_dir_all(&server).unwrap();
        let lock = server.join("lock");
        fs::write(&lock, "").unwrap();
        assert!(!is_served(&prefix, &servers), "left behind");
        // A process does not see its own locks.
        let hold = "import fcntl,sys; f=open(sys.argv[1],'w'); fcntl.lockf(f,fcntl.LOCK_EX); print(1,flush=True); sys.stdin.read()";
        let mut other = std::process::Command::new("python3")
            .args(["-I", "-c", hold])
            .arg(&lock)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut word = [0; 2];
        std::io::Read::read_exact(other.stdout.as_mut().unwrap(), &mut word).unwrap();
        assert!(is_served(&prefix, &servers));
        drop(other.stdin.take());
        other.wait().unwrap();
        assert!(!is_served(&prefix, &servers));
    }

    #[test]
    fn the_prefix_is_umus() {
        let launch = |options: &str| Launch {
            exe: "/x.exe".into(),
            args: Vec::new(),
            proton: String::new(),
            game_id: "umu-demo".to_owned(),
            apart: false,
            log: None,
            options: crate::options::Options::parse(options).unwrap(),
        };
        let none = |name: &str| (name == "HOME").then(|| "/home/pat".into());
        let find = |options| launch(options).prefix_with(none).unwrap();
        assert_eq!(find(""), Path::new("/home/pat/Games/battlenet"));
        assert_eq!(find("STORE= %command%"), Path::new("/home/pat/Games/umu/umu-demo"));
        assert_eq!(find("WINEPREFIX=~/wine %command%"), Path::new("/home/pat/wine"));
        assert_eq!(find("WINEPREFIX=/wine %command%"), Path::new("/wine"));
        let set = |name: &str| none(name).or((name == "WINEPREFIX").then(|| "/set".into()));
        assert_eq!(launch("").prefix_with(set).unwrap(), Path::new("/set"));

        let apart = |options| Launch { apart: true, ..launch(options) };
        let own = Path::new("/home/pat/Games/umu/umu-demo");
        assert_eq!(apart("").prefix_with(none).unwrap(), own);
        assert_eq!(apart("").own_prefix_with(none).unwrap(), own);
        for options in ["WINEPREFIX=/wine %command%", "STORE=x %command%"] {
            assert_eq!(apart(options).own_prefix_with(none), None);
        }
        assert_eq!(apart("").prefix_with(set).unwrap(), Path::new("/set"));
        assert_eq!(launch("").own_prefix_with(none), None);
    }
}
