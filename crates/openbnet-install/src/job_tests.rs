// SPDX-License-Identifier: GPL-3.0-or-later
//! Whole installs from a made-up server.

use std::collections::HashMap;

use openbnet_core::ribbit::Region;
use openbnet_tact::{blte, download, encoding, index, install};

use std::fs::OpenOptions;

use super::*;

const SERVER: &str = "https://cdn.example";

#[derive(Default)]
struct Server {
    files: HashMap<String, Vec<u8>>,
    seen: Mutex<Vec<String>>,
    /// Stops the job at a request for an archive's contents, after `lets`.
    stops: Option<Arc<Counters>>,
    lets: usize,
    /// How many of those there were, and their bytes.
    parts: AtomicUsize,
    sent: AtomicU64,
}

impl Transport for Server {
    fn get(&self, url: &str, _: u64) -> openbnet_core::Result<Vec<u8>> {
        self.seen.lock().unwrap().push(url.to_owned());
        let message = || "404".to_owned();
        let missing = || openbnet_core::Error::Http { url: url.to_owned(), message: message() };
        self.files.get(url).cloned().ok_or_else(missing)
    }

    fn get_range(&self, url: &str, from: u64, size: u64) -> openbnet_core::Result<Vec<u8>> {
        let all = self.get(url, u64::MAX)?;
        self.sent.fetch_add(size, Ordering::Relaxed);
        let before = self.parts.fetch_add(1, Ordering::Relaxed);
        if let Some(counters) = self.stops.as_ref().filter(|_| before >= self.lets) {
            counters.stop();
        }
        Ok(all[from as usize..][..size as usize].to_vec())
    }
}

/// One version of a game.
struct Build {
    name: &'static str,
    /// On disk: path, contents.
    files: Vec<(&'static str, Vec<u8>)>,
    /// In the storage: contents, and whether Windows needs it.
    objects: Vec<(Vec<u8>, bool)>,
    containerless: bool,
    subfolder: &'static str,
    /// Objects of a pack, after the others.
    pack: Vec<Vec<u8>>,
}

fn noise(size: usize, seed: u32) -> Vec<u8> {
    let mut state = seed;
    let next = |_| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    };
    (0..size).map(next).collect()
}

/// In chunks of 1500 bytes.
fn encoded(content: &[u8]) -> Vec<u8> {
    let chunk = |part: &[u8]| (blte::fixtures::chunk(b'N', part), part.len() as u32);
    blte::fixtures::container(&content.chunks(1500).map(chunk).collect::<Vec<_>>())
}

impl Server {
    fn put(&mut self, kind: &str, name: &Key, bytes: Vec<u8>) {
        let hex = name.to_hex();
        let path = format!("{SERVER}/{kind}/{}/{}/{hex}", &hex[..2], &hex[2..4]);
        self.files.insert(path, bytes);
    }

    /// A table the build configuration names: its two keys.
    fn table(&mut self, content: &[u8]) -> String {
        let bytes = encoded(content);
        let key = blte::encoding_key(&bytes).unwrap();
        self.put("tpr/demo/data", &key, bytes);
        format!("{} {}", Key::md5(content).to_hex(), key.to_hex())
    }

