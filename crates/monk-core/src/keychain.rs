//! Secrets kept in the OS keychain (the Secret Service on Linux, Keychain
//! on macOS, Credential Manager on Windows), never in a vault, a config
//! file or a log (ADR 0021, 0024). The agent keeps API keys here and long-
//! term memory the Neo4j backup's password. Behind the `keychain` feature,
//! so crates that need no secrets do not link the keychain.

/// The keychain service every Monk entry is filed under: the bundle id
/// (docs/adr/0024).
pub const SERVICE: &str = crate::brand::BUNDLE_ID;

/// The service keys were filed under before 0024. A secret found only
/// there is moved to [`SERVICE`] the first time it is read.
pub const LEGACY_SERVICE: &str = "monk";

/// The keychain could not be used (locked, absent on a headless machine).
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct KeychainError(pub String);

/// The secret saved for `account`, if any. With `MONK_NO_KEYCHAIN` set (a
/// headless machine, CI) the keychain is never asked.
pub fn get(account: &str) -> Result<Option<String>, KeychainError> {
    if std::env::var_os("MONK_NO_KEYCHAIN").is_some() {
        return Ok(None);
    }
    get_in(&Os, account)
}

/// Save `secret` for `account`, replacing any there. Surrounding
/// whitespace is dropped; an empty secret is refused.
pub fn set(account: &str, secret: &str) -> Result<(), KeychainError> {
    let secret = secret.trim();
    if secret.is_empty() {
        return Err(KeychainError("an empty secret is not saved".into()));
    }
    Os.set(SERVICE, account, secret)
}

/// Forget `account`'s secret, under the old service name too. Nothing
/// saved is not an error.
pub fn delete(account: &str) -> Result<(), KeychainError> {
    delete_in(&Os, account)
}

/// Where secrets live: the OS keychain, or a map in tests (keyring's mock
/// store does not share entries between `Entry` values).
trait Store {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError>;
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), KeychainError>;
    /// Nothing saved is not an error.
    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError>;
}

/// The OS keychain.
struct Os;

impl Os {
    fn entry(service: &str, account: &str) -> Result<keyring::Entry, KeychainError> {
        keyring::Entry::new(service, account).map_err(unavailable)
    }
}

impl Store for Os {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        match Self::entry(service, account)?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(unavailable(e)),
        }
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), KeychainError> {
        Self::entry(service, account)?
            .set_password(secret)
            .map_err(unavailable)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        match Self::entry(service, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(unavailable(e)),
        }
    }
}

fn unavailable(e: keyring::Error) -> KeychainError {
    KeychainError(format!("the system keychain is not available: {e}"))
}

/// The key under [`SERVICE`]; else one under [`LEGACY_SERVICE`], copied to
/// [`SERVICE`] and then removed from the old one. The key is returned even
/// if the copy or the removal fails: it still works, and a failed copy is
/// tried again on the next read.
fn get_in(store: &impl Store, account: &str) -> Result<Option<String>, KeychainError> {
    let clean = |k: String| Some(k.trim().to_owned()).filter(|k| !k.is_empty());
    if let Some(k) = store.get(SERVICE, account)?.and_then(clean) {
        return Ok(Some(k));
    }
    let Some(k) = store.get(LEGACY_SERVICE, account)?.and_then(clean) else {
        return Ok(None);
    };
    if store.set(SERVICE, account, &k).is_ok() {
        // A failed removal leaves a stale copy that is never read again.
        let _ = store.delete(LEGACY_SERVICE, account);
    }
    Ok(Some(k))
}

/// Forget `account`'s key under both service names.
fn delete_in(store: &impl Store, account: &str) -> Result<(), KeychainError> {
    store.delete(SERVICE, account)?;
    store.delete(LEGACY_SERVICE, account)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::*;

    /// A keychain in memory; `fail_set` makes every save fail.
    #[derive(Default)]
    struct Mem {
        map: RefCell<HashMap<(String, String), String>>,
        fail_set: bool,
    }

    impl Mem {
        fn with(service: &str, account: &str, secret: &str) -> Mem {
            let m = Mem::default();
            m.map
                .borrow_mut()
                .insert((service.into(), account.into()), secret.into());
            m
        }
        fn has(&self, service: &str, account: &str) -> Option<String> {
            self.map
                .borrow()
                .get(&(service.into(), account.into()))
                .cloned()
        }
    }

    impl Store for Mem {
        fn get(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
            Ok(self.has(service, account))
        }
        fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), KeychainError> {
            if self.fail_set {
                return Err(KeychainError("locked".into()));
            }
            self.map
                .borrow_mut()
                .insert((service.into(), account.into()), secret.into());
            Ok(())
        }
        fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
            self.map
                .borrow_mut()
                .remove(&(service.into(), account.into()));
            Ok(())
        }
    }

    #[test]
    fn the_service_is_the_bundle_id() {
        assert_eq!(SERVICE, "com.amoca.monk");
        assert_eq!(LEGACY_SERVICE, "monk");
    }

    #[test]
    fn a_key_under_the_old_service_moves_on_first_read() {
        let store = Mem::with("monk", "anthropic-api-key", " sk-old \n");
        let got = get_in(&store, "anthropic-api-key").unwrap();
        assert_eq!(got.as_deref(), Some("sk-old"));
        assert_eq!(
            store.has("com.amoca.monk", "anthropic-api-key").as_deref(),
            Some("sk-old")
        );
        assert_eq!(store.has("monk", "anthropic-api-key"), None);
        // Read again: from the new service.
        assert_eq!(
            get_in(&store, "anthropic-api-key").unwrap().as_deref(),
            Some("sk-old")
        );
    }

    #[test]
    fn the_new_service_wins_and_a_failed_copy_keeps_the_old_key() {
        let store = Mem::with("monk", "local-api-key", "old");
        store.set(SERVICE, "local-api-key", "new").unwrap();
        assert_eq!(
            get_in(&store, "local-api-key").unwrap().as_deref(),
            Some("new")
        );
        assert_eq!(store.has("monk", "local-api-key").as_deref(), Some("old"));

        let locked = Mem {
            fail_set: true,
            ..Mem::with("monk", "local-api-key", "old")
        };
        assert_eq!(
            get_in(&locked, "local-api-key").unwrap().as_deref(),
            Some("old")
        );
        assert_eq!(locked.has("monk", "local-api-key").as_deref(), Some("old"));
        assert_eq!(get_in(&Mem::default(), "local-api-key").unwrap(), None);
    }

    #[test]
    fn delete_clears_both_services() {
        let store = Mem::with("monk", "local-api-key", "old");
        store.set(SERVICE, "local-api-key", "new").unwrap();
        delete_in(&store, "local-api-key").unwrap();
        assert!(store.map.borrow().is_empty());
    }
}
