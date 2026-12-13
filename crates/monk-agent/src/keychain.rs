//! API keys typed into the app, kept in the OS keychain through
//! [`monk_core::keychain`] (docs/adr/0021). One key per provider, for
//! every vault of this user.

use crate::AgentError;

pub use monk_core::keychain::{LEGACY_SERVICE, SERVICE};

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
    monk_core::keychain::get(account).map_err(credentials)
}

/// Save `key` for `account`, replacing any key there.
pub fn set(account: &str, key: &str) -> Result<(), AgentError> {
    let key = key.trim();
    if key.is_empty() || key.contains(char::is_whitespace) {
        return Err(AgentError::Credentials(
            "an API key is one word with no spaces".into(),
        ));
    }
    monk_core::keychain::set(account, key).map_err(credentials)
}

/// Forget `account`'s key, under the old service name too. Nothing saved
/// is not an error.
pub fn delete(account: &str) -> Result<(), AgentError> {
    monk_core::keychain::delete(account).map_err(credentials)
}

fn credentials(e: monk_core::keychain::KeychainError) -> AgentError {
    AgentError::Credentials(e.0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
