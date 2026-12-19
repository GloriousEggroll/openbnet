// SPDX-License-Identifier: GPL-3.0-or-later
//! Link previews: what the server attaches to a whisper or a channel message
//! that holds a link, once it has looked the link up. The official client
//! shows them under the message; a GIF from GIPHY is shown as itself.
//!
//! An `EmbedInfo` (`bgs.protocol`): title 1, type 2, original URL 3,
//! thumbnail 4 (an `EmbedImage`: URL 1, width 2, height 3), provider 5
//! (name 1), description 6, HTML 8.

use crate::proto;

/// A picture of a preview, as the server describes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Picture {
    pub url: String,
    /// In pixels; 0 when not said.
    pub width: u32,
    pub height: u32,
}

/// One link's preview.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Embed {
    pub title: String,
    /// Such as `link`, `video`, or `error` for a link the server could not
    /// look up.
    pub kind: String,
    /// The link as it was in the message.
    pub original_url: String,
    pub thumbnail: Option<Picture>,
    /// Who the link is to, such as `GIPHY` or `YouTube`.
    pub provider: String,
    pub description: String,
}

impl Embed {
    pub fn read(embed: &[u8]) -> Embed {
        let text = |message: &[u8], field| {
            proto::string(message, field).unwrap_or_default().to_owned()
        };
        let size = |message: &[u8], field| {
            proto::number(message, field).map_or(0, |value| u32::try_from(value).unwrap_or(0))
        };
        Embed {
            title: text(embed, 1),
            kind: text(embed, 2),
            original_url: text(embed, 3),
            thumbnail: proto::bytes(embed, 4).map(|picture| Picture {
                url: text(picture, 1),
                width: size(picture, 2),
                height: size(picture, 3),
            }),
            provider: proto::bytes(embed, 5).map(|provider| text(provider, 1)).unwrap_or_default(),
            description: text(embed, 6),
        }
    }

    /// Every preview in field `field` of `message`.
    pub fn all(message: &[u8], field: u32) -> Vec<Embed> {
        proto::all_bytes(message, field).into_iter().map(Embed::read).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::proto::Writer;

    /// A made-up GIPHY preview, as the server sends one.
    pub fn giphy(url: &str, thumbnail: &str, width: u64, height: u64) -> Writer {
        Writer::new()
            .bytes(1, b"A made-up GIF")
            .bytes(2, b"link")
            .bytes(3, url.as_bytes())
            .message(
                4,
                Writer::new().bytes(1, thumbnail.as_bytes()).number(2, width).number(3, height),
            )
            .message(5, Writer::new().bytes(1, b"GIPHY"))
    }

    #[test]
    fn previews_read_as_the_server_sends_them() {
        let bytes = giphy("https://media.example/a.webp", "https://media.example/a.gif", 480, 270)
            .finish();
        let embed = Embed::read(&bytes);
        assert_eq!(embed.title, "A made-up GIF");
        assert_eq!(embed.kind, "link");
        assert_eq!(embed.original_url, "https://media.example/a.webp");
        assert_eq!(embed.provider, "GIPHY");
        let picture = embed.thumbnail.unwrap();
        assert_eq!((picture.url.as_str(), picture.width, picture.height), (
            "https://media.example/a.gif",
            480,
            270
        ));
        // Without a picture, and from nothing.
        let bare = Writer::new().bytes(3, b"https://example.org").finish();
        assert_eq!(Embed::read(&bare).thumbnail, None);
        assert_eq!(Embed::read(&[]), Embed::default());
    }
}
