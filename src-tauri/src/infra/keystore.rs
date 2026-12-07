//! OS keystore access: Windows Credential Manager or the Linux Secret
//! Service (GNOME Keyring, KWallet, KeePassXC …).
//!
//! Everything sensitive that must survive a restart (remembered Wi-Fi
//! devices, the audit-log key) goes here, never into a plain file. If no
//! keystore is available the app keeps such data in memory only and tells
//! the user.

#[cfg(test)]
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(test)]
use std::sync::Mutex;
use zeroize::Zeroizing;

/// Service name under which all entries are stored.
pub const SERVICE: &str = "dev.screencopy.app";
/// Entry names.
pub const RECENT_DEVICES: &str = "recent-devices";
pub const AUDIT_KEY: &str = "audit-key";

/// Windows Credential Manager limits a secret to 2560 bytes; stay below on
/// every platform so behaviour is the same everywhere.
pub const MAX_SECRET_BYTES: usize = 2_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeystoreError {
    /// No keystore, locked, or access denied.
    #[error("keystore unavailable")]
    Unavailable,
    #[error("secret too large")]
    TooLarge,
    #[error("keystore operation failed")]
    Failed,
}

pub trait SecretStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeystoreError>;
    fn set(&self, name: &str, data: &[u8]) -> Result<(), KeystoreError>;
    fn delete(&self, name: &str) -> Result<(), KeystoreError>;
}

#[cfg(windows)]
mod os {
    //! Windows Credential Manager via `keyring-core`.
    use super::{KeystoreError, SecretStore, MAX_SECRET_BYTES, SERVICE};
    use std::sync::Arc;
    use zeroize::Zeroizing;

    pub struct OsStore {
        store: Arc<keyring_core::CredentialStore>,
    }

    fn map_err(e: &keyring_core::Error) -> KeystoreError {
        use keyring_core::Error as E;
        match e {
            E::NoStorageAccess(_) | E::NoDefaultStore => KeystoreError::Unavailable,
            E::TooLong(..) => KeystoreError::TooLarge,
            _ => KeystoreError::Failed,
        }
    }

    impl OsStore {
        pub fn open() -> Option<Self> {
            let store: Arc<keyring_core::CredentialStore> =
                windows_native_keyring_store::Store::new().ok()?;
            Some(Self { store })
        }

        fn entry(&self, name: &str) -> Result<keyring_core::Entry, KeystoreError> {
            keyring_core::Entry::new_in_store(&self.store, SERVICE, name).map_err(|e| map_err(&e))
        }
    }

    impl SecretStore for OsStore {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeystoreError> {
            match self.entry(name)?.get_secret() {
                Ok(v) => Ok(Some(Zeroizing::new(v))),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(e) => Err(map_err(&e)),
            }
        }

        fn set(&self, name: &str, data: &[u8]) -> Result<(), KeystoreError> {
            if data.len() > MAX_SECRET_BYTES {
                return Err(KeystoreError::TooLarge);
            }
            self.entry(name)?.set_secret(data).map_err(|e| map_err(&e))
        }

