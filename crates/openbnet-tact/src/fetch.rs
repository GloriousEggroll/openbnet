// SPDX-License-Identifier: GPL-3.0-or-later
//! Downloading configs and loose data objects from a product's CDN, and
//! resolving a build down to its install manifest.
//!
//! Every object is content-addressed, so every download is verified: configs
//! by the MD5 of their body, data objects by the MD5 of their BLTE header
//! (the encoding key) and, once decoded, by the MD5 of the content (the
//! content key). A server that returns anything else is skipped in favour of
//! the next one.
//!
//! Most data is not in loose objects but in archives: an [archive
//! index](crate::index) says where, and [`Cdn::archive_range`] loads a part.

use openbnet_core::ribbit::{CdnRecord, Region, Ribbit, VersionRecord};
use openbnet_core::transport::Transport;

use crate::blte;
use crate::config::{BuildConfig, CdnConfig, KeyPair, SizePair};
use crate::download::DownloadManifest;
use crate::encoding::EncodingTable;
use crate::index::ArchiveIndex;
use crate::install::InstallManifest;
use crate::key::Key;
use crate::{Error, Result};

/// Largest config accepted. Build configs are a few KiB; CDN configs of the
/// biggest games list thousands of archives and reach the hundreds of KiB.
pub const CONFIG_LIMIT: u64 = 16 * 1024 * 1024;

/// Largest data object accepted, encoded or decoded, when the build config
/// does not state its size. The encoding table is the biggest object this
/// crate fetches: tens of MiB for large games, so 512 MiB leaves room for
/// growth while still bounding memory use.
pub const DATA_LIMIT: u64 = 512 * 1024 * 1024;

/// A product's CDN: the servers to try and the content path on each.
pub struct Cdn<T> {
    transport: T,
    record: CdnRecord,
    bases: Vec<String>,
}

impl<T: Transport> Cdn<T> {
    /// Fails when the record lists no usable server or its content path
    /// could escape the product's directory.
    pub fn new(transport: T, record: CdnRecord) -> Result<Self> {
        if !is_url_path(&record.path) {
            return Err(Error::UnsafePath(record.path.clone()));
        }
        let bases = record.server_bases();
        if bases.is_empty() {
            return Err(Error::format("cdns table", "no usable server listed"));
        }
        Ok(Cdn {
            transport,
            record,
            bases,
        })
    }

