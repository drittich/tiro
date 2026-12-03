use chrono::DateTime;
use tiro_core::local::models::LocalModel;
use tiro_core::keyfile::KeyError;
use tiro_core::platform::{DataFolder, Platform};
use tiro_core::spend::{SpendKind, Usage};

fn usage() -> Usage {
    Usage {
        model: "elevenlabs/scribe-v2".into(),
        cost: 0.0002,
        estimated: false,
        prompt_tokens: None,
        completion_tokens: None,
        seconds: Some(6.0),
        generation_id: None,
    }
}

#[test]
fn a_store_opened_on_any_data_folder_writes_the_adr_0005_layout_under_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("files");
    let data = DataFolder::new(root.clone());

    let store = data.open_store().unwrap();
    let meeting = store.create("Manual", DateTime::parse_from_rfc3339("2026-10-17T14:05:33-04:00").unwrap()).unwrap();
    data.spend_ledger().record(Some(&meeting.id), SpendKind::Transcription, Some(&usage()));

    assert_eq!(meeting.dir, root.join("meetings/2026-10-17-1405-manual"));
    assert!(meeting.dir.join("meeting.json").is_file());
    assert!(root.join("index.sqlite").is_file());
    assert_eq!(data.spend_ledger().entries().len(), 1);
    assert!(root.join("spend.jsonl").is_file());
    let model = LocalModel::LargeV3Turbo.file();
    assert_eq!(data.models().path(&model), root.join("models").join(&model.file_name));
}

#[test]
fn on_linux_the_folders_are_the_xdg_ones_and_the_key_is_the_key_file() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("XDG_DATA_HOME", dir.path().join("share"));
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));

    let platform = Platform::linux();

    assert_eq!(platform.data.root(), dir.path().join("share/tiro"));
    assert_eq!(platform.config, dir.path().join("config/tiro"));
    let key = dir.path().join("config/tiro/openrouter.key");
    assert_eq!(platform.secrets.location(), key.display().to_string());
    assert_eq!(platform.secrets.read_key(), Err(KeyError::Missing(key)));
}
