//! `~/.config/tiro/settings.json`. The API key is not stored here: it lives only in the key file.

use std::path::{Path, PathBuf};

use tiro_core::ask::DEFAULT_ASK_MODEL;
use tiro_core::embeddings::DEFAULT_EMBEDDING_MODEL;
use tiro_core::export::ScreenshotsMode;
use tiro_core::local::models::LocalModel;
use tiro_core::openrouter::DEFAULT_STT_MODEL;
use tiro_core::pipeline::PipelineConfig;
use tiro_core::summary::{SummarySettings, DEFAULT_SUMMARY_MODEL, ROOM_PROMPT_TEMPLATE, TWO_TRACK_PROMPT_TEMPLATE};
use tiro_core::update::Version;
use tiro_core::xdg::{self, home};
use serde::{Deserialize, Serialize};

use crate::recorder::SAMPLE_RATE;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Where Chunks are transcribed: OpenRouter, or on this machine.
    pub transcription: Transcription,
    /// The OpenRouter model Cloud transcription uses.
    pub stt_model: String,
    /// The model Local transcription uses.
    pub local_model: LocalModel,
    /// PipeWire node name of the microphone for the You Track; `None` follows the system default input.
    pub mic: Option<String>,
    /// The phone's microphone for the Room Track: a connected headset, wired, Bluetooth or USB, as the Kotlin side
    /// names it (`bluetooth:Jabra Evolve2`); `None` records with the phone's own microphones.
    pub phone_mic: Option<String>,
    pub summary_model: String,
    /// The model Passages and queries are embedded with for meaning search; blank turns meaning search off.
    pub embedding_model: String,
    /// The model that answers questions asked of the Meetings (Ask); blank turns asking off.
    pub ask_model: String,
    /// The summary prompt template; `None` uses the built-in one, so it follows updates.
    pub summary_prompt: Option<String>,
    /// How the user is named in the Summary and export (action-item owners); blank means "You".
    pub display_name: String,
    /// The folder of the last export, where the next Save dialog starts; `None` until the first export.
    pub last_export_dir: Option<PathBuf>,
    /// The last choice of how an export includes a Meeting's Screenshots, offered as the default next time.
    pub export_screenshots: ScreenshotsMode,
    /// Font family of the app's text, including Summaries and the Transcript.
    pub text_font: String,
    /// Size of the app's text in px; other sizes scale with it.
    pub text_size: u32,
    /// Font family of the Notes editor.
    pub notes_font: String,
    /// Size of the Notes editor's text in px.
    pub notes_size: u32,
    /// Light or dark colours, or whichever the system prefers.
    pub theme: Theme,
    /// Whether a recording Meeting captures screenshots of the meeting app's window. Only turned on after the
    /// user accepts the consent dialog in Settings.
    pub meeting_screenshots: bool,
    /// "Keep recordings": each Chunk's audio is kept in the Meeting's `recordings/` folder once transcribed, instead
    /// of deleted.
    pub keep_recordings: bool,
    /// Whether Tiro asks GitHub for newer releases; when off, it makes no requests there.
    pub check_for_updates: bool,
    /// The last release the user was notified about, so each is announced once. One that can't be read is
    /// forgotten rather than losing every other setting.
    #[serde(deserialize_with = "lenient_version")]
    pub announced_version: Option<Version>,
}

/// Where Chunks are transcribed (ADR-0007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transcription {
    /// OpenRouter, with zero-data-retention providers only (ADR-0004).
    #[default]
    Cloud,
    /// whisper.cpp on this machine's GPU, or its CPU.
    Local,
}

