use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tiro_core::keyfile::KeyError;
use tiro_core::platform::{CachedSecrets, SecretStore};

/// A store that counts how often it is asked, like the Android Keystore behind a call into Kotlin.
#[derive(Default)]
struct Vault {
    key: Mutex<Option<String>>,
    reads: AtomicUsize,
}

struct Counting(Arc<Vault>);

impl SecretStore for Counting {
    fn read_key(&self) -> Result<String, KeyError> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        self.0.key.lock().unwrap().clone().ok_or_else(|| KeyError::Missing("the vault".into()))
    }
    fn write_key(&self, key: &str) -> Result<(), KeyError> {
        if key == "refused" {
            return Err(KeyError::Io("the vault is locked".into()));
        }
        *self.0.key.lock().unwrap() = Some(key.into());
        Ok(())
    }
    fn remove_key(&self) -> Result<(), KeyError> {
        *self.0.key.lock().unwrap() = None;
        Ok(())
    }
    fn location(&self) -> String {
        "the vault".into()
    }
}

fn cached() -> (Arc<Vault>, CachedSecrets<Counting>) {
    let vault = Arc::new(Vault::default());
    (vault.clone(), CachedSecrets::new(Counting(vault)))
}

#[test]
fn the_key_is_fetched_from_the_store_once_and_then_held_in_memory() {
    let (vault, secrets) = cached();
    *vault.key.lock().unwrap() = Some("sk-or-v1-abc".into());

    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-abc");
    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-abc");
    assert_eq!(vault.reads.load(Ordering::SeqCst), 1);
    assert_eq!(secrets.location(), "the vault");
}

#[test]
fn a_missing_key_is_asked_for_again_so_one_stored_later_is_found() {
    let (vault, secrets) = cached();

    assert_eq!(secrets.read_key(), Err(KeyError::Missing("the vault".into())));
    *vault.key.lock().unwrap() = Some("sk-or-v1-abc".into());
    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-abc");
}

#[test]
fn a_replaced_key_is_used_at_once_and_a_removed_one_is_gone() {
    let (vault, secrets) = cached();
    secrets.write_key("sk-or-v1-old").unwrap();
    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-old");

    secrets.write_key("sk-or-v1-new").unwrap();
    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-new");
    assert_eq!(vault.key.lock().unwrap().as_deref(), Some("sk-or-v1-new"));

    secrets.remove_key().unwrap();
    assert_eq!(secrets.read_key(), Err(KeyError::Missing("the vault".into())));
    assert_eq!(*vault.key.lock().unwrap(), None);
}

#[test]
fn a_key_the_store_refused_is_not_held_in_memory() {
    let (_vault, secrets) = cached();
    secrets.write_key("sk-or-v1-old").unwrap();

    assert!(secrets.write_key("refused").is_err());
    assert_eq!(secrets.read_key().unwrap(), "sk-or-v1-old");
}
