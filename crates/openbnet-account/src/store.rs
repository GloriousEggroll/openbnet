// SPDX-License-Identifier: GPL-3.0-or-later
//! The files under `<data_dir>/account/`.
//!
//! Credentials (the session's cookies, the games' tokens) go to the keyring,
//! which is required: on a system without one, nothing is signed in. All files
//! are written owner-only, inside an owner-only directory, and replaced
//! atomically so a crash never leaves half a session behind.

use std::collections::BTreeMap;
use std::collections::hash_map::RandomState;
use std::fmt;
use std::fs::{self, DirBuilder, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openbnet_weblogin::Cookie;
use serde::{Deserialize, Serialize};

use crate::keyring::Vault;
use crate::{Error, Library, Profile};

const SESSION_FILE: &str = "session.json";
const LIBRARY_FILE: &str = "library.json";
/// Who is signed in, when the credentials are in the keyring.
const PROFILE_FILE: &str = "profile.json";
const TOKENS_FILE: &str = "game-tokens.json";
const DEVICE_ID_FILE: &str = "device-id.json";
/// There if the session is not to outlive the program.
const BRIEF_FILE: &str = "brief";
/// Names in the keyring.
const SESSION: &str = "session";
const TOKENS: &str = "game-tokens";
const DEVICE_ID: &str = "device-id";
pub(crate) const BROWSER_PROFILE_PREFIX: &str = "browser-profile-";

const PRIVATE_FILE_MODE: u32 = 0o600;
const PRIVATE_DIR_MODE: u32 = 0o700;

/// A stored session: who is signed in and the cookies that prove it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Session {
    pub profile: Profile,
    pub cookies: Vec<Cookie>,
}

/// Shows cookie names only; values are credentials.
impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.cookies.iter().map(|c| c.name.as_str()).collect();
        f.debug_struct("Session")
            .field("profile", &self.profile)
            .field("cookies", &names)
            .finish()
    }
}

/// The account's data: files in one directory, and the credentials among it
/// in a [`Vault`] when there is one.
///
/// Without a vault, for tests, credentials are in owner-only files instead.
/// A system that has no keyring, or one that is locked, is an error: secrets
/// never end up in a file.
#[derive(Clone)]
pub(crate) struct Store {
    pub dir: PathBuf,
    vault: Option<Arc<dyn Vault>>,
    /// Whether the user may be asked to unlock the keyring.
    ask: bool,
}

impl Store {
    /// Everything in files.
    pub fn files(dir: PathBuf) -> Store {
        Store { dir, vault: None, ask: true }
    }

    pub fn with_vault(dir: PathBuf, vault: Arc<dyn Vault>) -> Store {
        Store { dir, vault: Some(vault), ask: true }
    }

    /// The same store for work the user did not ask for: it fails rather
    /// than prompt.
    pub fn quiet(mut self) -> Store {
        self.ask = false;
        self
    }

    /// Who is signed in. Never touches the keyring.
    pub fn profile(&self) -> Option<Profile> {
        read_json::<Session>(&self.dir.join(SESSION_FILE))
            .map(|session| session.profile)
            .or_else(|| read_json(&self.dir.join(PROFILE_FILE)))
    }

    pub fn session(&self) -> Result<Option<Session>, Error> {
        // Also a file from before the keyring was used: moved there now.
        if let Some(session) = read_json::<Session>(&self.dir.join(SESSION_FILE)) {
            if self.vault.is_some() {
                self.move_from_file(SESSION_FILE, || self.save_session(&session))?;
            }
            return Ok(Some(session));
        }
        let Some(profile) = self.profile() else { return Ok(None) };
        // The profile is only in a file of its own when the cookies went to
        // the keyring. One that does not run just now still has them.
        if !self.ask
            && let Some(vault) = &self.vault
            && let Err(Error::NoKeyring) = vault.get(SESSION, false)
        {
            return Err(Error::Keyring("it is not running".to_owned()));
        }
        Ok(self.secret(SESSION)?.map(|cookies| Session { profile, cookies }))
    }

    pub fn save_session(&self, session: &Session) -> Result<(), Error> {
        if self.keep_secret(SESSION, &session.cookies)? {
            self.write_json(PROFILE_FILE, &session.profile)?;
            remove_file(&self.dir.join(SESSION_FILE))?;
        } else {
            self.write_json(SESSION_FILE, session)?;
            remove_file(&self.dir.join(PROFILE_FILE))?;
        }
        Ok(())
    }

    /// Whether the session ends with the program that made it.
    pub fn is_brief(&self) -> bool {
        self.dir.join(BRIEF_FILE).exists()
    }

