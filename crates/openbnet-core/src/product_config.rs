// SPDX-License-Identifier: GPL-3.0-or-later
//! Product configs: the per-build JSON document that tells a launcher how a
//! product is laid out on disk and how its binaries are started.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductConfig {
    pub product: String,
    pub supported_locales: Vec<String>,
    /// Sub-folder of the installation this product lives in when several
    /// products share one installation (e.g. `_retail_`).
    pub shared_subfolder: Option<PathBuf>,
    /// Default installation folder name, when the config names one.
    pub install_dir_name: Option<String>,
    /// Where the game's storage is, such as `Data`.
    pub data_dir: PathBuf,
    /// The game has no storage: all its files are plain files.
    pub containerless: bool,
    /// Tags of the files a 64-bit Windows computer needs.
    pub tags: Vec<String>,
    /// Optional parts that the user can choose, such as better textures.
    pub packs: Vec<Pack>,
    /// What an uninstallation deletes, in this order.
    pub deletions: Vec<Deletion>,
    /// What an installation writes to Windows' registry. The first games find
    /// their login server there.
    pub registry: Vec<RegistryKey>,
    /// What the publisher says the game needs, in bytes.
    pub required_space: Option<u64>,
    /// Windows binaries by role (`game`, `editor`, ...).
    pub binaries: BTreeMap<String, Binary>,
    /// What the game is started with in addition when it is handed a login,
    /// such as `-sso=1` for Heroes of the Storm.
    pub sso_arguments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryKey {
    /// For all users rather than for the one who plays.
    pub is_machine: bool,
    /// Below `Software`, as 32-bit programs see it.
    pub path: String,
    pub values: Vec<(String, RegistryValue)>,
}

/// Some are CD keys: `Debug` shows none of them.
#[derive(Clone, PartialEq, Eq)]
pub enum RegistryValue {
    Text(String),
    Texts(Vec<String>),
    Number(u32),
}

impl std::fmt::Debug for RegistryValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RegistryValue::Text(_) => "Text(…)",
            RegistryValue::Texts(_) => "Texts(…)",
            RegistryValue::Number(_) => "Number(…)",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binary {
    /// Path relative to the product folder; 64-bit build when both exist.
    pub relative_path: PathBuf,
    pub launch_arguments: Vec<String>,
}

/// An optional part of a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    /// Of the files that belong to it.
    pub tags: Vec<String>,
    /// Whether it is installed unless the user declines.
    pub is_default: bool,
    /// It is for those who have a license for it, such as a DLC, and is
    /// installed for them unless they decline.
    pub is_licensed: bool,
    /// By language, such as `deDE`, and `default`.
    pub titles: BTreeMap<String, String>,
    pub blurbs: BTreeMap<String, String>,
}

impl Pack {
    /// Its name in the language `locale`.
    pub fn title(&self, locale: &str) -> &str {
        in_language(&self.titles, locale).unwrap_or(&self.tags[0])
    }

    /// What to know before choosing it.
    pub fn about(&self, locale: &str) -> Option<&str> {
        in_language(&self.blurbs, locale)
    }
}

fn in_language<'a>(texts: &'a BTreeMap<String, String>, locale: &str) -> Option<&'a str> {
    texts.get(locale).or_else(|| texts.get("default")).map(String::as_str)
}

/// A file or folder to delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    /// Below the product's own folder, not that of the whole installation.
    pub of_game: bool,
    /// The last part may have `*` for anything.
    pub path: PathBuf,
    /// What is to stay of the folder.
    pub kept: Vec<PathBuf>,
}

impl ProductConfig {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let root: Value = serde_json::from_slice(bytes)?;
        let all = &root["all"]["config"];
        let win = &root["platform"]["win"]["config"];

        let product = all["product"]
            .as_str()
            .ok_or_else(|| Error::format("product config", "missing all.config.product"))?
            .to_owned();

        let supported_locales = strings(&all["supported_locales"]);

        let shared_subfolder = all["shared_container_default_subfolder"]
            .as_str()
            .filter(|folder| !folder.is_empty())
            .map(safe_relative)
            .transpose()?;

        let install_dir_name = win["form"]["game_dir"]["dirname"]
            .as_str()
            .or_else(|| all["form"]["game_dir"]["dirname"].as_str())
            .filter(|name| is_folder_name(name))
            .map(str::to_owned);

