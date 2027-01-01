// SPDX-License-Identifier: GPL-3.0-or-later
//! openbnet: an unofficial, open-source launcher for Battle.net games on
//! Linux.

#[macro_use]
mod tr;
mod alerts;
mod app;
mod audio;
mod autostart;
mod avatars;
mod backend;
mod chat;
mod clock;
mod cues;
mod desktop_icon;
mod display;
mod downloads;
mod elastic;
mod emoji;
mod events;
mod fit;
mod frame;
mod giphy;
mod friends;
mod ge_proton;
mod handoff;
mod home;
mod hover;
mod icon;
mod installer;
mod instance;
mod limits;
mod link;
mod look;
mod media;
mod model;
mod moving;
mod news;
mod notify;
mod parent;
mod popup;
mod probe;
mod reorder;
mod rich_presence;
mod scan;
mod settings;
mod setup;
mod shelf;
mod shortcuts;
mod slides;
mod strip;
mod theme;
mod tour;
mod tray;
mod updates;
mod view;
mod voice;
mod web;
mod web_pane;
mod web_transport;

/// openbnet's icon.
const ICON: &[u8] = include_bytes!("../assets/openbattlenet.svg");

fn main() -> iced::Result {
    let paths = app::Paths::discover();
    let settings = settings::Settings::load(&paths.settings);
    openbnet_core::locale::set(settings.client.language());
    // A diagnostic, off unless OPENBNET_CONTENT_PROBE is set; see mod probe.
    // Before the single-instance check, so it runs even beside a running
    // client.
    probe::run_if_asked(&paths.data_dir, settings.client.online_services);
    if !instance::claim(settings.client.several_instances, instance::wanted().as_deref()) {
        // The openbnet that runs shows its window or starts the game instead.
        return Ok(());
    }
    parent::watch();
    // A daemon starts without a window and does not end when its windows
    // close: openbnet first signs in, in a window of its own, and opens the
    // client only after that. It ends through `iced::exit`.
    let ended = iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .subscription(app::App::subscription)
        .scale_factor(app::App::scale_factor)
        .theme(|_: &app::App, _| theme::theme())
        // The windows draw their own background, with round corners.
        .style(|_, _| theme::window())
        .run();
    instance::release();
    openbnet_install::wait_for_jobs(std::time::Duration::from_secs(30));
    ended
}
