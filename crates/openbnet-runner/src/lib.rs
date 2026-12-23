// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs Windows game builds through [umu-launcher].
//!
//! `umu-run` is taken from the system when the distribution provides it and
//! from the zipapp bundled inside this crate otherwise, so a launcher built
//! on this crate works on a machine that has never installed umu.
//!
//! [umu-launcher]: https://github.com/Open-Wine-Components/umu-launcher

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

pub mod login;
pub mod running;
pub mod options;
pub mod prefix;
pub mod proton;

/// Where a distribution package installs `umu-run`, or where
/// `OPENBNET_UMU_RUN` said at build time, for systems that keep it elsewhere.
pub const SYSTEM_UMU_RUN: &str = match option_env!("OPENBNET_UMU_RUN") {
    Some(path) => path,
    None => "/usr/bin/umu-run",
};

/// See [`proton::LATEST_GE`].
pub const DEFAULT_PROTON: &str = proton::LATEST_GE;

/// `GAMEID` umu uses for a game it has no specific fixes for.
pub const DEFAULT_GAME_ID: &str = "umu-default";

/// `STORE` of everything started here, with which umu finds a game's fixes.
pub const STORE: &str = "battlenet";

/// The umu id of a product: `umu-` and its version-service code, so every
/// game and version has its own, such as `umu-fenris`.
pub fn game_id(product: &str) -> String {
    format!("umu-{product}")
}

/// The umu-launcher zipapp, embedded so the launcher needs no download to
/// run a game on a system without umu.
const BUNDLED: &[u8] = include_bytes!("../vendor/umu/umu-run");

/// Kept beside the zipapp by `scripts/update-umu.sh`, so the version and the
/// checksum cannot drift from the bytes they describe.
const BUNDLED_VERSION_FILE: &str = include_str!("../vendor/umu/VERSION");
const BUNDLED_SHA256_FILE: &str = include_str!("../vendor/umu/SHA256");

/// Name of the unpacked zipapp inside `<data_dir>/umu/<version>/`.
const UMU_RUN: &str = "umu-run";

/// rwxr-xr-x: the unpacked zipapp is run directly through its `#!` line.
const EXECUTABLE_MODE: u32 = 0o755;

/// The interpreter the zipapp's `#!/usr/bin/env python3` line asks for.
const PYTHON: &str = "python3";

/// The umu-launcher release whose zipapp is bundled.
pub fn bundled_version() -> &'static str {
    BUNDLED_VERSION_FILE.trim()
}

fn bundled_sha256() -> &'static str {
    BUNDLED_SHA256_FILE.trim()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UmuSource {
    /// [`SYSTEM_UMU_RUN`].
    System,
    /// The bundled zipapp, unpacked into the launcher's data directory.
    Bundled,
}

/// A usable `umu-run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Umu {
    pub source: UmuSource,
    pub path: PathBuf,
}

/// Everything needed to start one Windows executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// `PROTONPATH`: a Proton directory, or a name umu resolves itself such
    /// as [`DEFAULT_PROTON`].
    pub proton: String,
    /// `GAMEID`, see [`game_id`]. With it and [`STORE`], umu finds the fixes
    /// for a game.
    pub game_id: String,
    /// The prefix that openbnet keeps for it, which umu is given as
    /// `WINEPREFIX` unless the user names another.
    pub prefix: Option<PathBuf>,
    /// File that receives the combined output of umu and the game. Inherits
    /// the launcher's own output when `None`.
    pub log: Option<PathBuf>,
    /// What the user wants on top of that.
    pub options: options::Options,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not unpack the bundled umu-run to {path}: {source}")]
    Unpack { path: PathBuf, source: io::Error },

    #[error("the bundled umu-run needs python3, which was not found in PATH")]
    PythonMissing,

    #[error("game executable not found: {0}")]
    ExeMissing(PathBuf),

    #[error("could not prepare {path}: {source}")]
    Prepare { path: PathBuf, source: io::Error },

    #[error("could not start {program}: {source}")]
    Spawn { program: PathBuf, source: io::Error },
}

