//! API keys typed into the app, kept in the OS keychain (the Secret
//! Service on Linux, Keychain on macOS, Credential Manager on Windows),
//! never in the vault or a log (docs/adr/0021). One key per provider, for
//! every vault of this user.

use crate::AgentError;

/// The keychain service every Monk entry is filed under.
pub const SERVICE: &str = "monk";

/// The keychain account holding `provider`'s key: the Claude API's, or
/// the one for model servers on this machine.
pub fn account(provider: &str) -> &'static str {
    if provider == monk_core::config::PROVIDER_ANTHROPIC {
        "anthropic-api-key"
    } else {
        "local-api-key"
    }
}

fn entry(account: &str) -> Result<keyring::Entry, AgentError> {
    keyring::Entry::new(SERVICE, account).map_err(unavailable)
}

fn unavailable(e: keyring::Error) -> AgentError {
    AgentError::Credentials(format!("the system keychain is not available: {e}"))
}

/// The key saved for `account`, if any. With `MONK_NO_KEYCHAIN` set (a
/// headless machine, CI) the keychain is never asked.
pub fn get(account: &str) -> Result<Option<String>, AgentError> {
    if std::env::var_os("MONK_NO_KEYCHAIN").is_some() {
        return Ok(None);
    }
    match entry(account)?.get_password() {
        Ok(k) => Ok(Some(k.trim().to_owned()).filter(|k| !k.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(unavailable(e)),
    }
}

/// Save `key` for `account`, replacing any key there.
pub fn set(account: &str, key: &str) -> Result<(), AgentError> {
    let key = key.trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err(AgentError::Credentials(
            "an API key is one word with no spaces".into(),
        ));
    }
    entry(account)?.set_password(key).map_err(unavailable)
}

/// Forget `account`'s key. Nothing saved is not an error.
pub fn delete(account: &str) -> Result<(), AgentError> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(unavailable(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_per_provider_and_bad_keys_never_reach_the_store() {
        assert_eq!(account("anthropic"), "anthropic-api-key");
        assert_eq!(account("local"), "local-api-key");
        assert_eq!(account("sglang"), "local-api-key");
        assert!(set("monk-test-unused", "two words").is_err());
        assert!(set("monk-test-unused", "  ").is_err());
    }
}
