//! Settings schema, thread-safe `SettingsManager`, Windows DPAPI secret storage,
//! and HKCU Run-key launch-at-login registration for Entrelinhas on Windows.
//!
//! `FullSettings` matches the camelCase JSON contract in `WebUI/src/bridge.ts`
//! and `WebUIBridge+SettingsAndMCP.swift`. Secrets (API keys, auth tokens,
//! webhook signing secrets) are NEVER written in plaintext to `settings.json`;
//! they are encrypted via Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`)
//! under `<data_root>\secrets\<name>.dpapi`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::commands::CommandWebhookDestination;
use crate::paths::{AppPaths, atomic_write};
use crate::progression::{LevelColorOption, LevelSystem};
use crate::win32::hotkeys::{HotkeyTrigger, can_be_trigger};

/// Default local HTTP API port (matches `LocalAPIServer.defaultPort` on macOS).
pub const DEFAULT_LOCAL_API_PORT: u16 = 19222;
/// Left on automatic, the meeting's title picks the template.
pub const DEFAULT_MEETING_TEMPLATE_ID: &str = crate::meetings::MeetingTemplate::AUTOMATIC;
/// The one meeting indicator on Windows: the bar at the bottom of the screen (its id is the Mac's top bar).
pub const MEETING_INDICATOR_STYLE: &str = "notch";
/// What `settings.json` means today; `upgrade` brings older files here.
const SETTINGS_VERSION: u32 = 1;
/// Default orb hue (indigo/blue).
pub const DEFAULT_ORB_HUE: f64 = 0.60;
/// Default hot-word phrase.
pub const DEFAULT_HOT_WORD: &str = "paste it";
/// Registry Run subkey path under `HKCU`.
pub const WINDOWS_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Registry value name under the Run key. Not "Entrelinhas" while the old C# app is
/// still in use: that one writes the same key under that name.
pub const WINDOWS_RUN_VALUE_NAME: &str = "Entrelinhas2";
/// Secret name for the meeting webhook HMAC signing secret.
pub const SECRET_MEETING_WEBHOOK: &str = "meetingWebhookSecret";
/// The Soniox key for the live subtitles.
pub const SECRET_SONIOX_API_KEY: &str = "sonioxApiKey";
/// The ElevenLabs key for the interpreter's voice.
pub const SECRET_ELEVENLABS_API_KEY: &str = "elevenLabsApiKey";

/// Default password-manager process names / bundle IDs excluded from ambient context.
pub fn default_ambient_excluded_bundle_ids() -> Vec<String> {
    vec![
        "1password.exe".to_string(),
        "bitwarden.exe".to_string(),
        "keepass.exe".to_string(),
        "keepassxc.exe".to_string(),
        "lastpass.exe".to_string(),
        "com.agilebits.onepassword7".to_string(),
        "com.1password.1password".to_string(),
        "com.lastpass.LastPass".to_string(),
        "com.bitwarden.desktop".to_string(),
    ]
}