/// The app's colours: whichever the system prefers, or always light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Which settings apply where Tiro runs. Settings leaves out the rest rather than greying them out, and the rest
/// don't take effect (spec story 61).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applicable {
    /// The microphone for the You Track, login autostart and Meeting screenshots.
    pub desktop_recording: bool,
    /// Local transcription and its models; the phone is cloud-only.
    pub local_transcription: bool,
    /// Checking GitHub for a newer RPM.
    pub updates: bool,
    /// Fonts and the theme; the phone follows the system theme.
    pub appearance: bool,
    /// A Remove button for the API key. The desktop's key file is deleted by hand, as before.
    pub remove_key: bool,
    /// "Keep recordings". Only the phone offers it so far.
    pub keep_recordings: bool,
    /// Choosing a headset microphone for the Room Track instead of the phone's own.
    pub phone_mic: bool,
}

impl Applicable {
    pub const DESKTOP: Self = Self {
        desktop_recording: true,
        local_transcription: true,
        updates: true,
        appearance: true,
        remove_key: false,
        keep_recordings: false,
        phone_mic: false,
    };
    pub const PHONE: Self = Self {
        desktop_recording: false,
        local_transcription: false,
        updates: false,
        appearance: false,
        remove_key: true,
        keep_recordings: true,
        phone_mic: true,
    };
    /// This build's.
    pub const HERE: Self = if cfg!(target_os = "android") { Self::PHONE } else { Self::DESKTOP };

    /// The built-in summary prompt template Settings shows and resets to: the two-Track one on the desktop, and
    /// the Room one on the phone, whose Meetings are Room-only (ADR-0008).
    pub fn default_summary_prompt(self) -> &'static str {
        if self.desktop_recording { TWO_TRACK_PROMPT_TEMPLATE } else { ROOM_PROMPT_TEMPLATE }
    }

    /// The prompt template to save from Settings: `None`, following the built-in one, when `prompt` is blank or
    /// unchanged from [`Self::default_summary_prompt`].
    pub fn custom_summary_prompt(self, prompt: &str) -> Option<String> {
        let trimmed = prompt.trim();
        (!trimmed.is_empty() && trimmed != self.default_summary_prompt().trim()).then(|| prompt.to_owned())
    }
}

pub const DEFAULT_TEXT_FONT: &str = "Inter";
pub const DEFAULT_NOTES_FONT: &str = "Noto Sans Mono";
pub const FONT_SIZES: std::ops::RangeInclusive<u32> = 8..=32;

impl Default for Settings {
    fn default() -> Self {
        Self {
            transcription: Transcription::default(),
            stt_model: DEFAULT_STT_MODEL.into(),
            local_model: LocalModel::default(),
            mic: None,
            phone_mic: None,
            summary_model: DEFAULT_SUMMARY_MODEL.into(),
            embedding_model: DEFAULT_EMBEDDING_MODEL.into(),
            ask_model: DEFAULT_ASK_MODEL.into(),
            summary_prompt: None,
            display_name: String::new(),
            last_export_dir: None,
            export_screenshots: ScreenshotsMode::default(),
            text_font: DEFAULT_TEXT_FONT.into(),
            text_size: 15,
            notes_font: DEFAULT_NOTES_FONT.into(),
            notes_size: 14,
            theme: Theme::default(),
            meeting_screenshots: false,
            keep_recordings: false,
            check_for_updates: true,
            announced_version: None,
        }
    }
}

impl Settings {
    pub fn summary(&self) -> SummarySettings {
        SummarySettings {
            template: self.summary_prompt.clone(),
            display_name: self.display_name.clone(),
        }
    }

    /// How a Meeting's audio is cut, transcribed and kept, for recording and for "Retry failed Chunks".
    pub fn pipeline(&self) -> PipelineConfig {
        PipelineConfig { sample_rate: SAMPLE_RATE, keep_recordings: self.keep_recordings, ..PipelineConfig::default() }
    }

    /// These settings as they take effect where `applicable` says: without Local transcription, Chunks go to the
    /// cloud, without the appearance settings, the theme follows the system, and only the phone records from a chosen
    /// headset mic.
    pub fn in_effect(self, applicable: Applicable) -> Self {
        Self {
            transcription: if applicable.local_transcription { self.transcription } else { Transcription::Cloud },
            theme: if applicable.appearance { self.theme } else { Theme::System },
            keep_recordings: applicable.keep_recordings && self.keep_recordings,
            phone_mic: if applicable.phone_mic { self.phone_mic } else { None },
            ..self
        }
    }

