// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts openbnet with the desktop, by the freedesktop.org autostart
//! specification: a desktop entry in the user's `autostart` folder.

use std::io;
use std::path::{Path, PathBuf};

const FILE: &str = "openbattlenet.desktop";

/// The desktop entry that starts `program`.
pub fn entry(program: &[String], minimized: bool) -> String {
    let program = program.iter().map(|part| argument(part)).collect::<Vec<_>>().join(" ");
    let minimized = if minimized { " --minimized" } else { "" };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=OpenBattlenet\n\
         Comment=Unofficial launcher for Battle.net games\n\
         Exec={program}{minimized}\n\
         Icon=openbattlenet\n\
         Terminal=false\n\
         StartupWMClass=openbattlenet\n"
    )
}

/// One argument of an `Exec` line. It is quoted as the line is read, and
/// then escaped once more, as any text in a desktop entry.
pub fn argument(text: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+,:@%".contains(c);
    let mut quoted = String::new();
    for c in text.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            // Otherwise the start of a field code, such as `%f`.
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    if text.is_empty() || !text.chars().all(plain) {
        quoted = format!("\"{quoted}\"");
    }
    quoted
        .replace('\\', r"\\")
        .replace('\n', r"\n")
        .replace('\r', r"\r")
        .replace('\t', r"\t")
}

/// Whether openbnet starts with the desktop from now on, and if so, whether
/// it starts `minimized`.
pub fn set(enabled: bool, minimized: bool) -> io::Result<()> {
    let config = config().ok_or_else(|| io::Error::other("there is no home folder"))?;
    let program = if enabled { Some(command()?) } else { None };
    set_in(&config, program.as_deref(), minimized)
}

/// Whether openbnet starts with the desktop.
pub fn is_enabled() -> bool {
    config().is_some_and(|config| is_enabled_in(&config))
}

/// `$XDG_CONFIG_HOME`, or `~/.config`. A Flatpak keeps its entries where the
/// desktop that starts it reads them, with the rest of the home folder.
fn config() -> Option<PathBuf> {
    let dirs = directories::BaseDirs::new()?;
    if is_flatpak() {
        return Some(dirs.home_dir().join(".config"));
    }
    Some(dirs.config_dir().to_owned())
}

/// What a package said at build time to start the program as, for systems
/// where its own path changes with every update, such as Nix's store: a
/// name on `PATH`, usually.
const PACKAGED_PROGRAM: Option<&str> = option_env!("OPENBNET_PROGRAM");

/// The app id of a Flatpak build, which its desktop entries start with
/// `flatpak run`; set with `OPENBNET_FLATPAK_ID` at build time.
const FLATPAK_ID: Option<&str> = option_env!("OPENBNET_FLATPAK_ID");

/// Whether this is the Flatpak build.
pub(crate) fn is_flatpak() -> bool {
    FLATPAK_ID.is_some_and(|id| !id.is_empty())
}

/// What desktop entries start: `flatpak run <app-id>` in a Flatpak, else the
/// file of `program`.
pub fn command() -> io::Result<Vec<String>> {
    if let Some(id) = FLATPAK_ID.filter(|id| !id.is_empty()) {
        return Ok(vec!["flatpak".to_owned(), "run".to_owned(), id.to_owned()]);
    }
    let program = program()?;
    program_text(&program).map(|text| vec![text])
}

/// The file to start: of an AppImage, the image itself, as what runs from it
/// is only there for as long as it runs.
pub fn program() -> io::Result<PathBuf> {
    if let Some(program) = PACKAGED_PROGRAM.filter(|program| !program.is_empty()) {
        return Ok(program.into());
    }
    match std::env::var_os("APPIMAGE").filter(|image| !image.is_empty()) {
        Some(image) => Ok(image.into()),
        None => std::env::current_exe().map(still_there),
    }
}

fn program_text(program: &Path) -> io::Result<String> {
    program.to_str().map(str::to_owned).ok_or_else(|| {
        let text = format!("{} cannot be named in a desktop entry", program.display());
        io::Error::new(io::ErrorKind::InvalidInput, text)
    })
}

/// Linux marks the path of a program whose file was replaced since it
/// started, as by an update.
fn still_there(program: PathBuf) -> PathBuf {
    match program.to_str().and_then(|path| path.strip_suffix(" (deleted)")) {
        Some(path) if !program.exists() => PathBuf::from(path),
        _ => program,
    }
}