// ---------------------------------------------------------------------------
// Supporting DTOs matching WebUI/src/bridge.ts
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AICommandFolderBinding {
    pub id: String,
    pub folder_path: String,
    pub bot_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerOption {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayOption {
    pub id: i64,
    pub name: String,
    pub is_primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicOption {
    pub uid: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutLegendRow {
    pub id: String,
    pub action: String,
    pub prefix: Option<String>,
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSettings {
    pub show_in_dock: bool,
    pub launch_at_login: bool,
    pub beta_updates: bool,
    pub dictation_at_bottom: bool,
}

/// Runtime context supplied when projecting persisted settings into `FullSettings`.
#[derive(Debug, Clone, Default)]
pub struct FullSettingsRuntimeContext {
    pub available_mics: Vec<MicOption>,
    pub available_displays: Vec<DisplayOption>,
    pub templates: Vec<TemplateOption>,
    pub calendar_authorized: bool,
    pub is_logged_in: bool,
    pub has_hardware_notch: bool,
    pub total_words: u64,
    pub resolved_input_device_name: Option<String>,
    pub input_routing_message: Option<String>,
    pub is_lid_closed: bool,
    pub local_api_port: u16,
    pub local_api_running: bool,
}

/// Complete settings payload sent to `WebUI` (`settings.full` / `settings.update`).
///
/// Every JSON key matches `FullSettings` in `WebUI/src/bridge.ts:483-603`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullSettings {
    pub show_in_dock: bool,
    pub launch_at_login: bool,
    pub beta_updates: bool,
    pub dictation_at_bottom: bool,
    pub has_hardware_notch: bool,
    pub hotkey_trigger: String,
    pub hotkey_trigger_label: String,
    pub hotkey_trigger_options: Vec<TriggerOption>,
    pub hotkey_mode: String,
    pub hotkey_hold_lock_enabled: bool,
    pub hotkey_double_tap_lock_enabled: bool,
    pub command_shortcut_enabled: bool,
    pub live_transcript_preview_enabled: bool,
    pub transcription_language: String,
    pub primed_languages: Vec<String>,
    #[serde(rename = "inputDeviceUID")]
    pub input_device_uid: Option<String>,
    pub follow_system_microphone: bool,
    pub available_mics: Vec<MicOption>,
    pub memo_live_transcript_preview_enabled: bool,
    pub save_audio_enabled: bool,
    pub meeting_join_prompt_enabled: bool,
    pub meeting_auto_start_enabled: bool,
    pub meeting_auto_stop_enabled: bool,
    pub meeting_use_calendar_hints: bool,
    pub meeting_use_selected_microphone: bool,
    pub meeting_save_audio: bool,
    #[serde(rename = "meetingDefaultTemplateID")]
    pub meeting_default_template_id: String,
    pub templates: Vec<TemplateOption>,
    pub calendar_authorized: bool,
    pub is_logged_in: bool,
    pub user_email: Option<String>,
    pub user_display_name: Option<String>,

    pub notch_hidden: bool,
    pub notch_idle_visible: bool,
    pub overlay_mode: String,
    pub dictation_indicator_style: String,
    pub bottom_pill_layout: String,
    pub glass_orb_size: String,
    pub glass_orb_tint: String,
    pub glass_orb_opacity: f64,
    pub glass_orb_position_x: f64,
    pub glass_orb_position_y: f64,
    pub meeting_indicator_style: String,
    pub pinned_display_id: Option<i64>,
    pub available_displays: Vec<DisplayOption>,
    pub recoverable_dictation_issue_notices_enabled: bool,
    pub dictation_orb_hue: f64,
    pub default_orb_hue: f64,
    pub sounds_enabled: bool,
    pub sounds_volume: f64,
    pub current_level_name: String,
    pub current_level_number: usize,
    pub current_level_index: usize,
    pub total_words: u64,
    pub level_progress: f64,
    pub words_to_next_level: Option<u64>,
    pub level_colors: Vec<LevelColorOption>,

    pub hotkey_alternate_triggers: Vec<String>,
    pub hotkey_shortcuts_legend: Vec<ShortcutLegendRow>,
    pub fn_fallback_reason: Option<String>,
    pub copy_to_clipboard_enabled: bool,
    pub auto_send_enabled: bool,
    pub paste_delivery_mode: String,
    /// "system" (follow Windows), "light" or "dark".
    pub app_theme: String,
    /// Look for a newer version once a day and say so in the app.
    pub check_updates: bool,
    pub microphone_selection: String,
    #[serde(rename = "microphonePriorityUIDs")]
    pub microphone_priority_uids: Vec<String>,
    pub microphone_device_names: HashMap<String, String>,
    pub resolved_input_device_name: Option<String>,
    pub input_routing_message: Option<String>,
    pub is_lid_closed: bool,
    pub pause_media_while_recording: bool,
    pub duck_system_audio_while_recording: bool,
    pub low_latency_mode: bool,
    pub hot_mic_enabled: bool,
    pub hot_word: String,

    pub auto_punctuation_enabled: bool,
    pub remove_fillers_enabled: bool,
    pub remove_false_starts_enabled: bool,
    pub itn_enabled: bool,
    pub bullet_points_enabled: bool,
    pub vocabulary_boost_enabled: bool,
    pub polish_level_chat: String,
    pub polish_level_email: String,
    pub polish_level_other: String,
    pub dictation_finishing_mode: String,
    pub selection_transform_enabled: bool,
    pub email_signoff_name: Option<String>,
    pub email_signature_enabled: bool,
    pub cloud_personalization_examples_enabled: bool,

    pub meeting_recording_enabled: bool,
    pub meeting_summarization_enabled: bool,
    pub meeting_summary_style: String,
    pub meeting_enhancement_mode: String,
    pub meeting_auto_open_enhanced_notes: bool,
    pub meeting_voiceprint_learning_enabled: bool,
    pub meeting_webhook_enabled: bool,
    #[serde(rename = "meetingWebhookURL")]
    pub meeting_webhook_url: String,
    pub meeting_webhook_secret: String,
    pub people_gravatar_lookup_enabled: bool,

    pub history_retention_days: i32,
    pub context_metadata_enabled: bool,
    pub ambient_context_enabled: bool,
    pub hipaa_mode: bool,
    /// 100% local: nothing said, heard or written leaves this computer.
    pub local_only_mode: bool,
    pub crash_diagnostics_enabled: bool,
    pub analytics_enabled: bool,
    pub extended_telemetry_enabled: bool,
    pub labs_smart_auto_stop_enabled: bool,
    #[serde(rename = "localAPIEnabled")]
    pub local_api_enabled: bool,
    #[serde(rename = "localAPIPort")]
    pub local_api_port: u16,
    #[serde(rename = "localAPIRunning")]
    pub local_api_running: bool,
    pub auto_learn_vocabulary_enabled: bool,
    pub ai_commands_enabled: bool,
    pub ai_command_default_bot_id: String,
    pub ai_command_default_folder: String,
    pub ai_command_folder_bindings: Vec<AICommandFolderBinding>,
    pub ai_command_reply_mode: String,
    pub welcome_cards_dismissed: Vec<String>,
    pub sidebar_hidden_shortcuts: Vec<String>,
}

// ---------------------------------------------------------------------------
// Persisted on-disk settings (settings.json) — NO plaintext secrets!
// ---------------------------------------------------------------------------

/// Persisted settings written to `%LOCALAPPDATA%\Entrelinhas\settings.json`.
///
/// Includes both `FullSettings`-backed preferences and Windows local-only state.
/// Secrets are deliberately excluded and stored in Windows DPAPI files instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersistedSettings {
    /// 0 in files from before it existed.
    #[serde(default)]
    pub version: u32,
    // --- General & Window ---
    pub show_in_dock: bool,
    pub launch_at_login: bool,
    pub beta_updates: bool,
    pub dictation_at_bottom: bool,

    // --- Onboarding ---
    pub onboarding_completed: bool,
    pub onboarding_has_started: bool,
    pub onboarding_resume_step: String,
    pub agent_access_enabled: bool,

    // --- Hotkey ---
    pub hotkey_trigger: String,
    pub hotkey_alternate_triggers: Vec<String>,
    pub hotkey_mode: String,
    pub hotkey_hold_lock_enabled: bool,
    pub hotkey_double_tap_lock_enabled: bool,
    pub command_shortcut_enabled: bool,

    // --- Models & Language ---
    pub selected_model_id: String,
    pub transcription_language: String,
    pub primed_languages: Vec<String>,
    pub meeting_transcription_backend: String,

    // --- Audio & Microphone ---
    #[serde(rename = "inputDeviceUID")]
    pub input_device_uid: Option<String>,
    pub follow_system_microphone: bool,
    pub microphone_selection: String,
    #[serde(rename = "microphonePriorityUIDs")]
    pub microphone_priority_uids: Vec<String>,
    pub microphone_device_names: HashMap<String, String>,
    pub pause_media_while_recording: bool,
    pub duck_system_audio_while_recording: bool,
    pub low_latency_mode: bool,
    pub hot_mic_enabled: bool,
    pub hot_word: String,
    pub save_audio_enabled: bool,
    pub live_transcript_preview_enabled: bool,
    pub memo_live_transcript_preview_enabled: bool,

    // --- Appearance & Indicator ---
    pub notch_hidden: bool,
    pub notch_idle_visible: bool,
    pub overlay_mode: String,
    pub dictation_indicator_style: String,
    pub bottom_pill_layout: String,
    pub glass_orb_size: String,
    pub glass_orb_tint: String,
    pub glass_orb_opacity: f64,
    pub glass_orb_position_x: f64,
    pub glass_orb_position_y: f64,
    pub meeting_indicator_style: String,
    pub recoverable_dictation_issue_notices_enabled: bool,
    pub dictation_orb_hue: f64,
    pub sounds_enabled: bool,
    pub sounds_volume: f64,
    pub pinned_display_id: Option<i64>,

    // --- Output & Text Processing ---
    pub auto_paste_enabled: bool,
    pub copy_to_clipboard_enabled: bool,
    pub auto_send_enabled: bool,
    pub paste_delivery_mode: String,
    /// "system" (follow Windows), "light" or "dark".
    pub app_theme: String,
    /// Look for a newer version once a day and say so in the app.
    pub check_updates: bool,
    pub auto_punctuation_enabled: bool,
    pub remove_fillers_enabled: bool,
    pub remove_false_starts_enabled: bool,
    pub itn_enabled: bool,
    pub bullet_points_enabled: bool,
    pub vocabulary_boost_enabled: bool,
    pub polish_level_chat: String,
    pub polish_level_email: String,
    pub polish_level_other: String,
    pub dictation_finishing_mode: String,
    pub selection_transform_enabled: bool,
    pub email_signoff_name: Option<String>,
    pub email_signature_enabled: bool,
    pub cloud_personalization_examples_enabled: bool,

    // --- Meetings ---
    pub meeting_recording_enabled: bool,
    pub meeting_join_prompt_enabled: bool,
    pub meeting_auto_start_enabled: bool,
    pub meeting_auto_stop_enabled: bool,
    pub meeting_use_calendar_hints: bool,
    pub meeting_use_selected_microphone: bool,
    pub meeting_save_audio: bool,
    #[serde(rename = "meetingDefaultTemplateID")]
    pub meeting_default_template_id: String,
    pub meeting_summarization_enabled: bool,
    pub meeting_summary_style: String,
    pub meeting_enhancement_mode: String,
    pub meeting_auto_open_enhanced_notes: bool,
    pub meeting_voiceprint_learning_enabled: bool,
    pub meeting_webhook_enabled: bool,
    #[serde(rename = "meetingWebhookURL")]
    pub meeting_webhook_url: String,
    pub people_gravatar_lookup_enabled: bool,

    // --- Privacy & API & MCP ---
    pub history_retention_days: i32,
    pub context_metadata_enabled: bool,
    pub ambient_context_enabled: bool,
    pub ambient_excluded_bundle_ids: Vec<String>,
    pub hipaa_mode: bool,
    /// 100% local: nothing said, heard or written leaves this computer.
    pub local_only_mode: bool,
    pub crash_diagnostics_enabled: bool,
    pub analytics_enabled: bool,
    pub extended_telemetry_enabled: bool,
    pub labs_smart_auto_stop_enabled: bool,
    pub mcp_server_enabled: bool,
    #[serde(rename = "localAPIEnabled")]
    pub local_api_enabled: bool,
    pub auto_learn_vocabulary_enabled: bool,

    // --- AI Commands & Processing ---
    pub ai_commands_enabled: bool,
    pub ai_command_default_bot_id: String,
    pub ai_command_default_folder: String,
    pub ai_command_folder_bindings: Vec<AICommandFolderBinding>,
    pub ai_command_webhooks: Vec<CommandWebhookDestination>,
    pub ai_command_reply_mode: String,
    pub ai_processing_mode: String,
    pub ai_dictation_cleanup_enabled: bool,
    #[serde(rename = "aiUseCLIInAuto")]
    pub ai_use_cli_in_auto: bool,
    #[serde(rename = "aiBYOKProvider")]
    pub ai_byok_provider: String,
    #[serde(rename = "aiBYOKModel")]
    pub ai_byok_model: String,
    #[serde(rename = "aiBYOKBaseURL")]
    pub ai_byok_base_url: String,
    #[serde(rename = "localAIProviderPreset")]
    pub local_ai_provider_preset: String,
    #[serde(rename = "localAIEndpointURL")]
    pub local_ai_endpoint_url: String,
    #[serde(rename = "localAIModelName")]
    pub local_ai_model_name: String,
    /// The Entrelinhas' own model ("12b", "e4b"; empty: the one recommended for this computer).
    #[serde(rename = "localAIBuiltinModel")]
    pub local_ai_builtin_model: String,
    #[serde(rename = "aiPreferredCLI")]
    pub ai_preferred_cli: String,

    // --- Auth Profile (tokens live in DPAPI, never here) ---
    pub user_id: Option<String>,
    pub user_email: Option<String>,
    pub user_display_name: Option<String>,
    #[serde(rename = "userAvatarURL")]
    pub user_avatar_url: Option<String>,

    // --- UI Intro / Banner Flags ---
    pub feed_banner_dismissed: bool,
    pub memo_banner_dismissed: bool,
    pub journal_banner_dismissed: bool,
    pub smart_links_intro_seen: bool,
    pub memos_intro_seen: bool,
    pub journal_intro_seen: bool,
    pub journal_redesign_enabled: bool,
    pub pro_intro_seen: bool,
    pub progression_intro_seen: bool,
    pub dictionary_intro_seen: bool,
    pub archive_info_seen: bool,
    pub welcome_cards_dismissed: Vec<String>,
    pub sidebar_collapsed_sections: Vec<String>,
    pub sidebar_hidden_shortcuts: Vec<String>,

    // --- Local/Cloud Backup Metadata ---
    pub cloud_backup_timestamp: Option<f64>,
    pub cloud_backup_byte_size: Option<u64>,

    // --- Live subtitles (Soniox) ---
    /// Subtitle text size in the bar, 12–40 px.
    pub captions_text_size: u32,
    /// The bar's width (logical px), if resized.
    pub captions_width: Option<u32>,
    /// Show a draft of the translation (dimmer) before Soniox's own arrives.
    pub captions_draft: bool,
    /// The subtitles are made on this computer even with a Soniox key (without one they always are).
    pub captions_local: bool,
    /// Meetings heard live by Soniox (mic and call apart); the local model only as a fallback.
    pub meetings_live_soniox: bool,

    // --- Simultaneous interpretation ---
    /// Hold the talk key to be heard in the room's language.
    pub interpret_enabled: bool,
    /// The key held to talk ("rcontrol", "f13"…), see `interpret::talk_key`.
    pub interpret_talk_key: String,
    /// The language I speak ("pt"…).
    pub interpret_from: String,
    /// What the room hears: "room" (the language the subtitles hear most) or a language code.
    pub interpret_to: String,
    /// The voice per language heard: "eleven:<id>" or "system".
    pub interpret_voices: HashMap<String, String>,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            show_in_dock: true,
            launch_at_login: false,
            beta_updates: false,
            dictation_at_bottom: true,

            onboarding_completed: false,
            onboarding_has_started: false,
            onboarding_resume_step: String::new(),
            agent_access_enabled: false,

            hotkey_trigger: "rightAlt".to_string(),
            hotkey_alternate_triggers: Vec::new(),
            hotkey_mode: "hold".to_string(),
            hotkey_hold_lock_enabled: true,
            hotkey_double_tap_lock_enabled: false,
            command_shortcut_enabled: true,

            selected_model_id: crate::models::DEFAULT_DICTATION_MODEL_ID.to_string(),
            transcription_language: "auto".to_string(),
            primed_languages: Vec::new(),
            meeting_transcription_backend: crate::models::DEFAULT_MEETING_BACKEND_ID.to_string(),

            input_device_uid: None,
            follow_system_microphone: false,
            microphone_selection: "automatic".to_string(),
            microphone_priority_uids: Vec::new(),
            microphone_device_names: HashMap::new(),
            pause_media_while_recording: false,
            duck_system_audio_while_recording: true,
            low_latency_mode: false,
            hot_mic_enabled: false,
            hot_word: DEFAULT_HOT_WORD.to_string(),
            save_audio_enabled: true,
            live_transcript_preview_enabled: true,
            memo_live_transcript_preview_enabled: true,

            notch_hidden: false,
            notch_idle_visible: true,
            overlay_mode: "notch".to_string(),
            dictation_indicator_style: "bottomPill".to_string(),
            bottom_pill_layout: "classic".to_string(),
            glass_orb_size: "medium".to_string(),
            glass_orb_tint: "clear".to_string(),
            glass_orb_opacity: 1.0,
            glass_orb_position_x: 0.5,
            glass_orb_position_y: 0.0,
            meeting_indicator_style: MEETING_INDICATOR_STYLE.to_string(),
            recoverable_dictation_issue_notices_enabled: false,
            dictation_orb_hue: DEFAULT_ORB_HUE,
            sounds_enabled: true,
            sounds_volume: 0.6,
            pinned_display_id: None,

            auto_paste_enabled: true,
            copy_to_clipboard_enabled: false,
            auto_send_enabled: false,
            paste_delivery_mode: "auto".to_string(),
            app_theme: "system".to_string(),
            check_updates: true,
            auto_punctuation_enabled: true,
            remove_fillers_enabled: true,
            remove_false_starts_enabled: true,
            itn_enabled: true,
            bullet_points_enabled: false,
            vocabulary_boost_enabled: true,
            polish_level_chat: "clean".to_string(),
            polish_level_email: "clean".to_string(),
            polish_level_other: "clean".to_string(),
            dictation_finishing_mode: "balanced".to_string(),
            selection_transform_enabled: true,
            email_signoff_name: None,
            email_signature_enabled: true,
            cloud_personalization_examples_enabled: false,

            meeting_recording_enabled: false,
            meeting_join_prompt_enabled: true,
            meeting_auto_start_enabled: true,
            meeting_auto_stop_enabled: true,
            meeting_use_calendar_hints: false,
            meeting_use_selected_microphone: false,
            meeting_save_audio: true,
            meeting_default_template_id: DEFAULT_MEETING_TEMPLATE_ID.to_string(),
            meeting_summarization_enabled: true,
            meeting_summary_style: "detailedNotes".to_string(),
            meeting_enhancement_mode: "automatic".to_string(),
            meeting_auto_open_enhanced_notes: true,
            meeting_voiceprint_learning_enabled: false,
            meeting_webhook_enabled: false,
            meeting_webhook_url: String::new(),
            people_gravatar_lookup_enabled: false,

            history_retention_days: 90,
            context_metadata_enabled: true,
            // Off until asked for: it keeps a minute-by-minute record of the windows in use.
            ambient_context_enabled: false,
            ambient_excluded_bundle_ids: default_ambient_excluded_bundle_ids(),
            hipaa_mode: false,
            local_only_mode: false,
            crash_diagnostics_enabled: true,
            analytics_enabled: true,
            extended_telemetry_enabled: false,
            labs_smart_auto_stop_enabled: false,
            mcp_server_enabled: false,
            local_api_enabled: false,
            auto_learn_vocabulary_enabled: true,

            ai_commands_enabled: true,
            ai_command_default_bot_id: "claude-code".to_string(),
            ai_command_default_folder: String::new(),
            ai_command_folder_bindings: Vec::new(),
            ai_command_webhooks: Vec::new(),
            ai_command_reply_mode: "adaptive".to_string(),
            ai_processing_mode: "auto".to_string(),
            ai_dictation_cleanup_enabled: true,
            ai_use_cli_in_auto: true,
            ai_byok_provider: "anthropic".to_string(),
            ai_byok_model: String::new(),
            ai_byok_base_url: String::new(),
            local_ai_provider_preset: "ollama".to_string(),
            local_ai_endpoint_url: "http://127.0.0.1:11434/v1".to_string(),
            local_ai_model_name: "llama3.2".to_string(),
            local_ai_builtin_model: String::new(),
            ai_preferred_cli: "auto".to_string(),

            user_id: None,
            user_email: None,
            user_display_name: None,
            user_avatar_url: None,

            feed_banner_dismissed: false,
            memo_banner_dismissed: false,
            journal_banner_dismissed: false,
            smart_links_intro_seen: false,
            memos_intro_seen: false,
            journal_intro_seen: false,
            journal_redesign_enabled: false,
            pro_intro_seen: false,
            progression_intro_seen: false,
            dictionary_intro_seen: false,
            archive_info_seen: false,
            welcome_cards_dismissed: Vec::new(),
            sidebar_collapsed_sections: Vec::new(),
            sidebar_hidden_shortcuts: Vec::new(),

            cloud_backup_timestamp: None,
            cloud_backup_byte_size: None,
            captions_text_size: 18,
            captions_width: None,
            captions_draft: true,
            captions_local: false,
            meetings_live_soniox: true,
            interpret_enabled: false,
            interpret_talk_key: "rcontrol".to_string(),
            interpret_from: "pt".to_string(),
            interpret_to: "room".to_string(),
            interpret_voices: HashMap::new(),
        }
    }
}

impl PersistedSettings {
    /// Enforces Windows and privacy invariants after deserialization or edits.
    /// Values whose meaning changed since the file was written.
    fn upgrade(&mut self) {
        if self.version < 1 {
            // "Tópicos" was the default and the title won over it, which is what automatic is now.
            match self.meeting_default_template_id.as_str() {
                "topics" => self.meeting_default_template_id = DEFAULT_MEETING_TEMPLATE_ID.to_string(),
                "design_review" => self.meeting_default_template_id = "project".to_string(),
                _ => {}
            }
        }
        self.version = SETTINGS_VERSION;
    }

    pub fn normalize(&mut self) {
        // "Acessibilidade do Windows" was offered but never built (it pasted like Automático).
        if !matches!(self.paste_delivery_mode.as_str(), "auto" | "clipboard" | "direct_typing") {
            self.paste_delivery_mode = "auto".to_string();
        }
        // The screen-edge pill was a second meeting indicator with other buttons; everyone gets the bar.
        self.meeting_indicator_style = MEETING_INDICATOR_STYLE.to_string();
        self.captions_text_size = self.captions_text_size.clamp(12, 40);
        // HIPAA mode revokes cloud personalization consent.
        if self.hipaa_mode {
            self.cloud_personalization_examples_enabled = false;
            self.extended_telemetry_enabled = false;
        }
        if !self.analytics_enabled {
            self.extended_telemetry_enabled = false;
        }
        self.glass_orb_opacity = clamp_orb_opacity(self.glass_orb_opacity);
        self.glass_orb_position_x = clamp_unit(self.glass_orb_position_x, 0.5);
        self.glass_orb_position_y = clamp_unit(self.glass_orb_position_y, 0.0);
        self.dictation_orb_hue = clamp_unit(self.dictation_orb_hue, DEFAULT_ORB_HUE);
        self.sounds_volume = clamp_unit(self.sounds_volume, 0.6);
        if self.history_retention_days <= 0 {
            self.history_retention_days = 90;
        }
        self.welcome_cards_dismissed =
            normalized_welcome_card_ids(&self.welcome_cards_dismissed);
        self.primed_languages = normalize_primed_languages(&self.primed_languages);
        if !is_valid_dictation_indicator_style(&self.dictation_indicator_style) {
            self.dictation_indicator_style = "bottomPill".to_string();
        }
        if !is_valid_bottom_pill_layout(&self.bottom_pill_layout) {
            self.bottom_pill_layout = "classic".to_string();
        }
        self.dictation_at_bottom = self.dictation_indicator_style == "bottomPill";
        // Models dropped from the catalog (Parakeet, Qwen3, Nemotron, Cohere 1) fall back to
        // the ones that replaced them.
        if crate::models::dictation_model_spec(&self.selected_model_id).is_none() {
            self.selected_model_id = crate::models::DEFAULT_DICTATION_MODEL_ID.to_string();
        }
        if crate::models::meeting_backend_spec(&self.meeting_transcription_backend).is_none() {
            self.meeting_transcription_backend = crate::models::DEFAULT_MEETING_BACKEND_ID.to_string();
        }
    }

    /// No cloud service may be used: the 100% local mode, or an organization's HIPAA mode.
    /// Every path that leaves the computer asks this one question.
    pub fn cloud_blocked(&self) -> bool {
        self.local_only_mode || self.hipaa_mode
    }

    /// Whether a saved meeting may go to the webhook: in the 100% local mode, only to an address
    /// on this computer; never in HIPAA mode.
    pub fn meeting_webhook_allowed(&self) -> bool {
        let url = self.meeting_webhook_url.trim();
        self.meeting_webhook_enabled
            && !url.is_empty()
            && !self.hipaa_mode
            && (!self.local_only_mode || crate::ai::engine::is_loopback_endpoint_url(url))
    }

    /// Returns effective cloud personalization consent (`explicit && !cloud_blocked`).
    pub fn effective_cloud_personalization_examples_enabled(&self) -> bool {
        self.cloud_personalization_examples_enabled && !self.cloud_blocked()
    }

    /// Returns effective extended telemetry consent (`explicit && analytics_enabled && !cloud_blocked`).
    pub fn effective_extended_telemetry_enabled(&self) -> bool {
        self.extended_telemetry_enabled && self.analytics_enabled && !self.cloud_blocked()
    }
}

// ---------------------------------------------------------------------------
// SettingsManager (thread-safe RwLock + atomic JSON persistence + DPAPI)
// ---------------------------------------------------------------------------

/// Thread-safe settings manager backed by `<data_root>\settings.json` and DPAPI secrets.
#[derive(Debug, Clone)]
pub struct SettingsManager {
    paths: AppPaths,
    state: Arc<RwLock<PersistedSettings>>,
    /// What went wrong reading `settings.json` at launch, in words for the user (once).
    load_problem: Option<String>,
}

impl SettingsManager {
    /// Loads settings from `paths.settings_file()` (or creates defaults if missing/corrupt).
    pub fn load(paths: AppPaths) -> Result<Self> {
        paths.ensure_dirs().context("não foi possível criar as pastas do Entrelinhas")?;
        let settings_path = paths.settings_file();
        let backup_path = settings_path.with_extension("json.bak");
        let read = |path: &Path| -> std::result::Result<PersistedSettings, String> {
            let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
            serde_json::from_str::<PersistedSettings>(&raw).map_err(|e| e.to_string())
        };
        let mut load_problem = None;
        let mut settings = if settings_path.exists() {
            match read(&settings_path) {
                Ok(parsed) => {
                    // The last copy that read fine, for the day this one doesn't.
                    let _ = fs::copy(&settings_path, &backup_path);
                    parsed
                }
                Err(err) => {
                    tracing::warn!(path = %settings_path.display(), error = %err, "settings.json unreadable");
                    // Kept aside (not written over), to look at or put back by hand.
                    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
                    let _ = fs::rename(&settings_path, settings_path.with_extension(format!("json.ilegivel-{stamp}")));
                    match read(&backup_path) {
                        Ok(previous) => {
                            load_problem = Some(
                                "O arquivo de configurações estava ilegível. O Entrelinhas voltou à última cópia boa; confira as configurações.".to_string(),
                            );
                            previous
                        }
                        Err(_) => {
                            // Nothing to tell what was chosen: nothing goes to the cloud until
                            // the user says so again.
                            load_problem = Some(
                                "O arquivo de configurações estava ilegível e não havia cópia. As configurações voltaram ao padrão, com o modo 100% local ligado por segurança; desligue em Privacidade se quiser usar a nuvem.".to_string(),
                            );
                            PersistedSettings { local_only_mode: true, ..PersistedSettings::default() }
                        }
                    }
                }
            }
        } else {
            PersistedSettings::default()
        };

        settings.upgrade();
        settings.normalize();
        if load_problem.is_some() {
            // Written now, so a second reader (the captions, the MCP server) finds the same.
            if let Ok(bytes) = serde_json::to_vec_pretty(&settings) {
                let _ = atomic_write(&settings_path, &bytes);
            }
        }
        Ok(Self {
            paths,
            state: Arc::new(RwLock::new(settings)),
            load_problem,
        })
    }

    /// What went wrong reading the settings at launch, if anything (see `load`).
    pub fn load_problem(&self) -> Option<&str> {
        self.load_problem.as_deref()
    }

    /// Returns the underlying `AppPaths`.
    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// Returns a cloned snapshot of persisted settings.
    pub fn snapshot(&self) -> PersistedSettings {
        self.state.read().expect("settings lock poisoned").clone()
    }

    /// Mutates settings in-memory, normalizes invariants, and atomically saves `settings.json`.
    pub fn update<F, R>(&self, mutate: F) -> Result<R>
    where
        F: FnOnce(&mut PersistedSettings) -> R,
    {
        let mut guard = self.state.write().expect("settings lock poisoned");
        let result = mutate(&mut guard);
        guard.normalize();
        let serialized = serde_json::to_vec_pretty(&*guard)
            .context("serialize PersistedSettings")?;
        self.write_settings_file(&serialized)?;
        Ok(result)
    }

    /// Writes `settings.json`, and the same bytes as the last good copy: a file that later
    /// can't be read comes back as it was last saved, not as it was when the app opened.
    fn write_settings_file(&self, serialized: &[u8]) -> Result<()> {
        let path = self.paths.settings_file();
        atomic_write(&path, serialized).context("não foi possível gravar o settings.json")?;
        let _ = atomic_write(&path.with_extension("json.bak"), serialized);
        Ok(())
    }

    /// Atomically persists the current in-memory settings to `settings.json`.
    pub fn save(&self) -> Result<()> {
        let guard = self.state.read().expect("settings lock poisoned");
        let serialized = serde_json::to_vec_pretty(&*guard)
            .context("serialize PersistedSettings")?;
        self.write_settings_file(&serialized)?;
        Ok(())
    }

    /// Returns the `QuickSettings` view for `settings.get`.
    pub fn quick_settings(&self) -> QuickSettings {
        let s = self.snapshot();
        QuickSettings {
            show_in_dock: s.show_in_dock,
            launch_at_login: s.launch_at_login,
            beta_updates: s.beta_updates,
            dictation_at_bottom: s.dictation_at_bottom,
        }
    }

    /// Applies a `settings.update` JSON patch matching `WebUIBridge+SettingsAndMCP.swift:877-1037`.
    ///
    /// If `meetingWebhookSecret` is included in `patch`, it is stored encrypted via Windows DPAPI
    /// and never written to `settings.json`.
    pub fn apply_settings_patch(&self, patch: &Value) -> Result<()> {
        if let Some(obj) = patch.as_object() {
            if let Some(secret_val) = obj.get("meetingWebhookSecret") {
                if let Some(secret) = secret_val.as_str() {
                    let trimmed = secret.trim();
                    if trimmed.is_empty() {
                        self.delete_secret(SECRET_MEETING_WEBHOOK)?;
                    } else {
                        self.set_secret(SECRET_MEETING_WEBHOOK, trimmed)?;
                    }
                } else if secret_val.is_null() {
                    self.delete_secret(SECRET_MEETING_WEBHOOK)?;
                }
            }
        }
        self.update(|settings| {
            apply_settings_patch_to(settings, patch);
        })
    }

    /// Applies only the Bottom Pill / Glass Orb customization patch keys.
    pub fn apply_indicator_customization_patch(&self, patch: &Value) -> Result<()> {
        self.update(|settings| {
            apply_indicator_customization_patch(settings, patch);
        })
    }

    /// Projects persisted settings + runtime context into the `FullSettings` WebUI DTO.
    pub fn full_settings(&self, ctx: &FullSettingsRuntimeContext) -> FullSettings {
        let s = self.snapshot();
        let webhook_secret = self
            .get_secret(SECRET_MEETING_WEBHOOK)
            .ok()
            .flatten()
            .unwrap_or_default();

        let level_system = LevelSystem::default();
        let current_level = level_system.level_for(ctx.total_words);
        let level_index = level_system.level_index_for(ctx.total_words);
        let level_progress = level_system.progress_for(ctx.total_words);
        let words_to_next_level = level_system.words_to_next_level(ctx.total_words);
        let level_colors = level_system.level_colors(ctx.total_words);

        let local_port = if ctx.local_api_port > 0 {
            ctx.local_api_port
        } else {
            DEFAULT_LOCAL_API_PORT
        };

        let trigger_label = hotkey_trigger_display_name(&s.hotkey_trigger);
        let trigger_options = hotkey_trigger_options(&s.hotkey_trigger, &s.hotkey_alternate_triggers);
        let legend = hotkey_shortcuts_legend(
            &s.hotkey_mode,
            &hotkey_trigger_keycap_name(&s.hotkey_trigger),
            s.hotkey_hold_lock_enabled,
            s.hotkey_double_tap_lock_enabled,
            // Shift can't be added to a trigger that already has it (hotkeys.rs, command_available).
            s.ai_commands_enabled
                && s.command_shortcut_enabled
                && !std::iter::once(&s.hotkey_trigger)
                    .chain(&s.hotkey_alternate_triggers)
                    .any(|t| HotkeyTrigger::from_wire(t).uses_shift()),
        );

        FullSettings {
            show_in_dock: s.show_in_dock,
            launch_at_login: s.launch_at_login,
            beta_updates: s.beta_updates,
            dictation_at_bottom: s.dictation_at_bottom,
            has_hardware_notch: ctx.has_hardware_notch,
            hotkey_trigger: s.hotkey_trigger.clone(),
            hotkey_trigger_label: trigger_label,
            hotkey_trigger_options: trigger_options,
            hotkey_mode: s.hotkey_mode.clone(),
            hotkey_hold_lock_enabled: s.hotkey_hold_lock_enabled,
            hotkey_double_tap_lock_enabled: s.hotkey_double_tap_lock_enabled,
            command_shortcut_enabled: s.command_shortcut_enabled,
            live_transcript_preview_enabled: s.live_transcript_preview_enabled,
            transcription_language: s.transcription_language.clone(),
            primed_languages: s.primed_languages.clone(),
            input_device_uid: s.input_device_uid.clone(),
            follow_system_microphone: s.follow_system_microphone,
            available_mics: ctx.available_mics.clone(),
            memo_live_transcript_preview_enabled: s.memo_live_transcript_preview_enabled,
            save_audio_enabled: s.save_audio_enabled,
            meeting_join_prompt_enabled: s.meeting_join_prompt_enabled,
            meeting_auto_start_enabled: s.meeting_auto_start_enabled,
            meeting_auto_stop_enabled: s.meeting_auto_stop_enabled,
            meeting_use_calendar_hints: s.meeting_use_calendar_hints,
            meeting_use_selected_microphone: s.meeting_use_selected_microphone,
            meeting_save_audio: s.meeting_save_audio,
            meeting_default_template_id: s.meeting_default_template_id.clone(),
            templates: ctx.templates.clone(),
            calendar_authorized: ctx.calendar_authorized,
            is_logged_in: ctx.is_logged_in,
            user_email: s.user_email.clone(),
            user_display_name: s.user_display_name.clone(),

            notch_hidden: s.notch_hidden,
            notch_idle_visible: s.notch_idle_visible,
            overlay_mode: s.overlay_mode.clone(),
            dictation_indicator_style: s.dictation_indicator_style.clone(),
            bottom_pill_layout: s.bottom_pill_layout.clone(),
            glass_orb_size: s.glass_orb_size.clone(),
            glass_orb_tint: s.glass_orb_tint.clone(),
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            meeting_indicator_style: s.meeting_indicator_style.clone(),
            pinned_display_id: s.pinned_display_id,
            available_displays: ctx.available_displays.clone(),
            recoverable_dictation_issue_notices_enabled: s
                .recoverable_dictation_issue_notices_enabled,
            dictation_orb_hue: s.dictation_orb_hue,
            default_orb_hue: DEFAULT_ORB_HUE,
            sounds_enabled: s.sounds_enabled,
            sounds_volume: s.sounds_volume,
            current_level_name: current_level.name.to_string(),
            current_level_number: level_index + 1,
            current_level_index: level_index,
            total_words: ctx.total_words,
            level_progress,
            words_to_next_level,
            level_colors,

            hotkey_alternate_triggers: s.hotkey_alternate_triggers.clone(),
            hotkey_shortcuts_legend: legend,
            fn_fallback_reason: None,
            copy_to_clipboard_enabled: s.copy_to_clipboard_enabled,
            auto_send_enabled: s.auto_send_enabled,
            paste_delivery_mode: s.paste_delivery_mode.clone(),
            app_theme: s.app_theme.clone(),
            check_updates: s.check_updates,
            microphone_selection: s.microphone_selection.clone(),
            microphone_priority_uids: s.microphone_priority_uids.clone(),
            microphone_device_names: s.microphone_device_names.clone(),
            resolved_input_device_name: ctx.resolved_input_device_name.clone(),
            input_routing_message: ctx.input_routing_message.clone(),
            is_lid_closed: ctx.is_lid_closed,
            pause_media_while_recording: s.pause_media_while_recording,
            duck_system_audio_while_recording: s.duck_system_audio_while_recording,
            low_latency_mode: s.low_latency_mode,
            hot_mic_enabled: s.hot_mic_enabled,
            hot_word: s.hot_word.clone(),

            auto_punctuation_enabled: s.auto_punctuation_enabled,
            remove_fillers_enabled: s.remove_fillers_enabled,
            remove_false_starts_enabled: s.remove_false_starts_enabled,
            itn_enabled: s.itn_enabled,
            bullet_points_enabled: s.bullet_points_enabled,
            vocabulary_boost_enabled: s.vocabulary_boost_enabled,
            polish_level_chat: s.polish_level_chat.clone(),
            polish_level_email: s.polish_level_email.clone(),
            polish_level_other: s.polish_level_other.clone(),
            dictation_finishing_mode: s.dictation_finishing_mode.clone(),
            selection_transform_enabled: s.selection_transform_enabled,
            email_signoff_name: s.email_signoff_name.clone(),
            email_signature_enabled: s.email_signature_enabled,
            cloud_personalization_examples_enabled: s
                .effective_cloud_personalization_examples_enabled(),

            meeting_recording_enabled: s.meeting_recording_enabled,
            meeting_summarization_enabled: s.meeting_summarization_enabled,
            meeting_summary_style: s.meeting_summary_style.clone(),
            meeting_enhancement_mode: s.meeting_enhancement_mode.clone(),
            meeting_auto_open_enhanced_notes: s.meeting_auto_open_enhanced_notes,
            meeting_voiceprint_learning_enabled: s.meeting_voiceprint_learning_enabled,
            meeting_webhook_enabled: s.meeting_webhook_enabled,
            meeting_webhook_url: s.meeting_webhook_url.clone(),
            meeting_webhook_secret: webhook_secret,
            people_gravatar_lookup_enabled: s.people_gravatar_lookup_enabled,

            history_retention_days: s.history_retention_days,
            context_metadata_enabled: s.context_metadata_enabled,
            ambient_context_enabled: s.ambient_context_enabled,
            hipaa_mode: s.hipaa_mode,
            local_only_mode: s.local_only_mode,
            crash_diagnostics_enabled: s.crash_diagnostics_enabled,
            analytics_enabled: s.analytics_enabled,
            extended_telemetry_enabled: s.effective_extended_telemetry_enabled(),
            labs_smart_auto_stop_enabled: s.labs_smart_auto_stop_enabled,
            local_api_enabled: s.local_api_enabled,
            local_api_port: local_port,
            local_api_running: ctx.local_api_running,
            auto_learn_vocabulary_enabled: s.auto_learn_vocabulary_enabled,
            ai_commands_enabled: s.ai_commands_enabled,
            ai_command_default_bot_id: s.ai_command_default_bot_id.clone(),
            ai_command_default_folder: s.ai_command_default_folder.clone(),
            ai_command_folder_bindings: s.ai_command_folder_bindings.clone(),
            ai_command_reply_mode: if matches!(s.ai_command_reply_mode.as_str(), "adaptive" | "pill" | "openApp") {
                s.ai_command_reply_mode.clone()
            } else {
                "adaptive".to_string()
            },
            welcome_cards_dismissed: s.welcome_cards_dismissed.clone(),
            sidebar_hidden_shortcuts: s.sidebar_hidden_shortcuts.clone(),
        }
    }

    // -----------------------------------------------------------------------
    // Windows DPAPI secret storage
    // -----------------------------------------------------------------------

    /// Encrypts `value` with Windows DPAPI and stores it at `<secrets_dir>\<name>.dpapi`.
    pub fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        let path = self.paths.secret_file(name)?;
        let encrypted = dpapi_encrypt(value.as_bytes())
            .with_context(|| format!("não foi possível criptografar o segredo '{name}' (DPAPI)"))?;
        atomic_write(&path, &encrypted)
            .with_context(|| format!("não foi possível gravar o segredo criptografado '{name}'"))?;
        Ok(())
    }

    /// Reads and decrypts a secret from `<secrets_dir>\<name>.dpapi`.
    /// Returns `Ok(None)` if the secret does not exist.
    pub fn get_secret(&self, name: &str) -> Result<Option<String>> {
        let path = self.paths.secret_file(name)?;
        if !path.exists() {
            return Ok(None);
        }
        let encrypted = fs::read(&path)
            .with_context(|| format!("não foi possível ler o segredo criptografado '{name}'"))?;
        if encrypted.is_empty() {
            return Ok(None);
        }
        let decrypted = dpapi_decrypt(&encrypted)
            .with_context(|| format!("não foi possível descriptografar o segredo '{name}' (DPAPI)"))?;
        let text = String::from_utf8(decrypted)
            .with_context(|| format!("o segredo '{name}' não está em UTF-8 válido"))?;
        Ok(Some(text))
    }

    /// Deletes `<secrets_dir>\<name>.dpapi` if present.
    pub fn delete_secret(&self, name: &str) -> Result<()> {
        let path = self.paths.secret_file(name)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).with_context(|| format!("não foi possível excluir o segredo '{name}'")),
        }
    }

    /// Returns a masked key hint (e.g. `"sk-a…9f2d"` or `"••••"`) without exposing the secret.
    pub fn secret_key_hint(&self, name: &str) -> Option<String> {
        let value = self.get_secret(name).ok().flatten()?;
        key_hint(&value)
    }
}