    fn publish(&mut self, build: &Build) {
        let contents: Vec<&Vec<u8>> =
            build.files.iter().map(|f| &f.1).chain(build.objects.iter().map(|o| &o.0)).chain(&build.pack).collect();
        let (mut archive, mut entries, mut known, mut downloads) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for content in contents {
            let bytes = encoded(content);
            let key = blte::encoding_key(&bytes).unwrap();
            entries.push((key, bytes.len() as u32, archive.len() as u32));
            downloads.push((key, bytes.len() as u64, 0));
            known.push((Key::md5(content), content.len() as u64, vec![key]));
            archive.extend(bytes);
        }
        let index = index::fixtures::archive(&entries);
        let group = index::ArchiveIndex::group(std::slice::from_ref(&index)).unwrap();
        let hex = index.name().to_hex();
        let path = format!("{SERVER}/tpr/demo/data/{}/{}/{hex}", &hex[..2], &hex[2..4]);
        self.files.insert(path.clone(), archive);
        self.files.insert(format!("{path}.index"), index.bytes().to_vec());

        let windows: Vec<usize> = (0..downloads.len())
            .filter(|n| {
                let object = n.checked_sub(build.files.len()).and_then(|n| build.objects.get(n));
                object.is_none_or(|object| object.1)
            })
            .collect();
        let listed: Vec<_> = build
            .files
            .iter()
            .map(|(path, content)| (*path, Key::md5(content), content.len() as u32))
            .collect();
        let all: Vec<usize> = (0..listed.len()).collect();
        let install = install::fixtures::manifest(&[("Windows", 1, &all)], &listed);
        let pack: Vec<usize> = (build.files.len() + build.objects.len()..downloads.len()).collect();
        let tags = [("Windows", 1, &windows[..]), ("HighRes", 0x4000, &pack[..])];
        let download = download::fixtures::tagged(3, &downloads, &tags);
        let install = self.table(&install);
        let download = self.table(&download);
        let vfs = self.table(b"where everything is");
        // As the real ones do, the encoding table knows the manifests.
        for pair in [&install, &download] {
            let keys: Vec<Key> = pair.split(' ').filter_map(Key::from_hex).collect();
            known.push((keys[0], 1, vec![keys[1]]));
        }
        let encoding = self.table(&encoding::fixtures::table(&known));
        let config = format!(
            "# Build Configuration\n\nroot = {}\ninstall = {install}\ndownload = {download}\n\
             encoding = {encoding}\nvfs-root = {vfs}\nvfs-root-size = 1 1\n",
            "0".repeat(32)
        );
        let build_key = Key::md5(config.as_bytes());
        self.put("tpr/demo/config", &build_key, config.into_bytes());
        let config = format!("archives = {hex}\narchive-group = {}\n", group.name().to_hex());
        let cdn_key = Key::md5(config.as_bytes());
        self.put("tpr/demo/config", &cdn_key, config.into_bytes());
        let method = if build.containerless { "containerless ngdp" } else { "ngdp" };
        let product = format!(
            r#"{{"all":{{"config":{{"product":"demo","data_dir":"Data/","update_method":"{method}",
            "opaque_complex_data":{{"tags_config_uri":{{"install_packages":[
                {{"default_checked":false,"tags":["HighRes"]}}]}}}},
            "supported_locales":["enUS"],"shared_container_default_subfolder":"{}"}}}},
            "platform":{{"win":{{"config":{{"tags":["Windows"],"uninstall":[
                {{"delete_folder":{{"root":"%titlepath%","relative_paths":["Data"]}}}},
                {{"delete_file":{{"root":"%game%","relative_paths":["Demo.exe"]}}}}]}}}}}}}}"#,
            build.subfolder
        );
        let product_key = Key::md5(product.as_bytes());
        self.put("tpr/configs/data", &product_key, product.into_bytes());
        let base = "https://us.version.battle.net/v2/products/demo";
        let versions = format!(
            "Region!STRING:0|BuildConfig!HEX:16|CDNConfig!HEX:16|KeyRing!HEX:16|BuildId!DEC:4|\
             VersionsName!String:0|ProductConfig!HEX:16\nus|{}|{}||1|{}|{}\n",
            build_key.to_hex(),
            cdn_key.to_hex(),
            build.name,
            product_key.to_hex()
        );
        self.files.insert(format!("{base}/versions"), versions.into_bytes());
        let cdns = "Name!STRING:0|Path!STRING:0|Hosts!STRING:0|Servers!STRING:0|\
                    ConfigPath!STRING:0\nus|tpr/demo|cdn.example|https://cdn.example|\
                    tpr/configs/data\n";
        self.files.insert(format!("{base}/cdns"), cdns.into());
    }

    fn requests(&self, what: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|url| url.contains(what)).count()
    }
}

fn first() -> Build {
    Build {
        name: "1.0",
        files: vec![
            ("Demo.exe", noise(700, 1)),
            ("Support\\Big.bin", noise(20_000, 2)),
            ("Support\\Old.dll", noise(500, 3)),
        ],
        objects: vec![(noise(9000, 4), true), (noise(800, 5), true), (noise(900, 6), false)],
        containerless: false,
        subfolder: "",
        pack: Vec::new(),
    }
}

