// SPDX-License-Identifier: GPL-3.0-or-later
//! Tells when a game has ended. umu ends only after every program in the
//! prefix has, so the official client in the same one would keep a game
//! "running" for hours.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

const PAUSE: Duration = Duration::from_secs(1);
/// How long none of a game's programs may run before it counts as ended: its
/// launcher, the game and its updater start each other.
const GRACE: Duration = Duration::from_secs(6);

/// Waits until umu has ended, or the game in `folder`. `None` is for a game
/// that ran and has ended. Its status is not told: many end with one that
/// looks like an error when the player quits. Diablo II does.
pub fn wait(child: Child, folder: &Path) -> io::Result<Option<ExitStatus>> {
    wait_with(child, PAUSE, GRACE, || runs_in(folder, Path::new("/proc")))
}

fn wait_with(
    mut child: Child,
    pause: Duration,
    grace: Duration,
    is_running: impl Fn() -> bool,
) -> io::Result<Option<ExitStatus>> {
    // Until it was seen, only umu can tell.
    let mut last_seen: Option<Instant> = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(last_seen.is_none().then_some(status));
        }
        if is_running() {
            last_seen = Some(Instant::now());
        } else if last_seen.is_some_and(|seen| seen.elapsed() >= grace) {
            // Ended by nobody: other programs may depend on what it started.
            std::thread::spawn(move || child.wait());
            return Ok(None);
        }
        std::thread::sleep(pause);
    }
}

/// The folder whose programs are the game started by `exe`: that of the whole
/// installation in `root`, or of one version where several share it, such as
/// World of Warcraft's `_retail_`.
pub fn folder_of(root: &Path, exe: &Path) -> PathBuf {
    let version = exe.strip_prefix(root).ok().and_then(|inside| inside.components().next());
    match version {
        Some(Component::Normal(name)) if name.as_bytes().starts_with(b"_") => root.join(name),
        _ => root.to_owned(),
    }
}

/// Whether one of the user's Windows programs is from `folder`.
fn runs_in(folder: &Path, processes: &Path) -> bool {
    !programs_in(folder, processes).is_empty()
}

/// The process ids of the user's Windows programs from `folder`.
fn programs_in(folder: &Path, processes: &Path) -> Vec<i32> {
    let Ok(folder) = fs::canonicalize(folder) else {
        return Vec::new();
    };
    let user = rustix::process::getuid().as_raw();
    let Ok(entries) = fs::read_dir(processes) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.metadata().is_ok_and(|it| it.uid() == user))
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.parse::<i32>().ok()?;
            is_from(&entry.path(), &folder).then_some(id)
        })
        .collect()
}

/// How long the game's programs may take to end when asked to.
const PATIENCE: Duration = Duration::from_secs(5);

/// Ends the game in `folder`: asks its programs to end, and makes those that
/// are left after a while. Other programs of the prefix, such as another
/// game, go on. Returns how many there were.
pub fn stop(folder: &Path) -> usize {
    stop_in(folder, Path::new("/proc"), PATIENCE)
}

