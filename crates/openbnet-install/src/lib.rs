// SPDX-License-Identifier: GPL-3.0-or-later
//! Installs and updates games from the publisher's public content servers.
//!
//! A [`Job`] brings a folder to the current build of a product. Installing,
//! updating and continuing after a pause are the same thing: what is already
//! there and intact is kept, the rest is downloaded.

use std::collections::BTreeMap;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use openbnet_core::ribbit::Region;
use openbnet_core::transport::Transport;

mod build_info;
pub mod classic;
mod disk;
mod job;
mod plan;
mod pool;
mod progress;
mod record;
pub mod remove;

pub use disk::free_space;
pub use job::{game_size, mend, pack_sizes, tidy};
pub use progress::{Progress, State};
pub use record::{complete, identifier};

use progress::Counters;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Content(#[from] openbnet_tact::Error),
    #[error("The publisher's files for this version are incomplete.")]
    Incomplete,
    #[error("{0} is running. Close it first.")]
    InUse(String),
    #[error("There is not enough space: {needed} are needed, {free} are free.")]
    Space { needed: String, free: String },
    #[error("Could not write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    /// By [`Job::pause`].
    #[error("stopped")]
    Stopped,
}

impl Error {
    fn write(path: &Path, source: io::Error) -> Error {
        Error::Write { path: path.to_owned(), source }
    }
}

impl From<openbnet_core::Error> for Error {
    fn from(error: openbnet_core::Error) -> Error {
        Error::Content(error.into())
    }
}

/// What to install, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// Product code.
    pub product: String,
    pub region: Region,
    /// The installation's folder, which need not exist yet. For products
    /// that share a folder, the shared one.
    pub root: PathBuf,
    /// Such as `enUS`. An existing installation keeps its own.
    pub locale: String,
    /// The languages to change an existing installation to.
    pub languages: Option<openbnet_core::install::Languages>,
    /// Tags of optional parts, and whether they are to be there. An existing
    /// installation keeps its own without this.
    pub packs: Option<BTreeMap<String, bool>>,
    /// Only downloads what the publisher offers ahead of a release, for an
    /// existing installation. The game stays as it is, and the update to
    /// that build finds its files already there.
    pub ahead: bool,
}

/// An install or update that is running in the background.
pub struct Job {
    counters: Arc<Counters>,
}

impl Job {
    pub fn start(order: Order, transport: Arc<dyn Transport>) -> Job {
        let counters = Arc::new(Counters::new());
        let counted = Arc::clone(&counters);
        AT_WORK.fetch_add(1, Ordering::SeqCst);
        // On its own: dropping the job stops it soon, but does not wait.
        thread::spawn(move || {
            // A panic must not leave a download that never ends.
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                match openbnet_core::classic::find(&order.product) {
                    Some(game) => classic::run(game, &order, &*transport, &counted),
                    None => job::run(&order, &*transport, &counted),
                }
            }));
            counted.set(match outcome {
                Ok(Ok(())) => State::Done,
                Ok(Err(Error::Stopped)) => State::Paused,
                // What was cut short is no failure.
                Ok(Err(Error::Content(_))) if counted.is_stopped() => State::Paused,
                Ok(Err(error)) => State::Failed(error.to_string()),
                Err(_) => State::Failed("openbnet made a mistake while installing.".to_owned()),
            });
            AT_WORK.fetch_sub(1, Ordering::SeqCst);
        });
        Job { counters }
    }

    pub fn progress(&self) -> Progress {
        self.counters.look()
    }

    /// Stops soon; [`Progress::state`] says when. Continue with a new job
    /// for the same order.
    pub fn pause(&self) {
        self.counters.stop();
    }
}

static AT_WORK: AtomicUsize = AtomicUsize::new(0);

/// Waits for paused and dropped jobs to save what they have, so that any
/// client can go on from there. For the end of the program.
pub fn wait_for_jobs(longest: Duration) {
    let end = Instant::now() + longest;
    while AT_WORK.load(Ordering::SeqCst) > 0 && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.counters.stop();
    }
}

#[cfg(test)]
mod tests {
    use openbnet_core::ribbit::{Ribbit, VersionRecord};
    use openbnet_core::transport::MemoryTransport;

    use super::*;

    pub fn version_from(table: &str) -> VersionRecord {
        let url = "https://us.version.battle.net/v2/products/demo/versions";
        let transport = MemoryTransport::new().with(url, table);
        Ribbit::new(transport, Region::Us).version("demo").unwrap()
    }
}