fn second() -> Build {
    Build {
        name: "2.0",
        files: vec![("Demo.exe", noise(710, 7)), ("support\\big.bin", noise(20_000, 2))],
        objects: vec![(noise(9000, 4), true), (noise(850, 8), true)],
        ..first()
    }
}

fn order(root: &Path) -> Order {
    Order {
        product: "demo".into(),
        region: Region::Us,
        root: root.to_owned(),
        locale: "enUS".into(),
        languages: None,
        packs: None,
        ahead: false,
    }
}

fn key_of(content: &[u8]) -> Key {
    blte::encoding_key(&encoded(content)).unwrap()
}

fn read(root: &Path, path: &str) -> Vec<u8> {
    fs::read(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn installed(root: &Path) -> Option<String> {
    Some(Install::detect(root).unwrap()?.build("demo")?.version.clone())
}

#[test]
fn a_game_with_a_storage_is_installed_and_updated() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    server.publish(&first());
    let counters = Counters::new();
    run(&order(root), &server, &counters).unwrap();

    assert_eq!(read(root, "Demo.exe"), noise(700, 1));
    assert_eq!(read(root, "Support/Big.bin"), noise(20_000, 2));
    assert_eq!(installed(root).as_deref(), Some("1.0"));
    assert!(!root.join(NOTE).exists());
    let look = counters.look();
    assert!(look.download_total > 30_000);
    assert_eq!((look.downloaded, look.written), (look.download_total, look.write_total));
    {
        let store = Store::open(&root.join("Data/data")).unwrap();
        assert_eq!(store.read(&key_of(&noise(9000, 4))).unwrap(), encoded(&noise(9000, 4)));
        // Not for Windows, and a file that is on the disk already.
        assert!(!store.contains(&key_of(&noise(900, 6))));
        assert!(!store.contains(&key_of(&noise(700, 1))));
        assert!(store.contains(&key_of(b"where everything is")));
    }
    assert_eq!(fs::read_dir(root.join("Data/indices")).unwrap().count(), 2);

    // What the player added or changed is not the installer's to delete.
    fs::write(root.join("Support/mine.txt"), "mine").unwrap();
    server.publish(&second());
    run(&order(root), &server, &Counters::new()).unwrap();
    assert_eq!(installed(root).as_deref(), Some("2.0"));
    assert_eq!(read(root, "Demo.exe"), noise(710, 7));
    assert_eq!(read(root, "Support/mine.txt"), b"mine");
    assert!(!root.join("Support/Old.dll").exists());
    assert!(!root.join("support").exists(), "a second folder that differs in case only");
    let store = Store::open(&root.join("Data/data")).unwrap();
    assert!(store.contains(&key_of(&noise(850, 8))));
    assert!(!store.contains(&key_of(&noise(800, 5))), "the old version's data is gone");
}

#[test]
fn a_paused_update_leaves_the_old_version_and_continues() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    server.publish(&first());
    run(&order(root), &server, &Counters::new()).unwrap();

    server.publish(&second());
    let counters = Arc::new(Counters::new());
    server.stops = Some(Arc::clone(&counters));
    assert!(matches!(run(&order(root), &server, &counters), Err(Error::Stopped)));
    assert_eq!(installed(root).as_deref(), Some("1.0"));
    assert_eq!(read(root, "Demo.exe"), noise(700, 1));
    assert!(root.join(NOTE).exists());
    let total = counters.look().download_total;

    server.stops = None;
    let counters = Counters::new();
    run(&order(root), &server, &counters).unwrap();
    assert_eq!(read(root, "Demo.exe"), noise(710, 7));
    let look = counters.look();
    assert_eq!((look.download_total, look.downloaded), (total, total));
}

