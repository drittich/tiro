//! The phone's choice of microphone for the Room Track: its own microphones, or a connected wired, Bluetooth or USB
//! headset mic. The Kotlin side (`RecordingService`) lists the inputs and records from the chosen one; when that one
//! is missing at Start or disconnects mid-Meeting it carries on with the phone's microphones and says so, and the
//! Live view shows why.
//!
//! Plain data, so it is tested on the desktop too; only the phone uses it.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use serde::{Deserialize, Serialize};

/// What the recording service reports while it records. Matches the `CaptureEvent` object in
/// `gen/android/app/src/main/java/app/tiro/RecordingService.kt`, which builds each one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CaptureEvent {
    /// Recording moved to the phone's own microphones: the chosen `device` was not connected at Start, or it
    /// disconnected mid-Meeting.
    #[serde(rename_all = "camelCase")]
    FellBack { device: String, cause: FallbackCause },
    /// The OS silenced the microphone (an incoming phone call took it); silence is recorded until [`Self::Resumed`].
    Paused,
    /// The OS gave the microphone back.
    Resumed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FallbackCause {
    NotConnected,
    Disconnected,
}

impl CaptureEvent {
    /// What the Live view says about it while the Meeting records. Pausing is shown as the recording's
    /// `CaptureStatus` instead, so it has none.
    pub fn notice(&self) -> Option<String> {
        Some(match self {
            Self::FellBack { device, cause: FallbackCause::Disconnected } => {
                format!("{device} disconnected, so recording continues on the phone's microphones.")
            }
            Self::FellBack { device, cause: FallbackCause::NotConnected } => {
                format!("{device} isn't connected, so Tiro is recording with the phone's microphones.")
            }
            Self::Paused | Self::Resumed => return None,
        })
    }
}

/// A microphone Settings offers, as the Kotlin side lists it. Matches `InputDevice` in src/lib/api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDevice {
    /// Saved as `phoneMic`: the kind and product name, which stay the same when it reconnects.
    pub key: String,
    /// The name shown in Settings.
    pub name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(json: &str) -> CaptureEvent {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_headset_mic_that_disconnects_mid_meeting_says_recording_continues_on_the_phone() {
        let fell_back = event(r#"{"kind":"fellBack","device":"Jabra Evolve2","cause":"disconnected"}"#);
        assert_eq!(fell_back.notice().unwrap(), "Jabra Evolve2 disconnected, so recording continues on the phone's microphones.");
    }

    #[test]
    fn a_headset_mic_missing_at_start_says_the_phone_records() {
        let fell_back = event(r#"{"kind":"fellBack","device":"Lapel mic","cause":"notConnected"}"#);
        assert_eq!(fell_back.notice().unwrap(), "Lapel mic isn't connected, so Tiro is recording with the phone's microphones.");
    }

    #[test]
    fn the_os_silencing_the_microphone_and_giving_it_back_are_read_as_paused_and_resumed() {
        assert_eq!(event(r#"{"kind":"paused"}"#), CaptureEvent::Paused);
        assert_eq!(event(r#"{"kind":"resumed"}"#), CaptureEvent::Resumed);
    }
}