    pub fn set_brief(&self, brief: bool) -> Result<(), Error> {
        if brief {
            self.write_json(BRIEF_FILE, &true)?;
        } else {
            remove_file(&self.dir.join(BRIEF_FILE))?;
        }
        Ok(())
    }

    /// Login tokens by program code.
    pub fn game_tokens(&self) -> Result<BTreeMap<String, String>, Error> {
        if let Some(tokens) = read_json(&self.dir.join(TOKENS_FILE)) {
            if self.vault.is_some() {
                self.move_from_file(TOKENS_FILE, || self.save_game_tokens(&tokens))?;
            }
            return Ok(tokens);
        }
        Ok(self.secret(TOKENS)?.unwrap_or_default())
    }

    pub fn save_game_tokens(&self, tokens: &BTreeMap<String, String>) -> Result<(), Error> {
        if self.keep_secret(TOKENS, tokens)? {
            remove_file(&self.dir.join(TOKENS_FILE))?;
        } else {
            self.write_json(TOKENS_FILE, tokens)?;
        }
        Ok(())
    }

    /// The random id that Battle.net's sign-in pages know this device by, made
    /// at sign-in and kept as long as the login.
    pub fn device_id(&self) -> Result<Option<String>, Error> {
        if let Some(id) = read_json::<String>(&self.dir.join(DEVICE_ID_FILE)) {
            if self.vault.is_some() {
                self.move_from_file(DEVICE_ID_FILE, || self.save_device_id(&id))?;
            }
            return Ok(Some(id));
        }
        self.secret(DEVICE_ID)
    }

    pub fn save_device_id(&self, id: &str) -> Result<(), Error> {
        if self.keep_secret(DEVICE_ID, &id)? {
            remove_file(&self.dir.join(DEVICE_ID_FILE))?;
        } else {
            self.write_json(DEVICE_ID_FILE, &id)?;
        }
        Ok(())
    }

    /// Moves what an older openbnet kept in the file `name` to the keyring
    /// with `save`. Without a keyring the file is deleted: it is not kept
    /// anywhere then.
    fn move_from_file(
        &self,
        name: &str,
        save: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        match save() {
            Err(Error::NoKeyring) => {
                remove_file(&self.dir.join(name))?;
                Err(Error::NoKeyring)
            }
            other => other,
        }
    }

    fn secret<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Result<Option<T>, Error> {
        let Some(vault) = &self.vault else { return Ok(None) };
        match vault.get(name, self.ask) {
            Ok(bytes) => Ok(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok())),
            Err(Error::NoKeyring) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Puts a secret into the vault and makes sure it can be read back.
    /// False when there is no vault to put it into; a system without a
    /// keyring is [`Error::NoKeyring`].
    fn keep_secret<T: Serialize>(&self, name: &str, value: &T) -> Result<bool, Error> {
        let Some(vault) = &self.vault else { return Ok(false) };
        let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
        match vault.set(name, &bytes, self.ask) {
            Ok(()) => {}
            Err(error) => return Err(error),
        }
        // The caller deletes the file next, so this must really be there.
        if vault.get(name, self.ask)?.as_deref() != Some(bytes.as_slice()) {
            return Err(Error::Keyring("it did not keep what was stored".to_owned()));
        }
        Ok(true)
    }

    fn forget_secret(&self, name: &str) -> Result<(), Error> {
        match self.vault.as_ref().map(|vault| vault.remove(name)) {
            None | Some(Ok(()) | Err(Error::NoKeyring)) => Ok(()),
            Some(Err(error)) => Err(error),
        }
    }

    pub fn library(&self) -> Option<Library> {
        read_json(&self.dir.join(LIBRARY_FILE))
    }

    pub fn save_library(&self, library: &Library) -> io::Result<()> {
        self.write_json(LIBRARY_FILE, library)
    }

    /// Deletes the cached library. Fine if there is none.
    pub fn remove_library(&self) -> io::Result<()> {
        remove_file(&self.dir.join(LIBRARY_FILE))
    }

    /// Deletes what belongs to one account only, for when another signs in.
    pub fn remove_account_data(&self) -> Result<(), Error> {
        self.remove_library()?;
        remove_file(&self.dir.join(TOKENS_FILE))?;
        remove_file(&self.dir.join(DEVICE_ID_FILE))?;
        self.forget_secret(TOKENS)?;
        self.forget_secret(DEVICE_ID)
    }

    /// Creates the directory owner-only, or narrows it to that if it exists.
    pub fn ensure_dir(&self) -> io::Result<()> {
        ensure_private_dir(&self.dir)
    }

    /// A new, empty, owner-only browser profile directory.
    pub fn new_browser_profile(&self) -> io::Result<PathBuf> {
        self.ensure_dir()?;
        loop {
            let path = self
                .dir
                .join(format!("{BROWSER_PROFILE_PREFIX}{:016x}", random()));
            match DirBuilder::new().mode(PRIVATE_DIR_MODE).create(&path) {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }

    /// Deletes browser profiles left behind by an earlier run.
    pub fn remove_browser_profiles(&self) -> io::Result<()> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(BROWSER_PROFILE_PREFIX))
            {
                remove_tree(&entry.path())?;
            }
        }
        Ok(())
    }