#[test]
fn a_big_object_goes_on_where_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let large = noise(240_000, 40);
    let mut server = Server::default();
    server.publish(&Build { files: Vec::new(), objects: vec![(large.clone(), true)], ..first() });
    let counters = Arc::new(Counters::new());
    server.stops = Some(Arc::clone(&counters));
    server.lets = 40;
    assert!(matches!(run(&order(root), &server, &counters), Err(Error::Stopped)));
    let half = server.sent.swap(0, Ordering::Relaxed);
    let look = counters.look();
    assert!(half > 90_000 && look.downloaded > 90_000 && look.downloaded < look.download_total);
    let data = root.join("Data/data");
    assert!(!Store::open(&data).unwrap().contains(&key_of(&large)), "not before all is there");

    // Something else has used a little of the room meanwhile.
    let damaged = OpenOptions::new().write(true).open(data.join("data.000")).unwrap();
    damaged.write_all_at(&[7; 100], 50_000).unwrap();
    server.stops = None;
    let counters = Counters::new();
    run(&order(root), &server, &counters).unwrap();
    let rest = server.sent.load(Ordering::Relaxed);
    let whole = encoded(&large).len() as u64;
    assert!(rest + half < whole + 40_000, "{half} and {rest} of {whole}");
    assert_eq!(Store::open(&data).unwrap().read(&key_of(&large)).unwrap(), encoded(&large));
    let look = counters.look();
    assert_eq!((look.downloaded, look.written), (look.download_total, look.write_total));
}

#[test]
fn a_build_ahead_of_its_release_changes_nothing_yet() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    server.publish(&first());
    let ahead = Order { ahead: true, ..order(root) };
    assert!(run(&ahead, &server, &Counters::new()).is_err(), "nothing is offered");
    run(&order(root), &server, &Counters::new()).unwrap();

    let base = "https://us.version.battle.net/v2/products/demo";
    let now = server.files[&format!("{base}/versions")].clone();
    let heading = now.split_inclusive(|byte| *byte == b'\n').next().unwrap().to_vec();
    server.files.insert(format!("{base}/bgdl"), heading);
    let counters = Counters::new();
    run(&ahead, &server, &counters).unwrap();
    assert_eq!(counters.look().download_total, 0, "an empty table");
    server.files.insert(format!("{base}/bgdl"), now.clone());
    run(&ahead, &server, &counters).unwrap();
    assert_eq!(counters.look().download_total, 0, "what is installed");

    server.publish(&second());
    let next = server.files.insert(format!("{base}/versions"), now).unwrap();
    server.files.insert(format!("{base}/bgdl"), next.clone());
    run(&ahead, &server, &counters).unwrap();
    let look = counters.look();
    assert!(look.download_total > 0);
    assert_eq!(look.downloaded, look.download_total);
    assert_eq!(installed(root).as_deref(), Some("1.0"));
    assert_eq!(read(root, "Demo.exe"), noise(700, 1));
    let store = Store::open(&root.join("Data/data")).unwrap();
    assert!(store.contains(&key_of(&noise(850, 8))) && store.contains(&key_of(&noise(800, 5))));
    drop(store);

    // Released: there is hardly anything left to load.
    server.files.insert(format!("{base}/versions"), next);
    let counters = Counters::new();
    server.stops = Some(Arc::new(Counters::new()));
    run(&order(root), &server, &counters).unwrap();
    assert!(!server.stops.unwrap().is_stopped(), "no contents were asked for again");
    assert_eq!(installed(root).as_deref(), Some("2.0"));
    assert_eq!(read(root, "Demo.exe"), noise(710, 7));
}

#[test]
fn a_game_of_plain_files_only_loads_what_is_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    server.publish(&Build { containerless: true, ..first() });
    run(&order(root), &server, &Counters::new()).unwrap();
    assert!(!root.join("Data").exists());

    fs::write(root.join("Demo.exe"), noise(700, 9)).unwrap();
    let counters = Counters::new();
    run(&order(root), &server, &counters).unwrap();
    assert_eq!(read(root, "Demo.exe"), noise(700, 1));
    assert_eq!(counters.look().write_total, 700);
}

#[test]
fn a_shared_folder_keeps_each_version_in_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::default();
    server.publish(&Build { subfolder: "_demo_", ..first() });
    run(&order(dir.path()), &server, &Counters::new()).unwrap();
    assert_eq!(read(dir.path(), "_demo_/Demo.exe"), noise(700, 1));
    assert_eq!(read(dir.path(), "_demo_/.flavor.info"), b"Product Flavor!STRING:0\ndemo\n");
    assert!(dir.path().join("Data/data").exists());
}

