// SPDX-License-Identifier: GPL-3.0-or-later
//! Fetching content-addressed objects from the product CDNs.

use md5::{Digest, Md5};

use crate::product_config::ProductConfig;
use crate::ribbit::{CdnRecord, content_hash};
use crate::transport::Transport;
use crate::{Error, Result};

/// Product configs are small JSON documents (tens of KiB).
const CONFIG_LIMIT: u64 = 8 * 1024 * 1024;

impl CdnRecord {
    /// Base URLs (no trailing slash) to try in order: the advertised HTTPS
    /// servers first, then the plain HTTP ones. Everything fetched from them
    /// is verified against its content hash, so order is a privacy and
    /// reliability preference, not a trust decision.
    pub fn server_bases(&self) -> Vec<String> {
        let mut bases: Vec<String> = Vec::new();
        let mut add = |base: String| {
            if !bases.contains(&base) {
                bases.push(base);
            }
        };

        let servers: Vec<&str> = self
            .servers
            .iter()
            .filter_map(|server| server_base(server))
            .collect();
        for scheme in ["https://", "http://"] {
            for server in servers.iter().filter(|server| server.starts_with(scheme)) {
                add((*server).to_owned());
            }
        }
        for host in &self.hosts {
            if is_host(host) {
                add(format!("http://{host}"));
            }
        }
        bases
    }
}

/// URL of the config object `hash` under `config_path` on the server `base`.
pub fn config_url(base: &str, config_path: &str, hash: &str) -> String {
    format!(
        "{base}/{}/{}/{}/{hash}",
        config_path.trim_matches('/'),
        &hash[..2],
        &hash[2..4]
    )
}

/// Downloads and parses the product config `hash`, trying each server of
/// `cdn` until one returns bytes whose MD5 is `hash`.
pub fn fetch_product_config(
    transport: &impl Transport,
    cdn: &CdnRecord,
    hash: &str,
) -> Result<ProductConfig> {
    let hash = content_hash(hash, "ProductConfig")?;
    if !is_url_path(&cdn.config_path) {
        return Err(Error::UnsafePath(cdn.config_path.clone()));
    }

    let mut last_error = Error::format("cdns table", "no usable server listed");
    for base in cdn.server_bases() {
        let url = config_url(&base, &cdn.config_path, &hash);
        match transport
            .get(&url, CONFIG_LIMIT)
            .and_then(|bytes| verify_md5(&url, &hash, bytes))
        {
            Ok(bytes) => return ProductConfig::parse(&bytes),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn verify_md5(what: &str, expected: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let actual = hex::encode(Md5::digest(&bytes));
    if actual == expected {
        Ok(bytes)
    } else {
        Err(Error::Integrity {
            what: what.to_owned(),
            expected: expected.to_owned(),
            actual,
        })
    }
}

/// Reduces an advertised server URL to `scheme://host[:port]`, dropping the
/// query parameters the list carries. Returns `None` for anything else.
fn server_base(server: &str) -> Option<&str> {
    let without_query = server.split(['?', '#']).next()?.trim_end_matches('/');
    let host = without_query
        .strip_prefix("https://")
        .or_else(|| without_query.strip_prefix("http://"))?;
    is_host(host).then_some(without_query)
}

fn is_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}

fn is_url_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| segment != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MemoryTransport;

    const CONFIG: &[u8] = br#"{"all":{"config":{"product":"demo"}},"platform":{"win":{"config":{"binaries":{"game":{"relative_path":"Demo.exe"}}}}}}"#;

    fn cdn() -> CdnRecord {
        CdnRecord {
            name: "us".into(),
            path: "tpr/demo".into(),
            hosts: vec!["plain.example".into(), "second.example".into()],
            servers: vec![
                "http://plain.example/?maxhosts=4".into(),
                "https://secure.example/?maxhosts=4&fallback=1".into(),
                "ftp://nope.example/".into(),
            ],
            config_path: "tpr/configs/data".into(),
        }
    }

    fn hash_of(bytes: &[u8]) -> String {
        hex::encode(Md5::digest(bytes))
    }

    #[test]
    fn https_servers_are_tried_first_and_queries_dropped() {
        assert_eq!(
            cdn().server_bases(),
            [
                "https://secure.example",
                "http://plain.example",
                "http://second.example"
            ]
        );
    }

    #[test]
    fn builds_the_two_level_hash_path() {
        assert_eq!(
            config_url("https://h", "tpr/configs/data", "f220f1a2d27b38e9469987ff66e61f04"),
            "https://h/tpr/configs/data/f2/20/f220f1a2d27b38e9469987ff66e61f04"
        );
    }

    #[test]
    fn falls_back_to_the_next_server() {
        let hash = hash_of(CONFIG);
        // Only the last host in the list has the object.
        let url = config_url("http://second.example", "tpr/configs/data", &hash);
        let transport = MemoryTransport::new().with(url, CONFIG);
        let config = fetch_product_config(&transport, &cdn(), &hash).unwrap();
        assert_eq!(config.product, "demo");
    }

    #[test]
    fn corrupted_object_is_rejected_then_good_mirror_is_used() {
        let hash = hash_of(CONFIG);
        let bad = config_url("https://secure.example", "tpr/configs/data", &hash);
        let good = config_url("http://plain.example", "tpr/configs/data", &hash);

        let only_bad = MemoryTransport::new().with(bad, &b"{\"tampered\":true}"[..]);
        // The last error is the missing mirror; the tampered body never parses.
        assert!(fetch_product_config(&only_bad, &cdn(), &hash).is_err());

        let mut one_host = cdn();
        one_host.hosts.clear();
        one_host.servers = vec!["https://secure.example".into()];
        let error = fetch_product_config(&only_bad, &one_host, &hash).unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");

        let both = only_bad.with(good, CONFIG);
        assert_eq!(fetch_product_config(&both, &cdn(), &hash).unwrap().product, "demo");
    }

    #[test]
    fn rejects_bad_hash_and_config_path() {
        let transport = MemoryTransport::new();
        assert!(fetch_product_config(&transport, &cdn(), "../../x").is_err());

        let mut record = cdn();
        record.config_path = "tpr/../../secret".into();
        let error = fetch_product_config(&transport, &record, &hash_of(CONFIG)).unwrap_err();
        assert!(matches!(error, Error::UnsafePath(_)), "{error}");
    }
}