    /// Deletes the session, the cached library and the games' tokens. Fine if they are absent.
    pub fn clear(&self) -> Result<(), Error> {
        // Files first: a keyring that stays locked must not keep them.
        for name in [
            SESSION_FILE,
            PROFILE_FILE,
            LIBRARY_FILE,
            TOKENS_FILE,
            DEVICE_ID_FILE,
            BRIEF_FILE,
        ] {
            remove_file(&self.dir.join(name))?;
        }
        self.remove_browser_profiles()?;
        self.forget_secret(SESSION)?;
        self.forget_secret(TOKENS)?;
        self.forget_secret(DEVICE_ID)
    }

    fn write_json<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        self.ensure_dir()?;
        let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        write_private(&self.dir, name, &bytes)
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(PRIVATE_DIR_MODE)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(PRIVATE_DIR_MODE))
}

/// Writes `dir/name` with mode 0600 through a temporary file and a rename,
/// so readers see either the old or the new file, never a partial one.
pub(crate) fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temp = dir.join(format!(".{name}.{:016x}.tmp", random()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(PRIVATE_FILE_MODE)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, dir.join(name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(crate) fn remove_tree(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Unpredictable enough for temporary names, without a dependency.
fn random() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0),
    );
    hasher.write_u32(std::process::id());
    hasher.finish()
}

/// Generates a random RFC 4122 UUIDv4 (lowercase hex).
pub(crate) fn new_uuid() -> String {
    use std::io::Read;

    let mut bytes = [0u8; 16];
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        bytes[..8].copy_from_slice(&random().to_le_bytes());
        bytes[8..].copy_from_slice(&random().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = format!("{:032x}", u128::from_be_bytes(bytes));
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyring::tests::{FakeVault, State};
    use crate::{Evidence, Owned};

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn session() -> Session {
        Session {
            profile: Profile {
                account_id: Some(42),
                battle_tag: Some("Someone#1234".to_owned()),
            },
            cookies: vec![Cookie {
                name: "SESSIONID".to_owned(),
                value: "very-secret-cookie-value".to_owned(),
                domain: "account.battle.net".to_owned(),
                path: "/".to_owned(),
                secure: true,
                http_only: true,
                expires: None,
                same_site: None,
            }],
        }
    }

    #[test]
    fn session_round_trips_with_private_modes() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().join("account"));
        assert!(store.session().unwrap().is_none());
        store.save_session(&session()).unwrap();
        assert_eq!(store.session().unwrap(), Some(session()));
        assert_eq!(mode(&store.dir), 0o700);
        assert_eq!(mode(&store.dir.join(SESSION_FILE)), 0o600);
        // No temporary files are left behind.
        let names: Vec<_> = fs::read_dir(&store.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [SESSION_FILE]);
    }

    #[test]
    fn existing_wide_directory_is_narrowed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("account");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let store = Store::files(dir);
        store.save_session(&session()).unwrap();
        assert_eq!(mode(&store.dir), 0o700);
    }

    #[test]
    fn corrupt_files_read_as_absent() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().to_owned());
        fs::write(temp.path().join(SESSION_FILE), b"{not json").unwrap();
        fs::write(temp.path().join(LIBRARY_FILE), b"[1, 2]").unwrap();
        assert!(store.session().unwrap().is_none());
        assert!(store.library().is_none());
    }

    #[test]
    fn library_round_trips() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().join("account"));
        let library = Library {
            fetched_at: 7,
            entries: vec![Owned {
                title: Some("wow".to_owned()),
                name: "World of Warcraft".to_owned(),
                evidence: Evidence::GameAccount,
                status: Some("GOOD".to_owned()),
                region: Some("US".to_owned()),
            }],
            skipped: vec!["classic games: HTTP status 500".to_owned()],
            licenses: vec![crate::License {
                program: "WoW".to_owned(),
                title: Some("wow".to_owned()),
                name: "WoW1".to_owned(),
                region: "US".to_owned(),
                game: "Example Game".to_owned(),
                status: Some("Good".to_owned()),
                key: "1:42".to_owned(),
            }],
        };
        store.save_library(&library).unwrap();
        assert_eq!(store.library(), Some(library));
        assert_eq!(mode(&store.dir.join(LIBRARY_FILE)), 0o600);
    }

    #[test]
    fn browser_profiles_are_private_and_removable() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().join("account"));
        let first = store.new_browser_profile().unwrap();
        let second = store.new_browser_profile().unwrap();
        assert_ne!(first, second);
        assert_eq!(mode(&first), 0o700);
        fs::write(first.join("cookies.sqlite"), b"x").unwrap();
        store.remove_browser_profiles().unwrap();
        assert!(!first.exists() && !second.exists());
        assert!(store.dir.exists());
    }

    #[test]
    fn session_debug_hides_cookie_values() {
        let shown = format!("{:?} {:#?}", session(), session());
        assert!(!shown.contains("very-secret-cookie-value"));
        assert!(shown.contains("SESSIONID"));
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn everything_in(dir: &Path) -> String {
        names(dir).iter().map(|name| fs::read_to_string(dir.join(name)).unwrap()).collect()
    }

    #[test]
    fn credentials_move_from_files_to_the_keyring() {
        let temp = tempfile::tempdir().unwrap();
        let tokens = BTreeMap::from([("WoW".to_owned(), "secret-token".to_owned())]);
        let before = Store::files(temp.path().to_owned());
        before.save_session(&session()).unwrap();
        before.save_game_tokens(&tokens).unwrap();

        let vault = Arc::new(FakeVault::default());
        let store = Store::with_vault(temp.path().to_owned(), vault.clone());
        assert_eq!(store.session().unwrap(), Some(session()));
        assert_eq!(store.game_tokens().unwrap(), tokens);
        assert_eq!(names(temp.path()), [PROFILE_FILE]);
        assert!(!everything_in(temp.path()).contains("secret"));
        // And from there on.
        assert_eq!(store.session().unwrap(), Some(session()));
        assert_eq!(store.game_tokens().unwrap(), tokens);

        store.clear().unwrap();
        assert!(vault.items.lock().unwrap().is_empty());
        assert!(names(temp.path()).is_empty());
        assert!(store.session().unwrap().is_none());
    }

    #[test]
    fn a_locked_keyring_is_an_error_and_never_means_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let vault = Arc::new(FakeVault::default());
        let store = Store::with_vault(temp.path().to_owned(), vault.clone());
        store.save_session(&session()).unwrap();
        vault.become_(State::Locked);
        assert!(matches!(store.session(), Err(Error::KeyringLocked)));
        assert!(matches!(store.save_session(&session()), Err(Error::KeyringLocked)));
        assert!(matches!(store.game_tokens(), Err(Error::KeyringLocked)));
        assert!(!everything_in(temp.path()).contains("secret"));
        // Who it is stays known without it.
        assert_eq!(store.profile(), Some(session().profile));

        // Files that could not be moved stay until they can be.
        Store::files(temp.path().to_owned()).save_session(&session()).unwrap();
        assert!(store.session().is_err());
        assert_eq!(names(temp.path()), [SESSION_FILE]);
        vault.become_(State::Open);
        assert_eq!(store.session().unwrap(), Some(session()));
        assert_eq!(names(temp.path()), [PROFILE_FILE]);
    }

    #[test]
    fn without_a_keyring_nothing_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let tokens = BTreeMap::from([("WoW".to_owned(), "secret-token".to_owned())]);
        let vault = Arc::new(FakeVault::default());
        vault.become_(State::Missing);
        let store = Store::with_vault(temp.path().to_owned(), vault);
        assert!(matches!(store.save_session(&session()), Err(Error::NoKeyring)));
        assert!(matches!(store.save_game_tokens(&tokens), Err(Error::NoKeyring)));
        assert!(names(temp.path()).is_empty(), "{:?}", names(temp.path()));
        assert!(store.session().unwrap().is_none());

        // What an older openbnet kept in files is deleted, not used.
        let older = Store::files(temp.path().to_owned());
        older.save_session(&session()).unwrap();
        older.save_game_tokens(&tokens).unwrap();
        assert!(matches!(store.session(), Err(Error::NoKeyring)));
        assert!(matches!(store.game_tokens(), Err(Error::NoKeyring)));
        assert!(names(temp.path()).is_empty(), "{:?}", names(temp.path()));
    }

    #[test]
    fn device_id_uuid_and_round_trip() {
        let a = new_uuid();
        let b = new_uuid();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        let bytes = a.as_bytes();
        assert_eq!([bytes[8], bytes[13], bytes[18], bytes[23]], *b"----");
        assert_eq!(bytes[14], b'4');
        assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b'));

        let temp = tempfile::tempdir().unwrap();
        let store = Store::files(temp.path().to_owned());
        assert_eq!(store.device_id().unwrap(), None);
        store.save_device_id(&a).unwrap();
        assert_eq!(store.device_id().unwrap().as_deref(), Some(a.as_str()));
        store.clear().unwrap();
        assert_eq!(store.device_id().unwrap(), None);
    }
}