/// Formats a safe masked hint for an API key, matching `AIEngineResolver.maskAPIKey`.
pub fn key_hint(secret: &str) -> Option<String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return Some("••••".to_string());
    }
    let prefix: String = chars[..4].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    Some(format!("{prefix}…{suffix}"))
}

// ---------------------------------------------------------------------------
// Patch application matching WebUIBridge+SettingsAndMCP.swift:854-1037
// ---------------------------------------------------------------------------

/// Applies Bottom Pill layout and Glass Orb customization fields to `settings`.
/// Unknown enum values are ignored; numeric values are clamped.
pub fn apply_indicator_customization_patch(settings: &mut PersistedSettings, patch: &Value) {
    let Some(obj) = patch.as_object() else {
        return;
    };
    if let Some(val) = obj.get("pinnedDisplayId") {
        if val.is_null() {
            settings.pinned_display_id = None;
        } else if let Some(id) = val.as_i64() {
            if id > 0 {
                settings.pinned_display_id = Some(id);
            }
        }
    }
    if let Some(raw) = obj.get("bottomPillLayout").and_then(Value::as_str) {
        if is_valid_bottom_pill_layout(raw) {
            settings.bottom_pill_layout = raw.to_string();
        }
    }
    if let Some(raw) = obj.get("glassOrbSize").and_then(Value::as_str) {
        if is_valid_glass_orb_size(raw) {
            settings.glass_orb_size = raw.to_string();
        }
    }
    if let Some(raw) = obj.get("glassOrbTint").and_then(Value::as_str) {
        if is_valid_glass_orb_tint(raw) {
            settings.glass_orb_tint = raw.to_string();
        }
    }
    if let Some(val) = obj.get("glassOrbOpacity").and_then(Value::as_f64) {
        if val.is_finite() {
            settings.glass_orb_opacity = clamp_orb_opacity(val);
        }
    }
    let pos_x = obj
        .get("glassOrbPositionX")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite());
    let pos_y = obj
        .get("glassOrbPositionY")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite());
    if pos_x.is_some() || pos_y.is_some() {
        if let Some(x) = pos_x {
            settings.glass_orb_position_x = clamp_unit(x, settings.glass_orb_position_x);
        }
        if let Some(y) = pos_y {
            settings.glass_orb_position_y = clamp_unit(y, settings.glass_orb_position_y);
        }
    }
}

