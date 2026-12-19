// SPDX-License-Identifier: GPL-3.0-or-later
//! Reporting a player to the publisher, as "Report..." in the menu about a
//! friend does: a reason and what the user wrote.

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::Rpc;

pub const SERVICE: u32 = proto::service("bnet.protocol.report.v3.client.ReportService");

/// Methods of [`SERVICE`].
pub mod method {
    pub const SUBMIT_REPORT: u32 = 1;
}

/// Why a player is reported, as the official client offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Spam,
    Harassment,
    /// "Inappropriate": offensive content.
    Inappropriate,
}

impl Reason {
    pub const ALL: [Reason; 3] = [Reason::Spam, Reason::Harassment, Reason::Inappropriate];

    pub fn name(self) -> &'static str {
        match self {
            Reason::Spam => "Spam",
            Reason::Harassment => "Harassment",
            Reason::Inappropriate => "Inappropriate",
        }
    }

    /// The kind of issue, as the service numbers them.
    fn issue(self) -> u64 {
        match self {
            Reason::Spam => 0,
            Reason::Harassment => 1,
            Reason::Inappropriate => 2,
        }
    }
}

/// Where the player was come across: elsewhere than in a message, which is
/// what reporting from the friends list is.
const SOURCE_OTHER: u64 = 0;

/// The request that reports `account`.
pub fn request(account: u64, reason: Reason, text: &str) -> Vec<u8> {
    let user = Writer::new()
        .number(1, account)
        .number(2, reason.issue())
        .number(3, SOURCE_OTHER);
    let request = Writer::new();
    let request = if text.trim().is_empty() {
        request
    } else {
        request.bytes(1, text.trim().as_bytes())
    };
    request.message(2, user).finish()
}

/// Where a group was come across: `CLUB_SOURCE_NONE`, thought, not seen,
/// to be what the official client's "Report Group" sends; it names none of
/// the group's parts.
const CLUB_SOURCE_NONE: u64 = 0;

/// The request that reports the group `club`: its options 3 (club 1,
/// issue 3, source 4).
pub fn club_request(club: u64, reason: Reason, text: &str) -> Vec<u8> {
    let options = Writer::new()
        .number(1, club)
        .number(3, reason.issue())
        .number(4, CLUB_SOURCE_NONE);
    let request = Writer::new();
    let request = if text.trim().is_empty() {
        request
    } else {
        request.bytes(1, text.trim().as_bytes())
    };
    request.message(3, options).finish()
}

/// Reports the group `club` to the publisher.
pub fn submit_club(rpc: &mut dyn Rpc, club: u64, reason: Reason, text: &str) -> Result<(), Error> {
    rpc.call(SERVICE, method::SUBMIT_REPORT, &club_request(club, reason, text)).map(|_| ())
}

/// Reports `account` to the publisher.
pub fn submit(rpc: &mut dyn Rpc, account: u64, reason: Reason, text: &str) -> Result<(), Error> {
    rpc.call(SERVICE, method::SUBMIT_REPORT, &request(account, reason, text)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    #[test]
    fn a_report_names_the_player_and_the_reason() {
        let mut server = FakeServer::default();
        submit(&mut server, 42, Reason::Harassment, "  said mean things ").unwrap();
        let (service, method, body) = &server.asked[0];
        assert_eq!((*service, *method), (SERVICE, method::SUBMIT_REPORT));
        assert_eq!(proto::string(body, 1), Some("said mean things"));
        let user = proto::bytes(body, 2).unwrap();
        assert_eq!(proto::number(user, 1), Some(42));
        assert_eq!(proto::number(user, 2), Some(1));
        assert_eq!(proto::number(user, 3), Some(0));
        // Nothing written: no description at all.
        assert_eq!(proto::bytes(&request(42, Reason::Spam, " "), 1), None);
    }

    #[test]
    fn a_group_report_names_the_group_in_its_own_options() {
        let mut server = FakeServer::default();
        submit_club(&mut server, 77, Reason::Inappropriate, " rude name ").unwrap();
        let (_, method, body) = &server.asked[0];
        assert_eq!(*method, method::SUBMIT_REPORT);
        assert_eq!(proto::string(body, 1), Some("rude name"));
        assert_eq!(proto::bytes(body, 2), None);
        let club = proto::bytes(body, 3).unwrap();
        assert_eq!((proto::number(club, 1), proto::number(club, 3)), (Some(77), Some(2)));
        assert_eq!(proto::number(club, 4), Some(0));
    }
}
