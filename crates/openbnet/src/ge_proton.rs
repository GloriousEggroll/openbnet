// SPDX-License-Identifier: GPL-3.0-or-later
//! The latest release of GE-Proton, which games use unless the user chose
//! another Proton: found among its releases on GitHub, and downloaded and
//! installed for this computer's processor when it is not there yet.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use openbnet_core::transport::{HttpTransport, Transport};
use openbnet_runner::proton;
use sha2::{Digest, Sha512};

/// The latest release, as GitHub's public interface describes it.
const LATEST: &str =
    "https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases/latest";

/// How long its description may be.
const DESCRIPTION_LIMIT: u64 = 1 << 20;
/// How long a checksum file may be.
const CHECKSUM_LIMIT: u64 = 4096;
/// How long an archive may be; they are some 600 MB.
const ARCHIVE_LIMIT: u64 = 4 << 30;

/// A release of GE-Proton, with what to download of it for this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Such as `GE-Proton11-19`.
    pub tag: String,
    archive: String,
    checksum: String,
}

/// The latest release. Fails when there is none for this processor.
pub fn latest(transport: &HttpTransport) -> Result<Release, String> {
    let text = transport.get(LATEST, DESCRIPTION_LIMIT).map_err(|error| error.to_string())?;
    release_in(&text, proton::host_arch())
}

/// The release that the description `text` gives, for the processor `arch`.
fn release_in(text: &[u8], arch: &str) -> Result<Release, String> {
    let description: serde_json::Value =
        serde_json::from_slice(text).map_err(|error| error.to_string())?;
    let tag = description["tag_name"].as_str().unwrap_or_default();
    // A name of a folder, nothing more.
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
    if !tag.starts_with(proton::LATEST_GE) || !tag.chars().all(is_plain) {
        return Err(format!("the latest release has an unexpected name: {tag:?}"));
    }
    let assets = description["assets"].as_array().cloned().unwrap_or_default();
    let url = |name: &str| {
        let asset = assets.iter().find(|asset| asset["name"].as_str() == Some(name))?;
        let url = asset["browser_download_url"].as_str()?;
        url.starts_with("https://github.com/").then(|| url.to_owned())
    };
    let base = format!("{tag}-{arch}");
    let archive = url(&format!("{base}.tar.gz"));
    let checksum = url(&format!("{base}.sha512sum"));
    match (archive, checksum) {
        (Some(archive), Some(checksum)) => Ok(Release { tag: tag.to_owned(), archive, checksum }),
        _ => Err(format!("{tag} has no build for {arch}")),
    }
}

/// One download at a time: at the start and for a game may both want it.
static INSTALLING: Mutex<()> = Mutex::new(());

/// Downloads `release` and installs it among Steam's or umu's Protons,
/// unless it is there already. Returns the folder it is in.
pub fn install(transport: &HttpTransport, release: &Release) -> Result<PathBuf, String> {
    let _turn = INSTALLING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(found) = proton::find(&proton::installed(), &release.tag) {
        return Ok(found.path.clone());
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let home = home.ok_or("there is no home folder to install it in")?;
    let into = proton::install_folder(Path::new(&home));
    install_into(transport, release, &into)
}

fn install_into(
    transport: &HttpTransport,
    release: &Release,
    into: &Path,
) -> Result<PathBuf, String> {
    let checksum = transport.get(&release.checksum, CHECKSUM_LIMIT);
    let checksum = checksum.map_err(|error| error.to_string())?;
    let wanted = String::from_utf8_lossy(&checksum);
    let wanted = wanted.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
    if wanted.len() != 128 || !wanted.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("its checksum file has no checksum".to_owned());
    }
    fs::create_dir_all(into).map_err(|error| error.to_string())?;
    // Beside where it goes, so that it is moved there at once.
    let work = into.join(format!(".{}.openbattlenet", release.tag));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir(&work).map_err(|error| error.to_string())?;
    let result = unpack(transport, release, &wanted, &work, into);
    let _ = fs::remove_dir_all(&work);
    result
}

fn unpack(
    transport: &HttpTransport,
    release: &Release,
    wanted: &str,
    work: &Path,
    into: &Path,
) -> Result<PathBuf, String> {
    let archive = work.join("archive.tar.gz");
    let created = File::create(&archive).map_err(|error| error.to_string())?;
    let mut file = Hashing { file: created, sum: Sha512::new() };
    let downloaded = transport.download(&release.archive, ARCHIVE_LIMIT, &mut file);
    downloaded.map_err(|error| error.to_string())?;
    file.file.sync_all().map_err(|error| error.to_string())?;
    if hex::encode(file.sum.finalize()) != wanted {
        return Err("the download does not match its checksum".to_owned());
    }
    let unpacked = work.join("unpacked");
    fs::create_dir(&unpacked).map_err(|error| error.to_string())?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked)
        .arg("--no-same-owner")
        .status()
        .map_err(|error| format!("tar could not be started: {error}"))?;
    if !status.success() {
        return Err(format!("tar could not unpack it ({status})"));
    }
    let _ = fs::remove_file(&archive);
    let folder = sole_proton(&unpacked)?;
    let name = folder.file_name().ok_or("it holds no Proton")?.to_owned();
    let target = into.join(&name);
    if target.exists() {
        return Err(format!("{} is in the way", target.display()));
    }
    fs::rename(&folder, &target).map_err(|error| error.to_string())?;
    Ok(target)
}