/// Applies a `settings.update` JSON patch to `PersistedSettings`, matching
/// `WebUIBridge+SettingsAndMCP.swift:877-1037` validation rules.
pub fn apply_settings_patch_to(settings: &mut PersistedSettings, patch: &Value) {
    let Some(obj) = patch.as_object() else {
        return;
    };

    if let Some(v) = bool_field(obj, "showInDock") {
        settings.show_in_dock = v;
    }
    if let Some(v) = bool_field(obj, "launchAtLogin") {
        settings.launch_at_login = v;
    }
    if let Some(v) = bool_field(obj, "betaUpdates") {
        settings.beta_updates = v;
    }

    if let Some(raw) = str_field(obj, "dictationIndicatorStyle") {
        if is_valid_dictation_indicator_style(raw) {
            settings.dictation_indicator_style = raw.to_string();
            settings.dictation_at_bottom = raw == "bottomPill";
        }
    } else if let Some(v) = bool_field(obj, "dictationAtBottom") {
        settings.dictation_at_bottom = v;
        settings.dictation_indicator_style = if v {
            "bottomPill".to_string()
        } else {
            "notch".to_string()
        };
    }

    apply_indicator_customization_patch(settings, patch);

    if let Some(raw) = str_field(obj, "hotkeyTrigger") {
        if is_allowed_hotkey_trigger(raw) {
            settings.hotkey_trigger = raw.to_string();
            settings
                .hotkey_alternate_triggers
                .retain(|t| t != &settings.hotkey_trigger);
        }
    }
    if let Some(arr) = obj.get("hotkeyAlternateTriggers").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        seen.insert(settings.hotkey_trigger.clone());
        let mut resolved = Vec::new();
        for item in arr {
            if let Some(raw) = item.as_str() {
                if is_allowed_hotkey_trigger(raw) && seen.insert(raw.to_string()) {
                    resolved.push(raw.to_string());
                }
            }
        }
        settings.hotkey_alternate_triggers = resolved;
    }
    if let Some(raw) = str_field(obj, "hotkeyMode") {
        if matches!(raw, "hold" | "toggle") {
            settings.hotkey_mode = raw.to_string();
        }
    }
    if let Some(v) = bool_field(obj, "hotkeyHoldLockEnabled") {
        settings.hotkey_hold_lock_enabled = v;
    }
    if let Some(v) = bool_field(obj, "hotkeyDoubleTapLockEnabled") {
        settings.hotkey_double_tap_lock_enabled = v;
    }
    if let Some(v) = bool_field(obj, "liveTranscriptPreviewEnabled") {
        settings.live_transcript_preview_enabled = v;
    }
    if let Some(raw) = str_field(obj, "transcriptionLanguage") {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            settings.transcription_language = trimmed;
        }
    }
    if let Some(arr) = obj.get("primedLanguages").and_then(Value::as_array) {
        let raw_codes: Vec<String> = arr
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        settings.primed_languages = normalize_primed_languages(&raw_codes);
    }

    // Microphone selection precedence matches Swift:
    // microphoneSelection > inputDeviceUID > followSystemMicrophone
    if let Some(raw_sel) = str_field(obj, "microphoneSelection") {
        let trimmed = raw_sel.trim();
        match trimmed {
            "automatic" => {
                settings.microphone_selection = "automatic".to_string();
                settings.input_device_uid = None;
                settings.follow_system_microphone = false;
            }
            "systemDefault" => {
                settings.microphone_selection = "systemDefault".to_string();
                settings.input_device_uid = None;
                settings.follow_system_microphone = true;
            }
            other if !other.is_empty() => {
                settings.microphone_selection = other.to_string();
                settings.input_device_uid = Some(other.to_string());
                settings.follow_system_microphone = false;
            }
            _ => {}
        }
    } else if let Some(val) = obj.get("inputDeviceUID") {
        if val.is_null() {
            let explicit_follow = bool_field(obj, "followSystemMicrophone");
            if explicit_follow == Some(false) {
                settings.microphone_selection = "automatic".to_string();
                settings.follow_system_microphone = false;
            } else {
                settings.microphone_selection = "systemDefault".to_string();
                settings.follow_system_microphone = true;
            }
            settings.input_device_uid = None;
        } else if let Some(raw) = val.as_str() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                let explicit_follow = bool_field(obj, "followSystemMicrophone");
                if explicit_follow == Some(false) {
                    settings.microphone_selection = "automatic".to_string();
                    settings.follow_system_microphone = false;
                } else {
                    settings.microphone_selection = "systemDefault".to_string();
                    settings.follow_system_microphone = true;
                }
                settings.input_device_uid = None;
            } else {
                settings.microphone_selection = trimmed.to_string();
                settings.input_device_uid = Some(trimmed.to_string());
                settings.follow_system_microphone = false;
            }
        }
    } else if let Some(follow) = bool_field(obj, "followSystemMicrophone") {
        settings.follow_system_microphone = follow;
        if settings.input_device_uid.is_none() {
            settings.microphone_selection = if follow {
                "systemDefault".to_string()
            } else {
                "automatic".to_string()
            };
        }
    }

    if let Some(v) = bool_field(obj, "memoLiveTranscriptPreviewEnabled") {
        settings.memo_live_transcript_preview_enabled = v;
    }
    if let Some(v) = bool_field(obj, "saveAudioEnabled") {
        settings.save_audio_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingJoinPromptEnabled") {
        settings.meeting_join_prompt_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingAutoStartEnabled") {
        settings.meeting_auto_start_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingAutoStopEnabled") {
        settings.meeting_auto_stop_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingUseCalendarHints") {
        settings.meeting_use_calendar_hints = v;
    }
    if let Some(v) = bool_field(obj, "meetingUseSelectedMicrophone") {
        settings.meeting_use_selected_microphone = v;
    }
    if let Some(v) = bool_field(obj, "meetingSaveAudio") {
        settings.meeting_save_audio = v;
    }
    if let Some(raw) = str_field(obj, "meetingIndicatorStyle") {
        // Windows has one meeting indicator, the bar; "screenEdge" was the Mac's edge tab.
        if matches!(raw, "screenEdge" | "notch") {
            settings.meeting_indicator_style = MEETING_INDICATOR_STYLE.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "meetingDefaultTemplateID") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            settings.meeting_default_template_id = trimmed.to_string();
        }
    }
    if let Some(days) = obj.get("historyRetentionDays").and_then(Value::as_i64) {
        if days > 0 && days <= i32::MAX as i64 {
            settings.history_retention_days = days as i32;
        }
    }
    if let Some(v) = bool_field(obj, "notchHidden") {
        settings.notch_hidden = v;
    }
    if let Some(v) = bool_field(obj, "notchIdleVisible") {
        settings.notch_idle_visible = v;
    }
    if let Some(raw) = str_field(obj, "overlayMode") {
        if matches!(raw, "notch" | "panel") {
            settings.overlay_mode = raw.to_string();
        }
    }
    if let Some(v) = bool_field(obj, "recoverableDictationIssueNoticesEnabled") {
        settings.recoverable_dictation_issue_notices_enabled = v;
    }
    if let Some(hue) = obj.get("dictationOrbHue").and_then(Value::as_f64) {
        if hue.is_finite() {
            settings.dictation_orb_hue = hue.clamp(0.0, 1.0);
        }
    }
    if let Some(v) = bool_field(obj, "soundsEnabled") {
        settings.sounds_enabled = v;
    }
    if let Some(vol) = obj.get("soundsVolume").and_then(Value::as_f64) {
        if vol.is_finite() {
            settings.sounds_volume = vol.clamp(0.0, 1.0);
        }
    }
    if let Some(v) = bool_field(obj, "copyToClipboardEnabled") {
        settings.copy_to_clipboard_enabled = v;
    }
    if let Some(v) = bool_field(obj, "autoSendEnabled") {
        settings.auto_send_enabled = v;
    }
    if let Some(v) = bool_field(obj, "checkUpdates") {
        settings.check_updates = v;
    }
    if let Some(raw) = str_field(obj, "appTheme") {
        if matches!(raw, "system" | "light" | "dark") {
            settings.app_theme = raw.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "pasteDeliveryMode") {
        if matches!(raw, "auto" | "clipboard" | "direct_typing") {
            settings.paste_delivery_mode = raw.to_string();
        }
    }
    if let Some(v) = bool_field(obj, "pauseMediaWhileRecording") {
        settings.pause_media_while_recording = v;
    }
    if let Some(v) = bool_field(obj, "duckSystemAudioWhileRecording") {
        settings.duck_system_audio_while_recording = v;
    }
    if let Some(v) = bool_field(obj, "lowLatencyMode") {
        settings.low_latency_mode = v;
    }
    if let Some(v) = bool_field(obj, "hotMicEnabled") {
        settings.hot_mic_enabled = v;
    }
    if let Some(raw) = str_field(obj, "hotWord") {
        settings.hot_word = raw.to_string();
    }
    if let Some(v) = bool_field(obj, "autoPunctuationEnabled") {
        settings.auto_punctuation_enabled = v;
    }
    if let Some(v) = bool_field(obj, "removeFillersEnabled") {
        settings.remove_fillers_enabled = v;
    }
    if let Some(v) = bool_field(obj, "removeFalseStartsEnabled") {
        settings.remove_false_starts_enabled = v;
    }
    if let Some(v) = bool_field(obj, "itnEnabled") {
        settings.itn_enabled = v;
    }
    if let Some(v) = bool_field(obj, "bulletPointsEnabled") {
        settings.bullet_points_enabled = v;
    }
    if let Some(v) = bool_field(obj, "vocabularyBoostEnabled") {
        settings.vocabulary_boost_enabled = v;
    }
    if let Some(raw) = str_field(obj, "polishLevelChat") {
        if is_valid_polish_level(raw) {
            settings.polish_level_chat = raw.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "polishLevelEmail") {
        if is_valid_polish_level(raw) {
            settings.polish_level_email = raw.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "polishLevelOther") {
        if is_valid_polish_level(raw) {
            settings.polish_level_other = raw.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "dictationFinishingMode") {
        if matches!(raw, "fast" | "balanced" | "thorough") {
            settings.dictation_finishing_mode = raw.to_string();
        }
    }
    if let Some(v) = bool_field(obj, "selectionTransformEnabled") {
        settings.selection_transform_enabled = v;
    }
    if let Some(val) = obj.get("emailSignoffName") {
        if val.is_null() {
            settings.email_signoff_name = None;
        } else if let Some(raw) = val.as_str() {
            let trimmed = raw.trim();
            settings.email_signoff_name = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
    }
    if let Some(v) = bool_field(obj, "emailSignatureEnabled") {
        settings.email_signature_enabled = v;
    }
    if let Some(v) = bool_field(obj, "hipaaMode") {
        settings.hipaa_mode = v;
        if v {
            settings.cloud_personalization_examples_enabled = false;
            settings.extended_telemetry_enabled = false;
        }
    }
    if let Some(v) = bool_field(obj, "cloudPersonalizationExamplesEnabled") {
        settings.cloud_personalization_examples_enabled = v && !settings.hipaa_mode;
    }
    if let Some(v) = bool_field(obj, "meetingRecordingEnabled") {
        settings.meeting_recording_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingSummarizationEnabled") {
        settings.meeting_summarization_enabled = v;
    }
    if let Some(raw) = str_field(obj, "meetingSummaryStyle") {
        if matches!(raw, "standard" | "decisionsActions" | "detailedNotes") {
            settings.meeting_summary_style = raw.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "meetingEnhancementMode") {
        if matches!(raw, "local" | "automatic" | "cloud") {
            settings.meeting_enhancement_mode = raw.to_string();
        }
    }
    if let Some(v) = bool_field(obj, "meetingAutoOpenEnhancedNotes") {
        settings.meeting_auto_open_enhanced_notes = v;
    }
    if let Some(v) = bool_field(obj, "meetingVoiceprintLearningEnabled") {
        settings.meeting_voiceprint_learning_enabled = v;
    }
    if let Some(v) = bool_field(obj, "meetingWebhookEnabled") {
        settings.meeting_webhook_enabled = v;
    }
    if let Some(raw) = str_field(obj, "meetingWebhookURL") {
        settings.meeting_webhook_url = raw.to_string();
    }
    if let Some(v) = bool_field(obj, "peopleGravatarLookupEnabled") {
        settings.people_gravatar_lookup_enabled = v;
    }
    if let Some(v) = bool_field(obj, "contextMetadataEnabled") {
        settings.context_metadata_enabled = v;
    }
    if let Some(v) = bool_field(obj, "ambientContextEnabled") {
        settings.ambient_context_enabled = v;
    }
    if let Some(v) = bool_field(obj, "crashDiagnosticsEnabled") {
        settings.crash_diagnostics_enabled = v;
    }
    if let Some(v) = bool_field(obj, "analyticsEnabled") {
        settings.analytics_enabled = v;
        if !v {
            settings.extended_telemetry_enabled = false;
        }
    }
    // Unlike HIPAA mode, the choices it overrides are kept: turning it off brings them back.
    if let Some(v) = bool_field(obj, "localOnlyMode") {
        settings.local_only_mode = v;
    }
    let prev_smart_auto_stop = settings.labs_smart_auto_stop_enabled;
    if let Some(v) = bool_field(obj, "labsSmartAutoStopEnabled") {
        settings.labs_smart_auto_stop_enabled = v;
    }
    if let Some(v) = bool_field(obj, "extendedTelemetryEnabled") {
        settings.extended_telemetry_enabled =
            v && settings.analytics_enabled && !settings.hipaa_mode;
    } else if !prev_smart_auto_stop
        && settings.labs_smart_auto_stop_enabled
        && settings.analytics_enabled
        && !settings.hipaa_mode
        && !settings.extended_telemetry_enabled
    {
        settings.extended_telemetry_enabled = true;
    }
    if let Some(v) = bool_field(obj, "localAPIEnabled") {
        settings.local_api_enabled = v;
    }
    if let Some(v) = bool_field(obj, "autoLearnVocabularyEnabled") {
        settings.auto_learn_vocabulary_enabled = v;
    }
    if let Some(v) = bool_field(obj, "aiCommandsEnabled") {
        settings.ai_commands_enabled = v;
    }
    if let Some(raw) = str_field(obj, "aiCommandDefaultBotId") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            settings.ai_command_default_bot_id = trimmed.to_string();
        }
    }
    if let Some(raw) = str_field(obj, "aiCommandDefaultFolder") {
        settings.ai_command_default_folder = raw.trim().to_string();
    }
    if let Some(raw) = str_field(obj, "aiCommandReplyMode") {
        let trimmed = raw.trim();
        if matches!(trimmed, "adaptive" | "pill" | "openApp") {
            settings.ai_command_reply_mode = trimmed.to_string();
        }
    }
    if let Some(arr) = obj.get("aiCommandFolderBindings").and_then(Value::as_array) {
        let mut parsed = Vec::new();
        for entry in arr {
            let Some(map) = entry.as_object() else {
                continue;
            };
            let Some(folder_path) = map.get("folderPath").and_then(Value::as_str) else {
                continue;
            };
            let Some(bot_id) = map.get("botId").and_then(Value::as_str) else {
                continue;
            };
            let trimmed_folder = folder_path.trim();
            let trimmed_bot = bot_id.trim();
            if trimmed_folder.is_empty() || trimmed_bot.is_empty() {
                continue;
            }
            let id = map
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            parsed.push(AICommandFolderBinding {
                id,
                folder_path: trimmed_folder.to_string(),
                bot_id: trimmed_bot.to_string(),
            });
        }
        settings.ai_command_folder_bindings = parsed;
    }
    if let Some(arr) = obj.get("welcomeCardsDismissed").and_then(Value::as_array) {
        let raw_ids: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        settings.welcome_cards_dismissed = normalized_welcome_card_ids(&raw_ids);
    }
    if let Some(arr) = obj.get("sidebarHiddenShortcuts").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for val in arr {
            if let Some(raw) = val.as_str().map(str::trim).filter(|s| !s.is_empty() && *s != "all" && *s != "home") {
                if seen.insert(raw.to_string()) {
                    items.push(raw.to_string());
                }
            }
        }
        settings.sidebar_hidden_shortcuts = items;
    }
    if let Some(arr) = obj.get("sidebarCollapsedSections").and_then(Value::as_array) {
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for val in arr {
            if let Some(raw) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                if seen.insert(raw.to_string()) {
                    items.push(raw.to_string());
                }
            }
        }
        settings.sidebar_collapsed_sections = items;
    }

    settings.normalize();
}

/// Normalizes welcome card IDs: trimmed, non-empty, <= 40 chars, unique, max 32 entries.
pub fn normalized_welcome_card_ids(raw: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for value in raw {
        let id = value.trim();
        if id.is_empty() || id.chars().count() > 40 {
            continue;
        }
        if seen.insert(id.to_string()) {
            ids.push(id.to_string());
            if ids.len() == 32 {
                break;
            }
        }
    }
    ids
}

/// Normalizes up to 2 primed language codes: trimmed lowercase, excluding empty and "auto", deduplicated.
pub fn normalize_primed_languages(raw: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut langs = Vec::new();
    for item in raw {
        let code = item.trim().to_ascii_lowercase();
        if code.is_empty() || code == "auto" {
            continue;
        }
        if seen.insert(code.clone()) {
            langs.push(code);
            if langs.len() == 2 {
                break;
            }
        }
    }
    langs
}

fn bool_field(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    obj.get(key).and_then(Value::as_bool)
}

fn str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn clamp_orb_opacity(value: f64) -> f64 {
    if !value.is_finite() {
        return 1.0;
    }
    value.clamp(0.35, 1.0)
}

fn clamp_unit(value: f64, fallback: f64) -> f64 {
    if !value.is_finite() {
        return fallback;
    }
    value.clamp(0.0, 1.0)
}

/// The four styles offered. The edge slit, tray glyph, margin sliver, corner chamfer and window
/// pip are retired: a saved one becomes the pill in `normalize`.
fn is_valid_dictation_indicator_style(raw: &str) -> bool {
    matches!(
        raw,
        "notch" | "bottomPill" | "glassOrb" | "caretDot"
    )
}

fn is_valid_bottom_pill_layout(raw: &str) -> bool {
    // "minimal" is retired (two layouts: two lines or one); a saved one becomes "classic".
    matches!(raw, "compact" | "classic")
}

fn is_valid_glass_orb_size(raw: &str) -> bool {
    matches!(raw, "small" | "medium" | "large")
}

fn is_valid_glass_orb_tint(raw: &str) -> bool {
    matches!(
        raw,
        "clear" | "blue" | "violet" | "pink" | "amber" | "mint" | "graphite"
    )
}

fn is_valid_polish_level(raw: &str) -> bool {
    matches!(raw, "verbatim" | "clean" | "polished")
}

/// Validates global hotkey triggers (supports Windows triggers and macOS backup triggers).
pub fn is_allowed_hotkey_trigger(raw: &str) -> bool {
    if matches!(
        raw,
        "rightAlt"
            | "rightCtrl"
            | "rightShift"
            | "leftAlt"
            | "leftCtrl"
            | "ctrlShiftSpace"
            | "altSpace"
            | "winAlt"
            | "capsLock"
            | "f13"
            | "f14"
            | "f15"
            | "f16"
            | "fn"
            | "rightOption"
    ) {
        return true;
    }
    if let Some(code_str) = raw.strip_prefix("custom:") {
        return code_str.parse::<u16>().is_ok_and(|vk| can_be_trigger(vk as u32));
    }
    false
}

pub fn hotkey_trigger_display_name(raw: &str) -> String {
    match raw {
        "rightAlt" => "Alt direito".to_string(),
        "rightCtrl" => "Ctrl direito".to_string(),
        "rightShift" => "Shift direito".to_string(),
        "leftAlt" => "Alt esquerdo".to_string(),
        "leftCtrl" => "Ctrl esquerdo".to_string(),
        "ctrlShiftSpace" => "Ctrl + Shift + Espaço".to_string(),
        "altSpace" => "Alt + Espaço".to_string(),
        "winAlt" => "Win + Alt".to_string(),
        "capsLock" => "Caps Lock".to_string(),
        "f13" => "F13".to_string(),
        "f14" => "F14".to_string(),
        "f15" => "F15".to_string(),
        "f16" => "F16".to_string(),
        // Mac ids an older settings file may carry; on Windows both press Right Alt (hotkeys.rs).
        "fn" | "rightOption" => "Alt direito".to_string(),
        other => {
            match other.strip_prefix("custom:").map(|code| (code, code.parse::<u32>())) {
                // Not a key this app takes: the listener falls back to Right Alt (hotkeys.rs).
                Some((_, Ok(vk))) if !can_be_trigger(vk) => "Alt direito".to_string(),
                Some((_, Ok(vk))) => custom_key_name(vk),
                Some((code, _)) => format!("Tecla {code}"),
                None => other.to_string(),
            }
        }
    }
}

/// A key by its Windows code, as keyboards sold in Brazil and Windows itself call it.
fn custom_key_name(vk: u32) -> String {
    match vk {
        0x04 => "Mouse 3",
        0x05 => "Mouse 4",
        0x06 => "Mouse 5",
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x2D => "Insert",
        0x5D => "Tecla de menu",
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xA6 => "Voltar do navegador",
        0xA7 => "Avançar do navegador",
        0xA8 => "Atualizar do navegador",
        0xA9 => "Parar do navegador",
        0xAA => "Tecla de pesquisa",
        0xAB => "Tecla de favoritos",
        0xAC => "Tecla de página inicial",
        0xAD => "Tecla de mudo",
        0xAE => "Abaixar volume",
        0xAF => "Aumentar volume",
        0xB0 => "Próxima faixa",
        0xB1 => "Faixa anterior",
        0xB2 => "Parar mídia",
        0xB4 => "Tecla de e-mail",
        0xB5 => "Tecla de mídia",
        0xB6 => "Tecla de aplicativo 1",
        0xB7 => "Tecla de aplicativo 2",
        _ => return format!("Tecla {vk}"),
    }
    .to_string()
}

/// The name in the list of choices, with what helps to find the key in parentheses.
pub fn hotkey_trigger_option_name(raw: &str) -> String {
    let name = hotkey_trigger_display_name(raw);
    match raw {
        "rightAlt" => format!("{name} (Alt Gr)"),
        "custom:4" => format!("{name} (botão do meio)"),
        "custom:5" => format!("{name} (botão lateral, voltar)"),
        "custom:6" => format!("{name} (botão lateral, avançar)"),
        _ => name,
    }
}

pub fn hotkey_trigger_keycap_name(raw: &str) -> String {
    hotkey_trigger_display_name(raw)
}

/// The triggers offered by name; any other key is picked by pressing it (`hotkeys.capture`). Left
/// out because they get in the way on Windows: left Ctrl (Ctrl C, Ctrl click), left Alt (opens
/// the menu when let go, Alt Tab) and right Shift (held for 8 s it turns Filter Keys on). Whoever
/// already uses one keeps it, and sees it here.
pub fn hotkey_trigger_options(current: &str, alternates: &[String]) -> Vec<TriggerOption> {
    let mut presets =
        vec!["rightAlt", "rightCtrl", "ctrlShiftSpace", "custom:19", "custom:145", "custom:5", "custom:6"];
    for id in std::iter::once(current).chain(alternates.iter().map(String::as_str)) {
        if is_allowed_hotkey_trigger(id) && !presets.contains(&id) {
            presets.push(id);
        }
    }
    presets
        .into_iter()
        .map(|id| TriggerOption {
            id: id.to_string(),
            label: hotkey_trigger_option_name(id),
        })
        .collect()
}

fn hotkey_shortcuts_legend(
    mode: &str,
    trigger_keycap: &str,
    hold_lock_enabled: bool,
    double_tap_lock_enabled: bool,
    command_shortcut_enabled: bool,
) -> Vec<ShortcutLegendRow> {
    let mut rows = Vec::new();
    if mode == "toggle" {
        rows.push(ShortcutLegendRow {
            id: "dictate".to_string(),
            action: "Iniciar / parar o ditado".to_string(),
            prefix: Some("Aperte".to_string()),
            keys: vec![trigger_keycap.to_string()],
        });
    } else {
        rows.push(ShortcutLegendRow {
            id: "dictate".to_string(),
            action: "Segure para ditar".to_string(),
            prefix: Some("Segure".to_string()),
            keys: vec![trigger_keycap.to_string()],
        });
        if hold_lock_enabled {
            rows.push(ShortcutLegendRow {
                // The ids the WebUI looks for (TriggerKeyboard.tsx: lock-space, lock-double-tap).
                id: "lock-space".to_string(),
                action: "Travar mãos livres".to_string(),
                prefix: Some("Segure +".to_string()),
                keys: vec![trigger_keycap.to_string(), "Espaço".to_string()],
            });
        }
        if double_tap_lock_enabled {
            rows.push(ShortcutLegendRow {
                id: "lock-double-tap".to_string(),
                action: "Ligar ou desligar mãos livres".to_string(),
                prefix: Some("Toque duas vezes".to_string()),
                keys: vec![trigger_keycap.to_string()],
            });
        }
    }
    if command_shortcut_enabled {
        rows.push(ShortcutLegendRow {
            id: "command".to_string(),
            action: "Comando de voz".to_string(),
            prefix: Some("Segure".to_string()),
            keys: vec![trigger_keycap.to_string(), "Shift".to_string()],
        });
    }
    rows
}

// ---------------------------------------------------------------------------
// Windows DPAPI encryption / decryption
// ---------------------------------------------------------------------------

/// Encrypts `plaintext` for the current Windows user using DPAPI (`CryptProtectData`).
pub fn dpapi_encrypt(plaintext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    use windows::core::PCWSTR;

    let mut input_buf = plaintext.to_vec();
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input_buf.len())
            .map_err(|_| anyhow!("secret exceeds u32::MAX bytes"))?,
        pbData: if input_buf.is_empty() {
            std::ptr::null_mut()
        } else {
            input_buf.as_mut_ptr()
        },
    };
    let mut data_out = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &data_in,
            PCWSTR::null(),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
        .map_err(|e| anyhow!("CryptProtectData failed: {e}"))?;
    }

    let result = if data_out.pbData.is_null() || data_out.cbData == 0 {
        Vec::new()
    } else {
        unsafe {
            let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
            let out = slice.to_vec();
            let _ = LocalFree(Some(HLOCAL(data_out.pbData.cast())));
            out
        }
    };

    Ok(result)
}