impl Umu {
    /// [`SYSTEM_UMU_RUN`] when it exists and is executable; otherwise the
    /// bundled zipapp, unpacked under `data_dir` on first use.
    pub fn resolve(data_dir: &Path) -> Result<Umu, Error> {
        Umu::resolve_with(Path::new(SYSTEM_UMU_RUN), data_dir)
    }

    /// [`Umu::resolve`] with the system location injected, for tests.
    pub fn resolve_with(system: &Path, data_dir: &Path) -> Result<Umu, Error> {
        if is_executable_file(system) {
            return Ok(Umu {
                source: UmuSource::System,
                path: system.to_path_buf(),
            });
        }
        Ok(Umu {
            source: UmuSource::Bundled,
            path: unpack(data_dir)?,
        })
    }

    /// The command [`Umu::launch`] runs, without output redirection.
    pub fn command(&self, launch: &Launch) -> Command {
        // The working directory moves to the game's folder below, so a
        // relative exe path would stop pointing at the game.
        let exe = std::path::absolute(&launch.exe).unwrap_or_else(|_| launch.exe.clone());
        let mut command = match launch.options.wrapper.split_first() {
            Some((wrapper, args)) => {
                let mut command = Command::new(wrapper);
                command.args(args).arg(&self.path);
                command
            }
            None => Command::new(&self.path),
        };
        command.arg(&exe).args(&launch.args).args(&launch.options.args);
        surround(&mut command, launch);
        // Many games look for their data relative to the working directory.
        if let Some(dir) = exe.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            command.current_dir(dir);
        }
        command
    }

    /// Starts the game and returns the running `umu-run` process.
    pub fn launch(&self, launch: &Launch) -> Result<Child, Error> {
        self.launch_with_path(launch, std::env::var_os("PATH").as_deref())
    }

    /// Writes `text`, which is like what Windows' registry editor saves, to
    /// the registry of the prefix that `launch` will run in, and waits for
    /// the end of that. It is kept in `file`.
    pub fn import_registry(&self, launch: &Launch, text: &str, file: &Path) -> Result<(), Error> {
        let prepare = |source| Error::Prepare { path: file.to_owned(), source };
        let utf16 = std::iter::once(0xfeff).chain(text.encode_utf16());
        let bytes: Vec<u8> = utf16.flat_map(u16::to_le_bytes).collect();
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).map_err(prepare)?;
        }
        fs::write(file, bytes).map_err(prepare)?;
        let mut command = Command::new(&self.path);
        command.args(["regedit.exe", "/S", &login::windows_path(file)]);
        surround(&mut command, launch);
        join(&mut command, launch);
        if let Some(log) = &launch.log {
            let (stdout, stderr) = open_log(log)?;
            command.stdout(stdout).stderr(stderr);
        }
        let spawned = command.status();
        spawned.map(drop).map_err(|source| Error::Spawn { program: self.path.clone(), source })
    }

    /// Like [`Umu::launch`], handing `login` to the game first. The process
    /// is the helper's, which ends with the game and has its exit status.
    pub fn launch_signed_in(
        &self,
        launch: &Launch,
        login: &login::GameLogin,
    ) -> Result<Child, Error> {
        if !launch.exe.is_file() {
            return Err(Error::ExeMissing(launch.exe.clone()));
        }
        let request = login.write_request(launch)?;
        let helped = Launch {
            exe: login.helper.clone(),
            args: vec![login::windows_path(&request)],
            // The helper passes the arguments on.
            options: options::Options { args: Vec::new(), ..launch.options.clone() },
            ..launch.clone()
        };
        let started = self.launch(&helped);
        if started.is_err() {
            let _ = fs::remove_file(&request);
        }
        started
    }

    /// [`Umu::launch`] with `PATH` injected, so tests need not touch the
    /// process environment.
    fn launch_with_path(&self, launch: &Launch, path: Option<&OsStr>) -> Result<Child, Error> {
        if !launch.exe.is_file() {
            return Err(Error::ExeMissing(launch.exe.clone()));
        }
        // Checked here rather than left to the kernel, because a missing
        // interpreter otherwise surfaces as a confusing "No such file" for
        // an umu-run that plainly exists.
        if self.source == UmuSource::Bundled && find_in_path(PYTHON, path).is_none() {
            return Err(Error::PythonMissing);
        }

        let mut command = self.command(launch);
        join(&mut command, launch);
        if let Some(log) = &launch.log {
            let (stdout, stderr) = open_log(log)?;
            command.stdout(stdout).stderr(stderr);
        }

        command.spawn().map_err(|source| Error::Spawn {
            program: launch.options.wrapper.first().map_or(self.path.clone(), PathBuf::from),
            source,
        })
    }
}

