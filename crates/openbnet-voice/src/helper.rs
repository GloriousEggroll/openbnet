// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding and starting the helper, from the launcher's side.

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::thread;

use crate::wire::{self, Command, Event};

/// Names the helper program, overriding the search.
pub const VARIABLE: &str = "OPENBNET_VOICE";
pub const PROGRAM: &str = "openbnet-voice";

/// The helper running. It ends when this is dropped, leaving the channel.
pub struct Helper {
    /// `None` once it is ending.
    stdin: Option<ChildStdin>,
    child: Option<Child>,
}

impl std::fmt::Debug for Helper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Helper")
    }
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The helper: the one the variable names, or else next to the running
/// program, one directory up, in `../libexec/openbnet/`, or on `PATH`.
fn find(variable: Option<&OsStr>, exe: Option<&Path>, path: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(named) = variable.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(named)).filter(|named| is_program(named));
    }
    let directory = exe.and_then(Path::parent);
    let up = directory.and_then(Path::parent);
    let mut places: Vec<PathBuf> = directory.into_iter().chain(up).map(Path::to_path_buf).collect();
    places.extend(up.map(|up| up.join("libexec/openbnet")));
    // An empty entry would mean the current directory.
    places.extend(path.into_iter().flat_map(std::env::split_paths).filter(|dir| dir.is_absolute()));
    places.into_iter().map(|place| place.join(PROGRAM)).find(|program| is_program(program))
}

impl Helper {
    /// Starts the helper with `library`. `each` is told what it tells, on a
    /// thread of its own, and `None` once it has ended.
    pub fn start(
        library: &Path,
        mut each: impl FnMut(Option<Event>) + Send + 'static,
    ) -> std::io::Result<Helper> {
        let exe = std::env::current_exe().ok();
        let program = find(
            std::env::var_os(VARIABLE).as_deref(),
            exe.as_deref(),
            std::env::var_os("PATH").as_deref(),
        )
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, format!("{PROGRAM} is not installed"))
        })?;
        let mut command = Process::new(program);
        command.arg(library).stdin(Stdio::piped()).stdout(Stdio::piped()).process_group(0);
        let mut child = command.spawn()?;
        let stdout = child.stdout.take().expect("asked to be piped");
        let stdin = child.stdin.take();
        thread::spawn(move || {
            for line in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
                if let Ok(event) = serde_json::from_slice(&line) {
                    each(Some(event));
                }
            }
            each(None);
        });
        Ok(Helper { stdin, child: Some(child) })
    }

    /// Asks something of it; whether it still listens.
    pub fn send(&mut self, command: &Command) -> bool {
        self.stdin.as_mut().is_some_and(|stdin| stdin.write_all(&wire::line(command)).is_ok())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The end of its input is its sign to leave and end; it sees to it
        // itself that this does not take long.
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            thread::spawn(move || child.wait());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_looked_for_beside_the_program_first() {
        let root = tempfile::tempdir().unwrap();
        let make = |place: &str| {
            let path = root.path().join(place).join(PROGRAM);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let exe = root.path().join("bin/openbattlenet");
        let on_path = root.path().join("path");
        let look = || find(None, Some(&exe), Some(on_path.as_os_str()));
        assert_eq!(look(), None);
        for place in ["path", "libexec/openbnet", "bin"] {
            let made = make(place);
            assert_eq!(look(), Some(made));
        }
        let missing = root.path().join("missing");
        assert_eq!(find(Some(missing.as_os_str()), Some(&exe), None), None);
    }
}
