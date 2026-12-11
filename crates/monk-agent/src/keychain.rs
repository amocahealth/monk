//! API keys typed into the app, kept in the OS keychain (the Secret
//! Service on Linux, Keychain on macOS, Credential Manager on Windows),
//! never in the vault or a log (docs/adr/0021). One key per provider, for
//! every vault of this user.

use crate::AgentError;

/// The keychain service every Monk entry is filed under: the bundle id
/// (docs/adr/0024).
pub const SERVICE: &str = monk_core::brand::BUNDLE_ID;

/// The service keys were filed under before 0024. A key found only there
/// is moved to [`SERVICE`] the first time it is read.
pub const LEGACY_SERVICE: &str = "monk";

/// The keychain account holding `provider`'s key: the Claude API's (for
/// `anthropic`, and `auto`, which falls back to it), or the one for model
/// servers on this machine.
pub fn account(provider: &str) -> &'static str {
    use monk_core::config::{PROVIDER_ANTHROPIC, PROVIDER_AUTO};
    if provider == PROVIDER_ANTHROPIC || provider == PROVIDER_AUTO {
        "anthropic-api-key"
    } else {
        "local-api-key"
    }
}

/// The key saved for `account`, if any. With `MONK_NO_KEYCHAIN` set (a
/// headless machine, CI) the keychain is never asked.
pub fn get(account: &str) -> Result<Option<String>, AgentError> {
    if std::env::var_os("MONK_NO_KEYCHAIN").is_some() {
        return Ok(None);
    }
    get_in(&Os, account)
}

/// Save `key` for `account`, replacing any key there.
pub fn set(account: &str, key: &str) -> Result<(), AgentError> {
    let key = key.trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err(AgentError::Credentials(
            "an API key is one word with no spaces".into(),
        ));
    }
    Os.set(SERVICE, account, key)
}

/// Forget `account`'s key, under the old service name too. Nothing saved
/// is not an error.
pub fn delete(account: &str) -> Result<(), AgentError> {
    delete_in(&Os, account)
}

/// Where secrets live: the OS keychain, or a map in tests (keyring's mock
/// store does not share entries between `Entry` values).
trait Store {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, AgentError>;
    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), AgentError>;
    /// Nothing saved is not an error.
    fn delete(&self, service: &str, account: &str) -> Result<(), AgentError>;
}

/// The OS keychain.
struct Os;

impl Os {
    fn entry(service: &str, account: &str) -> Result<keyring::Entry, AgentError> {
        keyring::Entry::new(service, account).map_err(unavailable)
    }
}

impl Store for Os {
    fn get(&self, service: &str, account: &str) -> Result<Option<String>, AgentError> {
        match Self::entry(service, account)?.get_password() {
            Ok(k) => Ok(Some(k)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(unavailable(e)),
        }
    }

    fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), AgentError> {
        Self::entry(service, account)?
            .set_password(secret)
            .map_err(unavailable)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), AgentError> {
        match Self::entry(service, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(unavailable(e)),
        }
    }
}

fn unavailable(e: keyring::Error) -> AgentError {
    AgentError::Credentials(format!("the system keychain is not available: {e}"))
}

/// The key under [`SERVICE`]; else one under [`LEGACY_SERVICE`], copied to
/// [`SERVICE`] and then removed from the old one. The key is returned even
/// if the copy or the removal fails: it still works, and a failed copy is
/// tried again on the next read.
fn get_in(store: &impl Store, account: &str) -> Result<Option<String>, AgentError> {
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
fn delete_in(store: &impl Store, account: &str) -> Result<(), AgentError> {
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
        fn get(&self, service: &str, account: &str) -> Result<Option<String>, AgentError> {
            Ok(self.has(service, account))
        }
        fn set(&self, service: &str, account: &str, secret: &str) -> Result<(), AgentError> {
            if self.fail_set {
                return Err(AgentError::Credentials("locked".into()));
            }
            self.map
                .borrow_mut()
                .insert((service.into(), account.into()), secret.into());
            Ok(())
        }
        fn delete(&self, service: &str, account: &str) -> Result<(), AgentError> {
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

    #[test]
    fn accounts_per_provider_and_bad_keys_never_reach_the_store() {
        assert_eq!(account("anthropic"), "anthropic-api-key");
        assert_eq!(account("auto"), "anthropic-api-key");
        assert_eq!(account("local"), "local-api-key");
        assert_eq!(account("sglang"), "local-api-key");
        assert!(set("monk-test-unused", "two words").is_err());
        assert!(set("monk-test-unused", "  ").is_err());
    }
}