/// What umu is told about a game by variables.
fn surround(command: &mut Command, launch: &Launch) {
    command
        .env("PROTONPATH", &launch.proton)
        .env("GAMEID", &launch.game_id)
        .env("UMU_ID", &launch.game_id)
        .env("STORE", STORE)
        .envs(launch.own_prefix().map(|prefix| ("WINEPREFIX", prefix)))
        // Last, so that the user has the final say.
        .envs(launch.options.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null());
}

/// A prefix that the user chose can be shared, also with the official client.
/// Proton would wait for the end of whatever runs there, and show nothing.
fn join(command: &mut Command, launch: &Launch) {
    let is_set = launch.options.env.iter().any(|(name, _)| name == "PROTON_VERB");
    if !is_set && launch.prefix().is_some_and(|prefix| prefix::is_in_use(&prefix)) {
        command.env("PROTON_VERB", "run");
    }
}

/// Creates (or truncates) `log` and returns two handles to it, so stdout and
/// stderr interleave in one file in the order they were written.
fn open_log(log: &Path) -> Result<(File, File), Error> {
    let prepare = |path: &Path| {
        let path = path.to_path_buf();
        move |source| Error::Prepare { path, source }
    };
    if let Some(dir) = log.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(prepare(dir))?;
    }
    let stdout = File::create(log).map_err(prepare(log))?;
    let stderr = stdout.try_clone().map_err(prepare(log))?;
    Ok((stdout, stderr))
}

/// A regular file (after following symlinks) with any execute bit set.
fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// The first executable `name` in the directories of `path`, the way a
/// shell's lookup would find it.
fn find_in_path(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        // An empty entry means the current directory to a shell; `env` in
        // the zipapp's `#!` line ignores it, so skip it too.
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable_file(candidate))
}