#[test]
fn objects_near_each_other_share_a_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::default();
    let objects = (0..20).map(|seed| (noise(50, 100 + seed), true)).collect();
    server.publish(&Build { files: Vec::new(), objects, ..first() });
    let archives = server.files.keys().filter(|url| url.ends_with(".index")).cloned();
    let archive = archives.last().unwrap().trim_end_matches(".index").to_owned();
    run(&order(dir.path()), &server, &Counters::new()).unwrap();
    // The index, and the contents in one.
    assert_eq!(server.requests(&archive), 2);
}

#[test]
fn tidying_removes_only_what_openbnet_left() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Support")).unwrap();
    fs::write(root.join("Support/Big.bin.openbnet"), "half").unwrap();
    fs::write(root.join("Support/Big.bin"), "whole").unwrap();
    // Nothing of an unfinished job here.
    super::tidy(root);
    assert!(root.join("Support/Big.bin.openbnet").exists());
    fs::write(root.join(NOTE), "{}").unwrap();
    super::tidy(root);
    assert!(!root.join("Support/Big.bin.openbnet").exists() && !root.join(NOTE).exists());
    assert_eq!(read(root, "Support/Big.bin"), b"whole");
}

#[test]
fn a_game_is_changed_to_other_languages() {
    use openbnet_core::install::Languages;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    server.publish(&first());
    run(&order(root), &server, &Counters::new()).unwrap();
    let languages = || {
        Install::detect(root).unwrap().unwrap().build("demo").unwrap().languages().unwrap()
    };
    assert_eq!(languages(), Languages::both("enUS"));
    let wanted = Languages { text: "deDE".into(), speech: "frFR".into() };
    let change = Order { languages: Some(wanted.clone()), ..order(root) };
    run(&change, &server, &Counters::new()).unwrap();
    assert_eq!(languages(), wanted);
    assert_eq!(read(root, "Demo.exe"), noise(700, 1));
    // Later updates keep them.
    server.publish(&second());
    run(&order(root), &server, &Counters::new()).unwrap();
    assert_eq!(languages(), wanted);
}

/// `size` bytes on the disk, which can be fewer than a file seems to have.
fn used(folder: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let files = fs::read_dir(folder).unwrap().flatten();
    files.map(|file| file.metadata().unwrap().blocks() * 512).sum()
}

#[test]
fn a_pack_is_added_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut server = Server::default();
    let large = noise(3 << 20, 30);
    server.publish(&Build { pack: vec![large.clone(), noise(600, 31)], ..first() });
    run(&order(root), &server, &Counters::new()).unwrap();
    let data = root.join("Data/data");
    let has = |content: &[u8]| Store::open(&data).unwrap().contains(&key_of(content));
    let tags = || Install::detect(root).unwrap().unwrap().build("demo").unwrap().tags.clone();
    assert!(!has(&large) && !tags().contains("HighRes"));

    let pack = {
        let ribbit = Ribbit::new(&server as &dyn Transport, Region::Us);
        let version = ribbit.version("demo").unwrap();
        let record = ribbit.cdn("demo").unwrap();
        let transport = &server as &dyn Transport;
        fetch_product_config(&transport, &record, &version.product_config).unwrap().packs[0].clone()
    };
    let size = |content: &[u8]| encoded(content).len() as u64;
    let sizes = pack_sizes(Some(root), "demo", &[pack], Region::Us, &server).unwrap();
    assert_eq!(sizes, [size(&large) + size(&noise(600, 31))]);

    let change = |wanted| Order {
        packs: Some([("HighRes".to_owned(), wanted)].into()),
        ..order(root)
    };
    let before = used(&data);
    let counters = Counters::new();
    run(&change(true), &server, &counters).unwrap();
    assert!(has(&large) && has(&noise(9000, 4)) && tags().contains("Windows HighRes? US?"));
    assert!(used(&data) > before + (3 << 20) - (64 << 10));
    // It stays without being asked for again.
    run(&order(root), &server, &Counters::new()).unwrap();
    assert!(has(&large));

    run(&change(false), &server, &Counters::new()).unwrap();
    assert!(!has(&large) && has(&noise(9000, 4)) && !tags().contains("HighRes"));
    assert!(used(&data) < before + (64 << 10), "{} {before}", used(&data));
}

