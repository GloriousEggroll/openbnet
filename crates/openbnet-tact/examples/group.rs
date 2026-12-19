// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks the archive indexes of an installation, and that the combined
//! index built from them has the name the CDN config gives. Writes nothing.
//!
//! `cargo run -p openbnet-tact --example group -- <CDN config> <Data/indices>`

use std::fs;
use std::path::PathBuf;

use openbnet_tact::Key;
use openbnet_tact::config::CdnConfig;
use openbnet_tact::index::ArchiveIndex;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [config, indexes] = paths.as_slice() else {
        return Err("expected a CDN config and a folder of indexes".into());
    };
    let config = CdnConfig::parse(&fs::read(config)?)?;
    let load = |name: &Key| -> Result<ArchiveIndex, Box<dyn std::error::Error>> {
        let bytes = fs::read(indexes.join(format!("{name}.index")))?;
        Ok(ArchiveIndex::parse(bytes, name)?)
    };
    let archives = config.archives()?.iter().map(load).collect::<Result<Vec<_>, _>>()?;
    let total: usize = archives.iter().map(ArchiveIndex::len).sum();
    println!("{} archives, {total} objects", archives.len());
    if let Some(name) = config.file_index()? {
        println!("loose files: {:?}", load(&name).map(|index| index.len()));
    }
    println!("combined: {:?}", ArchiveIndex::group(&archives)?);
    println!("expected: {:?}", config.archive_group()?);
    Ok(())
}