    /// Records the folder of a file just exported to, so the next export starts there.
    pub fn remember_export(&mut self, saved: &Path) {
        self.last_export_dir = saved.parent().map(Path::to_path_buf);
    }
}

fn lenient_version<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Version>, D::Error> {
    Ok(Option::<serde_json::Value>::deserialize(deserializer)?.and_then(|v| serde_json::from_value(v).ok()))
}

fn path() -> PathBuf {
    crate::platform::get().config.join("settings.json")
}

/// The saved settings, as they take effect on this platform.
pub fn load() -> Settings {
    let saved = match std::fs::read_to_string(path()) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            tracing::warn!("ignoring unreadable settings: {e}");
            Settings::default()
        }),
        Err(_) => Settings::default(),
    };
    saved.in_effect(Applicable::HERE)
}

/// Loads, changes and saves the settings, one writer at a time. For writers off the UI's command path, such as the
/// update check, whose saves could otherwise interleave with each other's.
// Only the desktop's update check uses it so far.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn update(change: impl FnOnce(&mut Settings)) -> std::io::Result<()> {
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut settings = load();
    change(&mut settings);
    save(&settings)
}

pub fn save(settings: &Settings) -> std::io::Result<()> {
    let path = path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    xdg::write_atomic(&path, serde_json::to_string_pretty(settings)?.as_bytes())
}

/// The XDG Downloads folder (from `user-dirs.dirs`), defaulting to `~/Downloads`, or home if that is missing.
pub fn downloads_dir() -> PathBuf {
    let home = home();
    let configured = std::fs::read_to_string(xdg::config_home().join("user-dirs.dirs")).ok().and_then(|raw| {
        raw.lines().find_map(|line| {
            let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?.trim_matches('"');
            Some(PathBuf::from(value.replace("$HOME", &home.to_string_lossy())))
        })
    });
    [configured, Some(home.join("Downloads"))].into_iter().flatten().find(|p| p.is_dir()).unwrap_or(home)
}