/// Without a `program`, nothing is started.
fn set_in(config: &Path, program: Option<&[String]>, minimized: bool) -> io::Result<()> {
    let folder = config.join("autostart");
    let file = folder.join(FILE);
    let Some(program) = program else {
        return match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(&folder)?;
    // Not called `.desktop`, so that no desktop ever starts it.
    let draft = folder.join(format!(".{FILE}.{}", std::process::id()));
    let written = std::fs::write(&draft, entry(program, minimized))
        .and_then(|()| std::fs::rename(&draft, &file));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written
}

/// Desktops turn an entry off by a line in it, rather than remove it.
fn is_enabled_in(config: &Path) -> bool {
    let Ok(entry) = std::fs::read_to_string(config.join("autostart").join(FILE)) else {
        return false;
    };
    !entry
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[Desktop Entry]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.split_once('='))
        .any(|(key, value)| {
            matches!(
                (key.trim_end(), value.trim_start()),
                ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec(program: &str, minimized: bool) -> String {
        exec_of(&[program.to_owned()], minimized)
    }

    fn exec_of(program: &[String], minimized: bool) -> String {
        let entry = entry(program, minimized);
        let line = entry.lines().find_map(|line| line.strip_prefix("Exec="));
        line.unwrap().to_owned()
    }

    #[test]
    fn a_simple_path_stays_as_it_is() {
        assert_eq!(exec("/usr/bin/openbattlenet", false), "/usr/bin/openbattlenet");
        assert_eq!(exec("/usr/bin/openbattlenet", true), "/usr/bin/openbattlenet --minimized");
        let entry = entry(&["/usr/bin/openbattlenet".to_owned()], false);
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\nName=OpenBattlenet\n"));
        for line in ["Icon=openbattlenet", "Terminal=false", "StartupWMClass=openbattlenet"] {
            assert!(entry.lines().any(|other| other == line), "{line}");
        }
    }

    #[test]
    fn special_characters_are_quoted_and_escaped() {
        assert_eq!(exec("/a b/c", true), r#""/a b/c" --minimized"#);
        assert_eq!(exec("/50%f/c", false), "/50%%f/c");
        assert_eq!(exec("/a$b", false), r#""/a\\$b""#);
        assert_eq!(exec("/a`b", false), r#""/a\\`b""#);
        assert_eq!(exec("/a\"b", false), r#""/a\\"b""#);
        assert_eq!(exec("/a\\b", false), r#""/a\\\\b""#);
        assert_eq!(exec("/a'b;(c)&~#*?", false), r#""/a'b;(c)&~#*?""#);
        // A line break must not start a line of its own.
        assert_eq!(exec("/a\nHidden=true", false), r#""/a\nHidden=true""#);
    }

    #[test]
    fn a_command_keeps_its_arguments() {
        let flatpak = ["flatpak".to_owned(), "run".to_owned(), "io.example.App".to_owned()];
        assert_eq!(exec_of(&flatpak, false), "flatpak run io.example.App");
        assert_eq!(exec_of(&flatpak, true), "flatpak run io.example.App --minimized");
    }

    #[test]
    fn it_is_turned_on_and_off() {
        let config = tempfile::tempdir().unwrap();
        // The folder may not be there yet.
        let config = config.path().join("config");
        let program = ["/opt/openbattlenet".to_owned()];
        assert!(!is_enabled_in(&config));
        set_in(&config, None, false).unwrap();

        set_in(&config, Some(&program), false).unwrap();
        assert!(is_enabled_in(&config));
        set_in(&config, Some(&program), true).unwrap();
        let folder = config.join("autostart");
        assert_eq!(std::fs::read_to_string(folder.join(FILE)).unwrap(), entry(&program, true));
        // Nothing else is left there.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

        set_in(&config, None, true).unwrap();
        assert!(!is_enabled_in(&config));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn an_entry_that_the_desktop_turned_off_is_off() {
        let config = tempfile::tempdir().unwrap();
        let folder = config.path().join("autostart");
        std::fs::create_dir(&folder).unwrap();
        let enabled = |more: &str| {
            let entry = entry(&["/opt/openbattlenet".to_owned()], false) + more;
            std::fs::write(folder.join(FILE), entry).unwrap();
            is_enabled_in(config.path())
        };
        assert!(enabled("X-GNOME-Autostart-enabled=true\nHidden=false\n"));
        assert!(!enabled("X-GNOME-Autostart-enabled=false\n"));
        assert!(!enabled("Hidden = true\n"));
        // That of another group says nothing about the entry.
        assert!(enabled("[Desktop Action x]\nHidden=true\n"));
    }

    #[test]
    fn a_replaced_program_is_still_found() {
        let path = |path: &str| still_there(PathBuf::from(path));
        assert_eq!(path("/no/such/program (deleted)"), Path::new("/no/such/program"));
        assert_eq!(path("/no/such/program"), Path::new("/no/such/program"));
    }

    #[test]
    fn a_path_that_is_no_text_is_refused() {
        use std::os::unix::ffi::OsStrExt;
        let program = Path::new(std::ffi::OsStr::from_bytes(b"/a\xff"));
        let error = program_text(program).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
