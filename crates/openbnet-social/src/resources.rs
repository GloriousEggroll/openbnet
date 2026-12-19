// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the login server says a program's shared data is, such as the texts
//! of its rich presence: those are named by a program, a stream and a
//! number, and the first two name a file here.
//!
//! The service is in the published definitions of the protocol. The field
//! numbers were read from the descriptions inside the official client.

use crate::Error;
use crate::proto::{self, Writer};
use crate::rpc::Rpc;

/// `bnet.protocol.resources.Resources`.
pub const SERVICE: u32 = proto::service("bnet.protocol.resources.Resources");
const GET_CONTENT_HANDLE: u32 = 1;

/// A file with a program's data. It is the same for everyone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHandle {
    pub region: u32,
    /// What kind of file it is, as four letters.
    pub usage: u32,
    pub hash: Vec<u8>,
    pub url: Option<String>,
}

/// Asks for the file of `stream` of `program`.
pub fn content_handle(
    rpc: &mut impl Rpc,
    program: u32,
    stream: u32,
) -> Result<Option<ContentHandle>, Error> {
    let request = Writer::new().fixed32(1, program).fixed32(2, stream);
    let answer = rpc.call(SERVICE, GET_CONTENT_HANDLE, &request.finish())?;
    Ok(read(&answer))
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
        let found = content_handle(&mut server, 0x57_6f57, 5).unwrap().unwrap();
        assert_eq!((found.region, found.usage, found.hash.len()), (1, 2, 32));
        assert_eq!(found.url, None);
        assert_eq!(content_handle(&mut server, 0x57_6f57, 5).unwrap(), None);
    }
}