/// Decrypts a DPAPI blob produced by [`dpapi_encrypt`] using `CryptUnprotectData`.
pub fn dpapi_decrypt(ciphertext: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let mut input_buf = ciphertext.to_vec();
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input_buf.len())
            .map_err(|_| anyhow!("ciphertext exceeds u32::MAX bytes"))?,
        pbData: if input_buf.is_empty() {
            std::ptr::null_mut()
        } else {
            input_buf.as_mut_ptr()
        },
    };
    let mut data_out = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &data_in,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
        .map_err(|e| anyhow!("CryptUnprotectData failed: {e}"))?;
    }

    let result = if data_out.pbData.is_null() || data_out.cbData == 0 {
        Vec::new()
    } else {
        unsafe {
            let slice = std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize);
            let out = slice.to_vec();
            let _ = LocalFree(Some(HLOCAL(data_out.pbData.cast())));
            out
        }
    };

    Ok(result)
}

// ---------------------------------------------------------------------------
// Windows Registry Run key (Launch at Login)
// ---------------------------------------------------------------------------

/// Registers or unregisters Entrelinhas under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_launch_at_login(enabled: bool, exe_path: Option<&Path>) -> Result<()> {
    set_launch_at_login_in_subkey(
        WINDOWS_RUN_SUBKEY,
        WINDOWS_RUN_VALUE_NAME,
        enabled,
        exe_path,
    )
}

