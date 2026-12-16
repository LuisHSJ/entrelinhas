//! What used to be the Resonant's usage statistics (PostHog). Entrelinhas sends nothing about how
//! it is used: this keeps the calls the app still makes, and they do nothing; no network, no
//! file. The calls go away as each part of `app_state.rs` is rewritten. Only the sanitizer stays
//! working, because the app uses its error kinds and model families for its own messages.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value};

pub const REDACTED_PLACEHOLDER: &str = "[Redacted]";

/// What a launch looked like. Without statistics there is no history, so every field is empty.
#[derive(Debug, Clone, Default)]
pub struct LaunchSessionContext {
    pub is_first_launch: bool,
    pub is_new_day: bool,
    pub days_since_install: Option<i64>,
    pub launch_number: u64,
    pub updated_from_version: Option<String>,
    pub previous_session_unclean_exit: bool,
}

/// Takes the events the app still reports and drops them.
#[derive(Debug, Default)]
pub struct AnalyticsManager;

impl AnalyticsManager {
    pub fn new(_data_root: &Path, _tokio_rt: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(Self)
    }

    pub fn is_configured(&self) -> bool {
        false
    }

    pub fn is_telemetry_allowed(&self) -> bool {
        false
    }

    pub fn is_extended_telemetry_allowed(&self) -> bool {
        false
    }

    pub fn sync_extended_telemetry_state(&self, _enabled: bool) {}

    pub fn distinct_id(&self) -> Option<String> {
        None
    }

    pub fn start_gui_session(
        &self,
        _analytics_enabled: bool,
        _hipaa_mode: bool,
        _beta_tester: bool,
        _user_id: Option<&str>,
        _email: Option<&str>,
    ) -> LaunchSessionContext {
        LaunchSessionContext::default()
    }

    pub fn finish_gui_session(&self, _was_recording: bool) {}

    pub fn capture(&self, _event: &str, _properties: Map<String, Value>) {}

    pub fn set_analytics_enabled(&self, _enabled: bool) {}

    pub fn set_extended_telemetry_enabled(&self, _enabled: bool, _source: &str) {}

    pub fn sync_hipaa_mode(&self, _hipaa_mode: bool) {}

    pub fn set_beta_tester(&self, _enabled: bool) {}

    /// The counts no longer exist; the dictation is never reported as the first one.
    pub fn record_dictation_completed(&self, _word_count: u64) -> (u64, bool) {
        (0, false)
    }

    pub fn record_ui_feature_usage(&self, _surface: &str, _method: &str) {}
}

/// Plain names for an error or a model, used in the app's own messages and logs.
pub struct AnalyticsSanitizer;

impl AnalyticsSanitizer {
    pub fn classify_model_family(model_id: &str) -> &'static str {
        let normalized = model_id.to_ascii_lowercase();
        if normalized.contains("parakeet") || normalized.contains("fluid") {
            "parakeet"
        } else if normalized.contains("qwen") {
            "qwen3"
        } else if normalized.contains("cohere") {
            "cohere"
        } else {
            "other"
        }
    }

    pub fn length_bucket(char_len: usize) -> &'static str {
        match char_len {
            0 => "0",
            1..=40 => "1-40",
            41..=120 => "41-120",
            121..=400 => "121-400",
            401..=1000 => "401-1000",
            _ => "1000+",
        }
    }

    pub fn classify_dictation_error_kind(message: &str) -> &'static str {
        let lower = message.trim().to_ascii_lowercase();
        if lower.contains("cancel") {
            "cancelled"
        } else if lower.contains("not downloaded") || lower.contains("model") && lower.contains("missing") {
            "model_not_downloaded"
        } else if lower.contains("timeout") || lower.contains("timed out") {
            "timeout"
        } else if lower.contains("microphone") || lower.contains("wasapi") || lower.contains("audio device") || lower.contains("capture") {
            "audio_capture_error"
        } else if lower.contains("transcrib") || lower.contains("onnx") || lower.contains("stt") {
            "transcription_failed"
        } else if lower.contains("sqlite") || lower.contains("save") || lower.contains("disk") {
            "storage_failed"
        } else {
            "unknown"
        }
    }

    pub fn classify_meeting_error_kind(message: &str) -> &'static str {
        let lower = message.trim().to_ascii_lowercase();
        if lower.contains("cancel") {
            "cancelled"
        } else if lower.contains("permission") || lower.contains("denied") || lower.contains("unauthorized") {
            "permission_denied"
        } else if lower.contains("loopback") || lower.contains("system audio") {
            "system_audio_failed"
        } else if lower.contains("microphone") || lower.contains("wasapi") || lower.contains("audio device") {
            "audio_device_error"
        } else if lower.contains("not downloaded") || (lower.contains("model") && lower.contains("download")) {
            "model_unavailable"
        } else if lower.contains("transcrib") || lower.contains("diariz") {
            "transcription_failed"
        } else if lower.contains("save") || lower.contains("sqlite") || lower.contains("disk") || lower.contains("write") {
            "storage_failed"
        } else {
            "unknown"
        }
    }

    pub fn classify_model_error_kind(message: &str) -> &'static str {
        let lower = message.trim().to_ascii_lowercase();
        if lower.contains("cancel") {
            "cancelled"
        } else if lower.contains("timeout") || lower.contains("timed out") {
            "network_timed_out"
        } else if lower.contains("offline") || lower.contains("dns") || lower.contains("connection") {
            "network_error"
        } else if lower.contains("disk") || lower.contains("space") || lower.contains("no space") {
            "insufficient_disk"
        } else if lower.contains("sha") || lower.contains("checksum") || lower.contains("corrupt") || lower.contains("incomplete") {
            "incomplete_download"
        } else if lower.contains("http") || lower.contains("status") || lower.contains("download") {
            "download_failed"
        } else if lower.contains("load") || lower.contains("onnx") || lower.contains("directml") {
            "load_failed"
        } else {
            "unknown"
        }
    }

    pub fn normalize_meeting_app_name(raw: Option<&str>, room_mode: bool) -> &'static str {
        if room_mode {
            return "Room";
        }
        let Some(name) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return "Manual";
        };
        let lower = name.to_ascii_lowercase();
        if lower.contains("zoom") {
            "Zoom"
        } else if lower.contains("teams") {
            "Microsoft Teams"
        } else if lower.contains("meet") {
            "Google Meet"
        } else if lower.contains("webex") {
            "Webex"
        } else if lower.contains("discord") {
            "Discord"
        } else if lower.contains("slack") {
            "Slack"
        } else if lower.contains("chrome") || lower.contains("edge") || lower.contains("firefox") || lower.contains("brave") || lower.contains("arc") {
            "Browser"
        } else {
            "Other"
        }
    }
}

pub fn build_props<I, K>(pairs: I) -> Map<String, Value>
where
    I: IntoIterator<Item = (K, Value)>,
    K: Into<String>,
{
    pairs.into_iter().map(|(k, v)| (k.into(), v)).collect()
}
