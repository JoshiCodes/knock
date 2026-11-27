//! Secret values live in the OS keyring (Secret Service / KWallet on Linux)
//! or in a gitignored `<env>.secrets.yaml`. For CI, `KNOCK_SECRET_<NAME>`
//! environment variables win over both.

use crate::vars::SecretLookup;
use anyhow::Result;
use indexmap::IndexMap;
use std::collections::HashMap;
use std::sync::Mutex;

pub const SERVICE: &str = "knock";

fn account(collection: &str, env: Option<&str>, name: &str) -> String {
    format!("{collection}:{}:{name}", env.unwrap_or(""))
}

pub fn env_var_name(name: &str) -> String {
    let mut s = String::from("KNOCK_SECRET_");
    for c in name.chars() {
        s.push(if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' });
    }
    s
}

pub fn keyring_get(collection: &str, env: Option<&str>, name: &str) -> Option<String> {
    keyring::Entry::new(SERVICE, &account(collection, env, name))
        .ok()?
        .get_password()
        .ok()
}

pub fn keyring_set(collection: &str, env: Option<&str>, name: &str, value: &str) -> Result<()> {
    keyring::Entry::new(SERVICE, &account(collection, env, name))?.set_password(value)?;
    Ok(())
}

pub fn keyring_delete(collection: &str, env: Option<&str>, name: &str) -> Result<()> {
    match keyring::Entry::new(SERVICE, &account(collection, env, name))?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Generic keyring slot for things that are not variables (tokens, passphrases).
pub fn slot_get(key: &str) -> Option<String> {
    keyring::Entry::new(SERVICE, key).ok()?.get_password().ok()
}

pub fn slot_set(key: &str, value: &str) -> Result<()> {
    keyring::Entry::new(SERVICE, key)?.set_password(value)?;
    Ok(())
}

pub fn slot_delete(key: &str) -> Result<()> {
    match keyring::Entry::new(SERVICE, key)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Where a secret value was found, for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretSource {
    EnvVar,
    Keyring,
    File,
}

pub struct SecretStore {
    pub collection: String,
    pub env: Option<String>,
    pub file: IndexMap<String, String>,
    pub use_keyring: bool,
    cache: Mutex<HashMap<String, Option<(String, SecretSource)>>>,
}

impl SecretStore {
    pub fn new(collection: &str, env: Option<&str>, file: IndexMap<String, String>, use_keyring: bool) -> Self {
        Self {
            collection: collection.to_string(),
            env: env.map(str::to_string),
            file,
            use_keyring,
            cache: Mutex::default(),
        }
    }

    pub fn find(&self, name: &str) -> Option<(String, SecretSource)> {
        if let Some(hit) = self.cache.lock().unwrap().get(name) {
            return hit.clone();
        }
        let found = std::env::var(env_var_name(name))
            .ok()
            .map(|v| (v, SecretSource::EnvVar))
            .or_else(|| {
                if !self.use_keyring {
                    return None;
                }
                keyring_get(&self.collection, self.env.as_deref(), name)
                    .or_else(|| keyring_get(&self.collection, None, name))
                    .map(|v| (v, SecretSource::Keyring))
            })
            .or_else(|| self.file.get(name).cloned().map(|v| (v, SecretSource::File)));
        self.cache.lock().unwrap().insert(name.to_string(), found.clone());
        found
    }
}

impl SecretLookup for SecretStore {
    fn secret(&self, name: &str) -> Option<String> {
        self.find(name).map(|(v, _)| v)
    }
}
