// SPDX-License-Identifier: GPL-3.0-or-later
//! Plans an install of a product's current build from the public CDN.
//!
//! `cargo run -p openbnet-tact --example plan -- <product> [region] [locale]`
//!
//! Downloads only the build and CDN configs, the encoding table and the
//! install and download manifests, every one verified by its MD5.
//!
//! `TAGS="Windows enUS"` sets the tags of the installation. With
//! `IDX=<folder>`, compares the objects to load with those in the `.idx`
//! files of an installation there.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use openbnet_core::ribbit::Region;
use openbnet_core::transport::HttpTransport;
use openbnet_tact::fetch::resolve_build;
use openbnet_tact::tags::TagQuery;
use openbnet_tact::{Error, Key};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(product) = args.first() else {
        eprintln!("usage: plan <product> [region] [locale]");
        return ExitCode::from(2);
    };
    let region_code = args.get(1).map_or("us", String::as_str);
    let Some(region) = Region::ALL.into_iter().find(|r| r.code() == region_code) else {
        eprintln!("unknown region `{region_code}` (expected us, eu, kr or tw)");
        return ExitCode::from(2);
    };
    let locale = args.get(2).map_or("enUS", String::as_str);

    match plan(product, region, locale) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            match &error {
                Error::Encrypted { .. } => eprintln!(
                    "error: {error}\nThis build's manifests are encrypted; \
                     decryption is not supported."
                ),
                Error::Unsupported { .. } => {
                    eprintln!(
                        "error: {error}\nThis build uses a format openbnet does not support yet."
                    )
                }
                _ => eprintln!("error: {error}"),
            }
            ExitCode::FAILURE
        }
    }
}

