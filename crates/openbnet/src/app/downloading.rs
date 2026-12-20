// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Downloads as the window knows it: what starts by itself and
//! when, looking for games on this computer, and their desktop icons.

use std::path::PathBuf;

use iced::Task;
use openbnet_core::classic;

use super::{App, Message, about, unix_now};
use crate::backend;
use crate::downloads::{Entry, Kind, Saved};
use crate::model::{Installed, Launching, Live, Press, Tone};
use crate::scan::{self, Found};
use crate::settings::{AutoUpdates, DownloadSettings, OwnUpdates};
use crate::{clock, desktop_icon, installer, notify, updates};

/// A game counts as recently played for this long, in seconds.
const RECENTLY: u64 = 30 * 24 * 60 * 60;
/// Digits of a limit in KB/s: up to 10 GB/s.
const DIGITS: usize = 7;

/// A change under Settings › Downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Scan(bool),
    Icons(bool),
    MenuIcons(bool),
    PauseInGame(bool),
    Notify(bool),
    Updates(AutoUpdates),
    /// What one game does by itself.
    Own(&'static str, OwnUpdates),
    Limit(bool),
    LimitRate(String),
    AheadLimit(bool),
    AheadRate(String),
    Hours(bool),
    /// The end rather than the begin, and by how many hours.
    Hour(bool, i16),
}

#[derive(Debug, Clone)]
pub enum Event {
    Change(Change),
    ChooseFolder,
    /// `None` when the folder dialog was cancelled.
    FolderChosen(Option<PathBuf>),
    /// "Scan for Games", with its dialog.
    Scan,
    CloseScan,
    /// "Did we miss one?"
    Locate,
    Located(Option<PathBuf>, Option<Found>),
    /// `asked`: the user wanted to see it.
    Scanned { asked: bool, found: Vec<Found> },
    /// A build that the publisher offers ahead of its release.
    Ahead { product: String, build: Option<String> },
    /// Looks for updates while the window is in the system tray.
    Check,
}

/// "Scan for Games", over the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanDialog {
    Searching,
    Done,
}

fn rate(typed: &str) -> Option<u32> {
    let digits: String = typed.chars().filter(char::is_ascii_digit).take(DIGITS).collect();
    digits.parse().ok()
}