        fn delete(&self, name: &str) -> Result<(), KeystoreError> {
            match self.entry(name)?.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(map_err(&e)),
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    //! Freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC …).
    //! The transport session is encrypted (Diffie-Hellman), items go into the
    //! user's default (login) collection, never the in-memory "session" one.
    use super::{KeystoreError, SecretStore, MAX_SECRET_BYTES, SERVICE};
    use secret_service::blocking::{Collection, SecretService};
    use secret_service::{EncryptionType, Error};
    use std::collections::HashMap;
    use zeroize::Zeroizing;

    pub struct OsStore;

    fn map_err(e: &Error) -> KeystoreError {
        match e {
            Error::Crypto(_) => KeystoreError::Failed,
            // No provider, locked, prompt dismissed, no default collection.
            _ => KeystoreError::Unavailable,
        }
    }

    fn attrs(name: &str) -> HashMap<&str, &str> {
        HashMap::from([("service", SERVICE), ("account", name)])
    }

    /// Runs `f` on the unlocked default collection. A fresh connection per
    /// operation: operations are rare and this avoids sharing D-Bus state
    /// across threads.
    fn with_collection<T>(
        f: impl FnOnce(&Collection<'_>) -> Result<T, Error>,
    ) -> Result<T, KeystoreError> {
        let ss = SecretService::connect(EncryptionType::Dh).map_err(|e| map_err(&e))?;
        let c = ss.get_default_collection().map_err(|e| map_err(&e))?;
        c.ensure_unlocked().map_err(|e| map_err(&e))?;
        f(&c).map_err(|e| map_err(&e))
    }

    impl OsStore {
        pub fn open() -> Option<Self> {
            with_collection(|_| Ok(())).ok().map(|()| Self)
        }
    }

    impl SecretStore for OsStore {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeystoreError> {
            with_collection(|c| match c.search_items(attrs(name))?.first() {
                Some(item) => item.get_secret().map(|s| Some(Zeroizing::new(s))),
                None => Ok(None),
            })
        }

        fn set(&self, name: &str, data: &[u8]) -> Result<(), KeystoreError> {
            if data.len() > MAX_SECRET_BYTES {
                return Err(KeystoreError::TooLarge);
            }
            let label = format!("Screen Copy ({name})");
            with_collection(|c| {
                c.create_item(&label, attrs(name), data, true, "application/octet-stream")
                    .map(|_| ())
            })
        }

        fn delete(&self, name: &str) -> Result<(), KeystoreError> {
            with_collection(|c| {
                for item in c.search_items(attrs(name))? {
                    item.delete()?;
                }
                Ok(())
            })
        }
    }
}

/// Connects to the platform keystore. `None` if there is none (e.g. no
/// Secret Service provider running on Linux).
pub fn open_os() -> Option<Arc<dyn SecretStore>> {
    #[cfg(any(target_os = "linux", windows))]
    {
        os::OsStore::open().map(|s| Arc::new(s) as Arc<dyn SecretStore>)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Loads a 32-byte key, creating and storing a random one on first use.
pub fn load_or_create_key(
    store: &dyn SecretStore,
    name: &str,
) -> Result<Zeroizing<[u8; 32]>, KeystoreError> {
    let mut key = Zeroizing::new([0u8; 32]);
    if let Some(v) = store.get(name)? {
        if v.len() == 32 {
            key.copy_from_slice(&v);
            return Ok(key);
        }
        // Wrong size: unusable, replace it below.
    }
    getrandom::fill(key.as_mut()).map_err(|_| KeystoreError::Failed)?;
    store.set(name, key.as_ref())?;
    Ok(key)
}

/// In-memory store for tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    data: Mutex<HashMap<String, Vec<u8>>>,
    /// When set, every operation fails with this error.
    pub fail: Mutex<Option<KeystoreError>>,
}

#[cfg(test)]
impl MemoryStore {
    fn check(&self) -> Result<(), KeystoreError> {
        match self.fail.lock().map(|f| *f) {
            Ok(Some(e)) => Err(e),
            Ok(None) => Ok(()),
            Err(_) => Err(KeystoreError::Failed),
        }
    }

    pub fn raw(&self, name: &str) -> Option<Vec<u8>> {
        self.data.lock().ok()?.get(name).cloned()
    }
}

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, KeystoreError> {
        self.check()?;
        Ok(self.raw(name).map(Zeroizing::new))
    }

    fn set(&self, name: &str, data: &[u8]) -> Result<(), KeystoreError> {
        self.check()?;
        if data.len() > MAX_SECRET_BYTES {
            return Err(KeystoreError::TooLarge);
        }
        self.data
            .lock()
            .map_err(|_| KeystoreError::Failed)?
            .insert(name.to_owned(), data.to_vec());
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), KeystoreError> {
        self.check()?;
        self.data
            .lock()
            .map_err(|_| KeystoreError::Failed)?
            .remove(name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_created_once_and_reused() {
        let s = MemoryStore::default();
        let a = load_or_create_key(&s, AUDIT_KEY).map(|k| *k);
        let b = load_or_create_key(&s, AUDIT_KEY).map(|k| *k);
        assert!(a.is_ok());
        assert_eq!(a, b);
        assert_ne!(a, Ok([0u8; 32]));
    }

    #[test]
    fn broken_key_is_replaced() {
        let s = MemoryStore::default();
        let _ = s.set(AUDIT_KEY, b"short");
        let k = load_or_create_key(&s, AUDIT_KEY).map(|k| *k);
        assert_eq!(s.raw(AUDIT_KEY).map(|v| v.len()), Some(32));
        assert_eq!(k.ok().map(|k| k.to_vec()), s.raw(AUDIT_KEY));
    }

    #[test]
    fn unavailable_store_reports_error() {
        let s = MemoryStore::default();
        if let Ok(mut f) = s.fail.lock() {
            *f = Some(KeystoreError::Unavailable);
        }
        assert_eq!(
            load_or_create_key(&s, AUDIT_KEY).map(|_| ()),
            Err(KeystoreError::Unavailable)
        );
    }

    /// Against the real OS keystore. Run manually, e.g. on Linux:
    /// `dbus-run-session -- sh -c 'echo pw | gnome-keyring-daemon --unlock
    /// --components=secrets && cargo test -- --ignored os_keystore'`
    #[test]
    #[ignore = "needs a running OS keystore"]
    fn os_keystore_roundtrip() {
        let store = open_os().unwrap_or_else(|| panic!("no keystore"));
        let name = "selftest";
        assert_eq!(store.set(name, b"\x00\x01secret"), Ok(()));
        let got = store.get(name).map(|v| v.map(|v| v.to_vec()));
        assert_eq!(got, Ok(Some(b"\x00\x01secret".to_vec())));
        assert_eq!(store.delete(name), Ok(()));
        assert_eq!(store.get(name).map(|v| v.is_none()), Ok(true));
        assert_eq!(store.delete(name), Ok(()), "deleting twice is fine");
        assert_eq!(
            store.set(name, &vec![1; MAX_SECRET_BYTES + 1]),
            Err(KeystoreError::TooLarge)
        );
    }

    #[test]
    fn size_limit() {
        let s = MemoryStore::default();
        assert_eq!(
            s.set("x", &vec![0; MAX_SECRET_BYTES + 1]),
            Err(KeystoreError::TooLarge)
        );
    }
}
