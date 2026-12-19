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
use openbnet_core::ribbit::is_valid_product;

/// What a second start says to the first.
const SHOW: &[u8] = b"show\n";
/// And when it was started to play a game, whose product code follows.
const PLAY: &str = "play ";

/// The product of `--play <product>`, which a game's desktop icon has.
pub fn wanted() -> Option<String> {
    let mut arguments = std::env::args().skip_while(|argument| argument != "--play").skip(1);
    arguments.next().filter(|product| is_valid_product(product))
}

/// What another start asks for: only to show the window, or also to play.
fn request(said: &[u8]) -> Option<Option<String>> {
    if said.starts_with(SHOW) {
        return Some(None);
    }
    let product = std::str::from_utf8(said).ok()?.strip_prefix(PLAY)?.strip_suffix('\n')?;
    is_valid_product(product).then(|| Some(product.to_owned()))
}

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
/// itself, and this one should end; unless `several` may run at once. One
/// started to `play` a game always leaves that to the running one.
pub fn claim(several: bool, play: Option<&str>) -> bool {
    let Some(address) = address() else { return true };
    if let Ok(mut running) = UnixStream::connect(&address) {
        let said = match play {
            Some(product) => format!("{PLAY}{product}\n").into_bytes(),
            None if several => return true,
            None => SHOW.to_vec(),
        };
        let _ = running.write_all(&said);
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

/// Each time another start asks this openbnet to show itself, or to play a
/// game.
pub fn asks() -> Subscription<Option<String>> {
    Subscription::run(|| {
        iced::stream::channel(1, async move |mut asked: mpsc::Sender<Option<String>>| {
            let listener = LISTENER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
            let Some(listener) = listener else { return };
            let (sender, mut receiver) = mpsc::unbounded();
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut said = [0; 80];
                    let read = stream.read(&mut said).unwrap_or(0);
                    let Some(request) = request(&said[..read]) else { continue };
                    if sender.unbounded_send(request).is_err() {
                        break;
                    }
                }
            });
            while let Some(request) = receiver.next().await {
                let _ = asked.send(request).await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_start_shows_the_window_or_plays() {
        assert_eq!(request(SHOW), Some(None));
        assert_eq!(request(b"play fenris\n"), Some(Some("fenris".to_owned())));
        assert_eq!(request(b"play ../x\n"), None);
        assert_eq!(request(b"play fen"), None);
        assert_eq!(request(b""), None);
    }
}