        let data_dir = match all["data_dir"].as_str().filter(|dir| !dir.is_empty()) {
            Some(dir) => safe_relative(dir)?,
            None => PathBuf::from("Data"),
        };
        let method = all["update_method"].as_str().unwrap_or_default();
        let containerless = method.split_whitespace().any(|word| word == "containerless");
        let mut tags = strings(&win["tags"]);
        tags.extend(strings(&win["tags_64bit"]));
        let packages = &all["opaque_complex_data"]["tags_config_uri"]["install_packages"];
        let packs = packages
            .as_array()
            .into_iter()
            .flatten()
            .filter(|package| package["required"] != true)
            // Such as a DLC that comes with a license (`"default_checked":
            // "licensed"`), which the official client does not offer either.
            .filter(|package| package["visible"] != false)
            .map(|package| Pack {
                // They are written to a list of words.
                tags: strings(&package["tags"])
                    .into_iter()
                    .filter(|tag| !tag.is_empty() && !tag.contains([' ', ':', '?', '|', '\n']))
                    .collect(),
                is_default: package["default_checked"] == true,
                is_licensed: package["default_checked"] == "licensed",
                titles: texts(&package["title_string"]),
                blurbs: texts(&package["more_info_blurb_string"]),
            })
            .filter(|pack| !pack.tags.is_empty())
            .collect();
        let deletions = win["uninstall"].as_array().into_iter().flatten().flat_map(deletions).collect();
        let registry = win["install"].as_array().into_iter().flatten().flat_map(registry).collect();
        // Some documents have it as a floating-point number.
        let space = &win["form"]["game_dir"]["required_space"];
        let required_space = space.as_u64().or_else(|| space.as_f64().map(|size| size as u64));

        // Some have a setting of the game's own here, not an argument.
        let sso = all["opaque_product_specific"]["sso_launch_argument"].as_str();
        let is_argument = |text: &&str| {
            text.starts_with('-') && text.len() > 1 && !text.contains(char::is_whitespace)
        };
        let sso_arguments = sso.filter(is_argument).map(str::to_owned).into_iter().collect();

        let mut binaries = BTreeMap::new();
        if let Some(entries) = win["binaries"].as_object() {
            for (role, entry) in entries {
                let path = entry["relative_path_64"]
                    .as_str()
                    .or_else(|| entry["relative_path"].as_str());
                let Some(path) = path else { continue };
                binaries.insert(
                    role.clone(),
                    Binary {
                        relative_path: safe_relative(path)?,
                        launch_arguments: strings(&entry["launch_arguments"]),
                    },
                );
            }
        }

