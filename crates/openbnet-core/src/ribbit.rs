// SPDX-License-Identifier: GPL-3.0-or-later
//! Client for the public version service ("Ribbit" over HTTPS).
//!
//! `https://{region}.version.battle.net/v2/` publishes, per product code, the
//! current build of every region (`versions`) and where its content is hosted
//! (`cdns`). The responses are [BPSV tables](crate::bpsv).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::bpsv::{Row, Table};
use crate::transport::Transport;
use crate::{Error, Result};

/// Largest version-service response accepted. The full product summary is
/// the biggest one and is well under 100 KiB.
const RESPONSE_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Region {
    #[default]
    Us,
    Eu,
    Kr,
    Tw,
}

impl Region {
    pub const ALL: [Region; 4] = [Region::Us, Region::Eu, Region::Kr, Region::Tw];

    /// Code used in host names and in the `Region`/`Name` columns.
    pub fn code(self) -> &'static str {
        match self {
            Region::Us => "us",
            Region::Eu => "eu",
            Region::Kr => "kr",
            Region::Tw => "tw",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Region::Us => "Americas",
            Region::Eu => "Europe",
            Region::Kr => "Korea",
            Region::Tw => "Taiwan",
        }
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One row of a product's `versions` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRecord {
    pub region: String,
    pub build_config: String,
    pub cdn_config: String,
    pub key_ring: Option<String>,
    pub build_id: u32,
    /// Human-readable version, e.g. `3.0.1.24371`.
    pub versions_name: String,
    pub product_config: String,
}

/// One row of a product's `cdns` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdnRecord {
    pub name: String,
    /// Content path of the product on every host, e.g. `tpr/war3`.
    pub path: String,
    pub hosts: Vec<String>,
    /// Full server URLs, possibly carrying query parameters.
    pub servers: Vec<String>,
    /// Path product configs live under, e.g. `tpr/configs/data`.
    pub config_path: String,
}

/// One row of the product summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRecord {
    pub product: String,
    pub seqn: u64,
    /// Empty for the `versions` table, `cdn` or `bgdl` for the others.
    pub flags: String,
}

pub struct Ribbit<T> {
    transport: T,
    region: Region,
    base: String,
}

impl<T: Transport> Ribbit<T> {
    pub fn new(transport: T, region: Region) -> Self {
        let base = format!("https://{}.version.battle.net/v2", region.code());
        Self::with_base(transport, region, base)
    }