impl App {
    pub(super) fn downloading(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Change(change) => self.change_downloading(change),
            Event::ChooseFolder => self.ask_for_folder(
                t!("Default install directory").to_owned(),
                Some(self.games_folder()),
                |folder| Message::Downloading(Event::FolderChosen(folder)),
            ),
            Event::FolderChosen(folder) => {
                self.locating = false;
                let Some(folder) = folder else { return Task::none() };
                self.settings.downloading.folder = Some(folder);
                self.saved_changes()
            }
            Event::Scan => {
                if self.scan_dialog == Some(ScanDialog::Searching) {
                    return Task::none();
                }
                self.scan_dialog = Some(ScanDialog::Searching);
                self.scan(true)
            }
            Event::CloseScan => {
                self.scan_dialog = None;
                Task::none()
            }
            Event::Scanned { asked, found } => {
                if asked && self.scan_dialog.is_some() {
                    self.scan_dialog = Some(ScanDialog::Done);
                }
                self.take_in(found, asked)
            }
            Event::Locate => {
                let name = t!("Locate a game").to_owned();
                if self.locating {
                    return Task::none();
                }
                self.locating = true;
                Task::perform(
                    async move {
                        let dialog = rfd::AsyncFileDialog::new().set_title(name);
                        let folder = dialog.pick_folder().await?.path().to_path_buf();
                        let look = folder.clone();
                        let found = backend::detached(move || Ok(scan::scan(&[(look, 2)]))).await;
                        Some((folder, found.unwrap_or_default().into_iter().next()))
                    },
                    |answer| {
                        let (folder, found) = answer.map_or((None, None), |(f, it)| (Some(f), it));
                        Message::Downloading(Event::Located(folder, found))
                    },
                )
            }
            Event::Located(folder, found) => {
                self.locating = false;
                match (folder, found) {
                    (None, _) => Task::none(),
                    (Some(_), Some(found)) => self.take_in(vec![found], true),
                    (Some(folder), None) => {
                        let text = t!("No Battle.net game was found at {folder}.", folder = folder.display());
                        self.notify(notify::Notice::new(Tone::Warning, text))
                    }
                }
            }
            Event::Ahead { product, build } => {
                match build {
                    Some(build) => self.ahead.insert(product, build),
                    None => self.ahead.remove(&product),
                };
                self.auto_update()
            }
            Event::Check => {
                let now = unix_now();
                let check = if updates::due(self.last_check, now, updates::CHECK_EVERY) {
                    Task::batch([self.read_installs(), self.check_updates()])
                } else {
                    Task::none()
                };
                Task::batch([check, self.auto_update()])
            }
        }
    }

    fn change_downloading(&mut self, change: Change) -> Task<Message> {
        let installed: Vec<String> = self.installs.keys().cloned().collect();
        let settings = &mut self.settings.downloading;
        let mut look = false;
        match change {
            Change::Scan(on) => settings.scan = on,
            Change::Icons(on) => settings.icons = on,
            Change::MenuIcons(on) => settings.menu_icons = on,
            Change::PauseInGame(on) => settings.pause_in_game = on,
            Change::Notify(on) => settings.notify = on,
            Change::Updates(updates) => {
                if updates == AutoUpdates::PerGame && settings.updates != updates {
                    // As it was for all of them until now.
                    let own = |one: &String| (one.clone(), settings.own(one));
                    settings.games = installed.iter().map(own).collect();
                }
                settings.updates = updates;
                look = true;
            }
            Change::Own(product, own) => {
                settings.choose(product, own, installed.into_iter());
                look = true;
            }
            Change::Limit(on) => settings.limit.on = on,
            Change::LimitRate(typed) => settings.limit.rate = rate(&typed),
            Change::AheadLimit(on) => settings.ahead_limit.on = on,
            Change::AheadRate(typed) => settings.ahead_limit.rate = rate(&typed),
            Change::Hours(on) => settings.hours.on = on,
            Change::Hour(end, hours) => settings.hours.step(end, hours),
        }
        self.apply_limits();
        let check = if look { self.look_ahead_for_all() } else { Task::none() };
        Task::batch([check, self.saved_changes(), self.auto_update()])
    }

    /// Everything under Settings › Downloads, as at first.
    pub(super) fn reset_downloading(&mut self) -> Task<Message> {
        self.settings.downloading = DownloadSettings::default();
        self.apply_limits();
        Task::batch([self.look_ahead_for_all(), self.saved_changes()])
    }

    pub(super) fn apply_limits(&self) {
        let settings = &self.settings.downloading;
        self.downloads.limit(settings.limit.bytes(), settings.ahead_limit.bytes());
    }

    /// Where games are installed unless the user says otherwise.
    pub fn games_folder(&self) -> PathBuf {
        self.settings.downloading.folder.clone().unwrap_or_else(|| {
            let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned());
            home.unwrap_or_else(|| self.paths.data_dir.clone()).join("Games/Battle.net")
        })
    }

    fn ask_for_folder(
        &mut self,
        title: String,
        start: Option<PathBuf>,
        answer: impl Fn(Option<PathBuf>) -> Message + Send + 'static,
    ) -> Task<Message> {
        if self.locating {
            return Task::none();
        }
        self.locating = true;
        let start = start.and_then(|start| {
            start.ancestors().find(|folder| folder.is_dir()).map(std::path::Path::to_owned)
        });
        Task::perform(
            async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
                if let Some(start) = start {
                    dialog = dialog.set_directory(start);
                }
                Some(dialog.pick_folder().await?.path().to_path_buf())
            },
            answer,
        )
    }

    // What starts by itself.

    /// Whether the user plays a game that openbnet started.
    fn is_playing(&self) -> bool {
        let playing = |state: &Launching| matches!(state, Launching::Starting | Launching::Running);
        self.launching.values().any(playing)
    }

    /// Whether downloads wait for the end of the game being played.
    pub(super) fn holds_for_game(&self) -> bool {
        self.settings.downloading.pause_in_game && !self.loads_in_game && self.is_playing()
    }

    /// The user goes on with a download, also while playing.
    pub(super) fn load_in_game(&mut self) {
        self.loads_in_game = self.is_playing();
    }

    /// After a game: goes on with what waited for it, and with what was left
    /// when openbnet last ended.
    pub(super) fn load_after_game(&mut self) -> Task<Message> {
        let is_open = self.client_window.is_some() || self.hidden;
        if !is_open || !self.settings.downloading.pause_in_game || self.is_playing() {
            return Task::none();
        }
        let changed = self.downloads.take_up();
        self.turn_downloads(changed)
    }

    pub(super) fn is_time(&self) -> bool {
        let hours = self.settings.downloading.hours;
        !hours.on || hours.include(clock::minutes(unix_now()))
    }

    /// When an automatic update goes on that waits for its hours.
    pub fn waits_for_hours(&self, entry: &Entry) -> Option<String> {
        let waits = entry.is_auto() && entry.stage().is_active() && !self.is_time();
        waits.then(|| clock::name(self.settings.downloading.hours.from))
    }

    /// Stops what has to wait, before the queue is looked at.
    pub(super) fn hold_downloads(&mut self) {
        if !self.is_playing() {
            self.loads_in_game = false;
        }
        if self.holds_for_game() {
            self.downloads.hold(None);
        }
        if !self.is_time() {
            self.downloads.hold_auto();
        }
    }

    fn own_updates(&self, product: &str) -> OwnUpdates {
        let played = self
            .shelf
            .title_for_product(product)
            .and_then(|(title, _)| self.settings.last_played.get(title.id));
        let recently = played.is_some_and(|at| unix_now().saturating_sub(*at) < RECENTLY);
        self.settings.downloading.wanted(product, recently)
    }

    /// Starts the updates that are to start by themselves, and what can be
    /// downloaded ahead of its release.
    pub(super) fn auto_update(&mut self) -> Task<Message> {
        let is_open = self.client_window.is_some() || self.hidden;
        if !is_open || !self.is_time() {
            return Task::none();
        }
        let mut begun = Vec::new();
        for product in self.updates() {
            let Some(Live::Ready(version)) = self.live_version(product) else { continue };
            if self.own_updates(product).update
                && self.settings.skipped_updates.get(product) != Some(version)
                && self.downloads.get(product).is_none_or(Entry::is_ahead)
                && self.unfinished(product).is_none()
            {
                begun.push((product, None));
            }
        }
        let ahead: Vec<(String, String)> =
            self.ahead.iter().map(|(product, build)| (product.clone(), build.clone())).collect();
        for (product, build) in ahead {
            let Some((_, variant)) = self.shelf.title_for_product(&product) else { continue };
            if self.own_updates(&product).ahead
                && self.is_present(&product)
                && !self.has_update(&product)
                && self.settings.downloaded_ahead.get(&product) != Some(&build)
                && self.downloads.get(&product).is_none()
                && self.unfinished(&product).is_none()
            {
                begun.push((variant.product, Some(build)));
            }
        }
        if begun.is_empty() {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for (product, ahead) in begun {
            let Some(Installed::Present { root, .. }) = self.installs.get(product) else { continue };
            let locale = installer::DEFAULT_LOCALE.to_owned();
            let text = match ahead {
                Some(_) => t!("Its pre-release content is being downloaded."),
                None => t!("Its update has started automatically."),
            };
            let saved = Saved::new(product, root.clone(), locale, Kind::Update);
            self.downloads.add(Saved { ahead, auto: true, ..saved });
            if self.settings.downloading.notify {
                tasks.push(self.notify(about(&self.shelf, product, Tone::Normal, text.to_owned())));
            }
        }
        tasks.push(self.turn_downloads(true));
        Task::batch(tasks)
    }

    /// Asks whether the publisher offers something ahead of its release.
    pub(super) fn look_ahead(&self, product: &str) -> Task<Message> {
        let Some(Installed::Present { .. }) = self.installs.get(product) else {
            return Task::none();
        };
        if cfg!(test) || !self.own_updates(product).ahead || classic::find(product).is_some() {
            return Task::none();
        }
        let (transport, region) = (self.transport.clone(), self.settings.region);
        let (product, lookup) = (product.to_owned(), product.to_owned());
        Task::perform(
            backend::detached(move || Ok(backend::build_ahead(&transport, &lookup, region))),
            move |build| {
                let build = build.ok().flatten();
                Message::Downloading(Event::Ahead { product: product.clone(), build })
            },
        )
    }

    fn look_ahead_for_all(&self) -> Task<Message> {
        Task::batch(self.installs.keys().map(|product| self.look_ahead(product)))
    }

    /// What was downloaded ahead of its release.
    pub(super) fn loaded_ahead(&mut self, saved: Saved) -> Task<Message> {
        if let Some(build) = saved.ahead {
            self.settings.downloaded_ahead.insert(saved.product, build);
        }
        self.save()
    }

    /// The user called a download off: it does not start again by itself.
    pub(super) fn skip_update(&mut self, saved: &Saved) {
        let product = saved.product.clone();
        match &saved.ahead {
            Some(build) => {
                self.settings.downloaded_ahead.insert(product, build.clone());
            }
            None => {
                if let Some(Live::Ready(version)) = self.live_version(&product) {
                    let version = version.clone();
                    self.settings.skipped_updates.insert(product, version);
                }
            }
        }
    }

    // Games on this computer.

    /// Looks for games. In the background that is once, at the start.
    pub(super) fn scan(&mut self, asked: bool) -> Task<Message> {
        if !asked && (!self.settings.downloading.scan || std::mem::replace(&mut self.scanned, true)) {
            return Task::none();
        }
        // Tests must not look at the files of whoever runs them.
        if cfg!(test) {
            return Task::none();
        }
        let mut known = vec![self.games_folder()];
        let parents = self.settings.installs.values().filter_map(|root| root.parent());
        for parent in parents {
            if !known.iter().any(|one| one == parent) {
                known.push(parent.to_owned());
            }
        }
        let look = move || {
            let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned());
            Ok(scan::scan(&scan::places(&home.unwrap_or_default(), &known)))
        };
        Task::perform(backend::detached(look), move |found| {
            let found = found.unwrap_or_default();
            Message::Downloading(Event::Scanned { asked, found })
        })
    }

    /// Adds the games found to those that are installed.
    fn take_in(&mut self, found: Vec<Found>, asked: bool) -> Task<Message> {
        let mut names = Vec::new();
        for Found { root, games } in found {
            for (product, version) in games {
                let Some((_, variant)) = self.shelf.title_for_product(&product) else { continue };
                let product = variant.product;
                // One that openbnet is only installing there is not ready.
                let is_known = matches!(
                    self.installs.get(product),
                    Some(Installed::Present { .. } | Installed::Checking)
                ) || self.downloads.get(product).is_some();
                let left_out = self.settings.left_out.get(product) == Some(&root);
                if is_known || left_out && !asked {
                    continue;
                }
                self.settings.left_out.remove(product);
                self.settings.installs.insert(product.to_owned(), root.clone());
                let state = Installed::Present { root: root.clone(), version, unfinished: None };
                self.installs.insert(product.to_owned(), state);
                names.push(self.shelf.product_name(product));
            }
        }
        if names.is_empty() {
            return Task::none();
        }
        // The dialog shows them itself.
        let told = if asked && self.scan_dialog.is_some() {
            Task::none()
        } else {
            let text = t!("Found on this computer: {games}.", games = names.join(", "));
            self.notify(notify::Notice::new(Tone::Good, text))
        };
        Task::batch([
            told,
            self.save(),
            // Which tells what is unfinished there, too.
            self.read_installs(),
            self.look_up_new(),
            self.fill_favorites(),
        ])
    }

    // Desktop icons.

    /// Makes the icons of a game that was just installed, as the user has
    /// chosen.
    pub(super) fn make_icons(&self, product: &str) {
        let settings = &self.settings.downloading;
        let Some((title, _)) = self.shelf.title_for_product(product) else { return };
        if !settings.icons || cfg!(test) {
            return;
        }
        let mut places = desktop_icon::Places::discover();
        places.menu = places.menu.filter(|_| settings.menu_icons);
        let picture = self.icon(title).and_then(|key| self.gallery.get(&key).cloned());
        let (folder, id) = (self.paths.data_dir.join("icons"), title.id);
        let (product, name) = (product.to_owned(), self.shelf.product_name(product));
        std::thread::spawn(move || {
            let pixels = picture.as_ref().and_then(notify::pixels);
            let icon = pixels.and_then(|pixels| desktop_icon::keep_picture(&folder, id, pixels));
            if let Err(error) = desktop_icon::make(&places, &product, &name, icon.as_deref()) {
                eprintln!("openbnet: no desktop icon for {product}: {error}");
            }
        });
    }

    pub(super) fn remove_icons(&self, product: &str) {
        if !cfg!(test) {
            desktop_icon::remove(&desktop_icon::Places::discover(), product);
        }
    }

    /// Another start of openbnet, or this one, was asked to play a game.
    pub(super) fn ask_to_play(&mut self, product: String) -> Task<Message> {
        self.asked_to_play = Some(product);
        self.play_asked()
    }

    /// Starts it as soon as the window is there and the game's folder was
    /// looked at.
    pub(super) fn play_asked(&mut self) -> Task<Message> {
        let is_open = self.client_window.is_some() || self.hidden;
        let Some(product) = self.asked_to_play.as_deref().filter(|_| is_open) else {
            return Task::none();
        };
        let Some((_, variant)) = self.shelf.title_for_product(product) else {
            self.asked_to_play = None;
            return Task::none();
        };
        let product = variant.product;
        if matches!(self.installs.get(product), Some(Installed::Checking)) {
            return Task::none();
        }
        self.asked_to_play = None;
        let show = self.show_product(product);
        // An update comes first, which the page shows.
        let play = match self.primary(product).press {
            Some(Press::Play) => self.play(product),
            _ => Task::none(),
        };
        Task::batch([show, play])
    }

    /// Has the game start once the download in its folder has stopped, if
    /// that is one that goes on after the game.
    pub(super) fn make_way(&mut self, product: &'static str, signs_in: bool) {
        if self.blocking(product).is_some() || self.is_running(product) {
            return;
        }
        if let Some(Installed::Present { root, .. }) = self.installs.get(product) {
            self.downloads.hold(Some(root));
        }
        self.launching.insert(product.to_owned(), Launching::Starting);
        self.play_after = Some((product, signs_in));
    }

    /// Starts the game that waited for a download in its folder to stop.
    pub(super) fn play_after_download(&mut self) -> Task<Message> {
        let free = |(product, _): &(&str, bool)| self.changing(product).is_none();
        let Some((product, signs_in)) = self.play_after.filter(free) else {
            return Task::none();
        };
        self.play_after = None;
        match self.launching.remove(product) {
            Some(Launching::Starting) if signs_in => self.play(product),
            Some(Launching::Starting) => self.start(product, None),
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use openbnet_install::State;

    use super::*;
    use crate::app::LaunchEvent;
    use crate::downloads::{Downloads, Stage, tests::Fake};
    use crate::model::{Primary, Press};
    use crate::settings::{Hours, Settings};

    fn present(version: &str) -> Installed {
        Installed::Present {
            root: "/games/example".into(),
            version: version.to_owned(),
            unfinished: None,
        }
    }

    /// Diablo IV is installed, and was played lately.
    fn app(dir: &Path) -> App {
        let paths = super::super::Paths {
            settings: dir.join("settings.json"),
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        };
        let mut app = App::new(Settings::default(), paths);
        app.client_window = Some(iced::window::Id::unique());
        app.settings.installs = [("fenris".to_owned(), PathBuf::from("/games/example"))].into();
        app.installs.insert("fenris".to_owned(), present("1.0"));
        app.settings.last_played.insert("diablo4".to_owned(), unix_now() - 60);
        app
    }

    fn send(app: &mut App, message: Message) {
        let _ = app.update(message);
    }

    fn change(app: &mut App, change: Change) {
        send(app, Message::Downloading(Event::Change(change)));
    }

    fn live(app: &mut App, version: &str) {
        let result = Ok(Some(version.to_owned()));
        let region = app.settings.region;
        send(app, Message::LiveLoaded { product: "fenris".to_owned(), region, result });
    }

    fn ahead(app: &mut App, build: &str) {
        let event = Event::Ahead { product: "fenris".to_owned(), build: Some(build.to_owned()) };
        send(app, Message::Downloading(event));
    }

    fn fake(app: &App) -> Fake {
        app.downloads.fakes.last().unwrap().1.clone()
    }

    #[test]
    fn recently_played_games_update_by_themselves() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = app(dir.path());
        live(&mut one, "1.0");
        assert!(one.downloads.entries().is_empty());
        live(&mut one, "2.0");
        assert!(one.downloads.get("fenris").unwrap().is_auto());
        assert_eq!(one.notices.last().unwrap(), "Its update has started automatically.");

        // Called off, it does not come back, but the next version does.
        send(&mut one, Message::CancelDownload("fenris"));
        live(&mut one, "2.0");
        assert!(one.downloads.entries().is_empty());
        live(&mut one, "3.0");
        assert!(one.downloads.get("fenris").is_some());

        let mut one = app(dir.path());
        one.settings.last_played.insert("diablo4".to_owned(), unix_now() - RECENTLY - 60);
        live(&mut one, "2.0");
        assert!(one.downloads.entries().is_empty(), "not played lately");
        change(&mut one, Change::Updates(AutoUpdates::PerGame));
        assert!(one.downloads.get("fenris").is_some(), "chosen for the game itself");

        let mut one = app(dir.path());
        change(&mut one, Change::Updates(AutoUpdates::Never));
        live(&mut one, "2.0");
        assert!(one.downloads.entries().is_empty());
        assert_eq!(one.primary("fenris").press, Some(Press::Update));
    }

    #[test]
    fn automatic_updates_keep_to_their_hours() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let now = clock::minutes(unix_now());
        let hour = |by: u16| (now + by * 60) % 1440;
        let later = Hours { on: true, from: hour(3), to: hour(6) };
        app.settings.downloading.hours = later;
        live(&mut app, "2.0");
        assert!(app.downloads.entries().is_empty());
        app.settings.downloading.hours = Hours { on: true, from: hour(22), to: hour(3) };
        send(&mut app, Message::Downloading(Event::Check));
        let job = fake(&app);
        assert!(!job.is_told_to_stop());

        // Its hours end: it stops, and the old version can be played.
        app.settings.downloading.hours = later;
        send(&mut app, Message::TurnDownloads);
        assert!(job.is_told_to_stop());
        job.state(State::Paused);
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.downloads.fakes.len(), 1);
        let entry = app.downloads.get("fenris").unwrap();
        assert_eq!(app.waits_for_hours(entry), Some(clock::name(hour(3))));
        assert_eq!(app.primary("fenris").press, Some(Press::Play));
        // Unless the user does not want to wait.
        send(&mut app, Message::ResumeDownload("fenris"));
        assert_eq!(app.downloads.fakes.len(), 2);
    }

    #[test]
    fn downloads_wait_for_the_end_of_a_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        live(&mut app, "2.0");
        let job = fake(&app);
        app.launching.insert("w3".to_owned(), Launching::Running);
        send(&mut app, Message::TurnDownloads);
        assert!(job.is_told_to_stop());
        job.state(State::Paused);
        send(&mut app, Message::TurnDownloads);
        let entry = app.downloads.get("fenris").unwrap();
        assert_eq!(entry.stage(), Stage::Queued);
        assert!(app.waits_for_game(entry));
        // Asking for another one does not start this one.
        send(&mut app, Message::Update("fenris"));
        assert_eq!(app.downloads.fakes.len(), 1);
        // The user may want it all the same, for this game.
        send(&mut app, Message::ResumeDownload("fenris"));
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.downloads.fakes.len(), 2);
        assert!(!fake(&app).is_told_to_stop());
        app.launching.clear();
        send(&mut app, Message::TurnDownloads);
        app.launching.insert("w3".to_owned(), Launching::Running);
        change(&mut app, Change::PauseInGame(false));
        send(&mut app, Message::TurnDownloads);
        assert!(!fake(&app).is_told_to_stop());
        change(&mut app, Change::PauseInGame(true));
        send(&mut app, Message::TurnDownloads);
        assert!(fake(&app).is_told_to_stop());
    }

    #[test]
    fn what_the_last_run_left_goes_on_after_a_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut one = app(dir.path());
        for product in ["w3", "hsb", "pro"] {
            one.downloads.add(crate::downloads::tests::saved(product, Kind::Install));
        }
        send(&mut one, Message::PauseDownload("hsb"));
        one.downloads.rest();
        let left = one.downloads.saved();
        let play = |app: &mut App| {
            let launch = |event| Message::Launch { product: "fenris".to_owned(), event };
            send(app, launch(LaunchEvent::Started));
            send(app, launch(LaunchEvent::Exited(Ok(0))));
        };
        let stages = |app: &App| -> Vec<Stage> {
            app.downloads.entries().iter().map(Entry::stage).collect()
        };

        one.downloads = Downloads::restore(&left);
        change(&mut one, Change::PauseInGame(false));
        play(&mut one);
        assert_eq!(stages(&one), [Stage::Paused, Stage::Paused, Stage::Paused]);
        change(&mut one, Change::PauseInGame(true));
        // Another game still runs.
        one.launching.insert("wow".to_owned(), Launching::Running);
        play(&mut one);
        assert_eq!(stages(&one), [Stage::Paused, Stage::Paused, Stage::Paused]);
        one.launching.clear();
        play(&mut one);
        // Not the one that the user paused.
        assert_eq!(stages(&one), [Stage::Preparing, Stage::Paused, Stage::Queued]);
    }

    #[test]
    fn what_comes_ahead_is_loaded_once_and_lets_play() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        live(&mut app, "1.0");
        ahead(&mut app, "ab");
        assert!(app.downloads.fakes[0].0.ahead);
        assert_eq!(app.primary("fenris"), Primary { label: "Play", press: Some(Press::Play) });
        assert_eq!(app.button_hint("fenris"), None);

        // Two programs must not change the game's storage at once.
        send(&mut app, Message::Play("fenris"));
        assert!(app.starts.is_empty() && fake(&app).is_told_to_stop());
        fake(&app).state(State::Paused);
        send(&mut app, Message::TurnDownloads);
        assert_eq!(app.starts.len(), 1);
        assert_eq!(app.downloads.fakes.len(), 1, "waits for the game");
        app.launching.clear();
        send(&mut app, Message::TurnDownloads);
        fake(&app).state(State::Done);
        send(&mut app, Message::TurnDownloads);
        assert!(app.downloads.entries().is_empty());
        assert_eq!(app.settings.downloaded_ahead["fenris"], "ab");
        ahead(&mut app, "ab");
        assert!(app.downloads.entries().is_empty());
        ahead(&mut app, "cd");
        assert!(app.downloads.get("fenris").unwrap().is_ahead());
        // It is released.
        live(&mut app, "2.0");
        assert!(!app.downloads.get("fenris").unwrap().is_ahead());

        change(&mut app, Change::Updates(AutoUpdates::Latest));
        send(&mut app, Message::CancelDownload("fenris"));
        live(&mut app, "1.0");
        ahead(&mut app, "ef");
        assert!(app.downloads.entries().is_empty());
    }

    #[test]
    fn games_that_are_found_are_added() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let root = PathBuf::from("/games/w3");
        let found = vec![
            Found { root: root.clone(), games: vec![("w3".to_owned(), "2.0".to_owned())] },
            Found {
                root: "/elsewhere".into(),
                games: vec![("fenris".to_owned(), "9".to_owned()), ("agent".to_owned(), "1".to_owned())],
            },
        ];
        let scanned = |asked| Message::Downloading(Event::Scanned { asked, found: found.clone() });
        send(&mut app, scanned(false));
        assert_eq!(app.settings.installs["w3"], root);
        assert_eq!(app.installs["fenris"], present("1.0"), "the known one stays");
        assert_eq!(app.installs.len(), 2);
        assert!(app.notices.last().unwrap().contains("Warcraft III"));

        // Taken off the list, it comes back only when asked for.
        send(&mut app, Message::AskRemove("w3"));
        send(&mut app, Message::Remove);
        assert!(!app.installs.contains_key("w3"));
        send(&mut app, scanned(false));
        assert!(!app.installs.contains_key("w3"));
        send(&mut app, Message::Downloading(Event::Scan));
        assert_eq!(app.scan_dialog, Some(ScanDialog::Searching));
        send(&mut app, scanned(true));
        assert_eq!(app.scan_dialog, Some(ScanDialog::Done));
        assert!(app.installs.contains_key("w3") && app.settings.left_out.is_empty());
    }

    #[test]
    fn a_desktop_icon_plays_its_game() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        app.installs.insert("fenris".to_owned(), Installed::Checking);
        send(&mut app, Message::ShowAgain(Some("fenris".to_owned())));
        assert!(app.starts.is_empty());
        send(&mut app, Message::InstallsChecked(vec![("fenris".to_owned(), present("1.0"))]));
        assert_eq!(app.starts.len(), 1);
        assert_eq!(app.product(), "fenris");
        send(&mut app, Message::ShowAgain(Some("nonsense".to_owned())));
        assert_eq!((app.starts.len(), app.asked_to_play.clone()), (1, None));
    }

    #[test]
    fn limits_and_the_folder_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        change(&mut app, Change::Limit(true));
        change(&mut app, Change::LimitRate("2 500 KB".to_owned()));
        change(&mut app, Change::AheadRate("x".to_owned()));
        let chosen = Event::FolderChosen(Some("/drive/games".into()));
        send(&mut app, Message::Downloading(chosen));
        let kept = Settings::load(&app.paths.settings).downloading;
        assert_eq!((kept.limit.bytes(), kept.ahead_limit.rate), (Some(2_500_000), None));
        assert_eq!(app.games_folder(), PathBuf::from("/drive/games"));
        assert!(app.default_folder("fenris").starts_with("/drive/games"));
        let _ = app.reset_downloading();
        assert!(app.games_folder().ends_with("Games/Battle.net"));
    }
}
