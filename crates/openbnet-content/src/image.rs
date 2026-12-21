// SPDX-License-Identifier: GPL-3.0-or-later
//! Loading images.

use openbnet_core::transport::Transport;

use crate::cache::{Cache, is_hash};
use crate::{Error, Image, ImageRef, catalog, web};

const IMAGE_LIMIT: u64 = 16 * 1024 * 1024;

/// Host that can scale images; see [`scaled`].
const SCALING_HOST: &str = "blz-contentstack-images.akamaized.net";

/// The hosts images on game pages come from, the symbols of ratings, and
/// the icons of Battle.net's own pages, such as [`crate::GAME_PASS_LOGO`].
const HOSTS: [&str; 5] = [
    SCALING_HOST,
    "blz-contentstack-assets.akamaized.net",
    "bnetcmsus-a.akamaihd.net",
    "images.blz-contentstack.com",
    "baseui.akamaized.net",
];

pub(crate) fn load(
    cache: &Cache,
    transport: &dyn Transport,
    image: &ImageRef,
) -> Result<Image, Error> {
    match image {
        ImageRef::Catalog { hash, name } => {
            if !is_hash(hash) {
                return Err(Error::Refused(format!("{hash:?} ({name})")));
            }
            let bases = catalog::default_bases();
            let bytes = catalog::object(cache, transport, &bases, "data", hash, IMAGE_LIMIT)?;
            sniff(bytes)
        }
        ImageRef::Web { url } => {
            if !is_allowed(url) {
                return Err(Error::Refused(url.clone()));
            }
            if let Some(bytes) = cache.web(url, IMAGE_LIMIT)
                && let Ok(image) = sniff(bytes)
            {
                return Ok(image);
            }
            let bytes = transport.get(url, IMAGE_LIMIT)?;
            let image = sniff(bytes)?;
            let (Image::Svg(bytes) | Image::Raster(bytes)) = &image;
            cache.store_web(url, bytes);
            Ok(image)
        }
    }
}

/// Whether `url` is an image address [`load`] would fetch. The normal form
/// is required so that the address checked is the one requested.
pub(crate) fn is_allowed(url: &str) -> bool {
    web::https_url(url).as_deref() == Some(url)
        && web::host(url).is_some_and(|host| HOSTS.contains(&host))
}

/// Asks for a copy no wider than `width` where the host offers that. Some
/// originals are 6000 pixels wide and take over 8 MB.
pub(crate) fn scaled(url: String, width: u32) -> String {
    if web::host(&url) == Some(SCALING_HOST) && !url.contains(['?', '#']) {
        format!("{url}?width={width}&disable=upscale")
    } else {
        url
    }
}

/// Goes by content alone: names and declared types can be wrong.
fn sniff(bytes: Vec<u8>) -> Result<Image, Error> {
    let raster = bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(b"\xff\xd8\xff")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"));
    if raster {
        Ok(Image::Raster(bytes))
    } else if std::str::from_utf8(&bytes).is_ok_and(is_svg) {
        Ok(Image::Svg(bytes))
    } else {
        Err(Error::Format {
            what: "image",
            detail: "not an SVG, PNG, JPEG or WebP file".to_owned(),
        })
    }
}

/// Whether the root element is `svg`, going past declarations and comments.
fn is_svg(text: &str) -> bool {
    // Entity definitions can expand to gigabytes when the file is drawn.
    if text.contains("<!ENTITY") || text.contains('\0') {
        return false;
    }
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    loop {
        let end = if rest.starts_with("<?") {
            "?>"
        } else if rest.starts_with("<!--") {
            "-->"
        } else if rest.starts_with("<!DOCTYPE") {
            ">"
        } else {
            break;
        };
        match rest.split_once(end) {
            Some((_, after)) => rest = after.trim_start(),
            None => return false,
        }
    }
    let Some(tag) = rest.strip_prefix('<') else {
        return false;
    };
    let name = tag
        .split(|c: char| c.is_whitespace() || matches!(c, '>' | '/'))
        .next()
        .unwrap_or_default();
    matches!(name, "svg" | "svg:svg") && rest.trim_end().ends_with('>')
}