/// `<data_dir>/umu/<version>/umu-run`. Versioned so an upgraded launcher
/// never runs an older unpacked copy.
fn unpacked_path(data_dir: &Path) -> PathBuf {
    data_dir.join("umu").join(bundled_version()).join(UMU_RUN)
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Makes sure the bundled zipapp is present, intact and executable under
/// `data_dir`, and returns its path.
fn unpack(data_dir: &Path) -> Result<PathBuf, Error> {
    let target = unpacked_path(data_dir);
    let unpack_error = |path: &Path| {
        let path = path.to_path_buf();
        move |source| Error::Unpack { path, source }
    };

    // Any read failure (missing, unreadable, a directory) just means the
    // file has to be written; the rename below reports what cannot be fixed.
    if let Ok(existing) = fs::read(&target) {
        if sha256_hex(&existing) == bundled_sha256() {
            let mode = fs::metadata(&target)
                .map_err(unpack_error(&target))?
                .permissions()
                .mode();
            if mode & 0o111 == 0 {
                fs::set_permissions(&target, fs::Permissions::from_mode(EXECUTABLE_MODE))
                    .map_err(unpack_error(&target))?;
            }
            return Ok(target);
        }
    }

    let dir = target.parent().expect("unpacked_path always has a parent");
    fs::create_dir_all(dir).map_err(unpack_error(dir))?;

    let (temp, file) = create_temp(dir).map_err(unpack_error(dir))?;
    let written = write_executable(file, &temp).and_then(|()| fs::rename(&temp, &target));
    if let Err(source) = written {
        let _ = fs::remove_file(&temp);
        return Err(Error::Unpack {
            path: target,
            source,
        });
    }
    // Persist the rename itself; failing to is not worth failing a launch.
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
    Ok(target)
}

/// Distinguishes temp files of threads in one process; the pid separates
/// processes.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A new, uniquely named file in `dir`. Every writer gets its own file, so
/// concurrent launchers never write into each other's copy and the final
/// rename always installs a complete one.
fn create_temp(dir: &Path) -> io::Result<(PathBuf, File)> {
    let pid = std::process::id();
    loop {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".{UMU_RUN}.{pid}.{n}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(EXECUTABLE_MODE)
            .open(&temp)
        {
            Ok(file) => return Ok((temp, file)),
            // Left behind by a crashed process that had the same pid.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn write_executable(mut file: File, path: &Path) -> io::Result<()> {
    file.write_all(BUNDLED)?;
    file.flush()?;
    // The umask may have cleared bits requested at creation.
    fs::set_permissions(path, fs::Permissions::from_mode(EXECUTABLE_MODE))?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::symlink;

    fn write_mode(path: &Path, contents: &[u8], mode: u32) {
        fs::write(path, contents).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Spawning a script this process just wrote can fail with ETXTBSY
    /// while another test thread's fork still holds the write handle.
    fn launch_retrying(umu: &Umu, launch: &Launch) -> Result<Child, Error> {
        for _ in 0..50 {
            match umu.launch(launch) {
                Err(Error::Spawn { source, .. })
                    if source.kind() == io::ErrorKind::ExecutableFileBusy =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                result => return result,
            }
        }
        umu.launch(launch)
    }

    fn missing_system(dir: &Path) -> PathBuf {
        dir.join("no-such-umu-run")
    }

    #[test]
    fn bundled_zipapp_matches_its_lock_files() {
        assert_eq!(sha256_hex(BUNDLED), bundled_sha256());
        assert_eq!(bundled_sha256().len(), 64);
        assert!(!bundled_version().is_empty());
        assert!(!bundled_version().contains(char::is_whitespace));
    }

    #[test]
    fn bundled_blob_is_a_python_zipapp() {
        let first_line = BUNDLED.split(|&b| b == b'\n').next().unwrap();
        assert!(first_line.starts_with(b"#!"));
        assert!(String::from_utf8_lossy(first_line).contains("python"));
        // End-of-central-directory record of a zip archive.
        assert!(BUNDLED.windows(4).any(|w| w == b"PK\x05\x06"));
    }

    #[test]
    fn prefers_an_executable_system_umu() {
        let dir = tempfile::tempdir().unwrap();
        let system = dir.path().join("umu-run");
        write_mode(&system, b"#!/bin/sh\n", 0o755);

        let umu = Umu::resolve_with(&system, &dir.path().join("data")).unwrap();
        assert_eq!(
            umu,
            Umu {
                source: UmuSource::System,
                path: system
            }
        );
        assert!(!dir.path().join("data").exists());
    }

    #[test]
    fn follows_a_symlinked_system_umu() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real-umu-run");
        write_mode(&real, b"#!/bin/sh\n", 0o700);
        let link = dir.path().join("umu-run");
        symlink(&real, &link).unwrap();

        let umu = Umu::resolve_with(&link, &dir.path().join("data")).unwrap();
        assert_eq!(umu.source, UmuSource::System);
        assert_eq!(umu.path, link);
    }

    #[test]
    fn falls_back_to_bundled_when_system_is_unusable() {
        let dir = tempfile::tempdir().unwrap();
        let as_dir = dir.path().join("dir-umu-run");
        fs::create_dir(&as_dir).unwrap();
        let not_executable = dir.path().join("plain-umu-run");
        write_mode(&not_executable, b"#!/bin/sh\n", 0o644);

        let data = dir.path().join("data");
        for system in [missing_system(dir.path()), as_dir, not_executable] {
            let umu = Umu::resolve_with(&system, &data).unwrap();
            assert_eq!(umu.source, UmuSource::Bundled, "{}", system.display());
            assert_eq!(umu.path, unpacked_path(&data));
        }
    }

    #[test]
    fn unpacks_an_identical_executable_copy() {
        let dir = tempfile::tempdir().unwrap();
        let umu = Umu::resolve_with(&missing_system(dir.path()), dir.path()).unwrap();

        let expected = dir
            .path()
            .join("umu")
            .join(bundled_version())
            .join("umu-run");
        assert_eq!(umu.path, expected);
        assert_eq!(fs::read(&expected).unwrap(), BUNDLED);
        assert_eq!(mode(&expected), 0o755);
        assert_eq!(entries(expected.parent().unwrap()), ["umu-run"]);
    }

    #[test]
    fn second_unpack_reuses_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = unpack(dir.path()).unwrap();
        let before = fs::metadata(&first).unwrap();

        let second = unpack(dir.path()).unwrap();
        let after = fs::metadata(&second).unwrap();
        assert_eq!(first, second);
        // Same inode: the file was not rewritten.
        use std::os::unix::fs::MetadataExt;
        assert_eq!(before.ino(), after.ino());
        assert_eq!(entries(first.parent().unwrap()), ["umu-run"]);
    }

    #[test]
    fn replaces_a_corrupted_or_truncated_copy() {
        let dir = tempfile::tempdir().unwrap();
        let target = unpacked_path(dir.path());
        fs::create_dir_all(target.parent().unwrap()).unwrap();

        let mut corrupted = BUNDLED.to_vec();
        corrupted[100] ^= 0xff;
        for bad in [&corrupted[..], &BUNDLED[..BUNDLED.len() / 2], b""] {
            write_mode(&target, bad, 0o755);
            assert_eq!(unpack(dir.path()).unwrap(), target);
            assert_eq!(fs::read(&target).unwrap(), BUNDLED);
            assert_eq!(mode(&target), 0o755);
            assert_eq!(entries(target.parent().unwrap()), ["umu-run"]);
        }
    }

    #[test]
    fn restores_the_execute_bit() {
        let dir = tempfile::tempdir().unwrap();
        let target = unpack(dir.path()).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(unpack(dir.path()).unwrap(), target);
        assert_eq!(mode(&target), 0o755);
        assert_eq!(fs::read(&target).unwrap(), BUNDLED);
    }

    #[test]
    fn concurrent_unpacks_all_succeed() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let data = data.clone();
                std::thread::spawn(move || unpack(&data).unwrap())
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), unpacked_path(&data));
        }
        let target = unpacked_path(&data);
        assert_eq!(fs::read(&target).unwrap(), BUNDLED);
        assert_eq!(entries(target.parent().unwrap()), ["umu-run"]);
    }

    #[test]
    fn unpack_reports_the_failing_path() {
        let dir = tempfile::tempdir().unwrap();
        // `umu` is a file, so the version directory cannot be created.
        fs::write(dir.path().join("umu"), b"").unwrap();
        match unpack(dir.path()) {
            Err(Error::Unpack { path, .. }) => assert!(path.starts_with(dir.path())),
            other => panic!("expected Unpack, got {other:?}"),
        }
    }

    fn sample_launch(root: &Path) -> Launch {
        Launch {
            exe: root.join("Game Dir").join("Game.exe"),
            args: vec![
                "-launch".to_owned(),
                "two words".to_owned(),
                "--uid=wow_enus".to_owned(),
                String::new(),
            ],
            proton: DEFAULT_PROTON.to_owned(),
            game_id: DEFAULT_GAME_ID.to_owned(),
            prefix: None,
            log: Some(root.join("logs").join("wow.log")),
            options: options::Options::default(),
        }
    }

    #[test]
    fn command_passes_arguments_and_environment_verbatim() {
        let root = Path::new("/games");
        let launch = sample_launch(root);
        let umu = Umu {
            source: UmuSource::System,
            path: PathBuf::from(SYSTEM_UMU_RUN),
        };
        let command = umu.command(&launch);

        assert_eq!(command.get_program(), SYSTEM_UMU_RUN);
        let args: Vec<&OsStr> = command.get_args().collect();
        assert_eq!(
            args,
            [
                OsStr::new("/games/Game Dir/Game.exe"),
                OsStr::new("-launch"),
                OsStr::new("two words"),
                OsStr::new("--uid=wow_enus"),
                OsStr::new(""),
            ]
        );
        let mut envs: Vec<(&OsStr, Option<&OsStr>)> = command.get_envs().collect();
        envs.sort();
        assert_eq!(
            envs,
            [
                (OsStr::new("GAMEID"), Some(OsStr::new("umu-default"))),
                (OsStr::new("PROTONPATH"), Some(OsStr::new("GE-Proton"))),
                (OsStr::new("STORE"), Some(OsStr::new("battlenet"))),
                (OsStr::new("UMU_ID"), Some(OsStr::new("umu-default"))),
            ]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/games/Game Dir")));
    }

    #[test]
    fn launch_options_surround_the_command() {
        let umu = Umu { source: UmuSource::System, path: PathBuf::from(SYSTEM_UMU_RUN) };
        let mut launch = sample_launch(Path::new("/games"));
        launch.args = vec!["-launch".to_owned()];
        let line = "A=1 GAMEID=mine mangohud --dlsym %command% -windowed";
        launch.options = options::Options::parse(line).unwrap();
        let command = umu.command(&launch);
        assert_eq!(command.get_program(), "mangohud");
        let args: Vec<&OsStr> = command.get_args().collect();
        let exe = "/games/Game Dir/Game.exe";
        assert_eq!(args, ["--dlsym", SYSTEM_UMU_RUN, exe, "-launch", "-windowed"]);
        let envs: Vec<_> = command.get_envs().collect();
        for (name, value) in [("A", "1"), ("GAMEID", "mine")] {
            assert!(envs.contains(&(OsStr::new(name), Some(OsStr::new(value)))), "{name}");
        }
    }

    #[test]
    fn a_missing_wrapper_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = sample_launch(dir.path());
        fs::create_dir_all(launch.exe.parent().unwrap()).unwrap();
        fs::write(&launch.exe, "").unwrap();
        launch.options = options::Options::parse("/nowhere/tool %command%").unwrap();
        let umu = Umu { source: UmuSource::System, path: PathBuf::from(SYSTEM_UMU_RUN) };
        let failed = umu.launch(&launch).unwrap_err().to_string();
        assert!(failed.contains("/nowhere/tool"), "{failed}");
    }

    #[test]
    fn command_makes_a_relative_exe_absolute() {
        let umu = Umu {
            source: UmuSource::System,
            path: PathBuf::from(SYSTEM_UMU_RUN),
        };
        let mut launch = sample_launch(Path::new("/games"));
        launch.exe = PathBuf::from("Game.exe");
        let command = umu.command(&launch);

        let here = std::env::current_dir().unwrap();
        assert_eq!(command.get_args().next(), Some(here.join("Game.exe").as_os_str()));
        assert_eq!(command.get_current_dir(), Some(here.as_path()));
    }

    const FAKE_UMU: &str = r#"#!/bin/sh