fn stop_in(folder: &Path, processes: &Path, patience: Duration) -> usize {
    use rustix::process::{Pid, Signal, kill_process};
    let send = |ids: &[i32], signal: Signal| {
        for pid in ids.iter().filter_map(|id| Pid::from_raw(*id)) {
            let _ = kill_process(pid, signal);
        }
    };
    let found = programs_in(folder, processes);
    send(&found, Signal::TERM);
    let asked = Instant::now();
    loop {
        let left = programs_in(folder, processes);
        if left.is_empty() {
            break;
        }
        if asked.elapsed() >= patience {
            send(&left, Signal::KILL);
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    found.len()
}

fn is_from(process: &Path, folder: &Path) -> bool {
    let Ok(command) = fs::read(process.join("cmdline")) else {
        return false;
    };
    let command = String::from_utf8_lossy(&command);
    let program = command.split('\0').next().unwrap_or_default();
    if !program.to_ascii_lowercase().contains(".exe") {
        return false;
    }
    if is_windows_path_in(program, folder) {
        return true;
    }
    // Wine maps a program's file, however it was called.
    let Ok(maps) = fs::read(process.join("maps")) else {
        return false;
    };
    String::from_utf8_lossy(&maps).lines().any(|line| {
        let path = line.find('/').map(|start| Path::new(&line[start..]));
        path.is_some_and(|path| {
            let is_program = path.extension().is_some_and(|it| it.eq_ignore_ascii_case("exe"));
            is_program && path.starts_with(folder)
        })
    })
}

/// Whether `program`, such as `X:\Games\Example\Game.exe`, is in `folder`, of
/// which the drive may be any part: `/home/pat/Games/Example`.
fn is_windows_path_in(program: &str, folder: &Path) -> bool {
    let Some((_, inside)) = program.split_once(':') else {
        return false;
    };
    let inside = inside.replace('\\', "/").to_lowercase();
    let folder = folder.to_string_lossy().to_lowercase();
    folder.match_indices('/').any(|(at, _)| {
        inside.strip_prefix(&folder[at..]).is_some_and(|rest| rest.starts_with('/'))
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    use super::*;

    #[test]
    fn the_game_ends_before_umu_or_with_it() {
        let wait = |script: &str, seen: &[bool]| {
            let child = Command::new("sh").args(["-c", script]).spawn().unwrap();
            let looks = Cell::new(0);
            let is_running = || {
                let look = looks.replace(looks.get() + 1);
                seen.get(look).copied().unwrap_or(false)
            };
            wait_with(child, Duration::from_millis(5), Duration::from_millis(60), is_running)
                .unwrap()
                .map(|status| status.code())
        };
        // An updater runs between the game and the game.
        assert_eq!(wait("sleep 5", &[false, true, false, false, true]), None);
        assert_eq!(wait("exit 3", &[]), Some(Some(3)));
        // umu ends first, with what the game said when the player quit.
        assert_eq!(wait("sleep 0.1; exit 1", &[true; 1000]), None);
        // Never seen: umu is waited for, and says what went wrong.
        assert_eq!(wait("sleep 0.3; exit 4", &[]), Some(Some(4)));
    }

    /// A stand-in for a game: a program whose name ends in `.exe`, run from
    /// a folder of its own, that ignores being asked to end.
    #[test]
    fn stopping_ends_only_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let (game, other) = (dir.path().join("game"), dir.path().join("other"));
        // As Wine shows them: by their Windows path. One ignores being asked.
        let start = |folder: &Path, ignores: bool| {
            fs::create_dir(folder).unwrap();
            let name = format!("Z:{}\\Game.exe", folder.display()).replace('/', "\\");
            let trap = if ignores { "trap '' TERM;" } else { "" };
            // Bash itself takes the name: a `sleep` that is a link to a
            // multi-call coreutils, as on NixOS, does not run by another.
            let script = format!("{trap} while :; do sleep 1; done");
            Command::new("bash").arg0(&name).args(["-c", &script]).spawn().unwrap()
        };
        let mut stubborn = start(&game, true);
        let mut bystander = start(&other, false);
        std::thread::sleep(Duration::from_millis(300));
        assert!(runs_in(&game, Path::new("/proc")));
        assert_eq!(stop_in(&game, Path::new("/proc"), Duration::from_millis(500)), 1);
        assert!(stubborn.wait().unwrap().code().is_none(), "made to end");
        assert!(!runs_in(&game, Path::new("/proc")));
        assert!(bystander.try_wait().unwrap().is_none(), "the other one goes on");
        bystander.kill().unwrap();
        let _ = bystander.wait();
    }

    /// Starts `OPENBNET_GAME_EXE`, which is to end by itself, where another
    /// program keeps the prefix busy.
    #[test]
    #[ignore = "needs umu and a program"]
    fn a_real_game_ends_before_umu() {
        let exe = PathBuf::from(std::env::var_os("OPENBNET_GAME_EXE").unwrap());
        let folder = exe.parent().unwrap().to_owned();
        let launch = crate::Launch {
            exe,
            args: ["-n", "12", "127.0.0.1"].map(str::to_owned).into(),
            proton: std::env::var("PROTONPATH").unwrap(),
            game_id: "umu-d2".to_owned(),
            prefix: None,
            log: None,
            options: Default::default(),
        };
        let umu = crate::Umu::resolve(Path::new("/nowhere")).unwrap();
        let start = Instant::now();
        let status = wait(umu.launch(&launch).unwrap(), &folder).unwrap();
        println!("{status:?} after {:?}", start.elapsed());
        assert_eq!(status, None);
    }

    #[test]
    fn a_games_programs_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let folder = fs::canonicalize(dir.path()).unwrap().join("Games/Old Game");
        fs::create_dir_all(&folder).unwrap();
        let processes = dir.path().join("proc");
        let process = processes.join("12");
        fs::create_dir_all(&process).unwrap();
        let runs = |command: &str, maps: &str| {
            fs::write(process.join("cmdline"), command).unwrap();
            fs::write(process.join("maps"), maps).unwrap();
            runs_in(&folder, &processes)
        };
        let inside = folder.join("x64/Game.exe");
        let mapped = format!("7000-8000 r--p 00000000 00:26 252834345      {}\n", inside.display());
        assert!(runs("X:\\games\\Old Game\\Game.exe\0-x", ""));
        assert!(runs("Game.exe", &mapped));
        assert!(!runs("X:\\Games\\Old Game 2\\Game.exe", ""));
        assert!(!runs("C:\\windows\\explorer.exe\0/desktop", "7000-8000 r--p 0 00:26 1 /other/Game.exe\n"));
        // umu itself, which has the path as an argument.
        assert!(!runs(&format!("c:\\windows\\system32\\umu.exe\0{}", inside.display()), ""));
        assert!(!runs("/usr/bin/python3\0umu-run", &mapped));
    }

    #[test]
    fn versions_in_one_folder_are_told_apart() {
        let folder = |exe| folder_of(Path::new("/g"), Path::new(exe));
        assert_eq!(folder("/g/_retail_/Wow.exe"), Path::new("/g/_retail_"));
        assert_eq!(folder("/g/Support64/Switcher.exe"), Path::new("/g"));
        assert_eq!(folder("/g/Game.exe"), Path::new("/g"));
        assert_eq!(folder("/elsewhere/Game.exe"), Path::new("/g"));
    }
}
