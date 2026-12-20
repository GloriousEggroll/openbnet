// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the login server says a program's shared data is, such as the texts
//! of its rich presence: those are named by a program, a stream and a
//! number, and the first two name a file here.
//!
//! The service is in the published definitions of the protocol. The field
//! numbers were read from the descriptions inside the official client; so
//! was that the request's third field, which they call `version`, is the
//! language as four letters: `enUS` where it is left out.

use crate::Error;
use crate::friends::refusal_code;
use crate::proto::{self, Writer};
use crate::rpc::Rpc;

/// `bnet.protocol.resources.Resources`.
pub const SERVICE: u32 = proto::service("bnet.protocol.resources.Resources");
const GET_CONTENT_HANDLE: u32 = 1;

/// The server's code for something that does not exist.
const NOT_THERE: u32 = 4;

/// A file with a program's data. It is the same for everyone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHandle {
    pub region: u32,
    /// What kind of file it is, as four letters.
    pub usage: u32,
    pub hash: Vec<u8>,
    pub url: Option<String>,
}

/// The language the server gives where none is asked for: `enUS`.
pub const ENGLISH: u32 = u32::from_be_bytes(*b"enUS");

/// A language's code, such as `deDE`, as the server takes it.
pub fn language(code: &str) -> Option<u32> {
    let letters: [u8; 4] = code.as_bytes().try_into().ok()?;
    letters.iter().all(u8::is_ascii_alphabetic).then(|| u32::from_be_bytes(letters))
}

/// Asks for the file of `stream` of `program` in `language`: see
/// [`language`]. `None` is English. The answer is `None` where the program
/// has no such file.
pub fn content_handle(
    rpc: &mut impl Rpc,
    program: u32,
    stream: u32,
    language: Option<u32>,
) -> Result<Option<ContentHandle>, Error> {
    let mut request = Writer::new().fixed32(1, program).fixed32(2, stream);
    if let Some(language) = language.filter(|language| *language != ENGLISH) {
        request = request.fixed32(3, language);
    }
    match rpc.call(SERVICE, GET_CONTENT_HANDLE, &request.finish()) {
        Ok(answer) => Ok(read(&answer)),
        Err(error) if refusal_code(&error) == Some(NOT_THERE) => Ok(None),
        Err(error) => Err(error),
    }
}

fn read(answer: &[u8]) -> Option<ContentHandle> {
    Some(ContentHandle {
        region: proto::number(answer, 1)? as u32,
        usage: proto::number(answer, 2)? as u32,
        hash: proto::bytes(answer, 3)?.to_vec(),
        url: proto::string(answer, 4).filter(|url| !url.is_empty()).map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::FakeServer;

    #[test]
    fn a_file_is_asked_for_by_program_and_stream() {
        assert_eq!(SERVICE, 0xecbe_75ba);
        let answer = Writer::new().fixed32(1, 1).fixed32(2, 2).bytes(3, &[7; 32]);
        let mut server = FakeServer::answering([answer.finish(), Vec::new()]);
        let found = content_handle(&mut server, 0x57_6f57, 5, None).unwrap().unwrap();
        assert_eq!((found.region, found.usage, found.hash.len()), (1, 2, 32));
        assert_eq!(found.url, None);
        assert_eq!(content_handle(&mut server, 0x57_6f57, 5, None).unwrap(), None);
    }

    #[test]
    fn a_program_without_the_file_is_no_failure() {
        let mut server = FakeServer::answering([]);
        for code in [4, 3] {
            let refused = Error::LoginServer(format!("refused with code {code}"));
            server.answers.push_back(Err(refused));
        }
        assert_eq!(content_handle(&mut server, 1, 2, None).unwrap(), None);
        assert!(content_handle(&mut server, 1, 2, None).is_err());
    }

    #[test]
    fn a_language_other_than_english_is_asked_for_by_its_four_letters() {
        assert_eq!(language("deDE"), Some(0x6465_4445));
        assert_eq!(language("enUS"), Some(ENGLISH));
        assert_eq!(language("de"), None);
        assert_eq!(language("de-DE"), None);
        let mut server = FakeServer::answering([Vec::new(), Vec::new()]);
        content_handle(&mut server, 1, 2, language("deDE")).unwrap();
        content_handle(&mut server, 1, 2, language("enUS")).unwrap();
        let german = Writer::new().fixed32(1, 1).fixed32(2, 2).fixed32(3, 0x6465_4445).finish();
        let english = Writer::new().fixed32(1, 1).fixed32(2, 2).finish();
        let sent: Vec<&[u8]> = server.asked.iter().map(|call| call.2.as_slice()).collect();
        assert_eq!(sent, [german.as_slice(), english.as_slice()]);
    }
}