#[cfg(test)]
mod tests {
    use super::*;
    use openbnet_core::transport::MemoryTransport;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
    const URL: &str = "https://bnetcmsus-a.akamaihd.net/cms/a.jpg";

    fn web(url: &str) -> ImageRef {
        ImageRef::Web {
            url: url.to_owned(),
        }
    }

    #[test]
    fn kinds_are_told_by_content() {
        assert!(matches!(sniff(PNG.to_vec()), Ok(Image::Raster(_))));
        assert!(matches!(sniff(b"\xff\xd8\xff\xe0".to_vec()), Ok(Image::Raster(_))));
        assert!(matches!(sniff(b"RIFF\x01\0\0\0WEBPVP8 ".to_vec()), Ok(Image::Raster(_))));
        for svg in [
            "<svg/>",
            "\u{feff}<?xml version=\"1.0\"?>\n<!-- <x> -->\n<!DOCTYPE svg PUBLIC \"a\">\n\
             <svg xmlns=\"http://www.w3.org/2000/svg\"></svg>\n",
        ] {
            assert!(matches!(sniff(svg.into()), Ok(Image::Svg(_))), "{svg}");
        }
        for bad in [
            &b""[..],
            b"GIF89a",
            b"RIFF\x01\0\0\0WAVE",
            b"<html><svg/></html>",
            b"<svgx/>",
            b"<svg",
            b"<svg>\xff</svg>",
            b"<?xml",
            b"<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>",
        ] {
            assert!(sniff(bad.to_vec()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn other_hosts_are_refused_without_a_request() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        for url in [
            "https://images.example/a.png",
            "http://bnetcmsus-a.akamaihd.net/a.png",
            "https://bnetcmsus-a.akamaihd.net.example/a.png",
            "https://bnetcmsus-a.akamaihd.net@images.example/a.png",
            "https://BNETCMSUS-A.akamaihd.net/a.png",
            "file:///etc/passwd",
        ] {
            let transport = MemoryTransport::new().with(url, PNG);
            let error = load(&cache, &transport, &web(url)).unwrap_err();
            assert!(matches!(error, Error::Refused(_)), "{url}: {error}");
        }
        let image = ImageRef::Catalog {
            hash: "../../../../etc/passwd".to_owned(),
            name: String::new(),
        };
        let error = load(&cache, &MemoryTransport::new(), &image).unwrap_err();
        assert!(matches!(error, Error::Refused(_)), "{error}");
    }

    #[test]
    fn web_images_are_cached_unless_unusable() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path());
        let html = MemoryTransport::new().with(URL, &b"<html>"[..]);
        assert!(load(&cache, &html, &web(URL)).is_err());

        let online = MemoryTransport::new().with(URL, PNG);
        let offline = MemoryTransport::new();
        assert!(load(&cache, &offline, &web(URL)).is_err());
        load(&cache, &online, &web(URL)).unwrap();
        assert_eq!(load(&cache, &offline, &web(URL)).unwrap(), Image::Raster(PNG.to_vec()));
    }

    #[test]
    fn unwritable_cache_does_not_matter() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let cache = Cache::new(file.path());
        let online = MemoryTransport::new().with(URL, PNG);
        load(&cache, &online, &web(URL)).unwrap();
    }

    #[test]
    fn only_the_scaling_host_gets_parameters() {
        let url = format!("https://{SCALING_HOST}/a.png");
        assert_eq!(scaled(url.clone(), 800), format!("{url}?width=800&disable=upscale"));
        assert_eq!(scaled(format!("{url}?x"), 800), format!("{url}?x"));
        assert_eq!(scaled(URL.to_owned(), 800), URL);
        assert!(is_allowed(&scaled(url, 800)));
    }
}