/// Installed font families, sorted, for the font pickers. Empty when fontconfig cannot list them.
pub fn installed_fonts() -> Vec<String> {
    std::process::Command::new("fc-list")
        .args([":", "family"])
        .stderr(std::process::Stdio::null())
        .output()
        .map(|output| font_families(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

/// The primary family of each `fc-list : family` line (`Family,Localized name`), deduplicated and sorted.
fn font_families(fc_list: &str) -> Vec<String> {
    let families: std::collections::BTreeSet<String> = fc_list
        .lines()
        .filter_map(|line| line.split(',').next())
        .map(|family| family.replace('\\', "").trim().to_string())
        .filter(|family| !family.is_empty())
        .collect();
    families.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_remembers_its_folder_for_the_next_one() {
        let mut settings = Settings::default();
        settings.remember_export(Path::new("/home/d/Documents/meetings/Weekly sync.md"));
        let saved: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(saved.last_export_dir, Some(PathBuf::from("/home/d/Documents/meetings")));
    }

    #[test]
    fn settings_saved_before_any_export_have_no_export_folder() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.last_export_dir, None);
    }

    #[test]
    fn the_screenshots_export_choice_is_remembered_and_starts_as_a_folder() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.export_screenshots, ScreenshotsMode::Folder);
        let settings = Settings { export_screenshots: ScreenshotsMode::Embedded, ..Settings::default() };
        let saved: Settings = serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(saved.export_screenshots, ScreenshotsMode::Embedded);
    }

    #[test]
    fn settings_saved_before_font_settings_use_the_default_fonts() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!((settings.text_font.as_str(), settings.text_size), ("Inter", 15));
        assert_eq!((settings.notes_font.as_str(), settings.notes_size), ("Noto Sans Mono", 14));
    }

    #[test]
    fn meeting_screenshots_are_off_until_turned_on() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert!(!settings.meeting_screenshots);
        assert!(!Settings::default().meeting_screenshots);
    }

    #[test]
    fn settings_saved_before_the_theme_setting_follow_the_system() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy","textFont":"Cantarell"}"#).unwrap();
        assert_eq!(settings.theme, Theme::System);
        assert_eq!(settings.text_font, "Cantarell");
    }

    #[test]
    fn a_chosen_theme_is_kept() {
        let saved = serde_json::to_string(&Settings { theme: Theme::Dark, ..Settings::default() }).unwrap();
        assert!(saved.contains(r#""theme":"dark""#));
        let settings: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(settings.theme, Theme::Dark);
    }

    #[test]
    fn settings_saved_before_meaning_search_use_the_default_embedding_model_and_blank_stays_off() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.embedding_model, DEFAULT_EMBEDDING_MODEL);
        let saved = serde_json::to_string(&Settings { embedding_model: String::new(), ..Settings::default() }).unwrap();
        let settings: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(settings.embedding_model, "");
    }

    #[test]
    fn settings_saved_before_ask_use_the_default_ask_model_and_blank_stays_off() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.ask_model, DEFAULT_ASK_MODEL);
        let saved = serde_json::to_string(&Settings { ask_model: String::new(), ..Settings::default() }).unwrap();
        let settings: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(settings.ask_model, "");
    }

    #[test]
    fn settings_saved_before_update_checks_check_for_updates_and_have_announced_nothing() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert!(settings.check_for_updates);
        assert_eq!(settings.announced_version, None);
        let saved = serde_json::to_string(&Settings {
            check_for_updates: false,
            announced_version: Some("0.8.0".parse().unwrap()),
            ..Settings::default()
        })
        .unwrap();
        let settings: Settings = serde_json::from_str(&saved).unwrap();
        assert!(!settings.check_for_updates);
        assert!(saved.contains(r#""announcedVersion":"0.8.0""#));
        assert_eq!(settings.announced_version, Some("0.8.0".parse().unwrap()));
    }

    #[test]
    fn an_unreadable_announced_version_is_forgotten_and_the_other_settings_kept() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy","announcedVersion":"soon"}"#).unwrap();
        assert_eq!(settings.announced_version, None);
        assert_eq!(settings.display_name, "Darcy");
    }

    #[test]
    fn settings_saved_before_local_transcription_transcribe_in_the_cloud_with_turbo_ready_as_the_local_model() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.transcription, Transcription::Cloud);
        assert_eq!(settings.local_model, LocalModel::LargeV3Turbo);
    }

    #[test]
    fn a_chosen_local_model_is_kept() {
        let saved = serde_json::to_string(&Settings { transcription: Transcription::Local, local_model: LocalModel::LargeV3, ..Settings::default() }).unwrap();
        assert!(saved.contains(r#""transcription":"local""#), "{saved}");
        assert!(saved.contains(r#""localModel":"large-v3""#), "{saved}");
        let settings: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!((settings.transcription, settings.local_model), (Transcription::Local, LocalModel::LargeV3));
    }

    #[test]
    fn the_phone_leaves_out_the_desktops_recording_local_transcription_update_and_appearance_settings() {
        let phone = Applicable::PHONE;
        assert!(!phone.desktop_recording && !phone.local_transcription && !phone.updates && !phone.appearance);
        let desktop = Applicable::DESKTOP;
        assert!(desktop.desktop_recording && desktop.local_transcription && desktop.updates && desktop.appearance);
    }

    #[test]
    fn only_the_phone_removes_the_key_from_settings() {
        assert!(Applicable::PHONE.remove_key);
        assert!(!Applicable::DESKTOP.remove_key);
    }

    #[test]
    fn on_the_phone_settings_transcribe_in_the_cloud_and_follow_the_system_theme() {
        let saved = Settings { transcription: Transcription::Local, theme: Theme::Dark, display_name: "Darcy".into(), ..Settings::default() };

        let phone = saved.clone().in_effect(Applicable::PHONE);
        assert_eq!((phone.transcription, phone.theme), (Transcription::Cloud, Theme::System));
        assert_eq!(phone.display_name, "Darcy");

        let desktop = saved.in_effect(Applicable::DESKTOP);
        assert_eq!((desktop.transcription, desktop.theme), (Transcription::Local, Theme::Dark));
    }

    #[test]
    fn keep_recordings_is_offered_and_kept_on_the_phone_only() {
        let saved = Settings { keep_recordings: true, ..Settings::default() };

        assert!(saved.clone().in_effect(Applicable::PHONE).pipeline().keep_recordings);
        assert!(!saved.in_effect(Applicable::DESKTOP).pipeline().keep_recordings);
        assert!(!Settings::default().pipeline().keep_recordings, "off until turned on");
    }

    #[test]
    fn a_chosen_headset_mic_is_kept_and_used_on_the_phone_only() {
        let saved = serde_json::to_string(&Settings { phone_mic: Some("bluetooth:Jabra Evolve2".into()), ..Settings::default() }).unwrap();
        assert!(saved.contains(r#""phoneMic":"bluetooth:Jabra Evolve2""#), "{saved}");
        let saved: Settings = serde_json::from_str(&saved).unwrap();

        assert_eq!(saved.clone().in_effect(Applicable::PHONE).phone_mic.as_deref(), Some("bluetooth:Jabra Evolve2"));
        assert_eq!(saved.in_effect(Applicable::DESKTOP).phone_mic, None);
        assert!(Applicable::PHONE.phone_mic && !Applicable::DESKTOP.phone_mic);
    }

    #[test]
    fn the_phone_records_with_its_own_microphones_until_another_is_chosen() {
        let settings: Settings = serde_json::from_str(r#"{"displayName":"Darcy"}"#).unwrap();
        assert_eq!(settings.phone_mic, None);
    }

    #[test]
    fn the_desktop_microphone_is_unchanged_by_the_phones_choice() {
        let saved = Settings { mic: Some("alsa_input.usb-Rode".into()), phone_mic: Some("wired:Lapel".into()), ..Settings::default() };
        assert_eq!(saved.in_effect(Applicable::DESKTOP).mic.as_deref(), Some("alsa_input.usb-Rode"));
    }

    #[test]
    fn the_desktop_offers_the_two_track_prompt_and_the_phone_the_room_one() {
        assert_eq!(Applicable::DESKTOP.default_summary_prompt(), TWO_TRACK_PROMPT_TEMPLATE);
        assert_eq!(Applicable::PHONE.default_summary_prompt(), ROOM_PROMPT_TEMPLATE);
    }

    #[test]
    fn saving_the_unchanged_default_prompt_follows_the_built_in_one() {
        assert_eq!(Applicable::PHONE.custom_summary_prompt(&format!("{ROOM_PROMPT_TEMPLATE}
")), None);
        assert_eq!(Applicable::DESKTOP.custom_summary_prompt(TWO_TRACK_PROMPT_TEMPLATE), None);
        assert_eq!(Applicable::PHONE.custom_summary_prompt("  "), None);
    }

    #[test]
    fn an_edited_prompt_is_saved_as_written() {
        let edited = "Summarise {{transcript}} in three bullets.";
        assert_eq!(Applicable::PHONE.custom_summary_prompt(edited).as_deref(), Some(edited));
        // The other platform's default is someone's choice here, not this one's default.
        assert_eq!(Applicable::PHONE.custom_summary_prompt(TWO_TRACK_PROMPT_TEMPLATE).as_deref(), Some(TWO_TRACK_PROMPT_TEMPLATE));
    }

    #[test]
    fn font_families_lists_each_primary_family_once_in_order() {
        let fc_list = "Roboto,Roboto Light\nCantarell\nRoboto\nSource Code Pro\\-ish\n\n";
        assert_eq!(font_families(fc_list), ["Cantarell", "Roboto", "Source Code Pro-ish"]);
    }
}
