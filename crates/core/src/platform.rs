//! What the shell hands the core at startup: where the data and config folders are, and where the OpenRouter key is
//! kept. On Linux these are the XDG folders and the `0600` key file; another platform passes in its own.

use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// Where the OpenRouter key is kept. On Linux, the `0600` key file ([`crate::keyfile::Keyfile`]).
pub trait SecretStore: Send + Sync {
    /// The key, or why there is no usable one.
    fn read_key(&self) -> Result<String, KeyError>;
    /// Replaces the key.
    fn write_key(&self, key: &str) -> Result<(), KeyError>;
    /// Where the key is kept, as Settings shows it.
    fn location(&self) -> String;
}