#[test]
fn a_game_is_removed_with_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Demo");
    let mut server = Server::default();
    server.publish(&first());
    run(&order(&root), &server, &Counters::new()).unwrap();
    // Not named by the publisher, as if it were the player's.
    assert!(crate::remove::remove(&root, "demo", Region::Us, &server).unwrap());
    assert!(!root.join("Demo.exe").exists() && !root.join("Data").exists());
    assert!(root.join("Support/Big.bin").exists() && installed(&root).is_none());
    assert!(crate::remove::remove(&root, "demo", Region::Us, &server).is_err());
}

#[test]
#[ignore = "asks the publisher"]
fn the_real_packs_have_a_size() {
    let transport = openbnet_core::transport::HttpTransport::new();
    for product in ["fenris", "wow_classic"] {
        let ribbit = Ribbit::new(&transport as &dyn Transport, Region::Us);
        let (version, record) = (ribbit.version(product).unwrap(), ribbit.cdn(product).unwrap());
        let config = fetch_product_config(&transport, &record, &version.product_config).unwrap();
        let sizes = pack_sizes(None, product, &config.packs, Region::Us, &transport).unwrap();
        println!("{product}: {} {:?} {sizes:?}", config.packs[0].title("deDE"), config.packs[0].tags);
        assert!(sizes[0] > 1 << 30);
    }
}

/// The Outer Worlds 2 asks for 8 GB, and takes ten times as much.
#[test]
#[ignore = "asks the publisher"]
fn the_real_games_have_a_size() {
    let transport = openbnet_core::transport::HttpTransport::new();
    let regions = [Region::Us, Region::Eu, Region::Kr];
    let products = ["aqua", "scor", "ark", "w1r", "s1"];
    for (product, region) in products.into_iter().flat_map(|p| regions.map(|r| (p, r))) {
        let size = crate::game_size(product, region, "enUS", &transport);
        println!("{product} {region:?}: {size:?}");
        let size = size.unwrap();
        assert!(size > 1 << 20);
    }
}

/// How large the objects of `OPENBNET_PRODUCTS` are that are in no archive.
#[test]
#[ignore = "asks the publisher"]
fn the_real_loose_objects() {
    let transport = openbnet_core::transport::HttpTransport::new();
    let products = std::env::var("OPENBNET_PRODUCTS").unwrap_or_else(|_| "lazr".to_owned());
    for product in products.split(',') {
        let ribbit = Ribbit::new(&transport as &dyn Transport, Region::Us);
        let (version, record) = (ribbit.version(product).unwrap(), ribbit.cdn(product).unwrap());
        let config = fetch_product_config(&transport, &record, &version.product_config).unwrap();
        let cdn = Cdn::new(&transport as &dyn Transport, record).unwrap();
        let build = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig").unwrap());
        let build = build.unwrap();
        let cdn_config = cdn.cdn_config(&Key::parse(&version.cdn_config, "CDNConfig").unwrap());
        let cdn_config = cdn_config.unwrap();
        let encoding = cdn.encoding_table(&build).unwrap();
        let tags = plan::tags(&config, Region::Us, &plan::locale(&config, "enUS"));
        let query = TagQuery::parse(&tags);
        let counters = Counters::new();
        let contents =
            plan::contents(&cdn, &cdn_config, &build, &encoding, &config, &query, None, &counters);
        let contents = contents.unwrap();
        let files = contents.files.iter().map(|file| file.encoding);
        let wanted = contents.objects.iter().map(|(key, _)| *key).chain(files).collect();
        let places = plan::places(&cdn, &cdn_config, &wanted, None, &counters).unwrap();
        let unknown = wanted.iter().filter(|key| !places.contains_key(key)).count();
        let loose = |place: &&Place| place.archive.is_none();
        let mut sizes: Vec<u64> = places.values().filter(loose).map(|place| place.size).collect();
        sizes.sort_unstable();
        let over = |limit: u64| sizes.iter().filter(|size| **size > limit).count();
        println!(
            "{product}: {} wanted, {} loose with {} bytes, {unknown} in no index; over 16 MiB: \
             {}, over 512 MiB: {}, over 1 GiB: {}; largest {:?}",
            wanted.len(),
            sizes.len(),
            sizes.iter().sum::<u64>(),
            over(16 << 20),
            over(512 << 20),
            over((1 << 30) - 510),
            &sizes[sizes.len().saturating_sub(5)..],
        );
        if let Some((key, _)) = places.iter().filter(|(_, p)| p.archive.is_none()).max_by_key(|(_, p)| p.size) {
            let base = cdn.record().server_bases()[0].clone();
            let head = transport.get_range(&cdn.data_url(&base, key), 0, 8).unwrap();
            println!("   header of the largest: {:?}", openbnet_tact::blte::header_size(&head));
        }
    }
}

