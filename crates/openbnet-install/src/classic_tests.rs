// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::Mutex;

use openbnet_core::classic;
use openbnet_core::ribbit::Region;
use openbnet_core::{Error as CoreError, Result as CoreResult};

use super::*;

const COOKIE: &str = "demo=expires=1~access=/x/*~md5=00";
const SERVER: &str = "http://demo.blizzard.com.edgesuite.net/x/deDE";
const PIECE: usize = 100;

fn text(value: &str) -> String {
    format!("{}:{value}", value.len())
}

/// A program as the publisher's page gives out, with these files.
fn program(files: &[(&[&str], &[u8])], server: &str) -> Vec<u8> {
    let all: Vec<u8> = files.iter().flat_map(|file| file.1).copied().collect();
    let mut torrent = format!("d{}{}{}d{}l", text("direct download"), text(server), text("info"), text("files"));
    for (path, content) in files {
        let path: String = path.iter().map(|part| text(part)).collect();
        torrent += &format!("d{}i{}e{}l{path}ee", text("length"), content.len(), text("path"));
    }
    torrent += &format!("e{}i{PIECE}e{}", text("piece length"), text("pieces"));
    let hashes: Vec<u8> = all.chunks(PIECE).flat_map(|piece| Sha1::digest(piece).to_vec()).collect();
    let mut torrent = torrent.into_bytes();
    torrent.extend(format!("{}:", hashes.len()).bytes());
    torrent.extend(hashes);
    torrent.extend(format!("e{}i1ee", text("use pieces")).bytes());

    let mut program = b"MZ code".to_vec();
    for (name, block) in [(b"PSER", &torrent[..]), (b"IKOC", COOKIE.as_bytes()), (b"EDOM", b"1234")] {
        program.extend(block);
        program.extend(name);
        program.extend((-(block.len() as i32)).to_le_bytes());
    }
    program
}

