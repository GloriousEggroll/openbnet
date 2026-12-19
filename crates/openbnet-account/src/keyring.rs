// SPDX-License-Identifier: GPL-3.0-or-later
//! Credentials in the desktop's keyring, through the freedesktop Secret
//! Service that GNOME Keyring, KDE's wallet and others (Tessel's keyring,
//! KeePassXC) provide.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use secret_service::Error as ServiceError;
use secret_service::blocking::{Collection, Item, SecretService};
use secret_service::EncryptionType;

use crate::Error;

/// Where credentials are kept, by name. A trait so that the storage rules
/// are tested without a keyring.
pub(crate) trait Vault: Send + Sync {
    /// The secret, or `None` if there is none by that name. With `ask`
    /// false, a locked keyring is [`Error::KeyringLocked`] at once instead
    /// of asking the user to unlock it.
    fn get(&self, name: &str, ask: bool) -> Result<Option<Vec<u8>>, Error>;
    fn set(&self, name: &str, secret: &[u8], ask: bool) -> Result<(), Error>;
    /// Fine if there is none.
    fn remove(&self, name: &str) -> Result<(), Error>;
}

/// The keyring of the running desktop session. Connects for each use, so a
/// keyring that is restarted or locked in between does not matter.
pub(crate) struct Keyring {
    /// Tells the items of separate data directories apart.
    directory: String,
}

impl Keyring {
    pub fn new(directory: &Path) -> Arc<Keyring> {
        Arc::new(Keyring { directory: directory.to_string_lossy().into_owned() })
    }

    /// What the items are found by. Not secret: keyrings may store these
    /// unencrypted.
    fn attributes<'a>(&'a self, name: &'a str) -> HashMap<&'a str, &'a str> {
        HashMap::from([
            ("xdg:schema", "io.github.openbnet.Credentials"),
            ("application", "openbnet"),
            ("kind", name),
            ("directory", &self.directory),
        ])
    }
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keyring")
    }
}

impl Vault for Keyring {
    fn get(&self, name: &str, ask: bool) -> Result<Option<Vec<u8>>, Error> {
        let service = connect()?;
        let mut found = service.search_items(self.attributes(name)).map_err(error)?;
        if found.unlocked.is_empty()
            && let Some(item) = found.locked.pop()
        {
            unlock(&item, ask)?;
            found.unlocked.push(item);
        }
        match found.unlocked.first() {
            Some(item) => item.get_secret().map(Some).map_err(error),
            None => Ok(None),
        }
    }

    fn set(&self, name: &str, secret: &[u8], ask: bool) -> Result<(), Error> {
        let service = connect()?;
        let collection = default_collection(&service, ask)?;
        let label = match name {
            "session" => "openbnet: Battle.net session",
            "game-tokens" => "openbnet: game sign-ins",
            name => name,
        };
        collection
            .create_item(label, self.attributes(name), secret, true, "application/json")
            .map_err(error)?;
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), Error> {
        let service = connect()?;
        let found = service.search_items(self.attributes(name)).map_err(error)?;
        for item in found.locked {
            unlock(&item, true)?;
            item.delete().map_err(error)?;
        }
        for item in found.unlocked {
            item.delete().map_err(error)?;
        }
        Ok(())
    }
}

fn connect() -> Result<SecretService<'static>, Error> {
    // Encrypted between the programs too, so that watching the message bus
    // does not show the secrets.
    SecretService::connect(EncryptionType::Dh).map_err(|failure| match failure {
        ServiceError::Unavailable => Error::NoKeyring,
        ServiceError::Zbus(ref bus) if nobody_home(&bus.to_string()) => Error::NoKeyring,
        ServiceError::ZbusFdo(ref bus) if nobody_home(&bus.to_string()) => Error::NoKeyring,
        failure => error(failure),
    })
}

/// The message bus's way of saying that no program provides the service.
fn nobody_home(message: &str) -> bool {
    ["ServiceUnknown", "NameHasNoOwner", "was not provided by any .service files"]
        .iter()
        .any(|sign| message.contains(sign))
}