/// Returns `true` if `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` has `"Entrelinhas"`.
pub fn is_launch_at_login_enabled() -> bool {
    is_launch_at_login_enabled_in_subkey(WINDOWS_RUN_SUBKEY, WINDOWS_RUN_VALUE_NAME)
}

/// Testable helper that writes/deletes a Run value under an arbitrary `HKCU` subkey.
pub fn set_launch_at_login_in_subkey(
    subkey: &str,
    value_name: &str,
    enabled: bool,
    exe_path: Option<&Path>,
) -> Result<()> {
    use winreg::HKCU;

    let (key, _) = HKCU
        .create_subkey(subkey)
        .with_context(|| format!("não foi possível abrir ou criar HKCU\\{subkey}"))?;

    if enabled {
        let resolved: PathBuf = match exe_path {
            Some(p) => p.to_path_buf(),
            None => std::env::current_exe().context("não foi possível localizar o executável atual")?,
        };
        let command = format!("\"{}\"", resolved.display());
        key.set_value(value_name, &command)
            .with_context(|| format!("não foi possível gravar HKCU\\{subkey}\\{value_name}"))?;
    } else {
        match key.delete_value(value_name) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("não foi possível excluir HKCU\\{subkey}\\{value_name}"));
            }
        }
    }
    Ok(())
}