echo "PROTONPATH=$PROTONPATH"
echo "GAMEID=$GAMEID"
# printf: the echo of dash takes the \ of a Windows path for an escape.
for arg in "$@"; do
    printf 'ARG=[%s]\n' "$arg"
done
printf 'PWD=%s\n' "$(pwd)"
echo "this went to stderr" >&2
exit 3
"#;

    #[test]
    fn launches_through_umu_and_logs_everything() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let fake = root.join("fake-umu-run");
        write_mode(&fake, FAKE_UMU.as_bytes(), 0o755);
        let launch = sample_launch(root);
        fs::create_dir_all(launch.exe.parent().unwrap()).unwrap();
        fs::write(&launch.exe, b"MZ").unwrap();

        let umu = Umu {
            source: UmuSource::System,
            path: fake,
        };
        let status = launch_retrying(&umu, &launch).unwrap().wait().unwrap();
        assert_eq!(status.code(), Some(3));

        let mut log = String::new();
        File::open(launch.log.as_ref().unwrap())
            .unwrap()
            .read_to_string(&mut log)
            .unwrap();
        let exe_dir = launch.exe.parent().unwrap().canonicalize().unwrap();
        let expected = [
            "PROTONPATH=GE-Proton".to_owned(),
            "GAMEID=umu-default".to_owned(),
            format!("ARG=[{}]", launch.exe.display()),
            "ARG=[-launch]".to_owned(),
            "ARG=[two words]".to_owned(),
            "ARG=[--uid=wow_enus]".to_owned(),
            "ARG=[]".to_owned(),
            format!("PWD={}", exe_dir.display()),
            "this went to stderr".to_owned(),
        ];
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines, expected, "log was:\n{log}");
    }

    #[test]
    fn the_registry_is_imported_by_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let fake = root.join("fake-umu-run");
        write_mode(&fake, FAKE_UMU.as_bytes(), 0o755);
        let umu = Umu { source: UmuSource::System, path: fake };
        let (launch, file) = (sample_launch(root), root.join("x/a.reg"));
        // Another test may hold the new program open for a moment.
        while let Err(Error::Spawn { source, .. }) = umu.import_registry(&launch, "é", &file) {
            assert_eq!(source.kind(), io::ErrorKind::ExecutableFileBusy);
        }
        assert_eq!(fs::read(&file).unwrap(), [0xff, 0xfe, 0xe9, 0]);
        let log = fs::read_to_string(launch.log.unwrap()).unwrap();
        assert!(log.contains("ARG=[regedit.exe]\nARG=[/S]\nARG=[Z:\\"), "{log}");
    }

    #[test]
    fn launch_truncates_an_old_log() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let fake = root.join("fake-umu-run");
        write_mode(&fake, b"#!/bin/sh\necho new\n", 0o755);
        let launch = sample_launch(root);
        fs::create_dir_all(launch.exe.parent().unwrap()).unwrap();
        fs::write(&launch.exe, b"MZ").unwrap();
        let log = launch.log.clone().unwrap();
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "old output that is longer\n").unwrap();

        let umu = Umu {
            source: UmuSource::System,
            path: fake,
        };
        assert!(launch_retrying(&umu, &launch).unwrap().wait().unwrap().success());
        assert_eq!(fs::read_to_string(&log).unwrap(), "new\n");
    }

    #[test]
    fn launch_rejects_a_missing_exe() {
        let dir = tempfile::tempdir().unwrap();
        let launch = sample_launch(dir.path());
        let umu = Umu {
            source: UmuSource::System,
            path: PathBuf::from("/bin/true"),
        };
        match umu.launch(&launch) {
            Err(Error::ExeMissing(path)) => assert_eq!(path, launch.exe),
            other => panic!("expected ExeMissing, got {other:?}"),
        }
    }

    #[test]
    fn bundled_launch_needs_python() {
        let dir = tempfile::tempdir().unwrap();
        let launch = sample_launch(dir.path());
        fs::create_dir_all(launch.exe.parent().unwrap()).unwrap();
        fs::write(&launch.exe, b"MZ").unwrap();
        let empty_bin = dir.path().join("bin");
        fs::create_dir(&empty_bin).unwrap();

        let umu = Umu {
            source: UmuSource::Bundled,
            path: dir.path().join("umu-run"),
        };
        let path = empty_bin.into_os_string();
        assert!(matches!(
            umu.launch_with_path(&launch, Some(&path)),
            Err(Error::PythonMissing)
        ));
        assert!(matches!(
            umu.launch_with_path(&launch, None),
            Err(Error::PythonMissing)
        ));
    }

    #[test]
    fn finds_only_executable_files_in_path() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        let third = dir.path().join("third");
        for d in [&first, &second, &third] {
            fs::create_dir(d).unwrap();
        }
        write_mode(&first.join("python3"), b"", 0o644);
        fs::create_dir(second.join("python3")).unwrap();
        write_mode(&third.join("python3"), b"", 0o755);

        let path = std::env::join_paths([&first, &second, &third]).unwrap();
        assert_eq!(find_in_path("python3", Some(&path)), Some(third.join("python3")));

        let without = std::env::join_paths([&first, &second]).unwrap();
        assert_eq!(find_in_path("python3", Some(&without)), None);
        assert_eq!(find_in_path("python3", Some(OsStr::new(""))), None);
    }

    #[test]
    fn spawn_failure_names_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let mut launch = sample_launch(dir.path());
        launch.log = None;
        fs::create_dir_all(launch.exe.parent().unwrap()).unwrap();
        fs::write(&launch.exe, b"MZ").unwrap();
        let program = dir.path().join("missing-umu-run");
        let umu = Umu {
            source: UmuSource::System,
            path: program.clone(),
        };
        match umu.launch(&launch) {
            Err(Error::Spawn { program: p, .. }) => assert_eq!(p, program),
            other => panic!("expected Spawn, got {other:?}"),
        }
    }
}
