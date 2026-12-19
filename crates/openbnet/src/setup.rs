// SPDX-License-Identifier: GPL-3.0-or-later
//! The questions openbnet asks when it starts for the first time, before
//! anybody signs in: whether to use Battle.net's services, whether to use
//! voice chat, and which layout to show. Not in the official client.
//!
//! Nothing is kept until the last step: who closes the window is asked
//! again at the next start.

use crate::look::Layout;
use crate::settings::Settings;

/// What using openbnet may mean for the account, in plain words.
pub const SAFETY: &str =
    "https://github.com/GloriousEggroll/openbnet/blob/main/docs/ACCOUNT-SAFETY.md";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Services,
    Voice,
    Layout,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Services, Step::Voice, Step::Layout];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Services(bool),
    ServicesUnderstood(bool),
    Voice(bool),
    VoiceUnderstood(bool),
    Layout(Layout),
    Back,
    /// To the next step, or from the last one into the client.
    Next,
    /// The document about the account's safety, in the browser.
    Safety,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub step: Step,
    /// `None` until the user chooses: neither is suggested.
    services: Option<bool>,
    pub services_understood: bool,
    voice: Option<bool>,
    pub voice_understood: bool,
    pub layout: Layout,
}

impl Setup {
    /// With what is on already, for those who used openbnet before it asked.
    pub fn new(settings: &Settings) -> Setup {
        Setup {
            step: Step::default(),
            services: settings.client.online_services.then_some(true),
            services_understood: false,
            voice: settings.voice.enabled.then_some(true),
            voice_understood: false,
            layout: settings.client.layout,
        }
    }

    pub fn services(&self) -> Option<bool> {
        self.services
    }

    /// Without the services there is no voice chat to choose.
    pub fn voice(&self) -> Option<bool> {
        if self.services == Some(true) { self.voice } else { Some(false) }
    }

    /// Whether the step is answered. Without the services there is still a
    /// risk to have read of; without voice chat there is none of its own.
    /// Its library cannot be had `offline`.
    pub fn is_answered(&self, offline: bool) -> bool {
        match self.step {
            Step::Services => self.services.is_some() && self.services_understood,
            Step::Voice => match self.voice() {
                Some(true) => self.voice_understood && !offline,
                Some(false) => true,
                None => false,
            },
            Step::Layout => true,
        }
    }

    /// Follows `event`; whether that was the last step.
    pub fn update(&mut self, event: Event, offline: bool) -> bool {
        match event {
            Event::Services(on) => self.services = Some(on),
            Event::ServicesUnderstood(on) => self.services_understood = on,
            Event::Voice(on) => {
                if self.services == Some(true) {
                    self.voice = Some(on);
                }
            }
            Event::VoiceUnderstood(on) => self.voice_understood = on,
            Event::Layout(layout) => self.layout = layout,
            Event::Back => {
                self.step = match self.step {
                    Step::Services | Step::Voice => Step::Services,
                    Step::Layout => Step::Voice,
                }
            }
            Event::Next if self.is_answered(offline) => match self.step {
                Step::Services => self.step = Step::Voice,
                Step::Voice => self.step = Step::Layout,
                Step::Layout => return true,
            },
            Event::Next | Event::Safety => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(setup: &mut Setup, events: &[Event]) -> Step {
        for event in events {
            assert!(!setup.update(*event, false));
        }
        setup.step
    }

    #[test]
    fn each_step_waits_for_an_answer() {
        let mut setup = Setup::new(&Settings::default());
        assert_eq!(setup.services(), None, "nothing is suggested");
        assert_eq!(at(&mut setup, &[Event::Next]), Step::Services);
        assert_eq!(at(&mut setup, &[Event::Services(false), Event::Next]), Step::Services);
        assert_eq!(at(&mut setup, &[Event::ServicesUnderstood(true), Event::Next]), Step::Voice);
        // Nothing to choose, so nothing to agree to.
        assert_eq!(at(&mut setup, &[Event::Voice(true)]), Step::Voice);
        assert_eq!(setup.voice(), Some(false));
        assert_eq!(at(&mut setup, &[Event::Next]), Step::Layout);

        at(&mut setup, &[Event::Back, Event::Back, Event::Services(true), Event::Next]);
        assert_eq!(setup.step, Step::Voice);
        assert_eq!(setup.voice(), None, "not taken over from before");
        assert_eq!(at(&mut setup, &[Event::Next]), Step::Voice);
        assert_eq!(at(&mut setup, &[Event::Voice(true), Event::Next]), Step::Voice);
        at(&mut setup, &[Event::VoiceUnderstood(true)]);
        assert!(!setup.is_answered(true), "the library cannot be had");
        assert_eq!(at(&mut setup, &[Event::Next]), Step::Layout);
        assert!(setup.update(Event::Next, false));
    }

    #[test]
    fn what_is_on_already_is_chosen_but_not_agreed_to() {
        let mut settings = Settings::default();
        settings.client.online_services = true;
        settings.voice.enabled = true;
        settings.client.layout = Layout::Official;
        let setup = Setup::new(&settings);
        assert_eq!((setup.services(), setup.voice()), (Some(true), Some(true)));
        assert_eq!(setup.layout, Layout::Official);
        assert!(!setup.is_answered(false));
    }
}
