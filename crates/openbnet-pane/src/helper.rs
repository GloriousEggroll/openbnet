// SPDX-License-Identifier: GPL-3.0-or-later
//! The `openbnet-webpane` helper program: finding it, starting it, writing
//! to it, and making sure it never outlives its [`crate::Pane`].

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use crate::Error;
use crate::wire;

/// Names the helper program, overriding the search.
pub const WEBPANE_VARIABLE: &str = "OPENBNET_WEBPANE";

/// The helper's file name.
pub const WEBPANE_PROGRAM: &str = "openbnet-webpane";

/// How long a helper that was asked to close gets to do so.
const GRACE: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(20);

/// How much of the helper's standard error is kept for a message.
const STDERR_LINES: usize = 4;
const STDERR_LINE_BYTES: usize = 300;

/// Finds the helper: the program [`WEBPANE_VARIABLE`] names (and then only
/// that one; an empty value counts as unset), else next to the running
/// program or one directory up (where Cargo puts it relative to examples
/// and tests), else `../libexec/openbnet/` relative to the running program,
/// else on `PATH`.
pub(crate) fn find(
    variable: Option<&OsStr>,
    current_exe: Option<&Path>,
    path: Option<&OsStr>,
) -> Result<PathBuf, Error> {
    if let Some(value) = variable.filter(|value| !value.is_empty()) {
        let program = PathBuf::from(value);
        return if is_executable_file(&program) {
            Ok(program)
        } else {
            let reason = io::Error::new(io::ErrorKind::NotFound, "no executable file there");
            Err(Error::Launch { program, source: reason })
        };
    }
    let directory = current_exe.and_then(Path::parent);
    let up = directory.and_then(Path::parent);
    let mut places = Vec::new();
    places.extend(directory.map(Path::to_path_buf));
    places.extend(up.map(Path::to_path_buf));
    places.extend(up.map(|up| up.join("libexec/openbnet")));
    if let Some(path) = path {
        // An empty entry would mean the current directory.
        places.extend(std::env::split_paths(path).filter(|entry| entry.is_absolute()));
    }
    places
        .into_iter()
        .map(|place| place.join(WEBPANE_PROGRAM))
        .find(|candidate| is_executable_file(candidate))
        .ok_or(Error::NotInstalled)
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// The helper, in a process group of its own. The group is what gets
/// killed, because the web engine starts processes too. The leader stays
/// unreaped until then, so the group id cannot come to name anyone else.
pub(crate) struct Process(Child);

pub(crate) struct Pipes {
    pub(crate) stdin: ChildStdin,
    pub(crate) stdout: ChildStdout,
    pub(crate) stderr: ChildStderr,
}

impl Process {
    pub(crate) fn spawn(program: &Path, frames: &OwnedFd) -> Result<(Process, Pipes), Error> {
        let fd = frames.as_raw_fd();
        let mut command = Command::new(program);
        command
            .arg("--frames")
            .arg(fd.to_string())
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Either would undo something the pane promises: the first two open
        // the inspector to other programs, the last one speaks for itself.
        for name in [
            "WEBKIT_INSPECTOR_SERVER",
            "WEBKIT_INSPECTOR_HTTP_SERVER",
            "WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS",
        ] {
            command.env_remove(name);
        }
        // SAFETY: runs between fork and exec, where only async-signal-safe
        // calls are allowed; fcntl is one, and nothing here allocates. It
        // makes this one descriptor survive the exec, in the child only, so
        // that a game started at the same moment does not inherit it.
        unsafe {
            command.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        let mut child = command
            .spawn()
            .map_err(|source| Error::Launch { program: program.to_path_buf(), source })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            unreachable!("all three streams were asked to be piped");
        };
        Ok((Process(child), Pipes { stdin, stdout, stderr }))
    }

    pub(crate) fn id(&self) -> u32 {
        self.0.id()
    }

    /// Whether the helper has exited, without reaping it.
    fn has_exited(&self) -> bool {
        // SAFETY: siginfo_t is plain data, for which all zeroes is valid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        // SAFETY: waitid only writes into `info`. WNOWAIT leaves the child
        // waitable, so `Child::wait` still reaps it later.
        let result = unsafe { libc::waitid(libc::P_PID, self.0.id(), &mut info, flags) };
        // With WNOHANG and nothing exited yet, si_pid stays zero.
        // SAFETY: waitid filled in a SIGCHLD record, which has si_pid.
        result != 0 || unsafe { info.si_pid() != 0 }
    }

    /// Gives the helper [`GRACE`] to exit, then kills what is left.
    pub(crate) fn finish(mut self) {
        let deadline = Instant::now() + GRACE;
        while !self.has_exited() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
        self.kill();
    }

    fn kill(&mut self) {
        // SAFETY: plain system call. The group id is our unreaped child's
        // pid (process_group(0)), so it cannot name anyone else's group.
        unsafe { libc::killpg(self.0.id() as libc::pid_t, libc::SIGKILL) };
        let _ = self.0.wait();
    }
}

/// Commands on their way to the helper. A thread does the writing, so a
/// helper that stopped reading cannot hang the launcher's window, and input
/// that piled up in the meantime is merged.
#[derive(Clone)]
pub(crate) struct Outbox(Arc<(Mutex<Queue>, Condvar)>);

#[derive(Default)]
struct Queue {
    commands: VecDeque<wire::Command>,
    closed: bool,
}

impl Outbox {
    pub(crate) fn start(mut stdin: ChildStdin) -> Outbox {
        let outbox = Outbox(Arc::default());
        let shared = outbox.clone();
        thread::spawn(move || {
            while let Some(command) = shared.next() {
                let close = matches!(command, wire::Command::Close);
                if stdin.write_all(&wire::encode(&command)).is_err() || close {
                    break;
                }
            }
            shared.lock().closed = true;
            // Dropping `stdin` here is the helper's signal to exit.
        });
        outbox
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.0.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next(&self) -> Option<wire::Command> {
        let queue = self.lock();
        let waiting = |queue: &mut Queue| queue.commands.is_empty() && !queue.closed;
        let mut queue =
            self.0.1.wait_while(queue, waiting).unwrap_or_else(|poisoned| poisoned.into_inner());
        queue.commands.pop_front()
    }

    pub(crate) fn push(&self, command: wire::Command) {
        let mut queue = self.lock();
        if queue.closed {
            return;
        }
        if let Some(last) = queue.commands.back_mut()
            && merge(last, &command)
        {
            return;
        }
        queue.commands.push_back(command);
        self.0.1.notify_one();
    }
}

/// Folds `new` into the command before it if the two amount to one.
fn merge(last: &mut wire::Command, new: &wire::Command) -> bool {
    use wire::Command::{Move, Resize, Scroll};
    match (last, new) {
        (last @ Move { .. }, Move { .. }) | (last @ Resize { .. }, Resize { .. }) => {
            *last = new.clone();
            true
        }
        (
            Scroll { x, y, dx, dy, precise, stop: false, mods },
            Scroll { x: x2, y: y2, dx: dx2, dy: dy2, precise: p2, stop: false, mods: m2 },
        ) if precise == p2 && mods == m2 => {
            (*x, *y) = (*x2, *y2);
            *dx += dx2;
            *dy += dy2;
            true
        }
        _ => false,
    }
}

/// Calls `each` with every message until the helper's output ends.
pub(crate) fn read_messages(stdout: ChildStdout, mut each: impl FnMut(wire::Message)) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if let Some(message) = wire::decode(&line) {
            each(message);
        }
    }
}

