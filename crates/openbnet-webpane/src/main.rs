// SPDX-License-Identifier: GPL-3.0-or-later
//! openbnet's web pane: one page, rendered off screen with WPE WebKit.
//!
//! The launcher starts this program, sends it commands and input over
//! standard input, and shows the frames it leaves in shared memory. The
//! protocol is specified in `openbnet-pane`'s `wire` module. It is a
//! separate program so that the web engine is not linked into the launcher
//! and cannot take it down.

mod platform;
mod view;

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::process::ExitCode;
use std::sync::OnceLock;

use openbnet_pane::shm::Writer;
use openbnet_pane::wire::{self, Command, Message};

const USAGE: &str = "usage: openbnet-webpane --frames FD (started by openbnet)";

/// Where messages go: what was standard output when the program started.
static OUTPUT: OnceLock<File> = OnceLock::new();

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let fd = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--frames", fd] => fd.parse::<i32>().ok().filter(|&fd| fd > 2),
        ["--help" | "-h"] => {
            eprintln!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => None,
    };
    let Some(fd) = fd else {
        eprintln!("openbnet-webpane: wrong arguments\n{USAGE}");
        return ExitCode::from(2);
    };
    let writer = match adopt_memory(fd).and_then(Writer::new) {
        Ok(writer) => writer,
        Err(e) => {
            eprintln!("openbnet-webpane: no shared memory: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = keep_output() {
        eprintln!("openbnet-webpane: cannot set up standard output: {e}");
        return ExitCode::FAILURE;
    }

    let mut input = BufReader::new(std::io::stdin());
    let mut line = Vec::new();
    let opened = input.read_until(b'\n', &mut line).is_ok();
    let Some(open @ Command::Open { .. }) = opened.then(|| wire::decode(&line)).flatten() else {
        eprintln!("openbnet-webpane: the first command has to be \"open\"");
        return ExitCode::from(2);
    };
    // It may hold cookies.
    line.fill(0);

    glib::set_prgname(Some("openbnet-webpane"));
    glib::set_application_name("openbnet");
    let main_loop = glib::MainLoop::new(None, false);
    if let Err(e) = view::open(writer, open, &main_loop) {
        eprintln!("openbnet-webpane: {e}");
        return ExitCode::FAILURE;
    }
    std::thread::spawn(move || read_commands(input));
    main_loop.run();
    view::shut();
    ExitCode::SUCCESS
}

/// Takes over the descriptor the launcher left open for this program.
fn adopt_memory(fd: i32) -> std::io::Result<OwnedFd> {
    // SAFETY: the descriptor was inherited for this purpose and nothing
    // else in the program, which has only just started, uses it. If the
    // number is wrong, the first use fails and the program ends.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // The web engine's own processes have no business with it.
    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
    Ok(fd)
}

/// Keeps standard output for messages alone. The processes the web engine
/// starts inherit descriptor 1; pointing that at standard error means that
/// one that runs a page's code cannot speak for this program.
fn keep_output() -> std::io::Result<()> {
    let output = rustix::io::fcntl_dupfd_cloexec(rustix::stdio::stdout(), 3)?;
    rustix::stdio::dup2_stdout(rustix::stdio::stderr())?;
    let _ = OUTPUT.set(File::from(output));
    Ok(())
}

fn read_commands(input: BufReader<std::io::Stdin>) {
    let context = glib::MainContext::default();
    for line in input.split(b'\n') {
        let Ok(line) = line else { break };
        match wire::decode::<Command>(&line) {
            // Ahead of the web engine's own work, so that input does not
            // wait for a busy page's messages.
            Some(command) => {
                context.invoke_with_priority(glib::Priority::HIGH, move || view::handle(command));
            }
            None => eprintln!("openbnet-webpane: skipped a command it does not know"),
        }
    }
    // The launcher is gone, and the page with it.
    context.invoke(view::quit);
}

/// Writes one message. If the launcher stopped reading there is nobody left
/// to show a page to.
pub fn send(message: &Message) {
    let Some(mut output) = OUTPUT.get() else { return };
    if output.write_all(&wire::encode(message)).is_err() {
        std::process::exit(1);
    }
}