        Ok(ProductConfig {
            product,
            supported_locales,
            shared_subfolder,
            install_dir_name,
            data_dir,
            containerless,
            tags,
            packs,
            deletions,
            registry,
            required_space,
            binaries,
            sso_arguments,
        })
    }

    /// Tags of the packs that are installed unless the user declines.
    pub fn default_tags(&self) -> impl Iterator<Item = &str> {
        let packs = self.packs.iter().filter(|pack| pack.is_default);
        packs.flat_map(|pack| &pack.tags).map(String::as_str)
    }

    /// The binary the Play button starts.
    pub fn game(&self) -> Option<&Binary> {
        self.binaries.get("game")
    }

    /// Path of `binary` relative to the installation root.
    pub fn path_in_install(&self, binary: &Binary) -> PathBuf {
        match &self.shared_subfolder {
            Some(folder) => folder.join(&binary.relative_path),
            None => binary.relative_path.clone(),
        }
    }

    /// Where `binary` is in the installation in `root`. The configuration may
    /// say `WoW.exe` where the game has `Wow.exe`, which are one to Windows.
    pub fn program_in(&self, root: &Path, binary: &Binary) -> PathBuf {
        let path = self.path_in_install(binary);
        let exact = root.join(&path);
        if exact.exists() {
            return exact;
        }
        let found = path.iter().try_fold(root.to_owned(), |folder, name| {
            let exact = folder.join(name);
            if exact.exists() {
                return Some(exact);
            }
            let mut entries = std::fs::read_dir(folder).ok()?.flatten();
            let entry = entries.find(|entry| entry.file_name().eq_ignore_ascii_case(name))?;
            Some(entry.path())
        });
        found.unwrap_or(exact)
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn texts(value: &Value) -> BTreeMap<String, String> {
    let texts = value.as_object().into_iter().flatten();
    texts.filter_map(|(name, text)| Some((name.clone(), text.as_str()?.to_owned()))).collect()
}

/// Of one step of an uninstallation, what is in the game's folder. Others are
/// about Windows.
fn deletions(step: &Value) -> Vec<Deletion> {
    let lists = ["delete_folder", "delete_file"].iter().filter_map(|kind| step.get(kind));
    let mut found = Vec::new();
    for list in lists {
        let of_game = match list["root"].as_str() {
            Some("%game%") => true,
            Some("%titlepath%") => false,
            _ => continue,
        };
        let paths = |value| -> Vec<PathBuf> {
            strings(value).iter().filter_map(|path| safe_relative(path).ok()).collect()
        };
        let kept = paths(&list["exclusions"]);
        let is_usable = |path: &PathBuf| {
            let parent = path.parent().map(|parent| parent.to_string_lossy().contains('*'));
            // Never all there is.
            parent == Some(false) && path.to_str().is_some_and(|path| path.trim_matches('*') != "")
        };
        let paths = paths(&list["relative_paths"]).into_iter().filter(is_usable);
        found.extend(paths.map(|path| Deletion { of_game, path, kept: kept.clone() }));
    }
    found
}

/// Of one step of an installation, the keys of the registry that it makes.
/// Those with something openbnet does not understand are left out.
fn registry(step: &Value) -> Vec<RegistryKey> {
    let made = &step["create_registry_key"];
    let is_machine = match made["key_type"].as_str() {
        Some("HKEY_CURRENT_USER") => false,
        Some("HKEY_LOCAL_MACHINE") => true,
        _ => return Vec::new(),
    };
    let root = made["root"].as_str().unwrap_or_default();
    let keys = made["subkeys"].as_array().into_iter().flatten();
    keys.filter_map(|key| {
        let path = plain(&format!("{root}\\{}", key["name"].as_str()?))?;
        let (software, path) = path.split_once('\\')?;
        let is_usable = software.eq_ignore_ascii_case("software") && !path.contains(['[', ']']);
        let values = key["values"].as_array()?.iter().map(registry_value);
        let values = values.collect::<Option<Vec<_>>>()?;
        is_usable.then(|| RegistryKey { is_machine, path: path.to_owned(), values })
    })
    .collect()
}

fn registry_value(value: &Value) -> Option<(String, RegistryValue)> {
    let name = plain(value["name"].as_str()?)?;
    let content = &value["value"];
    let content = match value["type"].as_str()? {
        "REG_SZ" => RegistryValue::Text(plain(content.as_str()?)?),
        "REG_MULTI_SZ" => {
            let texts = content.as_array()?.iter().map(|text| plain(text.as_str()?));
            RegistryValue::Texts(texts.collect::<Option<_>>()?)
        }
        "REG_DWORD" => RegistryValue::Number(content.as_u64()?.try_into().ok()?),
        _ => return None,
    };
    Some((name, content))
}

/// `text`, if it is one line and has no `%variables%`.
fn plain(text: &str) -> Option<String> {
    let is_plain = !text.is_empty() && !text.contains(|c: char| c.is_control() || c == '%');
    is_plain.then(|| text.to_owned())
}

/// Whether `name` is a single folder, not a path that leads elsewhere.
fn is_folder_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains(['/', '\\', ':', '\0'])
}