/// The keyring new passwords go to, unlocked. A fresh desktop account may
/// have none yet; the service then asks the user to set one up.
fn default_collection<'a>(
    service: &'a SecretService<'a>,
    ask: bool,
) -> Result<Collection<'a>, Error> {
    let collection = match service.get_default_collection() {
        Ok(collection) => collection,
        Err(ServiceError::NoResult) if ask => {
            return service.create_collection("Login", "default").map_err(error);
        }
        Err(ServiceError::NoResult) => return Err(Error::KeyringLocked),
        Err(failure) => return Err(error(failure)),
    };
    if collection.is_locked().map_err(error)? {
        if !ask {
            return Err(Error::KeyringLocked);
        }
        collection.unlock().map_err(error)?;
    }
    Ok(collection)
}

fn unlock(item: &Item<'_>, ask: bool) -> Result<(), Error> {
    if !ask {
        return Err(Error::KeyringLocked);
    }
    item.unlock().map_err(error)
}

fn error(failure: ServiceError) -> Error {
    match failure {
        ServiceError::Locked | ServiceError::Prompt => Error::KeyringLocked,
        failure => Error::Keyring(failure.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;

    /// A keyring in memory that can be missing or locked.
    #[derive(Default)]
    pub(crate) struct FakeVault {
        pub items: Mutex<BTreeMap<String, Vec<u8>>>,
        pub state: Mutex<State>,
    }

    #[derive(Default, Clone, Copy, PartialEq)]
    pub(crate) enum State {
        #[default]
        Open,
        /// Locked, and the user dismisses the prompt.
        Locked,
        Missing,
    }

    impl FakeVault {
        pub fn become_(&self, state: State) {
            *self.state.lock().unwrap() = state;
        }

        fn check(&self) -> Result<(), Error> {
            match *self.state.lock().unwrap() {
                State::Open => Ok(()),
                State::Locked => Err(Error::KeyringLocked),
                State::Missing => Err(Error::NoKeyring),
            }
        }
    }

    impl Vault for FakeVault {
        fn get(&self, name: &str, _ask: bool) -> Result<Option<Vec<u8>>, Error> {
            self.check()?;
            Ok(self.items.lock().unwrap().get(name).cloned())
        }

        fn set(&self, name: &str, secret: &[u8], _ask: bool) -> Result<(), Error> {
            self.check()?;
            self.items.lock().unwrap().insert(name.to_owned(), secret.to_vec());
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<(), Error> {
            self.check()?;
            self.items.lock().unwrap().remove(name);
            Ok(())
        }
    }

    /// Against the keyring of the message bus the test runs on. Run it only
    /// in a session of its own: `dbus-run-session` with a keyring service.
    #[test]
    #[ignore = "writes to the session's keyring"]
    fn a_real_keyring_stores_replaces_and_removes() {
        let keyring = Keyring::new(Path::new("/nonexistent/openbnet-test"));
        keyring.remove("session").unwrap();
        assert_eq!(keyring.get("session", true).unwrap(), None);
        // As large as a real session, which is bigger than most passwords.
        let long = vec![b'x'; 6000];
        keyring.set("session", b"first", true).unwrap();
        keyring.set("session", &long, true).unwrap();
        keyring.set("game-tokens", b"{}", true).unwrap();
        assert_eq!(keyring.get("session", false).unwrap(), Some(long));
        let elsewhere = Keyring::new(Path::new("/nonexistent/other"));
        assert_eq!(elsewhere.get("session", true).unwrap(), None);
        for name in ["session", "game-tokens"] {
            keyring.remove(name).unwrap();
            assert_eq!(keyring.get(name, true).unwrap(), None);
        }
    }

    #[test]
    #[ignore = "needs a message bus without a keyring"]
    fn no_service_is_told_apart() {
        let keyring = Keyring::new(Path::new("/nonexistent/openbnet-test"));
        assert!(matches!(keyring.get("session", true), Err(Error::NoKeyring)));
    }
}
