// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes `.build.info`, the table in every installation that says what is
//! in it. Games read it to find their storage.

use std::fs;
use std::io;
use std::path::Path;

use openbnet_core::bpsv::Table;
use openbnet_core::install::BUILD_INFO;
use openbnet_core::ribbit::{CdnRecord, VersionRecord};

const COLUMNS: [(&str, &str); 15] = [
    ("Branch", "STRING:0"),
    ("Active", "DEC:1"),
    ("Build Key", "HEX:16"),
    ("CDN Key", "HEX:16"),
    ("Install Key", "HEX:16"),
    ("IM Size", "DEC:4"),
    ("CDN Path", "STRING:0"),
    ("CDN Hosts", "STRING:0"),
    ("CDN Servers", "STRING:0"),
    ("Tags", "STRING:0"),
    ("Armadillo", "STRING:0"),
    ("Last Activated", "STRING:0"),
    ("Version", "STRING:0"),
    ("KeyRing", "HEX:16"),
    ("Product", "STRING:0"),
];

/// The row of one installed product.
pub struct Row<'a> {
    pub product: &'a str,
    pub version: &'a VersionRecord,
    pub cdn: &'a CdnRecord,
    pub tags: &'a str,
}

impl Row<'_> {
    fn cell(&self, column: &str) -> String {
        match column {
            "Branch" => self.version.region.clone(),
            "Active" => "1".to_owned(),
            "Build Key" => self.version.build_config.clone(),
            "CDN Key" => self.version.cdn_config.clone(),
            "CDN Path" => self.cdn.path.clone(),
            "CDN Hosts" => self.cdn.hosts.join(" "),
            "CDN Servers" => self.cdn.servers.join(" "),
            "Tags" => self.tags.to_owned(),
            "Version" => self.version.versions_name.clone(),
            "KeyRing" => self.version.key_ring.clone().unwrap_or_default(),
            "Product" => self.product.to_owned(),
            _ => String::new(),
        }
    }
}

/// The table with `row` added, in place of the product's row before. Rows
/// of other products in the same folder stay as they are.
pub fn merged(existing: Option<&str>, row: &Row<'_>) -> String {
    let table = existing.and_then(|text| Table::parse(text).ok());
    let mut lines = vec![header()];
    for old in table.iter().flat_map(Table::rows) {
        let product = old.get("Product").unwrap_or_default();
        let same_family = old.get("CDN Path") == Some(row.cdn.path.as_str());
        // A row without a product is the only one of its family.
        if product == row.product || (product.is_empty() && same_family) {
            continue;
        }
        let cells = COLUMNS.map(|(name, _)| clean(old.get(name).unwrap_or_default()));
        lines.push(cells.join("|"));
    }
    lines.push(COLUMNS.map(|(name, _)| clean(&row.cell(name))).join("|"));
    lines.push(String::new());
    lines.join("\n")
}

/// The table without the row of `product`, which has the CDN path `family`.
pub fn without(existing: &str, product: &str, family: &str) -> String {
    let table = Table::parse(existing).ok();
    let others = table.iter().flat_map(Table::rows);
    let others = others.filter(|row| {
        let name = row.get("Product").unwrap_or_default();
        name != product && !(name.is_empty() && row.get("CDN Path") == Some(family))
    });
    let cells = |row: openbnet_core::bpsv::Row<'_>| {
        COLUMNS.map(|(name, _)| clean(row.get(name).unwrap_or_default())).join("|")
    };
    let lines = [header()].into_iter().chain(others.map(cells)).chain([String::new()]);
    lines.collect::<Vec<_>>().join("\n")
}

fn header() -> String {
    COLUMNS.map(|(name, kind)| format!("{name}!{kind}")).join("|")
}

/// A cell cannot hold what ends it.
fn clean(cell: &str) -> String {
    cell.replace(['|', '\n', '\r'], " ")
}

pub fn write(root: &Path, row: &Row<'_>) -> io::Result<()> {
    let path = root.join(BUILD_INFO);
    let existing = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    crate::disk::write(&path, merged(existing.as_deref(), row).as_bytes())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use openbnet_core::install::Install;

    use super::*;

    fn version(build: char) -> VersionRecord {
        let text = format!(
            "Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|KeyRing!HEX:16|BuildId!DEC:4|\
             VersionsName!String:0|ProductConfig!HEX:16\nus|{}|{}||1|1.{build}|{}\n",
            build.to_string().repeat(32),
            "c".repeat(32),
            "d".repeat(32),
        );
        crate::tests::version_from(&text)
    }

    fn cdn(path: &str) -> CdnRecord {
        CdnRecord {
            name: "us".into(),
            path: path.into(),
            hosts: vec!["a.example".into(), "b.example".into()],
            servers: vec!["https://a.example/?maxhosts=4".into()],
            config_path: "tpr/configs/data".into(),
        }
    }

    #[test]
    fn products_in_one_folder_keep_their_rows() {
        let (one, two, three, cdn) = (version('1'), version('2'), version('3'), cdn("tpr/demo"));
        let row = |product, version| Row { product, version, cdn: &cdn, tags: "Windows enUS" };
        let first = merged(None, &row("demo", &one));
        let second = merged(Some(&first), &row("demo_test", &two));
        let third = merged(Some(&second), &row("demo", &three));
        let install = Install::parse(PathBuf::new(), &third).unwrap();
        assert_eq!(install.builds.len(), 2);
        let demo = install.build("demo").unwrap();
        assert_eq!((demo.version.as_str(), demo.active), ("1.3", true));
        assert_eq!(demo.tags, "Windows enUS");
        assert_eq!(install.build("demo_test").unwrap().version, "1.2");
    }

    #[test]
    fn a_row_without_a_product_is_replaced_by_its_family() {
        let (one, two, cdn) = (version('1'), version('2'), cdn("tpr/demo"));
        let unnamed = merged(None, &Row { product: "", version: &one, cdn: &cdn, tags: "" });
        let named = Row { product: "demo", version: &two, cdn: &cdn, tags: "" };
        let text = merged(Some(&unnamed), &named);
        assert_eq!(Install::parse(PathBuf::new(), &text).unwrap().builds.len(), 1);
    }
}