fn plan(product: &str, region: Region, locale: &str) -> openbnet_tact::Result<()> {
    let build = resolve_build(HttpTransport::new(), product, region)?;
    let config = &build.build_config;
    println!("product:     {product} ({})", region.code());
    println!("version:     {}", build.version.versions_name);
    println!("build name:  {}", config.build_name().unwrap_or_else(|| "-".into()));
    println!("build uid:   {}", config.build_uid().unwrap_or_else(|| "-".into()));
    if let Some(key_ring) = &build.version.key_ring {
        println!("key ring:    {key_ring} (some content may be encrypted)");
    }
    println!("encoding:    {} content keys", build.encoding.len());
    println!(
        "install:     {} entries, {} tags",
        build.install.entries().len(),
        build.install.tags().len()
    );
    println!("tags offered (by type):");
    for (kind, names) in build.install.tags_by_kind() {
        println!("  type {kind:>5}: {}", names.join(" "));
    }

    let requested = ["Windows", "x86_64", locale];
    let selection = build.install.select(&requested);
    println!("selection for {}:", requested.join(" + "));
    if !selection.unknown.is_empty() {
        println!("  not offered (ignored): {}", selection.unknown.join(" "));
    }
    println!(
        "  {} files, {} bytes ({:.1} MiB)",
        selection.entries.len(),
        selection.total_size(),
        selection.total_size() as f64 / (1024.0 * 1024.0)
    );
    for entry in selection.entries.iter().take(10) {
        let path = entry.relative_path()?;
        let encoding_key = build
            .encoding
            .lookup(&entry.content_key)
            .and_then(|found| found.encoding_keys.first())
            .map_or_else(|| "(not in encoding table)".to_owned(), ToString::to_string);
        println!("  {:>12}  {encoding_key}  {}", entry.size, path.display());
    }

    let tags = std::env::var("TAGS").unwrap_or_else(|_| format!("Windows x86_64? {locale}"));
    let query = TagQuery::parse(&tags);
    let download = build.cdn.download_manifest(config, &build.encoding)?;
    let mut kinds: BTreeMap<u16, Vec<&str>> = BTreeMap::new();
    for tag in download.tags() {
        kinds.entry(tag.kind).or_default().push(&tag.name);
    }
    for (kind, names) in kinds {
        println!("download type {kind:>5}: {}", names.join(" "));
    }
    println!("tags `{query}`:");
    println!("  not offered: {:?}", query.select(download.tags(), 0).unknown);
    let files: Vec<_> = build.install.wanted(&query).collect();
    let size: u64 = files.iter().map(|file| u64::from(file.size)).sum();
    println!("  install:  {} files, {:.2} GiB", files.len(), gib(size));
    let objects: Vec<_> = download.wanted(&query).collect();
    let size: u64 = objects.iter().map(|object| object.size).sum();
    println!("  download: {} objects, {:.2} GiB", objects.len(), gib(size));
    let size: u64 = download.entries().iter().map(|object| object.size).sum();
    println!("  of        {} objects, {:.2} GiB", download.entries().len(), gib(size));
    let mut levels: BTreeMap<i8, u64> = BTreeMap::new();
    for object in &objects {
        *levels.entry(object.priority).or_default() += object.size;
    }
    let levels: Vec<_> = levels.into_iter().map(|(level, size)| (level, gib(size))).collect();
    println!("  by priority (GiB): {levels:.2?}");

    if let Ok(folder) = std::env::var("IDX") {
        let local = local_keys(folder.as_ref()).expect("an installation's Data/data");
        let wanted: HashSet<[u8; 9]> = objects.iter().map(|object| short(&object.key)).collect();
        let missing: Vec<_> =
            objects.iter().filter(|object| !local.contains(&short(&object.key))).collect();
        let all: HashSet<[u8; 9]> = download.entries().iter().map(|e| short(&e.key)).collect();
        println!("local: {} objects", local.len());
        println!(
            "  wanted, not there: {} ({:.3} GiB)",
            missing.len(),
            gib(missing.iter().map(|object| object.size).sum())
        );
        println!("  tag: wanted objects there / not there (GiB)");
        let selected = query.select(download.tags(), download.entries().len());
        for tag in download.tags() {
            let mut sizes = [0; 2];
            for (index, object) in download.entries().iter().enumerate() {
                if selected.contains(index) && tag.contains(index) {
                    sizes[usize::from(!local.contains(&short(&object.key)))] += object.size;
                }
            }
            println!("  {:>10}: {:.2} / {:.2}", tag.name, gib(sizes[0]), gib(sizes[1]));
        }
        let extra: Vec<_> = local.difference(&wanted).collect();
        println!("  there, not wanted: {}", extra.len());
        let known = extra.iter().filter(|key| all.contains(**key)).count();
        println!("  of these in the manifest: {known}");
        // The build's own tables, which its config names by encoding key.
        let mut own: HashSet<[u8; 9]> = HashSet::new();
        for name in config.config().keys() {
            let words = config.get(name).unwrap_or_default();
            own.extend(words.iter().filter_map(|word| Key::from_hex(word)).map(|key| short(&key)));
        }
        let segment = |key: &[u8; 9]| extra.iter().filter(|other| other[2..] == key[2..]).count();
        let named = extra.iter().filter(|key| own.contains(**key)).count();
        println!("  named in the build config: {named}");
        let headers = extra.iter().filter(|key| segment(key) > 9).count();
        println!("  headers of data files: {headers}");
        let files: HashSet<Key> = files
            .iter()
            .filter_map(|file| build.encoding.lookup(&file.content_key))
            .flat_map(|found| found.encoding_keys.to_vec())
            .collect();
        let loose = missing.iter().filter(|object| files.contains(&object.key)).count();
        println!("not there, but files of the install manifest: {loose} of {}", missing.len());
    }
    Ok(())
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 30)
}

/// Local indexes only have the first bytes of a key.
fn short(key: &Key) -> [u8; 9] {
    std::array::from_fn(|index| key.0[index])
}

/// Keys in the newest `.idx` file of each bucket.
fn local_keys(folder: &Path) -> std::io::Result<HashSet<[u8; 9]>> {
    let mut newest: BTreeMap<String, PathBuf> = BTreeMap::new();
    let entries = fs::read_dir(folder)?.flatten();
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths.into_iter().filter(|path| path.extension().is_some_and(|e| e == "idx")) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        newest.insert(name.chars().take(2).collect(), path);
    }
    let mut keys = HashSet::new();
    for path in newest.values() {
        let bytes = fs::read(path)?;
        let size = u32::from_le_bytes(std::array::from_fn(|index| bytes[32 + index])) as usize;
        for record in bytes[40..40 + size].chunks_exact(18) {
            keys.insert(std::array::from_fn(|index| record[index]));
        }
    }
    Ok(keys)
}
