//! What the shell hands the core at startup: where the data and config folders are, and where the OpenRouter key is
//! kept. On Linux these are the XDG folders and the `0600` key file; another platform passes in its own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use crate::keyfile::{KeyError, Keyfile};
use crate::local::models::ModelStore;
use crate::spend::SpendLedger;
use crate::store::{self, MeetingStore};

/// The folders and the secret store a shell supplies at startup.
pub struct Platform {
    pub data: DataFolder,
    /// Where `settings.json` and the shell's other config files go.
    pub config: PathBuf,
    pub secrets: Arc<dyn SecretStore>,
}

impl Platform {
    /// `$XDG_DATA_HOME/tiro`, `$XDG_CONFIG_HOME/tiro`, and the key file `openrouter.key` in the config folder.
    pub fn linux() -> Self {
        let config = crate::xdg::config_home().join("tiro");
        Self {
            data: DataFolder::new(crate::xdg::data_home().join("tiro")),
            secrets: Arc::new(Keyfile::new(config.join("openrouter.key"))),
            config,
        }
    }
}

/// The data folder, laid out as in ADR-0005: `meetings/`, `index.sqlite`, `spend.jsonl` and `models/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFolder {
    root: PathBuf,
}

impl DataFolder {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The Meeting store: the Meeting folders under `meetings/`, indexed in `index.sqlite`.
    pub fn open_store(&self) -> store::Result<MeetingStore> {
        MeetingStore::open(&self.root.join("meetings"), &self.root.join("index.sqlite"))
    }

    /// The Spend ledger, `spend.jsonl`.
    pub fn spend_ledger(&self) -> SpendLedger {
        SpendLedger::new(self.root.join("spend.jsonl"))
    }

    /// The models folder, `models/`.
    pub fn models(&self) -> ModelStore {
        ModelStore::new(self.root.join("models"))
    }
}

/// Where the OpenRouter key is kept. On Linux, the `0600` key file ([`crate::keyfile::Keyfile`]); on Android,
/// storage encrypted by a Keystore key, behind [`CachedSecrets`].
pub trait SecretStore: Send + Sync {
    /// The key, or why there is no usable one.
    fn read_key(&self) -> Result<String, KeyError>;
    /// Replaces the key.
    fn write_key(&self, key: &str) -> Result<(), KeyError>;
    /// Forgets the key. Removing a key that isn't there is not an error.
    fn remove_key(&self) -> Result<(), KeyError>;
    /// Where the key is kept, as Settings shows it.
    fn location(&self) -> String;
}

/// Holds the key in memory once read, for a store that is slow to ask, such as the Android Keystore across the
/// bridge to Kotlin. Writes and removals go to the store first; a missing key is asked for again on each read.
pub struct CachedSecrets<S> {
    store: S,
    key: Mutex<Option<String>>,
}

impl<S: SecretStore> CachedSecrets<S> {
    pub fn new(store: S) -> Self {
        Self { store, key: Mutex::new(None) }
    }
}

impl<S: SecretStore> SecretStore for CachedSecrets<S> {
    fn read_key(&self) -> Result<String, KeyError> {
        let mut held = self.key.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = held.as_ref() {
            return Ok(key.clone());
        }
        let key = self.store.read_key()?;
        *held = Some(key.clone());
        Ok(key)
    }

    fn write_key(&self, key: &str) -> Result<(), KeyError> {
        let mut held = self.key.lock().unwrap_or_else(PoisonError::into_inner);
        self.store.write_key(key)?;
        *held = None;
        Ok(())
    }

    fn remove_key(&self) -> Result<(), KeyError> {
        let mut held = self.key.lock().unwrap_or_else(PoisonError::into_inner);
        *held = None;
        self.store.remove_key()
    }

    fn location(&self) -> String {
        self.store.location()
    }
}