    pub fn record(&self) -> &CdnRecord {
        &self.record
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// `base/path/config/ab/cd/abcd…`
    pub fn config_url(&self, base: &str, hash: &Key) -> String {
        self.object_url(base, "config", hash)
    }

    /// `base/path/data/ab/cd/abcd…`: a loose data object.
    pub fn data_url(&self, base: &str, encoding_key: &Key) -> String {
        self.object_url(base, "data", encoding_key)
    }

    fn object_url(&self, base: &str, kind: &str, key: &Key) -> String {
        let hex = key.to_hex();
        format!(
            "{base}/{}/{kind}/{}/{}/{hex}",
            self.record.path.trim_matches('/'),
            &hex[..2],
            &hex[2..4]
        )
    }

    /// Downloads the config named `hash`, trying each server until one
    /// returns a body whose MD5 is `hash`.
    pub fn config_bytes(&self, hash: &Key) -> Result<Vec<u8>> {
        self.first_success(|base| {
            let url = self.config_url(base, hash);
            let bytes = self.transport.get(&url, CONFIG_LIMIT)?;
            hash.verify(url, &bytes)?;
            Ok(bytes)
        })
    }

    pub fn build_config(&self, hash: &Key) -> Result<BuildConfig> {
        BuildConfig::parse(&self.config_bytes(hash)?)
    }

    pub fn cdn_config(&self, hash: &Key) -> Result<CdnConfig> {
        CdnConfig::parse(&self.config_bytes(hash)?)
    }

    /// Downloads the loose BLTE object `encoding_key`, checking its header
    /// against the key. Not decoded.
    pub fn encoded_object(&self, encoding_key: &Key) -> Result<Vec<u8>> {
        self.first_success(|base| {
            let url = self.data_url(base, encoding_key);
            let bytes = self.transport.get(&url, DATA_LIMIT)?;
            blte::verify_encoding_key(&bytes, encoding_key)?;
            Ok(bytes)
        })
    }

    /// Downloads the loose object `encoding_key` of a build with
    /// `no-frame-encoding`, a bare chunk or a BLTE object, checked as
    /// [`crate::blte::verify_stored`] does. Not decoded.
    pub fn frameless_object(&self, encoding_key: &Key) -> Result<Vec<u8>> {
        self.first_success(|base| {
            let url = self.data_url(base, encoding_key);
            let bytes = self.transport.get(&url, DATA_LIMIT)?;
            crate::blte::verify_stored(&bytes, encoding_key)?;
            Ok(bytes)
        })
    }

    /// Downloads, decodes and verifies the loose object `encoding_key`,
    /// whose decoded bytes must hash to `content_key`. Decoded output is
    /// bounded by `limit`.
    ///
    /// A server whose object fails a check is skipped. Failures that would
    /// repeat on every server (encrypted or unsupported chunks, output over
    /// the limit) are returned at once.
    pub fn decoded_object(&self, encoding_key: &Key, content_key: &Key, limit: u64) -> Result<Vec<u8>> {
        self.first_success(|base| {
            let url = self.data_url(base, encoding_key);
            let bytes = self.transport.get(&url, DATA_LIMIT)?;
            blte::verify_encoding_key(&bytes, encoding_key)?;
            let decoded = blte::decode(&bytes, limit)?;
            content_key.verify(format!("decoded {url}"), &decoded)?;
            Ok(decoded)
        })
    }

    /// Fetches the encoding table the build config names.
    pub fn encoding_table(&self, build: &BuildConfig) -> Result<EncodingTable> {
        let keys = build.encoding()?;
        let limit = decoded_limit(build.encoding_size().ok());
        EncodingTable::parse(&self.decoded_object(&keys.encoding, &keys.content, limit)?)
    }

    /// Fetches the install manifest the build config names, resolving its
    /// encoding key through `encoding` when the config does not give one.
    pub fn install_manifest(&self, build: &BuildConfig, encoding: &EncodingTable) -> Result<InstallManifest> {
        let keys = build.install()?;
        let encoding_key = encoding_key(&keys, encoding)?;
        let limit = decoded_limit(build.install_size().ok());
        InstallManifest::parse(&self.decoded_object(&encoding_key, &keys.content, limit)?)
    }

    /// Fetches the download manifest the build config names.
    pub fn download_manifest(
        &self,
        build: &BuildConfig,
        encoding: &EncodingTable,
    ) -> Result<DownloadManifest> {
        let keys = build.download()?;
        let encoding_key = encoding_key(&keys, encoding)?;
        let limit = decoded_limit(build.download_size().ok());
        DownloadManifest::parse(&self.decoded_object(&encoding_key, &keys.content, limit)?)
    }

    /// Fetches the index of the archive `archive`, or of the loose files if
    /// that is the config's `file-index`. The file itself is
    /// [`ArchiveIndex::bytes`].
    pub fn archive_index(&self, archive: &Key) -> Result<ArchiveIndex> {
        self.first_success(|base| {
            let url = format!("{}.index", self.data_url(base, archive));
            ArchiveIndex::parse(self.transport.get(&url, DATA_LIMIT)?, archive)
        })
    }

    /// Fetches `len` bytes of an archive. Not checked: what they are is up
    /// to the caller, who knows the encoding keys of the objects in there.
    pub fn archive_range(&self, archive: &Key, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.first_success(|base| {
            Ok(self.transport.get_range(&self.data_url(base, archive), offset, len)?)
        })
    }

    fn first_success<R>(&self, mut attempt: impl FnMut(&str) -> Result<R>) -> Result<R> {
        let mut last_error = None;
        for base in &self.bases {
            match attempt(base) {
                Ok(value) => return Ok(value),
                Err(error) if is_server_specific(&error) => last_error = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last_error.unwrap_or_else(|| Error::format("cdns table", "no usable server listed")))
    }
}

/// The config's encoding key of a manifest, or the one `encoding` has for it.
fn encoding_key(keys: &KeyPair, encoding: &EncodingTable) -> Result<Key> {
    let find = || Some(*encoding.lookup(&keys.content)?.encoding_keys.first()?);
    let missing = || Error::NotInEncoding(keys.content.to_hex());
    keys.encoding.or_else(find).ok_or_else(missing)
}

/// Errors another mirror might not reproduce: transport failures and bytes
/// that do not match their name. Anything else is a property of the object
/// itself and would only be fetched again for nothing.
fn is_server_specific(error: &Error) -> bool {
    matches!(
        error,
        Error::Core(_) | Error::Integrity { .. } | Error::Format { .. }
    )
}

/// Decoded-size bound: the size the build config states, else [`DATA_LIMIT`].
fn decoded_limit(size: Option<SizePair>) -> u64 {
    size.map_or(DATA_LIMIT, |size| size.content.min(DATA_LIMIT))
}

/// Characters a CDN content path may use; it is spliced into every URL.
fn is_url_path(path: &str) -> bool {
    !path.is_empty()
        && path.split('/').all(|segment| segment != ".." && segment != ".")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_'))
}

/// Everything needed to plan an install of a product's current build.
pub struct ResolvedBuild<T> {
    pub version: VersionRecord,
    pub cdn: Cdn<T>,
    pub build_config: BuildConfig,
    pub cdn_config: CdnConfig,
    pub encoding: EncodingTable,
    pub install: InstallManifest,
}

/// Product + region → version record → build and CDN configs → encoding
/// table → install manifest, every step verified.
pub fn resolve_build<T: Transport>(transport: T, product: &str, region: Region) -> Result<ResolvedBuild<T>> {
    let ribbit = Ribbit::new(&transport, region);
    let version = ribbit.version(product)?;
    let record = ribbit.cdn(product)?;
    let cdn = Cdn::new(transport, record)?;

    let build_config = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig")?)?;
    let cdn_config = cdn.cdn_config(&Key::parse(&version.cdn_config, "CDNConfig")?)?;
    let encoding = cdn.encoding_table(&build_config)?;
    let install = cdn.install_manifest(&build_config, &encoding)?;
    Ok(ResolvedBuild {
        version,
        cdn,
        build_config,
        cdn_config,
        encoding,
        install,
    })
}

#[cfg(test)]
mod tests {
    use openbnet_core::transport::MemoryTransport;

    use super::*;
    use crate::blte::fixtures as blte_fx;
    use crate::encoding::fixtures as encoding_fx;
    use crate::install::fixtures as install_fx;

    const VERSION_SERVICE: &str = "https://us.version.battle.net/v2/products/demo";
    const PRIMARY: &str = "https://secure.example";
    const SECONDARY: &str = "http://plain.example";

    fn record() -> CdnRecord {
        CdnRecord {
            name: "us".into(),
            path: "tpr/demo".into(),
            hosts: vec!["plain.example".into()],
            servers: vec!["https://secure.example/?maxhosts=4".into()],
            config_path: "tpr/configs/data".into(),
        }
    }

    fn url(base: &str, kind: &str, key: &Key) -> String {
        let hex = key.to_hex();
        format!("{base}/tpr/demo/{kind}/{}/{}/{hex}", &hex[..2], &hex[2..4])
    }

    /// A complete offline CDN for a build with two install files, served by
    /// `base` only.
    fn fixture(base: &str, install_ekey_in_config: bool) -> MemoryTransport {
        let file_a = b"windows binary".as_slice();
        let file_b = b"english text".as_slice();
        let install = install_fx::manifest(
            &[("Windows", 1, &[0, 1]), ("enUS", 3, &[1])],
            &[
                ("Game.exe", Key::md5(file_a), file_a.len() as u32),
                ("Data/enUS/text.dat", Key::md5(file_b), file_b.len() as u32),
            ],
        );
        let install_blte = blte_fx::encode(&install);
        let install_ckey = Key::md5(&install);
        let install_ekey = blte::encoding_key(&install_blte).unwrap();

        let encoding = encoding_fx::table(&[
            (install_ckey, install.len() as u64, vec![install_ekey]),
            (Key::md5(file_a), file_a.len() as u64, vec![Key::md5(b"ea")]),
            (Key::md5(file_b), file_b.len() as u64, vec![Key::md5(b"eb")]),
        ]);
        let encoding_blte = blte_fx::encode(&encoding);
        let encoding_ekey = blte::encoding_key(&encoding_blte).unwrap();

        let install_line = if install_ekey_in_config {
            format!("install = {install_ckey} {install_ekey}\n")
        } else {
            format!("install = {install_ckey}\n")
        };
        let build = format!(
            "# Build Configuration\n\nroot = {}\n{install_line}install-size = {} {}\n\
             encoding = {} {encoding_ekey}\nencoding-size = {} {}\nbuild-name = 1.0-test\nbuild-uid = demo\n",
            Key::md5(b"root"),
            install.len(),
            install_blte.len(),
            Key::md5(&encoding),
            encoding.len(),
            encoding_blte.len(),
        );
        let cdn = format!("archives = {}\n", Key::md5(b"archive"));
        let build_key = Key::md5(build.as_bytes());
        let cdn_key = Key::md5(cdn.as_bytes());

        let versions = format!(
            "Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|KeyRing!HEX:16|BuildId!DEC:4|VersionsName!String:0|ProductConfig!HEX:16\n\
             ## seqn = 1\nus|{build_key}|{cdn_key}||1|1.0|{}\n",
            Key::md5(b"product config")
        );
        let cdns = "Name!STRING:0|Path!STRING:0|Hosts!STRING:0|Servers!STRING:0|ConfigPath!STRING:0\n\
                    ## seqn = 1\nus|tpr/demo|plain.example|https://secure.example/?maxhosts=4|tpr/configs/data\n";

        MemoryTransport::new()
            .with(format!("{VERSION_SERVICE}/versions"), versions)
            .with(format!("{VERSION_SERVICE}/cdns"), cdns)
            .with(url(base, "config", &build_key), build)
            .with(url(base, "config", &cdn_key), cdn)
            .with(url(base, "data", &encoding_ekey), encoding_blte)
            .with(url(base, "data", &install_ekey), install_blte)
    }

    #[test]
    fn resolves_a_build_end_to_end() {
        let resolved = resolve_build(fixture(PRIMARY, true), "demo", Region::Us).unwrap();
        assert_eq!(resolved.build_config.build_name().as_deref(), Some("1.0-test"));
        assert_eq!(resolved.cdn_config.archives().unwrap().len(), 1);
        assert_eq!(resolved.encoding.len(), 3);
        let selection = resolved.install.select(&["Windows", "enUS"]);
        assert_eq!(selection.entries.len(), 1);
        let entry = resolved.encoding.lookup(&selection.entries[0].content_key).unwrap();
        assert_eq!(entry.encoding_keys, [Key::md5(b"eb")]);
    }

    #[test]
    fn install_key_falls_back_to_the_encoding_table() {
        let resolved = resolve_build(fixture(PRIMARY, false), "demo", Region::Us).unwrap();
        assert_eq!(resolved.install.entries().len(), 2);
    }

    #[test]
    fn falls_back_to_the_second_server() {
        // Only the plain-HTTP host (tried second) has the content.
        let resolved = resolve_build(fixture(SECONDARY, true), "demo", Region::Us).unwrap();
        assert_eq!(resolved.install.entries().len(), 2);
    }

    #[test]
    fn rejects_an_object_whose_content_does_not_match() {
        // A well-formed object stored under its own encoding key, requested
        // with the wrong content key.
        let object = blte_fx::encode(b"some content");
        let ekey = blte::encoding_key(&object).unwrap();
        let transport = MemoryTransport::new().with(url(PRIMARY, "data", &ekey), object);
        let mut one_server = record();
        one_server.hosts.clear();
        let cdn = Cdn::new(transport, one_server).unwrap();
        let error = cdn
            .decoded_object(&ekey, &Key::md5(b"other content"), DATA_LIMIT)
            .unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");
        assert_eq!(
            cdn.decoded_object(&ekey, &Key::md5(b"some content"), DATA_LIMIT).unwrap(),
            b"some content"
        );
    }

    #[test]
    fn tampered_mirror_is_skipped() {
        let good = blte_fx::encode(b"some content");
        let ekey = blte::encoding_key(&good).unwrap();
        // Same header (so the encoding key matches), corrupted chunk.
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] ^= 0xFF;
        let transport = MemoryTransport::new()
            .with(url(PRIMARY, "data", &ekey), bad)
            .with(url(SECONDARY, "data", &ekey), good);
        let cdn = Cdn::new(transport, record()).unwrap();
        let content = Key::md5(b"some content");
        assert_eq!(cdn.decoded_object(&ekey, &content, DATA_LIMIT).unwrap(), b"some content");
    }

    #[test]
    fn object_under_the_wrong_name_is_rejected() {
        let object = blte_fx::encode(b"some content");
        let wrong = Key::md5(b"elsewhere");
        let transport = MemoryTransport::new().with(url(PRIMARY, "data", &wrong), object);
        let mut one_server = record();
        one_server.hosts.clear();
        let cdn = Cdn::new(transport, one_server).unwrap();
        let error = cdn.encoded_object(&wrong).unwrap_err();
        assert!(matches!(error, Error::Integrity { .. }), "{error}");
    }

    #[test]
    fn encrypted_object_is_reported_without_retrying() {
        let mut payload = vec![8];
        payload.extend_from_slice(&1u64.to_le_bytes());
        payload.extend_from_slice(&[4, 0, 0, 0, 0, b'S', 0]);
        let object = blte_fx::container(&[(blte_fx::chunk(b'E', &payload), 1)]);
        let ekey = blte::encoding_key(&object).unwrap();
        let transport = MemoryTransport::new().with(url(PRIMARY, "data", &ekey), object);
        let cdn = Cdn::new(transport, record()).unwrap();
        let error = cdn.decoded_object(&ekey, &Key::md5(b"x"), DATA_LIMIT).unwrap_err();
        assert!(matches!(error, Error::Encrypted { .. }), "{error}");
    }

    #[test]
    fn config_is_verified_against_its_name() {
        let body = b"root = 0b2114d628183a245639ccd583aed7a0\n";
        let hash = Key::md5(body);
        let transport = MemoryTransport::new()
            .with(url(PRIMARY, "config", &hash), &b"root = tampered\n"[..])
            .with(url(SECONDARY, "config", &hash), &body[..]);
        let cdn = Cdn::new(transport, record()).unwrap();
        assert!(cdn.build_config(&hash).unwrap().root().is_ok());
    }

    #[test]
    fn rejects_unsafe_cdn_paths() {
        for bad in ["", "tpr/../../etc", "tpr/demo?x=1", "tpr/demo#", "tpr/./demo"] {
            let mut record = record();
            record.path = bad.into();
            assert!(
                matches!(Cdn::new(MemoryTransport::new(), record), Err(Error::UnsafePath(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn builds_hash_paths() {
        let cdn = Cdn::new(MemoryTransport::new(), record()).unwrap();
        let key = Key::from_hex("dd5e630e7a6ad6466075eb1c50e283af").unwrap();
        assert_eq!(
            cdn.config_url("https://h", &key),
            "https://h/tpr/demo/config/dd/5e/dd5e630e7a6ad6466075eb1c50e283af"
        );
        assert_eq!(
            cdn.data_url("https://h", &key),
            "https://h/tpr/demo/data/dd/5e/dd5e630e7a6ad6466075eb1c50e283af"
        );
    }

    #[test]
    fn archives_are_read_in_parts_from_any_server() {
        let object = Key::md5(b"object");
        let index = crate::index::fixtures::archive(&[(object, 3, 4)]);
        let name = index.name();
        let damaged = index.bytes()[1..].to_vec();
        let transport = MemoryTransport::new()
            .with(format!("{}.index", url(PRIMARY, "data", &name)), damaged)
            .with(format!("{}.index", url(SECONDARY, "data", &name)), index.bytes())
            .with(url(SECONDARY, "data", &name), "0123456789");
        let cdn = Cdn::new(transport, record()).unwrap();
        let entry = cdn.archive_index(&name).unwrap().find(&object).unwrap();
        let part = cdn.archive_range(&name, entry.offset, u64::from(entry.size)).unwrap();
        assert_eq!(part, b"456");
        assert!(cdn.archive_range(&name, 8, 3).is_err());
    }
}
