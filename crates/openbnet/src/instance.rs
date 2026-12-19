// SPDX-License-Identifier: GPL-3.0-or-later
//! One openbnet at a time, as with the official client: a second start asks
//! the first to show its window and ends. Two would sign the same account in
//! twice, and each sign-in ends the other's session.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use iced::Subscription;

/// What a second start says to the first.
const SHOW: &[u8] = b"show\n";

/// Where the running openbnet listens: the user's runtime folder, which
/// only they can reach.
fn address() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join("openbnet.socket"))
}

/// The running openbnet's listener, taken by [`asks`].
static LISTENER: Mutex<Option<UnixListener>> = Mutex::new(None);

/// Whether the address is this openbnet's, not that of one before it.
static OWNS: AtomicBool = AtomicBool::new(false);

/// Whether this openbnet may run. If another runs, it is asked to show
/// itself, and this one should end; unless `several` may run at once.
pub fn claim(several: bool) -> bool {
    let Some(address) = address() else { return true };
    if let Ok(mut running) = UnixStream::connect(&address) {
        if several {
            return true;
        }
        let _ = running.write_all(SHOW);
        return false;
    }
    // Nothing answers: any file there is left from an openbnet that ended.
    let _ = std::fs::remove_file(&address);
    match UnixListener::bind(&address) {
        Ok(listener) => {
            OWNS.store(true, Ordering::Relaxed);
            *LISTENER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(listener);
        }
        Err(error) => eprintln!("openbnet: cannot listen for a second start: {error}"),
    }
    true
}

/// Each time another start asks this openbnet to show itself.
pub fn asks() -> Subscription<()> {
    Subscription::run(|| {
        iced::stream::channel(1, async move |mut asked: mpsc::Sender<()>| {
            let listener = LISTENER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
            let Some(listener) = listener else { return };
            let (sender, mut receiver) = mpsc::unbounded();
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut said = [0; 16];
                    let read = stream.read(&mut said).unwrap_or(0);
                    if said[..read].starts_with(SHOW) && sender.unbounded_send(()).is_err() {
                        break;
                    }
                }
            });
            while receiver.next().await.is_some() {
                let _ = asked.send(()).await;
            }
        })
    })
}

/// Takes the listening address away when openbnet ends.
pub fn release() {
    if OWNS.load(Ordering::Relaxed)
        && let Some(address) = address()
    {
        let _ = std::fs::remove_file(address);
    }
}
