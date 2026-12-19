// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs Vivox's library for the launcher, which starts this program with
//! the library's path for a voice call, asks with lines on standard input,
//! and reads what happens from standard output. It ends with its input, or
//! when no channel was joined for a while.
//!
//! The library has a text form (XML) of everything it is asked and tells,
//! which is all that is used here: so none of its header files are needed,
//! nor copied. What it is asked and answers holds passwords, so none of it
//! is ever printed.

mod engine;
mod sdk;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use openbnet_voice::library;
use openbnet_voice::wire::{self, Command, Event};

/// How long the voice service stays signed in to with no channel joined:
/// one joins another often right after leaving one.
const IDLE: Duration = Duration::from_secs(60);
/// How often the library is asked for what happened.
const TURN: Duration = Duration::from_millis(20);
/// How long leaving may take.
const GRACE: Duration = Duration::from_secs(4);

/// Where the launcher listens. The library may print what it likes to the
/// standard streams, which go nowhere from here on.
fn take_stdout() -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    let nowhere = std::fs::OpenOptions::new().write(true).open("/dev/null")?;
    use std::os::fd::AsRawFd;
    // SAFETY: plain system calls on this process's own descriptors, before
    // any thread is started; the copy is owned by the file made of it.
    unsafe {
        let copy = libc::fcntl(libc::STDOUT_FILENO, libc::F_DUPFD_CLOEXEC, 3);
        if copy < 0 {
            return Err(std::io::Error::last_os_error());
        }
        libc::dup2(nowhere.as_raw_fd(), libc::STDOUT_FILENO);
        libc::dup2(nowhere.as_raw_fd(), libc::STDERR_FILENO);
        Ok(std::fs::File::from_raw_fd(copy))
    }
}

fn main() {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("openbnet-voice is started by OpenBattlenet, not by hand.");
        std::process::exit(2);
    };
    let mut out = match take_stdout() {
        Ok(out) => out,
        Err(error) => {
            eprintln!("openbnet-voice: {error}");
            std::process::exit(1);
        }
    };
    let mut tell = move |event: Event| out.write_all(&wire::line(&event)).is_ok();
    let path = Path::new(&path);
    let loaded = match library::is_genuine(path) {
        Ok(true) => sdk::Sdk::load(path),
        Ok(false) => Err("it is not the library that openbnet knows".to_owned()),
        Err(error) => Err(error.to_string()),
    };
    let sdk = match loaded {
        Ok(sdk) => sdk,
        Err(why) => {
            tell(Event::Unusable { why });
            std::process::exit(1);
        }
    };

    let (sender, commands) = channel::<Command>();
    std::thread::spawn(move || {
        for line in BufReader::new(std::io::stdin()).split(b'\n').map_while(Result::ok) {
            if let Ok(command) = serde_json::from_slice(&line)
                && sender.send(command).is_err()
            {
                break;
            }
        }
    });

    let mut engine = engine::Engine::default();
    let mut busy = Instant::now();
    loop {
        let mut asked = Vec::new();
        match commands.recv_timeout(TURN) {
            Ok(command) => asked.extend(engine.command(command)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        while let Some(message) = sdk.message() {
            asked.extend(engine.message(&message));
        }
        // What is asked may fail at once, which may ask something else.
        while !asked.is_empty() {
            let refused: Vec<String> =
                asked.drain(..).filter(|request| !sdk.ask(&request.xml())).map(|r| r.id).collect();
            for id in refused {
                asked.extend(engine.answered(&id, engine::NOT_TAKEN));
            }
        }
        for event in engine.take_events() {
            if !tell(event) {
                break;
            }
        }
        if engine.is_busy() {
            busy = Instant::now();
        } else if busy.elapsed() >= IDLE {
            break;
        }
    }

    // Says goodbye, but not for long.
    std::thread::spawn(|| {
        std::thread::sleep(GRACE);
        std::process::exit(0);
    });
    for request in engine.goodbye() {
        sdk.ask(&request.xml());
    }
    let until = Instant::now() + GRACE / 2;
    while Instant::now() < until && !engine.is_gone() {
        while let Some(message) = sdk.message() {
            let _ = engine.message(&message);
        }
        std::thread::sleep(TURN);
    }
    sdk.end();
    std::process::exit(0);
}