/// Reads the big objects that are complete in `OPENBNET_FOLDER`.
#[test]
#[ignore = "needs an installation that is not finished"]
fn the_real_big_objects_are_whole() {
    let root = PathBuf::from(std::env::var_os("OPENBNET_FOLDER").unwrap());
    let note: Note = serde_json::from_slice(&fs::read(root.join(NOTE)).unwrap()).unwrap();
    let store = Store::open(&root.join("Data/data")).unwrap();
    let keys = note.begun.keys().filter_map(|key| Key::from_hex(key));
    let whole: Vec<Key> = keys.filter(|key| store.contains(key)).collect();
    let sizes: Vec<usize> = whole.iter().map(|key| store.read(key).unwrap().len()).collect();
    println!("{} begun, whole: {sizes:?}", note.begun.len());
    assert!(sizes.iter().any(|size| *size > 512 << 20));
}

/// Installs the smallest files of a game whose files are listed in a database
/// of their own, each chunk an object of its own (The Outer Worlds 2), from
/// the publisher's servers, and checks them against their content keys.
#[test]
#[ignore = "asks the publisher"]
fn the_real_frameless_files() {
    let transport = openbnet_core::transport::HttpTransport::new();
    let product = std::env::var("OPENBNET_PRODUCTS").unwrap_or_else(|_| "ark".to_owned());
    let ribbit = Ribbit::new(&transport as &dyn Transport, Region::Us);
    let (version, record) = (ribbit.version(&product).unwrap(), ribbit.cdn(&product).unwrap());
    let config = fetch_product_config(&transport, &record, &version.product_config).unwrap();
    let cdn = Cdn::new(&transport as &dyn Transport, record).unwrap();
    if let Some(ring) = version.key_ring.as_deref().filter(|ring| !ring.is_empty()) {
        let text = cdn.config_bytes(&Key::parse(ring, "KeyRing").unwrap()).unwrap();
        openbnet_tact::keys::add_key_ring(&String::from_utf8_lossy(&text));
    }
    let build = cdn.build_config(&Key::parse(&version.build_config, "BuildConfig").unwrap());
    let build = build.unwrap();
    assert!(plan::is_frameless(&build));
    let cdn_config = cdn.cdn_config(&Key::parse(&version.cdn_config, "CDNConfig").unwrap());
    let cdn_config = cdn_config.unwrap();
    let encoding = cdn.encoding_table(&build).unwrap();
    let query = TagQuery::parse(&plan::tags(&config, Region::Us, "enUS"));
    let counters = Counters::new();
    let contents =
        plan::contents(&cdn, &cdn_config, &build, &encoding, &config, &query, None, &counters);
    let contents = contents.unwrap();
    let mut files = contents.files.clone();
    files.sort_by_key(|file| file.size);
    // The two smallest, and the smallest of several chunks.
    let several = files.iter().find(|file| file.size > 4 << 20).cloned().unwrap();
    files.truncate(2);
    files.push(several);
    let chunks = contents.chunks.as_ref().unwrap();
    let wanted = files.iter().map(|file| file.encoding).chain(chunks.values().copied()).collect();
    let places = plan::places(&cdn, &cdn_config, &wanted, None, &counters).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let loader = Loader {
        root: dir.path(),
        cdn: &cdn,
        chunks: Some(chunks),
        places: &places,
        archives: cdn_config.archives().unwrap(),
        store: None,
        unsaved: AtomicU64::new(0),
        note: Mutex::new(Note::default()),
        counters: &counters,
    };
    let files = files.into_iter().map(|file| (places.get(&file.encoding).copied(), file));
    loader.load([vec![], vec![], vec![]], files.clone().collect()).unwrap();
    for (_, file) in files {
        let staged = disk::temporary(&disk::place(dir.path(), &file.path));
        assert!(is_intact(&staged, &file, &counters), "{}", file.path.display());
        println!("{}: {} bytes, intact", file.path.display(), file.size);
    }
}