/// Testable helper checking whether `value_name` exists and is non-empty under `HKCU\<subkey>`.
pub fn is_launch_at_login_enabled_in_subkey(subkey: &str, value_name: &str) -> bool {
    use winreg::HKCU;
    let Ok(key) = HKCU.open_subkey(subkey) else {
        return false;
    };
    match key.get_value::<String, _>(value_name) {
        Ok(val) => !val.trim().is_empty(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_default_template_becomes_automatic_once() {
        let dir = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(dir.path());
        paths.ensure_dirs().unwrap();
        fs::write(paths.settings_file(), r#"{"meetingDefaultTemplateId":"topics"}"#).unwrap();
        let settings = SettingsManager::load(paths.clone()).unwrap();
        assert_eq!(settings.snapshot().meeting_default_template_id, "auto");
        // Picked on purpose from now on, it stays.
        settings.apply_settings_patch(&serde_json::json!({ "meetingDefaultTemplateID": "topics" })).unwrap();
        let again = SettingsManager::load(paths).unwrap();
        assert_eq!(again.snapshot().meeting_default_template_id, "topics");
    }
    use serde_json::json;
    use tempfile::TempDir;

    #[test]
    fn meetings_always_show_the_bar() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        paths.ensure_dirs().unwrap();
        assert_eq!(SettingsManager::load(paths.clone()).unwrap().snapshot().meeting_indicator_style, "notch");
        // Someone who had picked the screen edge gets the bar, and asking for it again changes nothing.
        fs::write(paths.settings_file(), r#"{"meetingIndicatorStyle":"screenEdge"}"#).unwrap();
        let mgr = SettingsManager::load(paths.clone()).unwrap();
        assert_eq!(mgr.snapshot().meeting_indicator_style, "notch");
        mgr.apply_settings_patch(&json!({ "meetingIndicatorStyle": "screenEdge" })).unwrap();
        assert_eq!(SettingsManager::load(paths).unwrap().snapshot().meeting_indicator_style, "notch");
    }

    #[test]
    fn files_with_removed_mac_settings_still_load() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        paths.ensure_dirs().unwrap();
        // Keys from the macOS app that Windows never used (Apple Notes backup, trial flag).
        fs::write(
            paths.settings_file(),
            r#"{"appleNotesSyncEnabled":true,"hasUsedTrial":true,"historyRetentionDays":30}"#,
        )
        .unwrap();
        let mgr = SettingsManager::load(paths.clone()).unwrap();
        assert!(mgr.load_problem().is_none());
        assert_eq!(mgr.snapshot().history_retention_days, 30);
        // The next save drops them.
        mgr.update(|s| s.launch_at_login = false).unwrap();
        let saved = fs::read_to_string(paths.settings_file()).unwrap();
        assert!(!saved.contains("appleNotesSyncEnabled"));
        assert!(!saved.contains("hasUsedTrial"));
    }

    #[test]
    fn screen_context_is_off_on_new_installs_and_kept_on_existing_ones() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let mgr = SettingsManager::load(paths.clone()).unwrap();
        assert!(!mgr.snapshot().ambient_context_enabled);

        mgr.apply_settings_patch(&json!({ "ambientContextEnabled": true })).unwrap();
        mgr.apply_settings_patch(&json!({ "launchAtLogin": true })).unwrap();
        assert!(SettingsManager::load(paths).unwrap().snapshot().ambient_context_enabled);
    }

    #[test]
    fn settings_persistence_and_full_settings_camel_case_contract() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let mgr = SettingsManager::load(paths.clone()).unwrap();

        mgr.apply_settings_patch(&json!({
            "showInDock": false,
            "launchAtLogin": true,
            "betaUpdates": true,
            "dictationIndicatorStyle": "glassOrb",
            "bottomPillLayout": "compact",
            "glassOrbSize": "large",
            "glassOrbTint": "violet",
            "glassOrbOpacity": 0.1,
            "glassOrbPositionX": 1.8,
            "glassOrbPositionY": -0.5,
            "hotkeyTrigger": "rightCtrl",
            "hotkeyAlternateTriggers": ["rightCtrl", "f13", "invalid_key", "f13"],
            "hotkeyMode": "toggle",
            "transcriptionLanguage": "en",
            "primedLanguages": ["auto", " EN ", "de", "en", "fr"],
            "microphoneSelection": "mic-usb-1",
            "meetingDefaultTemplateID": "standup",
            "meetingWebhookURL": "https://hooks.example.com/resonant",
            "meetingWebhookSecret": "super-secret-hmac-key",
            "localAPIEnabled": true,
            "aiCommandDefaultBotId": "codex",
            "aiCommandFolderBindings": [
                {"folderPath": "D:\\Code\\app", "botId": "claude-code"},
                {"folderPath": "  ", "botId": "ignored"}
            ],
            "welcomeCardsDismissed": [" home ", "home", "vault", ""],
            "sidebarHiddenShortcuts": ["command", "command", "home"],
            "historyRetentionDays": 30,
            "hipaaMode": true,
            "cloudPersonalizationExamplesEnabled": true,
            "pinnedDisplayId": 12345
        }))
        .unwrap();

        // Reload from disk to verify atomic persistence & zero plaintext secrets.
        let raw_json = fs::read_to_string(paths.settings_file()).unwrap();
        assert!(!raw_json.contains("super-secret-hmac-key"));

        let reloaded = SettingsManager::load(paths).unwrap();
        let snap = reloaded.snapshot();
        assert_eq!(snap.pinned_display_id, Some(12345));
        assert!(!snap.show_in_dock);
        assert!(snap.launch_at_login);
        assert!(snap.beta_updates);
        assert_eq!(snap.dictation_indicator_style, "glassOrb");
        assert!(!snap.dictation_at_bottom);
        assert_eq!(snap.bottom_pill_layout, "compact");
        assert_eq!(snap.glass_orb_size, "large");
        assert_eq!(snap.glass_orb_tint, "violet");
        assert!((snap.glass_orb_opacity - 0.35).abs() < 1e-9);
        assert!((snap.glass_orb_position_x - 1.0).abs() < 1e-9);
        assert!((snap.glass_orb_position_y - 0.0).abs() < 1e-9);
        assert_eq!(snap.hotkey_trigger, "rightCtrl");
        assert_eq!(snap.hotkey_alternate_triggers, vec!["f13"]);
        assert_eq!(snap.hotkey_mode, "toggle");
        assert_eq!(snap.input_device_uid.as_deref(), Some("mic-usb-1"));
        assert_eq!(snap.meeting_default_template_id, "standup");
        assert_eq!(snap.meeting_webhook_url, "https://hooks.example.com/resonant");
        assert!(snap.local_api_enabled);
        assert_eq!(snap.ai_command_default_bot_id, "codex");
        assert_eq!(snap.ai_command_folder_bindings.len(), 1);
        assert_eq!(snap.primed_languages, vec!["en", "de"]);
        assert_eq!(snap.welcome_cards_dismissed, vec!["home", "vault"]);
        assert_eq!(snap.sidebar_hidden_shortcuts, vec!["command"]);
        assert!(snap.duck_system_audio_while_recording);
        assert_eq!(snap.history_retention_days, 30);
        // HIPAA mode forces cloud personalization off
        assert!(snap.hipaa_mode);
        assert!(snap.cloud_blocked());
        assert!(!snap.cloud_personalization_examples_enabled);

        let full = reloaded.full_settings(&FullSettingsRuntimeContext {
            available_displays: vec![DisplayOption {
                id: 12345,
                name: "Studio Display".to_string(),
                is_primary: true,
            }],
            total_words: 150,
            local_api_port: 19222,
            local_api_running: true,
            ..Default::default()
        });
        let full_val = serde_json::to_value(&full).unwrap();
        let obj = full_val.as_object().unwrap();
        assert!(obj.contains_key("inputDeviceUID"));
        assert!(obj.contains_key("meetingDefaultTemplateID"));
        assert!(obj.contains_key("microphonePriorityUIDs"));
        assert!(obj.contains_key("meetingWebhookURL"));
        assert!(obj.contains_key("localAPIEnabled"));
        assert!(obj.contains_key("localAPIPort"));
        assert!(obj.contains_key("localAPIRunning"));
        assert!(obj.contains_key("aiCommandDefaultBotId"));
        assert_eq!(obj["pinnedDisplayId"], json!(12345));
        assert_eq!(
            obj["availableDisplays"],
            json!([{"id": 12345, "name": "Studio Display", "isPrimary": true}])
        );
        assert_eq!(obj["meetingWebhookSecret"], json!("super-secret-hmac-key"));
        assert_eq!(obj["currentLevelName"], json!("Falante"));
        assert_eq!(obj["currentLevelNumber"], json!(2));

        // Null clears pinnedDisplayId; booleans and non-positive numbers are ignored.
        reloaded
            .apply_settings_patch(&json!({"pinnedDisplayId": true}))
            .unwrap();
        assert_eq!(reloaded.snapshot().pinned_display_id, Some(12345));
        reloaded
            .apply_settings_patch(&json!({"pinnedDisplayId": -1}))
            .unwrap();
        assert_eq!(reloaded.snapshot().pinned_display_id, Some(12345));
        reloaded
            .apply_settings_patch(&json!({"pinnedDisplayId": null}))
            .unwrap();
        assert_eq!(reloaded.snapshot().pinned_display_id, None);
    }

    #[test]
    fn dpapi_secret_roundtrip_and_key_hint() {
        let tmp = TempDir::new().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        let mgr = SettingsManager::load(paths.clone()).unwrap();

        assert_eq!(mgr.get_secret("anthropicApiKey").unwrap(), None);
        mgr.set_secret("anthropicApiKey", "sk-ant-api03-1234567890abcdef")
            .unwrap();

        let disk_bytes = fs::read(paths.secret_file("anthropicApiKey").unwrap()).unwrap();
        let disk_str = String::from_utf8_lossy(&disk_bytes);
        assert!(!disk_str.contains("sk-ant-api03"));

        assert_eq!(
            mgr.get_secret("anthropicApiKey").unwrap().as_deref(),
            Some("sk-ant-api03-1234567890abcdef")
        );
        assert_eq!(
            mgr.secret_key_hint("anthropicApiKey").as_deref(),
            Some("sk-a…cdef")
        );
        assert_eq!(key_hint("short").as_deref(), Some("••••"));
        assert_eq!(key_hint("   "), None);

        mgr.delete_secret("anthropicApiKey").unwrap();
        assert_eq!(mgr.get_secret("anthropicApiKey").unwrap(), None);
    }

    #[test]
    fn registry_run_helper_roundtrip_on_isolated_test_subkey() {
        let test_subkey = format!(
            r"Software\ResonantTest\RunTest_{}",
            Uuid::new_v4().simple()
        );
        let exe = PathBuf::from(r"C:\Program Files\Entrelinhas\entrelinhas.exe");

        assert!(!is_launch_at_login_enabled_in_subkey(
            &test_subkey,
            WINDOWS_RUN_VALUE_NAME
        ));
        set_launch_at_login_in_subkey(&test_subkey, WINDOWS_RUN_VALUE_NAME, true, Some(&exe))
            .unwrap();
        assert!(is_launch_at_login_enabled_in_subkey(
            &test_subkey,
            WINDOWS_RUN_VALUE_NAME
        ));
        set_launch_at_login_in_subkey(&test_subkey, WINDOWS_RUN_VALUE_NAME, false, None).unwrap();
        assert!(!is_launch_at_login_enabled_in_subkey(
            &test_subkey,
            WINDOWS_RUN_VALUE_NAME
        ));

        // Clean up temporary test subkey.
        let _ = winreg::HKCU.delete_subkey_all(&test_subkey);
    }

    #[test]
    fn unreadable_settings_come_back_from_the_last_good_copy_or_locked_down() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path());
        paths.ensure_dirs().unwrap();
        let mgr = SettingsManager::load(paths.clone()).unwrap();
        mgr.update(|s| s.history_retention_days = 30).unwrap();
        // The copy follows every save, not only each launch: a change made since opening is kept.
        mgr.update(|s| s.hotkey_trigger = "f23".into()).unwrap();
        fs::write(paths.settings_file(), b"{ broken").unwrap();
        let back = SettingsManager::load(paths.clone()).unwrap();
        assert!(back.load_problem().is_some());
        assert_eq!(back.snapshot().history_retention_days, 30, "the last good copy");
        assert_eq!(back.snapshot().hotkey_trigger, "f23", "as it was last saved");
        assert!(!back.snapshot().local_only_mode);
        // No copy at all: defaults, with nothing sent to the cloud.
        fs::remove_file(paths.settings_file().with_extension("json.bak")).unwrap();
        fs::write(paths.settings_file(), b"{ broken").unwrap();
        let locked = SettingsManager::load(paths.clone()).unwrap();
        assert!(locked.snapshot().local_only_mode);
        // Written back: the next reader agrees.
        assert!(SettingsManager::load(paths).unwrap().snapshot().local_only_mode);
    }

    #[test]
    fn local_only_mode_overrides_choices_without_losing_them() {
        let mut s = PersistedSettings::default();
        let patch = |s: &mut PersistedSettings, v: serde_json::Value| apply_settings_patch_to(s, &v);
        assert!(!s.cloud_blocked(), "off unless picked");
        s.cloud_personalization_examples_enabled = true;
        s.meeting_webhook_enabled = true;
        s.meeting_webhook_url = "https://exemplo.com/ata".into();
        assert!(s.meeting_webhook_allowed());

        patch(&mut s, serde_json::json!({ "localOnlyMode": true }));
        s.normalize();
        assert!(s.cloud_blocked());
        assert!(!s.effective_cloud_personalization_examples_enabled());
        assert!(!s.meeting_webhook_allowed());
        s.meeting_webhook_url = "http://127.0.0.1:5678/ata".into();
        assert!(s.meeting_webhook_allowed(), "a server on this computer is local");

        patch(&mut s, serde_json::json!({ "localOnlyMode": false }));
        assert!(s.effective_cloud_personalization_examples_enabled());
    }
}