#[derive(Default)]
struct Server {
    answers: HashMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Transport for Server {
    fn get(&self, url: &str, _: u64) -> CoreResult<Vec<u8>> {
        let missing = || CoreError::Http { url: url.to_owned(), message: "not found".to_owned() };
        self.answers.get(url).cloned().ok_or_else(missing)
    }

    fn get_with_cookie(&self, url: &str, cookie: &str, limit: u64) -> CoreResult<Vec<u8>> {
        assert_eq!(cookie, COOKIE);
        self.asked.lock().unwrap().push(url.to_owned());
        self.get(url, limit)
    }
}

#[test]
fn an_installer_is_downloaded_and_mended() {
    let tome: Vec<u8> = (0..730).map(|number| (number * 7 % 251) as u8).collect();
    let files: [(&[&str], &[u8]); 4] = [
        (&["DirectX", "a.cab"], b"a small file"),
        (&["empty"], b""),
        (&["Installer Tome.mpq"], &tome),
        (&["Installer.exe"], b"MZ the installer"),
    ];
    let mut server = Server::default();
    let page = format!("{PAGE}?os=win&locale=deDE&product=D2DV");
    server.answers.insert(page, program(&files, SERVER));
    let all: Vec<u8> = files.iter().flat_map(|file| file.1).copied().collect();
    for (number, piece) in all.chunks(PIECE).enumerate() {
        server.answers.insert(format!("{SERVER}/{number}"), piece.to_vec());
    }
    let dir = tempfile::tempdir().unwrap();
    let order = Order {
        product: "d2".to_owned(),
        region: Region::Us,
        root: dir.path().join("new"),
        locale: "deDE".to_owned(),
        languages: None,
        packs: None,
        ahead: false,
    };
    let load = || {
        let counters = Counters::new();
        run(classic::find("d2").unwrap(), &order, &server, &counters).unwrap();
        let progress = counters.look();
        assert_eq!((progress.downloaded, progress.written), (all.len() as u64, all.len() as u64));
        let download = order.root.join(classic::DOWNLOAD);
        assert_eq!(fs::read(download.join(TOME)).unwrap(), tome);
        assert_eq!(fs::read_dir(download).unwrap().count(), 1);
        std::mem::take(&mut *server.asked.lock().unwrap()).len()
    };
    assert_eq!(load(), all.len().div_ceil(PIECE));
    // Those with a part of another file.
    assert_eq!(load(), 2);
    let damaged = OpenOptions::new().write(true).open(order.root.join(classic::DOWNLOAD).join(TOME)).unwrap();
    damaged.write_all_at(b"?", 350).unwrap();
    assert_eq!(load(), 3);
}

#[test]
fn the_expansion_is_downloaded_with_its_game() {
    let mut server = Server::default();
    let mut all = 0;
    for (code, base, fill) in [("D2DV", SERVER, 3u8), ("D2XP", "http://demo.blizzard.com.edgesuite.net/xp/deDE", 5)] {
        let tome: Vec<u8> = (0..250).map(|number| (number as u8).wrapping_mul(fill)).collect();
        let files: [(&[&str], &[u8]); 1] = [(&["Installer Tome.mpq"], &tome)];
        server.answers.insert(format!("{PAGE}?os=win&locale=deDE&product={code}"), program(&files, base));
        for (number, piece) in tome.chunks(PIECE).enumerate() {
            server.answers.insert(format!("{base}/{number}"), piece.to_vec());
        }
        all += tome.len() as u64;
    }
    let dir = tempfile::tempdir().unwrap();
    let order = Order {
        product: "d2".to_owned(),
        region: Region::Us,
        root: dir.path().join("Diablo II"),
        locale: "deDE".to_owned(),
        languages: None,
        packs: Some([("d2lod".to_owned(), true)].into()),
        ahead: false,
    };
    let counters = Counters::new();
    run(classic::find("d2").unwrap(), &order, &server, &counters).unwrap();
    // One download, of both.
    let progress = counters.look();
    assert_eq!((progress.downloaded, progress.download_total), (all, all));
    for folder in [classic::DOWNLOAD, classic::EXPANSION_DOWNLOAD] {
        assert_eq!(fs::metadata(order.root.join(folder).join(TOME)).unwrap().len(), 250);
    }
}

#[test]
fn only_what_is_as_expected_is_used() {
    let read = |path: &[&str], server: &str| {
        Installer::read(&program(&[(path, b"x"), (&["Installer Tome.mpq"], b"MZ")], server)).is_some()
    };
    assert!(read(&["a", "b"], SERVER));
    for path in [&["..", "b"][..], &["/etc"], &["a/b"], &["a\\b"], &["."], &[""], &[]] {
        assert!(!read(path, SERVER), "{path:?}");
    }
    for server in ["http://example.com/x", "http://a.blizzard.com.example.com/", "file:///x",
        "http://example.com?.blizzard.com/", "http://me@a.blizzard.com"] {
        assert!(!read(&["a"], server), "{server}");
    }
    let whole = program(&[(&["Installer Tome.mpq"], b"MZ")], SERVER);
    // Without the last block, which is not used, it is still whole.
    let last = whole.len() - (4 + 8);
    for end in (0..whole.len()).filter(|end| *end != last) {
        assert_eq!(Installer::read(&whole[..end]), None);
    }
    assert!(Value::read("l".repeat(100_000).as_bytes(), 0).is_none());
}

/// Downloads the smallest installer, 530 MB, to `OPENBNET_CLASSIC_DIR`. With
/// `OPENBNET_CLASSIC=d2` and `OPENBNET_CLASSIC_PACKS=d2lod`, the game's with
/// its expansion's, as one.
#[test]
#[ignore = "needs network and room"]
fn a_whole_installer_is_downloaded() {
    let root = PathBuf::from(std::env::var_os("OPENBNET_CLASSIC_DIR").unwrap());
    let order = Order {
        product: std::env::var("OPENBNET_CLASSIC").unwrap_or("d2lod".to_owned()),
        region: Region::Us,
        root,
        locale: std::env::var("OPENBNET_CLASSIC_LOCALE").unwrap_or("enUS".to_owned()),
        languages: None,
        packs: std::env::var("OPENBNET_CLASSIC_PACKS").ok().map(|pack| [(pack, true)].into()),
        ahead: false,
    };
    let job = crate::Job::start(order, std::sync::Arc::new(openbnet_core::transport::HttpTransport::new()));
    while !job.progress().state.is_over() {
        thread::sleep(Duration::from_millis(500));
    }
    let end = job.progress();
    assert_eq!(end.state, State::Done);
    assert_eq!((end.downloaded, end.written), (end.download_total, end.write_total));
    eprintln!("downloaded {} bytes", end.download_total);
}

/// The installer of the expansion goes over what that of the game made.
#[test]
fn a_game_is_unpacked_with_its_key() {
    use mpq::tests::make;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let download = root.join(classic::DOWNLOAD);
    let inner = |name: &str, files: &[(&str, &[u8])]| {
        let path = root.join(name);
        make(&path, files);
        let content = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        content
    };
    let get = |archive: &str, name: &str| {
        let mut out = Vec::new();
        mpq::Archive::open(&root.join(archive)).unwrap().copy(name, &mut out).ok().map(|_| out)
    };
    let (data, char) = (inner("a", &[("x", b"data")]), inner("b", &[("y", b"char")]));
    fs::create_dir(&download).unwrap();
    make(&download.join(TOME), &[
        ("Common\\d2data.mpq", &data),
        ("Common\\d2char.mpq", &char),
        ("PC\\Diablo II.exe", b"old program"),
        ("PC-100\\Game.exe", b"old part"),
        ("MAC\\Diablo II.app\\x", b"not here"),
    ]);
    let (game, expansion) = (classic::find("d2").unwrap(), classic::find("d2lod").unwrap());
    assert!(set_up(game, root, "", "Pat").is_err());
    assert_eq!(game.version_in(root), None);
    set_up(game, root, "MADEUP", "Pat").unwrap();
    assert!(game.version_in(root).is_some() && !download.exists());
    assert_eq!(get("d2data.mpq", "x").unwrap(), b"data");
    assert_eq!(get("d2data.mpq", "Game.exe").unwrap(), b"old part");
    assert_eq!(get("d2data.mpq", game.key_file).unwrap(), key::encrypted("MADEUP").unwrap());
    assert_eq!(get("d2data.mpq", OWNER_FILE).unwrap(), key::encrypted("Pat").unwrap());
    let there = |root: &Path| {
        let mut names: Vec<_> =
            fs::read_dir(root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(there(root), ["Diablo II.exe", "d2char.mpq", "d2data.mpq"]);

    // It waits in a folder of its own while the game is set up.
    let download = expansion.download_in(root);
    fs::create_dir(&download).unwrap();
    make(&download.join(TOME), &[
        ("Common\\d2exp.mpq", b"more"),
        ("PC\\Diablo II.exe", b"new program"),
        ("PC-100x\\Game.exe", b"new part"),
    ]);
    set_up(expansion, root, "OTHER", "Pat").unwrap();
    assert!(expansion.version_in(root).is_some());
    assert_eq!(fs::read(root.join("Diablo II.exe")).unwrap(), b"new program");
    assert_eq!(get("d2char.mpq", "y").unwrap(), b"char");
    assert_eq!(get("d2char.mpq", expansion.key_file).unwrap(), key::encrypted("OTHER").unwrap());
    assert_eq!(get("d2data.mpq", game.key_file).unwrap(), key::encrypted("MADEUP").unwrap());
}

/// Unpacks what `OPENBNET_CLASSIC_DIR` has, with a key that is none.
#[test]
#[ignore = "needs a download"]
fn a_real_one_is_unpacked() {
    let root = PathBuf::from(std::env::var_os("OPENBNET_CLASSIC_DIR").unwrap());
    let product = std::env::var("OPENBNET_CLASSIC").unwrap();
    let classic = classic::find(&product).unwrap();
    set_up(classic, &root, "FAUSSECLEFAUSSECLEFAUSSECL", "Player").unwrap();
    println!("{:?}", classic.version_in(&root));
}

/// Asks the publisher's page; run with `--ignored`.
#[test]
#[ignore = "needs network"]
fn every_language_has_an_installer() {
    let transport = openbnet_core::transport::HttpTransport::new();
    for classic in &classic::ALL {
        for locale in classic::LOCALES {
            let url = format!("{PAGE}?os=win&locale={locale}&product={}", classic.code);
            let program = transport.get_page(&url, PROGRAM_LIMIT).unwrap();
            let installer = Installer::read(&program).unwrap();
            assert!(installer.server.ends_with(locale));
            assert!(installer.size * 2 < classic.space + (1 << 28), "{}", installer.size);
            let last = *installer.pieces().last().unwrap();
            installer.load(last, &transport, &Counters::new()).unwrap();
            println!("{} {locale}: {} bytes", classic.product, installer.size);
        }
    }
}