/// The one folder of a Proton that `unpacked` holds.
fn sole_proton(unpacked: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(unpacked).map_err(|error| error.to_string())?;
    let folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    let is_proton = |folder: &Path| {
        folder.join("proton").is_file() && folder.join("toolmanifest.vdf").is_file()
    };
    match folders.as_slice() {
        [folder] if is_proton(folder) => Ok(folder.clone()),
        _ => Err("it does not hold one Proton".to_owned()),
    }
}

/// A file that keeps the checksum of what is written to it.
struct Hashing {
    file: File,
    sum: Sha512,
}

impl Write for Hashing {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.sum.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn description(tag: &str, assets: &[&str]) -> Vec<u8> {
        let base = "https://github.com/GloriousEggroll/proton-ge-custom/releases/download";
        let asset = |name: &&str| {
            let url = format!("{base}/{tag}/{name}");
            serde_json::json!({"name": name, "browser_download_url": url})
        };
        let assets: Vec<_> = assets.iter().map(asset).collect();
        serde_json::json!({"tag_name": tag, "assets": assets}).to_string().into_bytes()
    }

    #[test]
    fn the_build_for_this_processor_is_chosen() {
        let names = [
            "GE-Proton11-19-aarch64.sha512sum",
            "GE-Proton11-19-aarch64.tar.gz",
            "GE-Proton11-19-x86_64.sha512sum",
            "GE-Proton11-19-x86_64.tar.gz",
        ];
        let text = description("GE-Proton11-19", &names);
        let release = release_in(&text, "x86_64").unwrap();
        assert_eq!(release.tag, "GE-Proton11-19");
        assert!(release.archive.ends_with("/GE-Proton11-19/GE-Proton11-19-x86_64.tar.gz"));
        assert!(release.checksum.ends_with("/GE-Proton11-19-x86_64.sha512sum"));
        let arm = release_in(&text, "aarch64").unwrap();
        assert!(arm.archive.ends_with("GE-Proton11-19-aarch64.tar.gz"));
        let error = release_in(&text, "riscv64").unwrap_err();
        assert_eq!(error, "GE-Proton11-19 has no build for riscv64");
        // Without its checksum, nothing is downloaded.
        let half = description("GE-Proton11-19", &names[2..3]);
        assert!(release_in(&half, "x86_64").is_err());
    }

    #[test]
    fn only_a_plain_release_name_is_taken() {
        for tag in ["../GE-Proton11-19", "GE-Proton11-19/..", "Other11-1", ""] {
            let text = description(tag, &[]);
            assert!(release_in(&text, "x86_64").unwrap_err().contains("unexpected name"), "{tag}");
        }
        assert!(release_in(b"not json", "x86_64").is_err());
    }

    #[test]
    fn only_a_folder_with_a_proton_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(sole_proton(dir.path()).is_err());
        let folder = dir.path().join("GE-Proton11-19-x86_64");
        fs::create_dir(&folder).unwrap();
        assert!(sole_proton(dir.path()).is_err());
        fs::write(folder.join("proton"), "").unwrap();
        fs::write(folder.join("toolmanifest.vdf"), "").unwrap();
        assert_eq!(sole_proton(dir.path()).unwrap(), folder);
        fs::create_dir(dir.path().join("other")).unwrap();
        assert!(sole_proton(dir.path()).is_err());
    }

    /// Downloads the latest release into `OPENBNET_PROTON_DIR`.
    #[test]
    #[ignore = "downloads some 600 MB"]
    fn the_latest_release_is_installed() {
        let into = PathBuf::from(std::env::var_os("OPENBNET_PROTON_DIR").unwrap());
        let transport = HttpTransport::new();
        let release = latest(&transport).unwrap();
        let folder = install_into(&transport, &release, &into).unwrap();
        println!("{}", folder.display());
        assert!(folder.join("proton").is_file());
        let found = proton::installed_in_folders(&[into]);
        assert!(proton::is_installed(&found, &release.tag));
    }

    #[test]
    fn what_is_written_is_summed() {
        let dir = tempfile::tempdir().unwrap();
        let file = File::create(dir.path().join("f")).unwrap();
        let mut hashing = Hashing { file, sum: Sha512::new() };
        hashing.write_all(b"abc").unwrap();
        let sum = hex::encode(hashing.sum.finalize());
        assert!(sum.starts_with("ddaf35a193617aba"));
    }
}