/// Converts a path from remote data into a relative path that cannot leave
/// the directory it is joined to. Accepts either slash direction.
fn safe_relative(raw: &str) -> Result<PathBuf> {
    let unsafe_path = || Error::UnsafePath(raw.to_owned());
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(unsafe_path());
    }
    let mut path = PathBuf::new();
    for component in raw.split(['/', '\\']) {
        match component {
            "" | "." => continue,
            ".." => return Err(unsafe_path()),
            name if name.contains(':') || name.contains('\0') => return Err(unsafe_path()),
            name => path.push(name),
        }
    }
    if path.as_os_str().is_empty() {
        return Err(unsafe_path());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(binaries: &str, extra_all: &str) -> Vec<u8> {
        format!(
            r#"{{
              "all": {{ "config": {{ "product": "demo", "supported_locales": ["enUS", "deDE"] {extra_all} }} }},
              "platform": {{ "win": {{ "config": {{
                "binaries": {binaries},
                "form": {{ "game_dir": {{ "dirname": "Demo Game" }} }}
              }} }} }}
            }}"#
        )
        .into_bytes()
    }

    #[test]
    fn reads_what_an_install_needs() {
        let plain = ProductConfig::parse(&config("{}", "")).unwrap();
        assert_eq!(plain.data_dir, PathBuf::from("Data"));
        assert!(!plain.containerless && plain.tags.is_empty() && plain.packs.is_empty());
        assert_eq!(plain.required_space, None);

        let bytes = serde_json::json!({
            "all": {"config": {
                "product": "demo", "data_dir": "Demo\\Files", "update_method": "containerless ngdp",
                "form": {"game_dir": {"dirname": "Demo Game"}},
                "opaque_complex_data": {"tags_config_uri": {"install_packages": [
                    {"required": true, "title_string": {"default": "Base"}},
                    {"default_checked": true, "tags": ["HighRes"],
                     "title_string": {"default": "Textures", "deDE": "Texturen"}},
                    {"default_checked": false, "tags": ["Extra"]},
                    {"default_checked": "licensed", "licenses": [7], "tags": ["DLC"]},
                    {"default_checked": "licensed", "tags": ["Hidden"], "visible": false},
                ]}},
            }},
            "platform": {"win": {"config": {
                "tags": ["Windows"], "tags_64bit": ["x86_64"],
                "uninstall": [
                    {"delete_registry_key_list": {"root": "%game%"}},
                    {"delete_folder": {"root": "%game%", "relative_paths": ["Data", "..", "*", "a*/b", "/etc"]}},
                    {"delete_file": {"root": "%game%", "relative_paths": ["Demo*.exe"]}},
                    {"delete_folder": {"root": "%localappdata%Demo", "relative_paths": ["Data"]}},
                ],
                "form": {"game_dir": {"required_space": 1.5e9}},
            }}},
        });
        let full = ProductConfig::parse(bytes.to_string().as_bytes()).unwrap();
        assert_eq!(full.data_dir, PathBuf::from("Demo/Files"));
        assert!(full.containerless);
        assert_eq!(full.tags, ["Windows", "x86_64"]);
        assert_eq!(full.default_tags().collect::<Vec<_>>(), ["HighRes"]);
        let licensed: Vec<_> = full.packs.iter().map(|pack| pack.is_licensed).collect();
        assert_eq!(licensed, [false, false, true]);
        let pack = &full.packs[0];
        assert_eq!((pack.title("deDE"), pack.title("frFR"), pack.about("frFR")), ("Texturen", "Textures", None));
        let paths: Vec<_> = full.deletions.iter().map(|it| it.path.to_str().unwrap()).collect();
        assert_eq!(paths, ["Data", "Demo*.exe"]);
        assert_eq!(full.required_space, Some(1_500_000_000));
        assert_eq!(full.install_dir_name.as_deref(), Some("Demo Game"));

        for wrong in ["..", "../x", "a\\b", "C:"] {
            let document = serde_json::json!({"all": {"config": {
                "product": "demo", "form": {"game_dir": {"dirname": wrong}},
            }}});
            let config = ProductConfig::parse(document.to_string().as_bytes()).unwrap();
            assert_eq!(config.install_dir_name, None, "{wrong}");
        }
    }

    #[test]
    fn reads_what_an_install_writes_to_the_registry() {
        let key = |name: &str, values: Value| serde_json::json!({"name": name, "values": values});
        let value = |kind: &str, value: Value| {
            serde_json::json!([{"name": "It", "type": kind, "value": value}])
        };
        let document = serde_json::json!({
            "all": {"config": {"product": "demo"}},
            "platform": {"win": {"config": {"install": [
                {"desktop_shortcut": {"link": "x"}},
                {"create_registry_key": {
                    "flags": "WOW_32BIT", "key_type": "HKEY_CURRENT_USER", "root": "Software",
                    "subkeys": [
                        key("Demo\\A", value("REG_MULTI_SZ", serde_json::json!(["1", "two"]))),
                        key("Demo\\B", value("REG_DWORD", serde_json::json!(7))),
                        key("Demo\\C", value("REG_SZ", serde_json::json!("SECRET"))),
                        key("Demo\\D", value("REG_SZ", serde_json::json!("%installpath%"))),
                        key("Demo\\E", value("REG_SZ", serde_json::json!("a\r\n[HKEY_USERS]"))),
                        key("Demo\\F", value("REG_BINARY", serde_json::json!("00"))),
                        key("Demo]\\G", value("REG_DWORD", serde_json::json!(1))),
                    ],
                }},
                {"create_registry_key": {
                    "key_type": "HKEY_USERS", "root": "Software",
                    "subkeys": [key("Demo", value("REG_DWORD", serde_json::json!(1)))],
                }},
            ]}}},
        });
        let config = ProductConfig::parse(document.to_string().as_bytes()).unwrap();
        let found: Vec<_> = config.registry.iter().map(|key| (&*key.path, &key.values[0].1)).collect();
        let texts = RegistryValue::Texts(vec!["1".to_owned(), "two".to_owned()]);
        let text = RegistryValue::Text("SECRET".to_owned());
        let wanted =
            [("Demo\\A", &texts), ("Demo\\B", &RegistryValue::Number(7)), ("Demo\\C", &text)];
        assert_eq!(found, wanted);
        assert!(!format!("{config:?}").contains("SECRET"));
    }

    #[test]
    fn reads_game_binary_and_arguments() {
        let bytes = config(
            r#"{ "game": { "launch_arguments": ["-launch"], "relative_path": "x86_64/Demo Game.exe" },
                 "editor": { "relative_path": "x86_64/Editor.exe" } }"#,
            "",
        );
        let config = ProductConfig::parse(&bytes).unwrap();
        assert_eq!(config.product, "demo");
        assert_eq!(config.supported_locales, ["enUS", "deDE"]);
        assert_eq!(config.install_dir_name.as_deref(), Some("Demo Game"));

        let game = config.game().unwrap();
        assert_eq!(game.relative_path, PathBuf::from("x86_64/Demo Game.exe"));
        assert_eq!(game.launch_arguments, ["-launch"]);
        assert_eq!(config.path_in_install(game), PathBuf::from("x86_64/Demo Game.exe"));
        assert!(config.binaries["editor"].launch_arguments.is_empty());
    }

    #[test]
    fn prefers_the_64_bit_binary() {
        let bytes = config(
            r#"{ "game": { "relative_path": "Demo.exe", "relative_path_64": "x64/Demo64.exe" } }"#,
            "",
        );
        let config = ProductConfig::parse(&bytes).unwrap();
        assert_eq!(config.game().unwrap().relative_path, PathBuf::from("x64/Demo64.exe"));
    }

    #[test]
    fn shared_subfolder_is_part_of_the_install_path() {
        let bytes = config(
            r#"{ "game": { "relative_path": "Demo.exe" } }"#,
            r#", "shared_container_default_subfolder": "_retail_""#,
        );
        let config = ProductConfig::parse(&bytes).unwrap();
        let game = config.game().unwrap();
        assert_eq!(config.path_in_install(game), PathBuf::from("_retail_/Demo.exe"));
    }

    #[test]
    fn a_program_is_found_whatever_its_letters_case() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = config(
            r#"{ "game": { "relative_path": "X64/DeMo.exe" } }"#,
            r#", "shared_container_default_subfolder": "_retail_""#,
        );
        let config = ProductConfig::parse(&bytes).unwrap();
        let find = || config.program_in(dir.path(), config.game().unwrap());
        assert_eq!(find(), dir.path().join("_retail_/X64/DeMo.exe"));
        let program = dir.path().join("_retail_/x64/Demo.exe");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "").unwrap();
        assert_eq!(find(), program);
    }

    #[test]
    fn normalises_backslashes() {
        assert_eq!(safe_relative(r"Support64\Demo.exe").unwrap(), PathBuf::from("Support64/Demo.exe"));
        assert_eq!(safe_relative("./a//b").unwrap(), PathBuf::from("a/b"));
    }

    #[test]
    fn rejects_paths_that_escape_the_installation() {
        for bad in ["../evil.exe", "a/../../evil.exe", "/usr/bin/sh", r"\\host\share\x.exe", "C:/x.exe", "", "./"] {
            assert!(safe_relative(bad).is_err(), "{bad:?} was accepted");
        }
        let bytes = config(r#"{ "game": { "relative_path": "../../bin/sh" } }"#, "");
        assert!(matches!(ProductConfig::parse(&bytes), Err(Error::UnsafePath(_))));
    }

    #[test]
    fn reads_what_a_login_adds_to_the_arguments() {
        let sso = |value: &str| {
            let extra = format!(r#", "opaque_product_specific": {{ "sso_launch_argument": "{value}" }}"#);
            ProductConfig::parse(&config("{}", &extra)).unwrap().sso_arguments
        };
        assert_eq!(sso("-sso=1"), ["-sso=1"]);
        assert!(sso("OnlineService.SSO=true").is_empty());
        assert!(sso("-a b").is_empty() && sso("-").is_empty());
        assert!(ProductConfig::parse(&config("{}", "")).unwrap().sso_arguments.is_empty());
    }

    #[test]
    fn config_without_windows_binaries_has_no_game() {
        let bytes = br#"{ "all": { "config": { "product": "demo" } } }"#;
        let config = ProductConfig::parse(bytes).unwrap();
        assert!(config.game().is_none());
        assert!(ProductConfig::parse(b"{}").is_err());
    }
}