    /// Uses `base` (no trailing slash) instead of the public host.
    pub fn with_base(transport: T, region: Region, base: impl Into<String>) -> Self {
        Self {
            transport,
            region,
            base: base.into(),
        }
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn summary(&self) -> Result<Vec<SummaryRecord>> {
        let table = self.table(&format!("{}/summary", self.base))?;
        table
            .rows()
            .map(|row| {
                Ok(SummaryRecord {
                    product: row.require("Product", "summary")?.to_owned(),
                    seqn: decimal(row.require("Seqn", "summary")?, "summary Seqn")?,
                    flags: row.get("Flags").unwrap_or_default().to_owned(),
                })
            })
            .collect()
    }

    pub fn versions(&self, product: &str) -> Result<Vec<VersionRecord>> {
        let url = format!("{}/products/{}/versions", self.base, checked(product)?);
        self.table(&url)?.rows().map(version_record).collect()
    }

    pub fn cdns(&self, product: &str) -> Result<Vec<CdnRecord>> {
        let url = format!("{}/products/{}/cdns", self.base, checked(product)?);
        self.table(&url)?.rows().map(cdn_record).collect()
    }

    /// The build currently published for this client's region.
    pub fn version(&self, product: &str) -> Result<VersionRecord> {
        let code = self.region.code();
        self.versions(product)?
            .into_iter()
            .find(|record| record.region == code)
            .ok_or_else(|| Error::NoBuild {
                product: product.to_owned(),
                region: code.to_owned(),
            })
    }

    /// The build that players may download before it is released, if the
    /// publisher offers one for this client's region. Most products do not
    /// have that table at all, which is an error like any other.
    pub fn background(&self, product: &str) -> Result<Option<VersionRecord>> {
        let url = format!("{}/products/{}/bgdl", self.base, checked(product)?);
        let table = self.table(&url)?;
        let code = self.region.code();
        let mine = table.rows().find(|row| row.get("Region") == Some(code));
        mine.map(version_record).transpose()
    }

    /// The CDN record for this client's region.
    pub fn cdn(&self, product: &str) -> Result<CdnRecord> {
        let code = self.region.code();
        self.cdns(product)?
            .into_iter()
            .find(|record| record.name == code)
            .ok_or_else(|| Error::NoCdn {
                product: product.to_owned(),
                region: code.to_owned(),
            })
    }

    fn table(&self, url: &str) -> Result<Table> {
        let body = self.transport.get(url, RESPONSE_LIMIT)?;
        let text = String::from_utf8(body)
            .map_err(|_| Error::format("version service response", "not valid UTF-8"))?;
        Table::parse(&text)
    }
}

/// Product codes end up in URLs, so only the characters real codes use are
/// accepted.
pub fn is_valid_product(product: &str) -> bool {
    !product.is_empty()
        && product.len() <= 64
        && product
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn checked(product: &str) -> Result<&str> {
    if is_valid_product(product) {
        Ok(product)
    } else {
        Err(Error::InvalidProduct(product.to_owned()))
    }
}

fn version_record(row: Row<'_>) -> Result<VersionRecord> {
    const WHAT: &str = "versions table";
    Ok(VersionRecord {
        region: row.require("Region", WHAT)?.to_owned(),
        build_config: content_hash(row.require("BuildConfig", WHAT)?, "BuildConfig")?,
        cdn_config: content_hash(row.require("CDNConfig", WHAT)?, "CDNConfig")?,
        key_ring: row
            .get_non_empty("KeyRing")
            .map(|value| content_hash(value, "KeyRing"))
            .transpose()?,
        build_id: decimal(row.require("BuildId", WHAT)?, "BuildId")?,
        versions_name: row.require("VersionsName", WHAT)?.to_owned(),
        product_config: content_hash(row.require("ProductConfig", WHAT)?, "ProductConfig")?,
    })
}

fn cdn_record(row: Row<'_>) -> Result<CdnRecord> {
    const WHAT: &str = "cdns table";
    let list = |column: &str| -> Vec<String> {
        row.get(column)
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    Ok(CdnRecord {
        name: row.require("Name", WHAT)?.to_owned(),
        path: row.require("Path", WHAT)?.to_owned(),
        hosts: list("Hosts"),
        servers: list("Servers"),
        config_path: row.require("ConfigPath", WHAT)?.to_owned(),
    })
}

/// Validates a 16-byte content hash written as 32 hex digits and returns it
/// lower-cased. Hashes are spliced into CDN URLs, so nothing else is accepted.
pub(crate) fn content_hash(value: &str, what: &'static str) -> Result<String> {
    if value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(value.to_ascii_lowercase())
    } else {
        Err(Error::format(what, format!("`{value}` is not a 32-digit hex hash")))
    }
}

fn decimal<N: std::str::FromStr>(value: &str, what: &'static str) -> Result<N> {
    value
        .trim()
        .parse()
        .map_err(|_| Error::format(what, format!("`{value}` is not a number")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MemoryTransport;

    const BASE: &str = "https://test.invalid/v2";

    const VERSIONS: &str = "\
Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|KeyRing!HEX:16|BuildId!DEC:4|VersionsName!String:0|ProductConfig!HEX:16
## seqn = 4086085
us|DD5E630E7A6AD6466075EB1C50E283AF|989ada303d8ecd52bb65716c5dd97453||24371|3.0.1.24371|f220f1a2d27b38e9469987ff66e61f04
eu|dd5e630e7a6ad6466075eb1c50e283af|989ada303d8ecd52bb65716c5dd97453|3ca57fe7319a297346440e4d2a03a0cd|24372|3.0.2.24372|f220f1a2d27b38e9469987ff66e61f04
";

    const CDNS: &str = "\
Name!STRING:0|Path!STRING:0|Hosts!STRING:0|Servers!STRING:0|ConfigPath!STRING:0
## seqn = 3719874
us|tpr/war3|level3.example us.cdn.example|http://level3.example/?maxhosts=4 https://us.cdn.example/?maxhosts=4&fallback=1|tpr/configs/data
";

    fn client(region: Region) -> Ribbit<MemoryTransport> {
        let transport = MemoryTransport::new()
            .with(format!("{BASE}/products/w3/versions"), VERSIONS)
            .with(format!("{BASE}/products/w3/cdns"), CDNS)
            .with(
                format!("{BASE}/summary"),
                "Product!STRING:0|Seqn!DEC:4|Flags!STRING:0\n## seqn = 9\nw3|3719874|cdn\nw3|4086085|\n",
            );
        Ribbit::with_base(transport, region, BASE)
    }

    #[test]
    fn selects_the_build_of_the_configured_region() {
        let us = client(Region::Us).version("w3").unwrap();
        assert_eq!(us.versions_name, "3.0.1.24371");
        assert_eq!(us.build_id, 24371);
        assert_eq!(us.key_ring, None);
        // Hashes are normalised to lower case.
        assert_eq!(us.build_config, "dd5e630e7a6ad6466075eb1c50e283af");

        let eu = client(Region::Eu).version("w3").unwrap();
        assert_eq!(eu.versions_name, "3.0.2.24372");
        assert_eq!(
            eu.key_ring.as_deref(),
            Some("3ca57fe7319a297346440e4d2a03a0cd")
        );
    }

    #[test]
    fn missing_region_is_reported_not_substituted() {
        let error = client(Region::Kr).version("w3").unwrap_err();
        assert!(matches!(error, Error::NoBuild { .. }), "{error}");
        let error = client(Region::Eu).cdn("w3").unwrap_err();
        assert!(matches!(error, Error::NoCdn { .. }), "{error}");
    }

    #[test]
    fn parses_cdn_lists() {
        let cdn = client(Region::Us).cdn("w3").unwrap();
        assert_eq!(cdn.path, "tpr/war3");
        assert_eq!(cdn.config_path, "tpr/configs/data");
        assert_eq!(cdn.hosts, ["level3.example", "us.cdn.example"]);
        assert_eq!(cdn.servers.len(), 2);
    }

    #[test]
    fn parses_summary() {
        let summary = client(Region::Us).summary().unwrap();
        assert_eq!(summary.len(), 2);
        assert_eq!(summary[0].flags, "cdn");
        assert_eq!(summary[1].seqn, 4086085);
    }

    #[test]
    fn rejects_product_codes_that_could_alter_the_url() {
        for bad in ["", "../summary", "w3/versions", "W3", "w3?x=1", "w 3"] {
            let error = client(Region::Us).versions(bad).unwrap_err();
            assert!(matches!(error, Error::InvalidProduct(_)), "{bad:?}: {error}");
        }
        assert!(is_valid_product("wow_classic_era"));
        assert!(is_valid_product("w3-legacy-tft"));
    }

    #[test]
    fn rejects_malformed_hashes() {
        let bad = VERSIONS.replace("989ada303d8ecd52bb65716c5dd97453||24371", "../../etc||24371");
        let transport = MemoryTransport::new().with(format!("{BASE}/products/w3/versions"), bad);
        let error = Ribbit::with_base(transport, Region::Us, BASE)
            .versions("w3")
            .unwrap_err();
        assert!(matches!(error, Error::Format { .. }), "{error}");
    }
}