/// Reads the helper's standard error to its end and returns the last lines.
/// It has to be drained anyway, or a chatty web engine would block on it.
pub(crate) fn last_words(stderr: ChildStderr, echo: bool) -> String {
    let mut lines: VecDeque<String> = VecDeque::new();
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        // Bounded even for a line that never ends.
        let mut limited = (&mut reader).take(64 * 1024);
        match limited.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        line.truncate(STDERR_LINE_BYTES);
        let text: String = String::from_utf8_lossy(&line)
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if echo {
            eprintln!("{text}");
        }
        if lines.len() == STDERR_LINES {
            lines.pop_front();
        }
        lines.push_back(text.to_owned());
    }
    Vec::from(lines).join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::Command;

    fn program(path: &Path, mode: u32) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        path.to_path_buf()
    }

    #[test]
    fn finds_the_helper() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let exe = program(&root.join("bin/openbnet"), 0o755);
        let elsewhere = root.join("elsewhere");
        let find = |variable: Option<&Path>| {
            find(variable.map(Path::as_os_str), Some(&exe), Some(elsewhere.as_os_str()))
        };
        assert!(matches!(find(None), Err(Error::NotInstalled)));

        // From the last place looked at to the first.
        for place in ["elsewhere", "libexec/openbnet", ".", "bin"] {
            let helper = program(&root.join(place).join(WEBPANE_PROGRAM), 0o755);
            let found = find(None).unwrap().canonicalize().unwrap();
            assert_eq!(found, helper.canonicalize().unwrap());
        }
        let chosen = program(&root.join("own/pane"), 0o755);
        assert_eq!(find(Some(&chosen)).unwrap(), chosen);
        assert!(find(Some(Path::new(""))).unwrap().starts_with(root.join("bin")));

        // A wrong choice is an error, not a reason to look elsewhere.
        for bad in [program(&root.join("own/plain"), 0o644), root.join("missing"), root.into()] {
            assert!(matches!(find(Some(&bad)), Err(Error::Launch { .. })), "{bad:?}");
        }
    }

    #[test]
    fn waiting_input_is_merged() {
        let outbox = Outbox(Arc::default());
        let at = |x| Command::Move { x, y: 0.0, mods: 0 };
        let wheel = |dy, stop| Command::Scroll {
            x: 1.0,
            y: 1.0,
            dx: 0.0,
            dy,
            precise: false,
            stop,
            mods: 0,
        };
        for command in [
            at(1.0),
            at(2.0),
            Command::Leave,
            at(3.0),
            wheel(1.0, false),
            wheel(2.0, false),
            wheel(0.0, true),
            wheel(4.0, false),
        ] {
            outbox.push(command);
        }
        let queue = outbox.lock();
        let expected = [
            at(2.0),
            Command::Leave,
            at(3.0),
            wheel(3.0, false),
            wheel(0.0, true),
            wheel(4.0, false),
        ];
        assert!(queue.commands.iter().eq(expected.iter()));
    }
}
