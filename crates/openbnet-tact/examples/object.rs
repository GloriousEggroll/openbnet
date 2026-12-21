// SPDX-License-Identifier: GPL-3.0-or-later
//! Downloads and decodes one object of a product's current build, named by a
//! field of its build config, for looking at formats openbnet does not read.
//!
//! `cargo run -p openbnet-tact --example object -- <product> <field> <out-file>`
//!
//! The field's last key is taken as a content key when the encoding table
//! has it, else as an encoding key. Loose objects and archives are tried.

use std::process::ExitCode;

use openbnet_core::ribbit::{Region, Ribbit};
use openbnet_core::transport::HttpTransport;
use openbnet_tact::fetch::Cdn;
use openbnet_tact::{blte, keys, Key};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [product, field, out] = &args[..] else {
        eprintln!("usage: object <product> <field> <out-file>");
        return ExitCode::from(2);
    };
    match run(product, field, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(product: &str, field: &str, out: &str) -> Result<(), Box<dyn std::error::Error>> {
    let transport = HttpTransport::new();
    let ribbit = Ribbit::new(&transport, Region::Us);
    let version = ribbit.version(product)?;
    let cdn = Cdn::new(HttpTransport::new(), ribbit.cdn(product)?)?;
    if let Some(ring) = version.key_ring.as_deref().filter(|ring| !ring.is_empty()) {
        let text = cdn.config_bytes(&Key::parse(ring, "KeyRing")?)?;
        eprintln!("keys: {}", keys::add_key_ring(&String::from_utf8_lossy(&text)));
    }
    let build = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig")?)?;
    let cdn_config = cdn.cdn_config(&Key::parse(&version.cdn_config, "CDNConfig")?)?;
    for key in build.config().keys().filter(|_| !field.contains(':')) {
        eprintln!("build: {key} = {}", build.get(key).unwrap_or_default().join(" "));
    }
    let given;
    let values = match field.split_once(':') {
        Some((_, key)) => {
            given = [key.to_owned()];
            &given[..]
        }
        None => build.get(field).ok_or("no such field")?,
    };
    eprintln!("{field} = {}", values.join(" "));
    let first = Key::parse(&values[0], "field")?;
    let encoding = cdn.encoding_table(&build)?;
    if std::env::var_os("SUMMARY").is_some() {
        for key in cdn_config.config().keys() {
            let values = cdn_config.get(key).unwrap_or_default();
            eprintln!("cdn: {key}: {} values, first {:?}", values.len(), values.first());
        }
        let sizes: Vec<u64> = encoding.entries().map(|entry| entry.size).collect();
        let multi = encoding.entries().filter(|entry| entry.encoding_keys.len() > 1).count();
        eprintln!("encoding: {} entries, {multi} with several keys", sizes.len());
        let mut sorted = sizes.clone();
        sorted.sort_unstable();
        let total: u64 = sizes.iter().sum();
        eprintln!("sizes: min {:?} median {:?} max {:?}, total {total}",
            sorted.first(), sorted.get(sorted.len() / 2), sorted.last());
        if let Some(path) = std::env::var_os("DUMP") {
            let lines: Vec<String> = encoding
                .entries()
                .map(|entry| format!("{} {} {}", entry.content_key, entry.size, entry.encoding_keys[0]))
                .collect();
            std::fs::write(path, lines.join("\n"))?;
        }
        return Ok(());
    }
    let ekey = match encoding.lookup(&first).filter(|_| !field.starts_with("ekey:")) {
        Some(entry) => {
            eprintln!("content key, size {}, encoding keys {}", entry.size, entry.encoding_keys.len());
            entry.encoding_keys[0]
        }
        None => Key::parse(values.last().unwrap(), "field")?,
    };
    let bytes = match cdn.encoded_object(&ekey) {
        Ok(bytes) => {
            eprintln!("loose, {} bytes", bytes.len());
            bytes
        }
        Err(_) => {
            let mut found = None;
            for archive in cdn_config.archives()? {
                let index = cdn.archive_index(&archive)?;
                if let Some(entry) = index.find(&ekey) {
                    eprintln!("in archive {archive}, {} bytes", entry.size);
                    let range = cdn.archive_range(&archive, entry.offset, u64::from(entry.size))?;
                    found = Some(range);
                    break;
                }
            }
            found.ok_or("in no archive")?
        }
    };
    let decoded = match blte::decode(&bytes, 1 << 31) {
        Ok(decoded) => decoded,
        Err(error) => {
            eprintln!("not BLTE ({error}); kept as it is");
            bytes
        }
    };
    std::fs::write(out, &decoded)?;
    eprintln!("wrote {} bytes", decoded.len());
    Ok(())
}
