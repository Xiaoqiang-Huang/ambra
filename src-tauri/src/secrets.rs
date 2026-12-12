use std::collections::HashMap;
use std::sync::Mutex;

use ambra_core::config::KEYRING_SERVICE;
use ambra_core::AmbraError;

pub trait SecretStore: Send + Sync {
    fn set_secret(&self, account: &str, value: &str) -> Result<(), AmbraError>;
    fn get_secret(&self, account: &str) -> Result<Option<String>, AmbraError>;
    fn has_secret(&self, account: &str) -> bool;
}

pub fn slot_secret_account(slot: &str) -> Result<String, AmbraError> {
    match slot.trim() {
        "chat" | "background" | "vision" | "embedding" => Ok(format!("slot:{}", slot.trim())),
        other => Err(AmbraError::Validation(format!(
            "Unknown AI slot '{other}'; expected one of: chat, background, vision, embedding"
        ))),
    }
}

#[derive(Debug, Default)]
pub struct OsKeyringStore;

impl OsKeyringStore {
    pub fn new() -> Self {
        Self
    }
}

impl SecretStore for OsKeyringStore {
    fn set_secret(&self, account: &str, value: &str) -> Result<(), AmbraError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to access OS keyring entry '{account}': {e}"
            ))
        })?;

        if value.trim().is_empty() {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(AmbraError::VaultIo(format!(
                    "Failed to delete OS keyring secret '{account}': {e}"
                ))),
            }
        } else {
            entry.set_password(value).map_err(|e| {
                AmbraError::VaultIo(format!(
                    "Failed to store OS keyring secret '{account}': {e}"
                ))
            })
        }
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>, AmbraError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, account).map_err(|e| {
            AmbraError::VaultIo(format!(
                "Failed to access OS keyring entry '{account}': {e}"
            ))
        })?;

        match entry.get_password() {
            Ok(secret) if secret.trim().is_empty() => Ok(None),
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AmbraError::VaultIo(format!(
                "Failed to read OS keyring secret '{account}': {e}"
            ))),
        }
    }

    fn has_secret(&self, account: &str) -> bool {
        matches!(self.get_secret(account), Ok(Some(v)) if !v.trim().is_empty())
    }
}

#[derive(Debug, Default)]
pub struct MemoryKeyringStore {
    secrets: Mutex<HashMap<String, String>>,
}

impl MemoryKeyringStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for MemoryKeyringStore {
    fn set_secret(&self, account: &str, value: &str) -> Result<(), AmbraError> {
        let mut guard = self
            .secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if value.trim().is_empty() {
            guard.remove(account);
        } else {
            guard.insert(account.to_string(), value.to_string());
        }
        Ok(())
    }

    fn get_secret(&self, account: &str) -> Result<Option<String>, AmbraError> {
        let guard = self
            .secrets
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(guard.get(account).cloned().filter(|v| !v.trim().is_empty()))
    }

    fn has_secret(&self, account: &str) -> bool {
        matches!(self.get_secret(account), Ok(Some(v)) if !v.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_keyring_store_sets_gets_and_clears_secrets() {
        let store = MemoryKeyringStore::new();
        let account = slot_secret_account("chat").unwrap();
        assert_eq!(account, "slot:chat");
        assert!(!store.has_secret(&account));
        assert_eq!(store.get_secret(&account).unwrap(), None);

        let token = format!("token_{}", "abc123xyz");
        store.set_secret(&account, &token).unwrap();
        assert!(store.has_secret(&account));
        assert_eq!(
            store.get_secret(&account).unwrap().as_deref(),
            Some(token.as_str())
        );

        store.set_secret(&account, "   ").unwrap();
        assert!(!store.has_secret(&account));
        assert_eq!(store.get_secret(&account).unwrap(), None);
    }

    #[test]
    fn rejects_invalid_slot_name() {
        assert!(matches!(
            slot_secret_account("unknown"),
            Err(AmbraError::Validation(_))
        ));
    }
}
