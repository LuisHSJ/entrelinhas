use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use crate::ai::{
    AIBYOKProvider, AIEngineConfig, AIEngineService, AIProcessingMode, AITaskKind,
    LocalAIProviderPreset,
};
use crate::analytics::{build_props, AnalyticsManager, AnalyticsSanitizer};
use crate::api::http_server::{start_local_api_server, LocalApiConfig, LocalApiHandle};
use crate::api::mcp_manager::MCPManager;
use crate::archive::ArchiveWriter;
use crate::audio::{
    enumerate_capture_devices, play_cue, resolve_microphone_routing, toggle_media_play_pause,
    AudioCaptureSession, AudioCueKind, AudioInputDevice, CaptureConfig, CaptureLevelSnapshot,
    LoopbackConfig, MeetingLevels, MeetingLoopbackSession, MicLevelMonitor, MicrophoneRoutingResult,
    MicrophoneSelection, SystemAudioDucker,
};
use crate::commands::pairing::{CommandCallbackCoordinator, CommandPairingPayload};
use crate::commands::stream::{normalize_step_note, CommandStreamEvent};
use crate::commands::{
    command_webhook_headers_secret_name, command_webhook_secret_name, is_valid_webhook_id,
    resolve_command_route, validate_webhook_url, CommandExecutionContext, CommandLaunchOutcome,
    CommandWebhookSender,
};
use crate::db::{
    ActionItem, AmbientSnapshotRecord, Bookmark, CorrectionEventRecord, DataStore, DictationRecord,
    MeetingRecord, MemoRecord, Person, WebhookDeliveryDTO,
};
use crate::importers::AudioFormat;
use crate::meetings::{
    detect_running_meeting, inspect_tracked_app_audio_activity, parse_transcript_markdown,
    AskResult, CalendarProvider, CompanionMode, CompanionState, ExtractedActionItem,
    LocalMeetingNoteSynthesizer, LocalMeetingQAEngine, MeetingAskRecipe, MeetingAskTemplateStore,
    MeetingPhase, MeetingQAContext, MeetingRecorderState, MeetingSummaryStyle, MeetingTemplate,
    MeetingTemplateStore, MeetingTranscriptLine, MicSummary, SectionKind, SynthesizedNotes,
    TrackedAppAudioActivity, WebhookDispatcher,
};
use crate::memory::{MemoryIndexManager, MemoryStatusDTO};
use crate::models::{
    dictation_model_catalog, dictation_model_spec, format_model_size,
    is_dictation_model_downloaded, is_meeting_backend_downloaded, is_speaker_model_downloaded,
    meeting_backend_catalog, meeting_backend_spec, speaker_model_catalog, speaker_model_spec,
    DictationModelDTO, DownloadCancelToken, DownloadPhase, ExecutionBackend, LocalDiarizer,
    LocalSttEngine, MeetingModelDTO, ModelDownloader, ModelsSnapshot, PreloadReservation,
    SpeakerModelDTO, VoiceEnrollmentManager, VoiceProfileStatusDTO, DEFAULT_MEETING_BACKEND_ID,
};
use crate::paths::AppPaths;
use crate::settings::{
    hotkey_trigger_display_name, hotkey_trigger_keycap_name, hotkey_trigger_options,
    FullSettings, FullSettingsRuntimeContext, MicOption, SettingsManager, TemplateOption,
    SECRET_MEETING_WEBHOOK,
};
use crate::text_processing::{
    ContextEntity, ContextEntityKind, ContextPacket, DictionaryCorrectionSnapshot,
    PostProcessingConfiguration, PostProcessor, SelectionTransformSupport, SmartLink,
    TranscriptTokenTiming,
};
use crate::ui::tray::TrayVisualState;
use crate::win32::context::{
    active_caret_point, active_window_rect, capture_active_window_context, ActiveWindowContext,
    AmbientCollectorHandle, IndicatorPoint, IndicatorRect,
};
use crate::win32::hotkeys::{
    CaptureTriggerAction, CaptureTriggerConfig, HotkeyListenerHandle, HotkeyMode, HotkeyTrigger,
};
use crate::win32::paste::{
    copy_to_clipboard, deliver_text, extract_post_paste_corrections, PasteDeliveryMode,
};
use crate::win32::shell::send_windows_toast;

pub const SECRET_BYOK_API_KEY: &str = "aiByokApiKey";
pub const SECRET_LOCAL_AI_API_KEY: &str = "localAiApiKey";
/// The AI's suggested meeting name, tidied: first line, no quotes or trailing period, and only if
/// it is a short name rather than a sentence.
pub fn meeting_title_from_ai(said: &str) -> Option<String> {
    let line = said.lines().map(str::trim).find(|l| !l.is_empty())?;
    let t = line
        .trim_start_matches(|c: char| c == '#' || c.is_whitespace())
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | '*' | '`'))
        .trim_end_matches('.')
        .trim();
    let words = t.split_whitespace().count();
    (1..=10).contains(&words).then(|| t.chars().take(80).collect())
}

/// What became of a command said over a selection (`rewrite_selection_with_ai`).
enum SelectionRewrite {
    Done(String),
    NotACommand,
    Failed(String),
}

/// The longest a dictation or a memo records before it stops by itself (and says so).
const DICTATION_MAX_SECS: f64 = 600.0;
const MEMO_MAX_SECS: f64 = 1800.0;

/// Start of a meeting's notes engine when its AI failed and the built-in notes stand in; the
/// reason follows. The meeting screen shows it as a warning above the ata.
pub const AI_NOTES_FAILED: &str = "Mecanismo local embutido — a IA não escreveu esta ata: ";
/// Why the AI's notes are missing when the user stopped them (follows `AI_NOTES_FAILED`).
pub const NOTES_STOPPED: &str = "você parou a IA; a ata pode ser refeita depois";

/// The meeting model that suits this computer: the big one is too slow without a graphics card.
fn suited_meeting_backend(card: crate::ai::local::Graphics) -> &'static str {
    if card == crate::ai::local::Graphics::None {
        crate::models::LIGHT_MEETING_BACKEND_ID
    } else {
        DEFAULT_MEETING_BACKEND_ID
    }
}

/// Waits until the user asks to stop the notes being written.
async fn stop_asked(cancelled: &std::sync::atomic::AtomicBool) {
    while !cancelled.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Surface {
    Main,
    Companion,
    Onboarding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceTarget {
    All,
    One(Surface),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorMicOption {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorModelTransferState {
    pub model_name: String,
    pub status_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    pub is_loading: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndicatorVisualState {
    pub kind: String,
    pub style: String,
    pub state: String,
    pub level: f64,
    pub hue: f64,
    pub bottom_pill_layout: String,
    pub glass_orb_size: String,
    pub glass_orb_tint: String,
    pub glass_orb_opacity: f64,
    pub glass_orb_position_x: f64,
    pub glass_orb_position_y: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caret: Option<IndicatorPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_rect: Option<IndicatorRect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    /// Meeting pill: the person silenced the mic with the pill's button (`muted` also covers a
    /// dictation and the mic being muted in Windows).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_muted_by_hand: Option<bool>,
    /// Meeting pill: the input device itself is muted in Windows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_muted_in_windows: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    /// Seconds before a meeting stops on its own, while that countdown runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_stop_seconds: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkey_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hotkey_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processing_stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_action_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_action_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_fallback: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_unavailable_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_selection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_mics: Option<Vec<IndicatorMicOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_learn_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_learn_duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paste_hint_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notch_idle_visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_transfer: Option<IndicatorModelTransferState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_agent_preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_step_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_step_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_reply_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_reply_is_long: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_run_id: Option<String>,
}

impl Default for IndicatorVisualState {
    fn default() -> Self {
        Self {
            kind: "dictation".to_string(),
            style: "bottomPill".to_string(),
            state: "idle".to_string(),
            level: 0.0,
            hue: 0.60,
            bottom_pill_layout: "classic".to_string(),
            glass_orb_size: "medium".to_string(),
            glass_orb_tint: "clear".to_string(),
            glass_orb_opacity: 0.88,
            glass_orb_position_x: 0.5,
            glass_orb_position_y: 0.0,
            preview_text: None,
            error_message: None,
            caret: None,
            window_rect: None,
            phase: None,
            title: None,
            duration_seconds: None,
            muted: None,
            mic_muted_by_hand: None,
            mic_muted_in_windows: None,
            paused: None,
            auto_stop_seconds: None,
            spoken: None,
            written: None,
            count: None,
            text: None,
            mode: None,
            locked: None,
            elapsed_seconds: None,
            hotkey_label: None,
            hotkey_mode: None,
            processing_stage: None,
            done_text: None,
            error_title: None,
            error_action_label: None,
            error_action_kind: None,
            mic_name: None,
            mic_fallback: None,
            mic_unavailable_name: None,
            mic_selection: None,
            available_mics: None,
            word_learn_kind: None,
            word_learn_duration_ms: None,
            paste_hint_kind: None,
            notch_idle_visible: None,
            model_transfer: None,
            command_agent_name: None,
            command_agent_preset: None,
            command_step_note: None,
            command_step_count: None,
            command_reply_text: None,
            command_reply_is_long: None,
            command_item_id: None,
            command_run_id: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum HostEvent {
    Push {
        target: SurfaceTarget,
        generation: Option<u64>,
        name: String,
        payload: Value,
    },
    SyncGeneration(u64),
    IndicatorUpdate(IndicatorVisualState),
    TrayState(TrayVisualState),
    RefreshTrayMenu,
    RefreshIndicator,
    SetSkipTaskbar(bool),
    SystemThemeChanged(bool),
    ShowMain {
        route: Option<Value>,
    },
    ShowMainBackground {
        route: Option<Value>,
    },
    ShowOnboarding,
    CloseWindow(Surface),
    CloseWindowIfGeneration {
        surface: Surface,
        generation: u64,
    },
    DragWindow(Surface),
    ZoomWindow(Surface),
    SetCompanionMode(String),
    OpenSettingsAudio,
    /// Show or hide the subtitle bar.
    CaptionsVisible(bool),
    /// What the subtitle bar shows (its JSON state).
    CaptionsUpdate(Value),
    /// Save a page as a PDF.
    SavePdf(crate::ui::pdf::PdfRequest),
    Quit,
}

pub type HostSink = Arc<dyn Fn(HostEvent) + Send + Sync>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadStatus {
    pub progress: f64,
    pub status_text: Option<String>,
    pub error: Option<String>,
    #[serde(skip)]
    pub phase: DownloadPhase,
}

#[derive(Default)]
pub struct DownloadTrackingState {
    pub dictation_active: HashMap<String, DownloadCancelToken>,
    pub dictation_status: HashMap<String, DownloadStatus>,
    pub dictation_loading: Option<(String, indicator_policy::ModelPreparationSource)>,
    pub dictation_loading_attempt: Option<u64>,
    pub dictation_source: HashMap<String, indicator_policy::ModelPreparationSource>,
    pub meeting_active: HashMap<String, DownloadCancelToken>,
    pub meeting_status: HashMap<String, DownloadStatus>,
    pub speaker_active: HashMap<String, DownloadCancelToken>,
    pub speaker_status: HashMap<String, DownloadStatus>,
    pub errors: HashMap<String, String>,
}

impl DownloadTrackingState {
    /// Clears in-flight loading metadata for any model other than `keep_model_id`
    /// and returns its attempt ID so callers can cancel it in `LocalSttEngine`.
    fn cancel_other_loading(&mut self, keep_model_id: &str) -> Option<u64> {
        let other_id = self
            .dictation_loading
            .as_ref()
            .filter(|(cur, _)| cur != keep_model_id)
            .map(|(cur, _)| cur.clone())?;
        self.dictation_loading = None;
        let attempt_id = self.dictation_loading_attempt.take();
        self.dictation_source.remove(&other_id);
        if let Some(st) = self.dictation_status.get_mut(&other_id) {
            if st.status_text.as_deref() == Some(onboarding_gate::LOADING_MODEL_STATUS) {
                st.status_text = None;
            }
        }
        attempt_id
    }

    fn set_dictation_loading_state(
        &mut self,
        model_id: &str,
        source: indicator_policy::ModelPreparationSource,
        attempt_id: u64,
    ) {
        self.dictation_loading = Some((model_id.to_string(), source));
        self.dictation_loading_attempt = Some(attempt_id);
        self.dictation_source.insert(model_id.to_string(), source);
        self.dictation_status.insert(
            model_id.to_string(),
            DownloadStatus {
                progress: 1.0,
                status_text: Some(onboarding_gate::LOADING_MODEL_STATUS.to_string()),
                error: None,
                phase: DownloadPhase::Finalizing,
            },
        );
    }

    fn clear_dictation_ready_state(&mut self, model_id: &str) {
        if self
            .dictation_loading
            .as_ref()
            .is_some_and(|(cur, _)| cur == model_id)
        {
            self.dictation_loading = None;
            self.dictation_loading_attempt = None;
        }
        self.dictation_source.remove(model_id);
        self.dictation_status.insert(
            model_id.to_string(),
            DownloadStatus {
                progress: 1.0,
                status_text: None,
                error: None,
                phase: DownloadPhase::Finalizing,
            },
        );
    }

    fn record_dictation_load_error(&mut self, model_id: &str, msg: String) {
        if self
            .dictation_loading
            .as_ref()
            .is_some_and(|(cur, _)| cur == model_id)
        {
            self.dictation_loading = None;
            self.dictation_loading_attempt = None;
        }
        self.dictation_source.remove(model_id);
        self.dictation_status.insert(
            model_id.to_string(),
            DownloadStatus {
                progress: 1.0,
                status_text: None,
                error: Some(msg),
                phase: DownloadPhase::Finalizing,
            },
        );
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DownloadPreloadPlan {
    Skip,
    AlreadyLoaded,
    Run {
        attempt_id: u64,
        prefer_gpu: Option<bool>,
    },
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
enum SpawnPreloadPlan {
    StaleSelection,
    AlreadyActiveOrLoading,
    AlreadyLoaded,
    Run {
        attempt_id: u64,
        prefer_gpu: Option<bool>,
    },
    Failed(String),
}

pub struct DictationRuntimeState {
    pub phase: String, // "idle" | "starting" | "recording" | "transcribing" | "error"
    pub is_recording: bool,
    pub capture_generation: u64,
    pub session_id: Option<String>,
    pub mode: String, // "dictation" | "command" | "memo"
    pub locked: bool,
    pub started_at_iso: Option<String>,
    pub started_instant: Option<Instant>,
    pub active_mic_name: Option<String>,
    pub mic_fallback: bool,
    pub mic_unavailable_name: Option<String>,
    pub available_mics: Vec<IndicatorMicOption>,
    pub session: Option<AudioCaptureSession>,
    pub ducker: Option<SystemAudioDucker>,
    pub target_context: Option<ActiveWindowContext>,
    pub target_caret: Option<IndicatorPoint>,
    pub target_window_rect: Option<IndicatorRect>,
    pub last_live_text: Option<String>,
}

impl Default for DictationRuntimeState {
    fn default() -> Self {
        Self {
            phase: "idle".to_string(),
            is_recording: false,
            capture_generation: 0,
            session_id: None,
            mode: "dictation".to_string(),
            locked: false,
            started_at_iso: None,
            started_instant: None,
            active_mic_name: None,
            mic_fallback: false,
            mic_unavailable_name: None,
            available_mics: Vec::new(),
            session: None,
            ducker: None,
            target_context: None,
            target_caret: None,
            target_window_rect: None,
            last_live_text: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct OnboardingRuntimeState {
    pub accessibility_prompt_fired: bool,
    pub input_monitoring_prompt_fired: bool,
    pub practice_outcome: Option<String>,
    pub practice_preview: Option<String>,
    pub delivered_app_name: Option<String>,
    pub failed_attempts: usize,
    pub last_failure_was_mic_start: bool,
    /// Why the practice was skipped, recorded when the user takes the escape hatch.
    pub skip_reason: Option<String>,
    pub is_finishing_capture: bool,
    /// `onboarding_gate::SKIP_DELAY` has passed since the practice step appeared.
    pub skip_delay_elapsed: bool,
    /// Bumped whenever the practice timer is armed or cancelled, so a stale
    /// timer never flips `skip_delay_elapsed` for a newer visit.
    pub practice_timer_generation: u64,
    /// The AI-tools switch's starting value. `None` on a first run (on, as on
    /// macOS); a reopened onboarding starts from what the user had.
    pub agent_access_default: Option<bool>,
}

impl Default for OnboardingRuntimeState {
    fn default() -> Self {
        Self {
            accessibility_prompt_fired: false,
            input_monitoring_prompt_fired: false,
            practice_outcome: None,
            practice_preview: None,
            delivered_app_name: None,
            failed_attempts: 0,
            last_failure_was_mic_start: false,
            skip_reason: None,
            is_finishing_capture: false,
            skip_delay_elapsed: false,
            practice_timer_generation: 0,
            agent_access_default: None,
        }
    }
}

/// The practice step's rules, mirroring `OnboardingPracticeGate` on macOS
/// (Sources/Entrelinhas/Features/Onboarding/OnboardingPracticePolicy.swift).
/// Pure functions so the gate is unit-tested without a window or a mic.
pub mod onboarding_gate {
    use std::time::Duration;

    use super::ExecutionBackend;

    pub const FAILED_ATTEMPTS_BEFORE_SKIP: usize = 2;
    pub const SKIP_DELAY: Duration = Duration::from_secs(30);
    pub const LOADING_MODEL_STATUS: &str = "Carregando o modelo…";
    pub const MODEL_LOAD_TIMEOUT: Duration = Duration::from_secs(240);

    pub(crate) async fn preload_model_with_timeout<F>(
        timeout: Duration,
        display_name: &str,
        op: F,
    ) -> std::result::Result<ExecutionBackend, (&'static str, String)>
    where
        F: FnOnce() -> super::Result<ExecutionBackend> + Send + 'static,
    {
        let handle = tokio::task::spawn_blocking(op);
        match tokio::time::timeout(timeout, handle).await {
            Ok(Ok(Ok(backend))) => Ok(backend),
            Ok(Ok(Err(err))) => {
                let msg = err.to_string();
                let kind = super::AnalyticsSanitizer::classify_model_error_kind(&msg);
                Err((kind, msg))
            }
            Ok(Err(join_err)) => Err(("load_failed", join_err.to_string())),
            Err(_) => Err((
                "load_timed_out",
                format!("{display_name} está demorando demais para carregar. Tente de novo."),
            )),
        }
    }

    /// Continue unlocks once the practice resolved: a real transcript, an
    /// earlier dictation on this device, or an explicit skip.
    pub fn can_continue_practice(outcome: Option<&str>) -> bool {
        outcome.is_some()
    }

    /// The reason "Skip for now" is on offer, or `None` while it stays hidden.
    /// Precedence: model error, then repeated failed attempts, then the timer.
    pub fn skip_reason(
        outcome: Option<&str>,
        model_error: bool,
        failed_attempts: usize,
        skip_delay_elapsed: bool,
    ) -> Option<&'static str> {
        if outcome.is_some() {
            return None;
        }
        if model_error {
            return Some("model_error");
        }
        if failed_attempts >= FAILED_ATTEMPTS_BEFORE_SKIP {
            return Some("attempt_failed");
        }
        if skip_delay_elapsed {
            return Some("timeout");
        }
        None
    }

    /// The mic picker stays available while the practice is unresolved.
    pub fn shows_microphone_picker(outcome: Option<&str>) -> bool {
        outcome.is_none()
    }

    /// Ready only when the files are on disk and nothing is still downloading,
    /// loading or failed, so the first key press can never hit a cold model.
    pub fn model_ready(
        downloaded: bool,
        is_downloading: bool,
        status_text: Option<&str>,
        error: Option<&str>,
    ) -> bool {
        downloaded
            && !is_downloading
            && status_text != Some(LOADING_MODEL_STATUS)
            && error.is_none()
    }

    /// The microphone value the onboarding `<select>` expects: one of its
    /// option values ("automatic", "systemDefault" or a device UID).
    pub fn selected_mic(
        input_device_uid: Option<&str>,
        follow_system_microphone: bool,
        microphone_selection: &str,
    ) -> String {
        if let Some(uid) = input_device_uid.filter(|v| !v.is_empty()) {
            return uid.to_string();
        }
        if follow_system_microphone {
            return "systemDefault".to_string();
        }
        match microphone_selection.trim() {
            "" => "automatic".to_string(),
            other => other.to_string(),
        }
    }

    /// Where the "Allow AI coding tools" switch starts: on for a first run,
    /// the user's current choice when onboarding is reopened.
    pub fn agent_access_default(reopened_with: Option<bool>) -> bool {
        reopened_with.unwrap_or(true)
    }

    pub fn step_index(step: &str) -> usize {
        match step {
            "permissions" => 1,
            "local" => 2,
            "practice" => 3,
            "done" => 4,
            _ => 0,
        }
    }
}

/// Pure presentation, launch-readiness, and model-transfer resolution rules
/// matching macOS `AppState.isOverlayReadyForPresentation` and
/// `IndicatorModelTransferResolver`.
pub mod indicator_policy {
    use std::time::{Duration, Instant};

    use super::IndicatorModelTransferState;
    use crate::models::DownloadPhase;

    pub const TRANSFER_REFRESH_INTERVAL: Duration = Duration::from_millis(200);

    /// Caret-anchored styles need the caret or active window rect, which is only
    /// known after the UIA context capture. Showing them before that would draw
    /// the dot at a fallback spot and then jump, so they skip the instant show.
    pub fn shows_instant_trigger_overlay(style: &str) -> bool {
        !matches!(style, "caretDot" | "windowCornerPip")
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum ModelPreparationState {
        Idle,
        Downloading(f64),
        Loading,
        Ready,
        Failed,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ModelPreparationSource {
        AppLaunch,
        OnboardingPrefetch,
        OnboardingDownload,
        Settings,
        Dictation,
    }

    impl ModelPreparationSource {
        pub fn as_analytics_str(self) -> &'static str {
            match self {
                Self::AppLaunch => "app_launch",
                Self::OnboardingPrefetch => "onboarding_prefetch",
                Self::OnboardingDownload => "onboarding_download",
                Self::Settings => "settings",
                Self::Dictation => "dictation_start",
            }
        }
    }

    /// Mirrors macOS `AppState.isOverlayReadyForPresentation`.
    pub fn is_overlay_ready(
        has_loaded_local_model: bool,
        active_model_loaded: bool,
        has_user_triggered_overlay: bool,
    ) -> bool {
        has_loaded_local_model || active_model_loaded || has_user_triggered_overlay
    }

    /// Determines whether the indicator overlay window should be shown on Windows.
    /// Active states and transient cards always show; idle overlays wait until
    /// `overlay_ready` unless an active model transfer is in progress.
    pub fn should_show_indicator(
        kind: &str,
        state: &str,
        style: &str,
        notch_hidden: bool,
        notch_idle_visible: bool,
        overlay_ready: bool,
        has_model_transfer: bool,
    ) -> bool {
        match kind {
            "hidden" => false,
            "meeting" | "wordLearn" | "pasteHint" | "commandReply" | "interpret" => true,
            _ => {
                if state != "idle" {
                    return true;
                }
                if has_model_transfer {
                    return !(style == "notch" && notch_hidden);
                }
                if !overlay_ready || notch_hidden {
                    return false;
                }
                style == "glassOrb" || (style == "bottomPill" && notch_idle_visible)
            }
        }
    }

    /// Guards delayed transient auto-dismiss timers against dismissing newer
    /// overlays (such as an immediate recording pill replacing an error).
    pub fn should_auto_dismiss_transient(
        current_epoch: u64,
        scheduled_epoch: u64,
        dictation_phase: &str,
    ) -> bool {
        current_epoch == scheduled_epoch && dictation_phase == "idle"
    }

    /// Strips a trailing `(Beta)` suffix and trims whitespace, matching
    /// Swift `DictationModelDownloadGuidance.cleanModelName`.
    pub fn clean_model_name(display_name: Option<&str>) -> Option<String> {
        let raw = display_name?.trim();
        if raw.is_empty() {
            return None;
        }
        let lower = raw.to_ascii_lowercase();
        let stripped = if lower.ends_with("(beta)") {
            raw[..raw.len() - "(beta)".len()].trim()
        } else {
            raw
        };
        if stripped.is_empty() {
            None
        } else {
            Some(stripped.to_string())
        }
    }

    fn clamp01(v: f64) -> f64 {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Resolves the idle indicator's active model download or loading state,
    /// mirroring macOS `IndicatorModelTransferResolver.resolve`.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_model_transfer(
        onboarding_completed: bool,
        active_model_display_name: Option<&str>,
        preparation_state: ModelPreparationState,
        is_downloading: bool,
        download_progress: f64,
        download_phase: DownloadPhase,
        active_preparation_source: Option<ModelPreparationSource>,
        meeting_download_display_name: Option<&str>,
        meeting_download_progress: f64,
    ) -> Option<IndicatorModelTransferState> {
        if onboarding_completed {
            let clean_name = clean_model_name(active_model_display_name)
                .unwrap_or_else(|| "Modelo de fala".to_string());
            match preparation_state {
                ModelPreparationState::Downloading(state_progress) => {
                    let resolved_progress = clamp01(state_progress).max(clamp01(download_progress));
                    let detail_text = match download_phase {
                        DownloadPhase::Preparing => Some("Conectando…".to_string()),
                        DownloadPhase::Downloading => None,
                        DownloadPhase::Finalizing => Some("Preparando os arquivos…".to_string()),
                    };
                    return Some(IndicatorModelTransferState {
                        model_name: clean_name.clone(),
                        status_text: format!("Baixando {clean_name}…"),
                        detail_text,
                        progress: Some(resolved_progress),
                        is_loading: false,
                    });
                }
                ModelPreparationState::Loading => {
                    let should_show_loading = !matches!(
                        active_preparation_source,
                        Some(
                            ModelPreparationSource::AppLaunch
                                | ModelPreparationSource::OnboardingPrefetch
                        )
                    );
                    if should_show_loading {
                        return Some(IndicatorModelTransferState {
                            model_name: clean_name.clone(),
                            status_text: format!("Carregando {clean_name}…"),
                            detail_text: None,
                            progress: None,
                            is_loading: true,
                        });
                    }
                }
                ModelPreparationState::Idle
                | ModelPreparationState::Ready
                | ModelPreparationState::Failed => {
                    if is_downloading {
                        let resolved_progress = clamp01(download_progress);
                        return Some(IndicatorModelTransferState {
                            model_name: clean_name.clone(),
                            status_text: format!("Baixando {clean_name}…"),
                            detail_text: (download_phase == DownloadPhase::Preparing)
                                .then(|| "Conectando…".to_string()),
                            progress: Some(resolved_progress),
                            is_loading: false,
                        });
                    }
                }
            }
        }

        if let Some(meeting_name) = meeting_download_display_name {
            let clean_name = clean_model_name(Some(meeting_name))
                .unwrap_or_else(|| meeting_name.to_string());
            let resolved_progress = clamp01(meeting_download_progress);
            return Some(IndicatorModelTransferState {
                model_name: clean_name.clone(),
                status_text: format!("Baixando {clean_name}…"),
                detail_text: None,
                progress: Some(resolved_progress),
                is_loading: false,
            });
        }

        None
    }

    /// Throttles model download indicator refreshes to at most a few per second,
    /// while always emitting phase transitions and completion.
    pub fn should_emit_transfer_refresh(
        last_emit: Option<Instant>,
        last_phase: Option<DownloadPhase>,
        now: Instant,
        phase: DownloadPhase,
        fraction: f64,
        min_interval: Duration,
    ) -> bool {
        if last_emit.is_none() || last_phase != Some(phase) || fraction >= 1.0 {
            return true;
        }
        last_emit.is_some_and(|t| now.saturating_duration_since(t) >= min_interval)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingSnapshotDTO {
    pub step: String,
    pub step_index: usize,
    pub total_steps: usize,
    pub trigger_key: String,
    pub trigger_key_label: String,
    pub trigger_short_name: String,
    pub hotkey_mode: String,
    pub trigger_options: Vec<crate::settings::TriggerOption>,
    pub fn_fallback_reason: Option<String>,
    pub selected_mic: String,
    pub available_mics: Vec<MicOption>,
    pub permissions: OnboardingPermissionsDTO,
    pub model: OnboardingModelDTO,
    pub is_recording: bool,
    pub is_finishing_capture: bool,
    pub practice_outcome: Option<String>,
    pub practice_preview: Option<String>,
    pub delivered_app_name: Option<String>,
    pub failed_attempts: usize,
    pub last_failure_was_microphone_start: bool,
    pub skip_reason: Option<String>,
    pub can_continue_practice: bool,
    pub shows_microphone_picker: bool,
    pub detected_agent_clients: Vec<String>,
    pub agent_access_enabled: bool,
    /// The 100% local mode, picked in the "local" step.
    pub local_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingPermissionsDTO {
    pub microphone: bool,
    pub microphone_not_determined: bool,
    pub accessibility: bool,
    pub accessibility_prompt_fired: bool,
    pub input_monitoring: bool,
    pub input_monitoring_prompt_fired: bool,
    pub all_granted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingModelDTO {
    pub id: String,
    pub display_name: String,
    pub ready: bool,
    pub is_downloading: bool,
    pub progress: f64,
    pub status_text: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliTranscriptionReport {
    pub raw_text: String,
    pub processed_text: String,
    pub model_id: String,
    pub backend: String,
    pub duration_seconds: f64,
    pub word_count: usize,
    pub saved_id: Option<String>,
}

pub struct AppState {
    pub paths: AppPaths,
    pub settings: SettingsManager,
    pub store: DataStore,
    pub archive: ArchiveWriter,
    pub memory: MemoryIndexManager,
    pub template_store: RwLock<MeetingTemplateStore>,
    pub ask_template_store: RwLock<MeetingAskTemplateStore>,
    pub enhancing_meeting_ids: Mutex<HashSet<String>>,
    pub calendar: CalendarProvider,
    pub webhooks: WebhookDispatcher,
    pub command_webhooks: CommandWebhookSender,
    pub command_pairing: Arc<CommandCallbackCoordinator>,
    pub active_command_run: Mutex<Option<ActiveCommandRunState>>,
    pub last_command_reply: Mutex<Option<(String, String)>>,
    pub mcp_manager: MCPManager,
    pub local_api: Mutex<Option<LocalApiHandle>>,

    pub downloader: ModelDownloader,
    pub stt: LocalSttEngine,
    pub diarizer: LocalDiarizer,
    pub voice_enrollment: VoiceEnrollmentManager,
    pub mic_monitor: Mutex<MicLevelMonitor>,
    pub hotkey_handle: Mutex<Option<HotkeyListenerHandle>>,
    pub ambient_handle: Mutex<Option<AmbientCollectorHandle>>,
    pub stt_lock: Mutex<()>,

    pub host_sink: RwLock<Option<HostSink>>,
    pub generation: AtomicU64,
    pub dictation: Mutex<DictationRuntimeState>,
    pub meeting: Mutex<MeetingRecorderState>,
    pub meeting_loopback: Mutex<Option<MeetingLoopbackSession>>,
    /// Who holds the meeting's mic silent: the pill's mic button and/or a dictation.
    pub meeting_mic_mute: crate::meetings::mic_mute::MeetingMicMute,
    /// Soniox hearing the meeting being recorded (see `meetings::live`).
    pub meeting_live: Mutex<Option<crate::meetings::live::LiveTranscriber>>,
    /// Live subtitles: the running session and what the bar and settings show.
    pub captions: Mutex<crate::captions::control::CaptionsRuntime>,
    /// Simultaneous interpretation: the press being held and what settings show.
    pub interpret: Mutex<crate::interpret::InterpretRuntime>,
    pub auto_stop_shadow: Mutex<WindowsAutoStopShadowTracker>,
    pub companion: Mutex<CompanionState>,
    pub onboarding: Mutex<OnboardingRuntimeState>,
    pub downloads: Mutex<DownloadTrackingState>,
    pub dismissed_meeting_keys: Mutex<Vec<String>>,
    pub voice_enroll_push_running: AtomicBool,
    pub has_loaded_local_model: AtomicBool,
    pub has_user_triggered_overlay: AtomicBool,
    pub dictation_waiting_stt: AtomicBool,
    pub pending_main_route: Mutex<Option<Value>>,
    pub indicator_epoch: AtomicU64,
    pub indicator_showing_transient: AtomicBool,
    /// Set once the background housekeeping started at launch has finished.
    pub startup_housekeeping_done: AtomicBool,
    /// What the last look for a newer version found.
    pub update: Mutex<crate::updates::UpdateState>,

    pub analytics: Arc<AnalyticsManager>,
    pub tokio_rt: tokio::runtime::Handle,
}

struct FinalizableMeetingJob {
    id: String,
    title: String,
    app_name: Option<String>,
    started_at: String,
    ended_at: String,
    fallback_secs: f64,
    user_notes: String,
    bookmarks_vec: Vec<crate::meetings::MeetingBookmark>,
    event_id: Option<String>,
    detect_url: Option<String>,
    retry_mixed: Option<Vec<f32>>,
    retry_wav: Option<std::path::PathBuf>,
    loopback: Option<MeetingLoopbackSession>,
    room_mode: bool,
    /// The interpreter's sentences, added to the transcript.
    interpreted: Vec<crate::meetings::recorder::MeetingUtterance>,
    /// Soniox hearing the meeting live; its lines are the transcript unless it broke.
    live: Option<crate::meetings::live::LiveTranscriber>,
}

pub const WINDOWS_EXTENDED_SILENCE_SECS: f64 = 900.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAutoStopSource {
    WindowGone,
    TrackedAppAudioEnded,
    ExtendedSilence,
}

impl WindowsAutoStopSource {
    pub fn reason_str(self) -> &'static str {
        match self {
            Self::WindowGone => "window_gone",
            Self::TrackedAppAudioEnded => "tracked_app_audio_ended",
            Self::ExtendedSilence => "extended_silence",
        }
    }

    pub fn countdown_secs(self) -> i64 {
        match self {
            Self::WindowGone => 15,
            Self::TrackedAppAudioEnded => 30,
            Self::ExtendedSilence => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAutoStopDecision {
    NoChange,
    ClearPending,
    ArmWindowGone,
    ArmTrackedAppAudioEnded,
    ArmExtendedSilence,
    TriggerStop,
}

#[derive(Debug, Clone, Copy)]
pub struct WindowsAutoStopInput {
    pub auto_stop_enabled: bool,
    pub is_paused: bool,
    pub suppress_auto_stop: bool,
    pub room_mode: bool,
    pub smart_auto_stop_enabled: bool,
    pub has_tracked_app: bool,
    pub app_detected: bool,
    pub tracked_app_mic_active: Option<bool>,
    pub tracked_app_output_active: Option<bool>,
    pub pending_deadline_reached: bool,
    pub pending_source: Option<WindowsAutoStopSource>,
    pub system_silent_secs: f64,
    pub mic_silent_secs: f64,
    pub any_audio_silent_secs: f64,
    pub elapsed_secs: f64,
}

pub fn evaluate_windows_auto_stop_v2(input: WindowsAutoStopInput) -> WindowsAutoStopDecision {
    if !input.auto_stop_enabled || input.is_paused || input.suppress_auto_stop {
        return if input.pending_source.is_some() {
            WindowsAutoStopDecision::ClearPending
        } else {
            WindowsAutoStopDecision::NoChange
        };
    }

    if input.room_mode {
        if let Some(src) = input.pending_source {
            if src != WindowsAutoStopSource::ExtendedSilence || input.any_audio_silent_secs < 5.0 {
                return WindowsAutoStopDecision::ClearPending;
            }
            if input.pending_deadline_reached {
                return WindowsAutoStopDecision::TriggerStop;
            }
            return WindowsAutoStopDecision::NoChange;
        }
        if input.elapsed_secs >= WINDOWS_EXTENDED_SILENCE_SECS
            && input.any_audio_silent_secs >= WINDOWS_EXTENDED_SILENCE_SECS
        {
            return WindowsAutoStopDecision::ArmExtendedSilence;
        }
        return WindowsAutoStopDecision::NoChange;
    }

    if let Some(src) = input.pending_source {
        let active_audio_resumed = match src {
            WindowsAutoStopSource::WindowGone => {
                input.app_detected
                    || input.any_audio_silent_secs < 5.0
                    || (input.smart_auto_stop_enabled && input.tracked_app_mic_active == Some(true))
            }
            WindowsAutoStopSource::TrackedAppAudioEnded => {
                input.app_detected
                    || input.tracked_app_mic_active == Some(true)
                    || input.tracked_app_output_active == Some(true)
                    || input.mic_silent_secs < 5.0
            }
            WindowsAutoStopSource::ExtendedSilence => {
                if input.smart_auto_stop_enabled
                    && input.has_tracked_app
                    && input.tracked_app_mic_active == Some(false)
                    && input.tracked_app_output_active == Some(false)
                {
                    input.mic_silent_secs < 5.0
                } else {
                    input.any_audio_silent_secs < 5.0
                }
            }
        };
        if active_audio_resumed {
            return WindowsAutoStopDecision::ClearPending;
        }
        if input.pending_deadline_reached {
            return WindowsAutoStopDecision::TriggerStop;
        }
        return WindowsAutoStopDecision::NoChange;
    }

    if input.smart_auto_stop_enabled
        && input.has_tracked_app
        && !input.app_detected
        && input.tracked_app_mic_active == Some(false)
        && input.tracked_app_output_active == Some(false)
        && input.mic_silent_secs >= 30.0
    {
        return WindowsAutoStopDecision::ArmTrackedAppAudioEnded;
    }

    if input.has_tracked_app
        && !input.app_detected
        && input.any_audio_silent_secs >= 20.0
        && (!input.smart_auto_stop_enabled || input.tracked_app_mic_active != Some(true))
    {
        return WindowsAutoStopDecision::ArmWindowGone;
    }

    let extended_silence_triggered = input.elapsed_secs >= WINDOWS_EXTENDED_SILENCE_SECS
        && (input.any_audio_silent_secs >= WINDOWS_EXTENDED_SILENCE_SECS
            || (input.smart_auto_stop_enabled
                && input.has_tracked_app
                && input.tracked_app_mic_active == Some(false)
                && input.tracked_app_output_active == Some(false)
                && input.mic_silent_secs >= WINDOWS_EXTENDED_SILENCE_SECS));
    if extended_silence_triggered {
        return WindowsAutoStopDecision::ArmExtendedSilence;
    }

    WindowsAutoStopDecision::NoChange
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_windows_auto_stop(
    auto_stop_enabled: bool,
    is_paused: bool,
    suppress_auto_stop: bool,
    has_tracked_app: bool,
    app_detected: bool,
    pending_deadline_reached: bool,
    pending_source: Option<WindowsAutoStopSource>,
    system_silent_secs: f64,
    any_audio_silent_secs: f64,
    elapsed_secs: f64,
) -> WindowsAutoStopDecision {
    evaluate_windows_auto_stop_v2(WindowsAutoStopInput {
        auto_stop_enabled,
        is_paused,
        suppress_auto_stop,
        room_mode: false,
        smart_auto_stop_enabled: false,
        has_tracked_app,
        app_detected,
        tracked_app_mic_active: None,
        tracked_app_output_active: None,
        pending_deadline_reached,
        pending_source,
        system_silent_secs,
        mic_silent_secs: any_audio_silent_secs,
        any_audio_silent_secs,
        elapsed_secs,
    })
}

/// Runs Smart Auto-Stop v2 silently while `labs_smart_auto_stop_enabled` is false
/// so shadow telemetry measures lead time and speech after a hypothetical stop.
#[derive(Debug, Default)]
pub struct WindowsAutoStopShadowTracker {
    room_mode: bool,
    pending_source: Option<WindowsAutoStopSource>,
    pending_deadline: Option<chrono::DateTime<chrono::Utc>>,
    first_would_stop_at: Option<Instant>,
    first_would_stop_reason: Option<WindowsAutoStopSource>,
    first_app_name: Option<String>,
    first_mic_active: Option<bool>,
    first_output_active: Option<bool>,
    speech_after_would_stop: bool,
    speech_events_after_would_stop: u32,
    last_speech_age_secs: Option<f64>,
}

impl WindowsAutoStopShadowTracker {
    pub fn reset(&mut self, room_mode: bool) {
        *self = Self {
            room_mode,
            ..Self::default()
        };
    }

    pub fn evaluate(
        &mut self,
        input: WindowsAutoStopInput,
        app_name: Option<&str>,
    ) {
        self.evaluate_at(input, app_name, Instant::now(), Utc::now());
    }

    pub fn evaluate_at(
        &mut self,
        mut input: WindowsAutoStopInput,
        app_name: Option<&str>,
        now_instant: Instant,
        now_utc: chrono::DateTime<chrono::Utc>,
    ) {
        if let Some(stopped_at) = self.first_would_stop_at {
            let since_would_stop = now_instant
                .saturating_duration_since(stopped_at)
                .as_secs_f64();
            let audible_age = if input.has_tracked_app
                && !self.room_mode
                && input.tracked_app_mic_active == Some(false)
                && input.tracked_app_output_active == Some(false)
            {
                input.mic_silent_secs
            } else {
                input.any_audio_silent_secs
            };
            if since_would_stop >= 2.0 && audible_age + 2.0 < since_would_stop {
                let is_new_event = self
                    .last_speech_age_secs
                    .map(|prev| audible_age + 1.0 < prev)
                    .unwrap_or(true);
                if is_new_event {
                    self.speech_after_would_stop = true;
                    self.speech_events_after_would_stop =
                        self.speech_events_after_would_stop.saturating_add(1);
                }
                self.last_speech_age_secs = Some(audible_age);
            } else if since_would_stop >= 2.0 {
                self.last_speech_age_secs = Some(audible_age);
            }
            return;
        }

        input.smart_auto_stop_enabled = true;
        input.room_mode = self.room_mode;
        input.pending_source = self.pending_source;
        input.pending_deadline_reached = self.pending_deadline.is_some_and(|d| now_utc >= d);

        match evaluate_windows_auto_stop_v2(input) {
            WindowsAutoStopDecision::ClearPending => {
                self.pending_source = None;
                self.pending_deadline = None;
            }
            WindowsAutoStopDecision::ArmWindowGone => {
                self.pending_source = Some(WindowsAutoStopSource::WindowGone);
                self.pending_deadline = Some(
                    now_utc + chrono::Duration::seconds(WindowsAutoStopSource::WindowGone.countdown_secs()),
                );
            }
            WindowsAutoStopDecision::ArmTrackedAppAudioEnded => {
                self.pending_source = Some(WindowsAutoStopSource::TrackedAppAudioEnded);
                self.pending_deadline = Some(
                    now_utc
                        + chrono::Duration::seconds(
                            WindowsAutoStopSource::TrackedAppAudioEnded.countdown_secs(),
                        ),
                );
            }
            WindowsAutoStopDecision::ArmExtendedSilence => {
                self.pending_source = Some(WindowsAutoStopSource::ExtendedSilence);
                self.pending_deadline = Some(
                    now_utc
                        + chrono::Duration::seconds(
                            WindowsAutoStopSource::ExtendedSilence.countdown_secs(),
                        ),
                );
            }
            WindowsAutoStopDecision::TriggerStop => {
                self.first_would_stop_at = Some(now_instant);
                self.first_would_stop_reason = self.pending_source;
                self.first_app_name = app_name.map(String::from);
                self.first_mic_active = input.tracked_app_mic_active;
                self.first_output_active = input.tracked_app_output_active;
                self.pending_source = None;
                self.pending_deadline = None;
            }
            WindowsAutoStopDecision::NoChange => {}
        }
    }

    pub fn finalize_props(
        &self,
        stopped_at: Instant,
        duration_secs: f64,
        fallback_app_name: Option<&str>,
        actual_stop_was_auto: bool,
    ) -> serde_json::Map<String, Value> {
        let resolved_app = self
            .first_app_name
            .as_deref()
            .or(fallback_app_name)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown");

        let mut props = serde_json::Map::new();
        props.insert("schema_version".to_string(), json!(1));
        props.insert(
            "would_have_stopped".to_string(),
            json!(self.first_would_stop_at.is_some()),
        );
        props.insert(
            "would_stop_reason".to_string(),
            json!(
                self.first_would_stop_reason
                    .map(|r| r.reason_str())
                    .unwrap_or("none")
            ),
        );
        props.insert("actual_stop_was_auto".to_string(), json!(actual_stop_was_auto));
        props.insert("app_name".to_string(), json!(resolved_app));
        props.insert("is_room_mode".to_string(), json!(self.room_mode));
        props.insert(
            "speech_after_would_stop".to_string(),
            json!(self.speech_after_would_stop),
        );
        props.insert(
            "speech_events_after_would_stop".to_string(),
            json!(self.speech_events_after_would_stop),
        );
        props.insert(
            "recording_duration_seconds".to_string(),
            json!(duration_secs.max(0.0).round() as u64),
        );
        if let Some(would_at) = self.first_would_stop_at {
            let lead = stopped_at
                .saturating_duration_since(would_at)
                .as_secs_f64()
                .round() as u64;
            props.insert("lead_time_seconds".to_string(), json!(lead));
        }
        if let Some(mic_active) = self.first_mic_active {
            props.insert("tracked_app_mic_active".to_string(), json!(mic_active));
        }
        if let Some(output_active) = self.first_output_active {
            props.insert("tracked_app_output_active".to_string(), json!(output_active));
        }
        props
    }
}

pub struct ActiveCommandRunState {
    pub run_id: String,
    pub cancel_tx: tokio::sync::watch::Sender<bool>,
}

impl AppState {
    /// Initializes `AppState` rooted at `paths`.
    pub fn new(paths: AppPaths, tokio_rt: tokio::runtime::Handle) -> Result<Arc<Self>> {
        paths.ensure_dirs().context("ensure Entrelinhas app dirs")?;
        let settings = SettingsManager::load(paths.clone()).context("load settings")?;
        let store = DataStore::open(&paths.db_path).context("open SQLite datastore")?;
        let _ = crate::organization::ensure_built_in_folders(&store);

        let archive = ArchiveWriter::new(paths.clone());
        let _ = archive.ensure_dirs();
        let memory = MemoryIndexManager::new(&paths.data_root, &paths.db_path);

        let template_store =
            MeetingTemplateStore::load_from(paths.data_root.join("meeting_templates.json"));
        let ask_template_store =
            MeetingAskTemplateStore::load_from(paths.data_root.join("ask_templates.json"));
        let calendar = CalendarProvider::new(paths.data_root.join("calendars"));
        let _ = calendar.ensure_dir();

        let webhooks = WebhookDispatcher::default();
        let command_webhooks = CommandWebhookSender::default();
        let command_pairing = Arc::new(CommandCallbackCoordinator::new(paths.user_dir.clone()));
        let mcp_manager = MCPManager::for_current_exe();

        let downloader =
            ModelDownloader::new(paths.models_dir.clone()).context("init model downloader")?;
        let stt = LocalSttEngine::new(paths.models_dir.clone());
        let diarizer = LocalDiarizer::new(paths.models_dir.clone());
        let voice_enrollment = VoiceEnrollmentManager::new(paths.voiceprints_dir.clone());
        let analytics = AnalyticsManager::new(&paths.data_root, tokio_rt.clone());

        let state = Arc::new(Self {
            paths,
            settings,
            store,
            archive,
            memory,
            template_store: RwLock::new(template_store),
            ask_template_store: RwLock::new(ask_template_store),
            enhancing_meeting_ids: Mutex::new(HashSet::new()),
            calendar,
            webhooks,
            command_webhooks,
            command_pairing,
            active_command_run: Mutex::new(None),
            last_command_reply: Mutex::new(None),
            mcp_manager,
            local_api: Mutex::new(None),
            downloader,
            stt,
            diarizer,
            voice_enrollment,
            mic_monitor: Mutex::new(MicLevelMonitor::new()),
            hotkey_handle: Mutex::new(None),
            ambient_handle: Mutex::new(None),
            stt_lock: Mutex::new(()),
            host_sink: RwLock::new(None),
            generation: AtomicU64::new(1),
            dictation: Mutex::new(DictationRuntimeState::default()),
            meeting: Mutex::new(MeetingRecorderState::default()),
            meeting_loopback: Mutex::new(None),
            meeting_mic_mute: Default::default(),
            meeting_live: Mutex::new(None),
            captions: Mutex::new(Default::default()),
            interpret: Mutex::new(Default::default()),
            auto_stop_shadow: Mutex::new(WindowsAutoStopShadowTracker::default()),
            companion: Mutex::new(CompanionState::default()),
            onboarding: Mutex::new(OnboardingRuntimeState::default()),
            downloads: Mutex::new(DownloadTrackingState::default()),
            dismissed_meeting_keys: Mutex::new(Vec::new()),
            voice_enroll_push_running: AtomicBool::new(false),
            has_loaded_local_model: AtomicBool::new(false),
            has_user_triggered_overlay: AtomicBool::new(false),
            dictation_waiting_stt: AtomicBool::new(false),
            pending_main_route: Mutex::new(None),
            indicator_epoch: AtomicU64::new(0),
            indicator_showing_transient: AtomicBool::new(false),
            startup_housekeeping_done: AtomicBool::new(false),
            update: Mutex::new(Default::default()),
            analytics,
            tokio_rt,
        });

        // Housekeeping that reads the whole history (old items past the retention, the search
        // index brought up to date) runs after the app is up, not in front of the first window.
        {
            let st = Arc::clone(&state);
            let spawned = std::thread::Builder::new().name("startup-housekeeping".into()).spawn(move || {
                let started = Instant::now();
                if let Some(problem) = st.settings.load_problem() {
                    send_windows_toast("Configurações restauradas", problem, None);
                }
                let mut pruned_for = st.settings.snapshot().history_retention_days;
                st.prune_expired_history(pruned_for);
                let _ = st.memory.reconcile_if_ready(&st.store);
                st.startup_housekeeping_done.store(true, Ordering::SeqCst);
                tracing::info!(ms = started.elapsed().as_millis() as u64, "startup housekeeping done");
                // The app lives in the tray for weeks: what expires goes once a day, and a
                // shorter limit chosen in Privacidade applies within minutes, not at the next launch.
                let st = Arc::downgrade(&st);
                let mut last_run = Instant::now();
                loop {
                    std::thread::sleep(Duration::from_secs(600));
                    let Some(st) = st.upgrade() else { return };
                    let days = st.settings.snapshot().history_retention_days;
                    if days != pruned_for || last_run.elapsed() >= Duration::from_secs(24 * 3600) {
                        if st.prune_expired_history(days) {
                            let _ = st.memory.reconcile_if_ready(&st.store);
                            st.push("feed.changed", Value::Null);
                        }
                        pruned_for = days;
                        last_run = Instant::now();
                    }
                }
            });
            if spawned.is_err() {
                state.startup_housekeeping_done.store(true, Ordering::SeqCst);
            }
        }

        let weak_for_pair = Arc::downgrade(&state);
        state.command_pairing.set_on_paired(Arc::new(move |payload| {
            if let Some(st) = weak_for_pair.upgrade() {
                st.handle_pairing_completed(payload);
            }
        }));
        let weak_for_dl = Arc::downgrade(&state);
        state.command_pairing.set_on_deeplink_url(Arc::new(move |raw_url| {
            if let Some(st) = weak_for_dl.upgrade() {
                st.handle_incoming_url(&raw_url);
            }
        }));

        state.sync_local_api_server();
        Ok(state)
    }

    pub fn begin_gui_analytics_session(&self) {
        let s = self.settings.snapshot();
        let ctx = self.analytics.start_gui_session(
            s.analytics_enabled,
            s.cloud_blocked(),
            s.beta_updates,
            s.user_id.as_deref(),
            s.user_email.as_deref(),
        );
        self.analytics
            .sync_extended_telemetry_state(s.effective_extended_telemetry_enabled());
        self.analytics.capture(
            "app_launched",
            build_props([
                ("is_first_launch", json!(ctx.is_first_launch)),
                ("is_new_day", json!(ctx.is_new_day)),
                ("launch_number", json!(ctx.launch_number)),
                (
                    "days_since_install",
                    ctx.days_since_install.map(|d| json!(d)).unwrap_or(Value::Null),
                ),
                (
                    "previous_session_unclean_exit",
                    json!(ctx.previous_session_unclean_exit),
                ),
                ("os_family", json!("Windows")),
                ("arch", json!(std::env::consts::ARCH)),
            ]),
        );
        if let Some(prev) = ctx.updated_from_version {
            self.analytics.capture(
                "app_updated",
                build_props([("previous_version", json!(prev))]),
            );
        }
        if ctx.is_new_day {
            self.analytics.capture(
                "daily_active",
                build_props([
                    (
                        "days_since_install",
                        ctx.days_since_install.map(|d| json!(d)).unwrap_or(Value::Null),
                    ),
                    ("launch_number", json!(ctx.launch_number)),
                ]),
            );
        }
    }

    pub fn finish_gui_analytics_session(&self) {
        let dictating = self
            .dictation
            .lock()
            .map(|g| g.is_recording)
            .unwrap_or(false);
        let in_meeting = self
            .meeting
            .lock()
            .map(|m| m.is_recording())
            .unwrap_or(false);
        self.analytics.finish_gui_session(dictating || in_meeting);
    }

    pub fn memory_status_dto(&self) -> MemoryStatusDTO {
        self.memory.status()
    }

    pub fn rebuild_memory_index(&self) -> Result<MemoryStatusDTO> {
        self.memory.rebuild(&self.store)
    }

    pub fn clear_and_pause_memory_index(&self) -> Result<MemoryStatusDTO> {
        self.memory.clear_and_pause()
    }

    pub fn resume_memory_index(&self) -> Result<MemoryStatusDTO> {
        self.memory.resume(&self.store)
    }

    pub fn set_host_sink(&self, sink: Option<HostSink>) {
        if let Ok(mut guard) = self.host_sink.write() {
            *guard = sink;
        }
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn bump_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn emit_host(&self, event: HostEvent) {
        if let Ok(guard) = self.host_sink.read() {
            if let Some(ref sink) = *guard {
                sink(event);
            }
        }
    }

    pub fn push(&self, name: &str, payload: Value) {
        self.push_targeted(SurfaceTarget::All, Some(self.current_generation()), name, payload);
    }

    pub fn push_to(&self, surface: Surface, name: &str, payload: Value) {
        self.push_targeted(
            SurfaceTarget::One(surface),
            Some(self.current_generation()),
            name,
            payload,
        );
    }

    pub fn push_targeted(
        &self,
        target: SurfaceTarget,
        generation: Option<u64>,
        name: &str,
        payload: Value,
    ) {
        self.emit_host(HostEvent::Push {
            target,
            generation,
            name: name.to_string(),
            payload,
        });
    }

    fn active_dictation_model_id(&self) -> String {
        let s = self.settings.snapshot();
        if s.selected_model_id.is_empty() {
            crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
        } else {
            s.selected_model_id
        }
    }

    pub fn is_overlay_ready(&self) -> bool {
        let active_id = self.active_dictation_model_id();
        indicator_policy::is_overlay_ready(
            self.has_loaded_local_model.load(Ordering::SeqCst),
            self.stt.is_loaded(&active_id),
            self.has_user_triggered_overlay.load(Ordering::SeqCst),
        )
    }

    pub fn mark_local_model_loaded(&self) {
        let prev = self.has_loaded_local_model.swap(true, Ordering::SeqCst);
        if !prev {
            self.refresh_idle_indicator_if_applicable();
        }
    }

    pub fn mark_overlay_user_triggered(&self) {
        self.has_user_triggered_overlay.store(true, Ordering::SeqCst);
    }

    pub(crate) fn emit_indicator(&self, vis: IndicatorVisualState, transient: bool) -> u64 {
        self.indicator_showing_transient.store(transient, Ordering::SeqCst);
        let epoch = self
            .indicator_epoch
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        self.emit_host(HostEvent::IndicatorUpdate(vis));
        epoch
    }

    pub fn dismiss_error_immediately(&self) {
        self.indicator_showing_transient.store(false, Ordering::SeqCst);
        self.indicator_epoch.fetch_add(1, Ordering::SeqCst);
    }

    pub fn current_model_transfer(&self) -> Option<IndicatorModelTransferState> {
        let (
            onboarding_completed,
            active_display_name,
            is_downloading,
            download_progress,
            download_phase,
            preparation_state,
            active_source,
            meeting_name,
            meeting_progress,
        ) = match self.downloads.lock() {
            Ok(dl) => {
                let s = self.settings.snapshot();
                let active_id = if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id.clone()
                };
                let active_display_name =
                    dictation_model_spec(&active_id).map(|m| m.display_name);
                let active_dl = dl.dictation_active.contains_key(&active_id);
                let status = dl.dictation_status.get(&active_id);
                let status_progress = status.map(|st| st.progress).unwrap_or(0.0);
                let phase = status.map(|st| st.phase).unwrap_or(DownloadPhase::Preparing);
                let is_loading = dl
                    .dictation_loading
                    .as_ref()
                    .is_some_and(|(id, _)| id == &active_id);
                let source = dl
                    .dictation_loading
                    .as_ref()
                    .filter(|(id, _)| id == &active_id)
                    .map(|(_, src)| *src)
                    .or_else(|| dl.dictation_source.get(&active_id).copied());

                let prep_state = if active_dl {
                    indicator_policy::ModelPreparationState::Downloading(status_progress)
                } else if is_loading {
                    indicator_policy::ModelPreparationState::Loading
                } else if status.and_then(|st| st.error.as_ref()).is_some() {
                    indicator_policy::ModelPreparationState::Failed
                } else if self.stt.is_loaded(&active_id) {
                    indicator_policy::ModelPreparationState::Ready
                } else {
                    indicator_policy::ModelPreparationState::Idle
                };

                let active_meeting_id = if dl.meeting_active.contains_key(&s.meeting_transcription_backend) {
                    Some(s.meeting_transcription_backend.as_str())
                } else {
                    dl.meeting_active.keys().next().map(String::as_str)
                };
                let (m_name, m_prog) = match active_meeting_id {
                    Some(mid) => (
                        meeting_backend_spec(mid).map(|m| m.display_name),
                        dl.meeting_status.get(mid).map(|st| st.progress).unwrap_or(0.0),
                    ),
                    None => (None, 0.0),
                };

                (
                    s.onboarding_completed,
                    active_display_name,
                    active_dl,
                    status_progress,
                    phase,
                    prep_state,
                    source,
                    m_name,
                    m_prog,
                )
            }
            Err(_) => {
                let s = self.settings.snapshot();
                let active_id = if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id
                };
                let active_display_name =
                    dictation_model_spec(&active_id).map(|m| m.display_name);
                (
                    s.onboarding_completed,
                    active_display_name,
                    false,
                    0.0,
                    DownloadPhase::Preparing,
                    if self.stt.is_loaded(&active_id) {
                        indicator_policy::ModelPreparationState::Ready
                    } else {
                        indicator_policy::ModelPreparationState::Idle
                    },
                    None,
                    None,
                    0.0,
                )
            }
        };

        indicator_policy::resolve_model_transfer(
            onboarding_completed,
            active_display_name,
            preparation_state,
            is_downloading,
            download_progress,
            download_phase,
            active_source,
            meeting_name,
            meeting_progress,
        )
    }

    pub fn refresh_idle_indicator_if_applicable(&self) {
        if !self.is_dictation_idle() || self.indicator_showing_transient.load(Ordering::SeqCst) {
            return;
        }
        let meeting_active = self
            .meeting
            .try_lock()
            .ok()
            .and_then(|m| m.phase)
            .is_some_and(|p| matches!(p, MeetingPhase::Starting | MeetingPhase::Recording));
        if meeting_active {
            return;
        }
        self.hide_indicator();
    }

    fn maybe_refresh_transfer_indicator(
        &self,
        throttle: &Mutex<(Option<Instant>, Option<DownloadPhase>)>,
        phase: DownloadPhase,
        fraction: f64,
    ) {
        let now = Instant::now();
        let should_refresh = if let Ok(mut guard) = throttle.lock() {
            let (last_emit, last_phase) = *guard;
            if indicator_policy::should_emit_transfer_refresh(
                last_emit,
                last_phase,
                now,
                phase,
                fraction,
                indicator_policy::TRANSFER_REFRESH_INTERVAL,
            ) {
                *guard = (Some(now), Some(phase));
                true
            } else {
                false
            }
        } else {
            false
        };
        if should_refresh {
            self.refresh_idle_indicator_if_applicable();
        }
    }

    pub fn update_indicator_from_settings(
        &self,
        kind: &str,
        state: &str,
        level: f64,
        preview_text: Option<String>,
    ) {
        let s = self.settings.snapshot();
        let (
            caret,
            window_rect,
            mode,
            locked,
            elapsed_seconds,
            mic_name,
            mic_fallback,
            mic_unavailable_name,
            available_mics,
        ) = if kind == "dictation" {
            self.dictation
                .try_lock()
                .map(|g| {
                    let elapsed = g
                        .started_instant
                        .map(|t| t.elapsed().as_secs_f64())
                        .unwrap_or(0.0);
                    (
                        if state != "idle" { g.target_caret } else { None },
                        if state != "idle" { g.target_window_rect } else { None },
                        Some(g.mode.clone()),
                        Some(g.locked),
                        if g.is_recording { Some(elapsed) } else { None },
                        g.active_mic_name.clone(),
                        if g.mic_fallback { Some(true) } else { None },
                        g.mic_unavailable_name.clone(),
                        if g.available_mics.is_empty() {
                            None
                        } else {
                            Some(g.available_mics.clone())
                        },
                    )
                })
                .unwrap_or((None, None, None, None, None, None, None, None, None))
        } else {
            (None, None, None, None, None, None, None, None, None)
        };
        let processing_stage = if state == "transcribing" {
            Some("Transcrevendo…".to_string())
        } else {
            None
        };
        let hotkey_label = Some(hotkey_trigger_display_name(&s.hotkey_trigger));
        let hotkey_mode = Some(s.hotkey_mode.clone());
        let mic_selection = Some(s.microphone_selection.clone());
        let model_transfer = if kind == "dictation" && state == "idle" {
            self.current_model_transfer()
        } else {
            None
        };
        let vis = IndicatorVisualState {
            kind: kind.to_string(),
            style: if kind == "meeting" {
                s.meeting_indicator_style.clone()
            } else {
                s.dictation_indicator_style.clone()
            },
            state: state.to_string(),
            level: level.clamp(0.0, 1.0),
            hue: s.dictation_orb_hue,
            bottom_pill_layout: s.bottom_pill_layout.clone(),
            glass_orb_size: s.glass_orb_size.clone(),
            glass_orb_tint: s.glass_orb_tint.clone(),
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            preview_text,
            caret,
            window_rect,
            mode,
            locked,
            elapsed_seconds,
            hotkey_label,
            hotkey_mode,
            processing_stage,
            mic_name,
            mic_fallback,
            mic_unavailable_name,
            mic_selection,
            available_mics,
            notch_idle_visible: Some(s.notch_idle_visible),
            model_transfer,
            ..Default::default()
        };
        self.emit_indicator(vis, false);
    }

    pub fn hide_indicator(&self) {
        self.update_indicator_from_settings("dictation", "idle", 0.0, None);
    }

    pub fn is_meeting_recording(&self) -> bool {
        self.meeting
            .lock()
            .map(|m| matches!(m.phase, Some(MeetingPhase::Starting | MeetingPhase::Recording)))
            .unwrap_or(false)
    }

    /// A dictation started or ended during the meeting: its words stay out of the meeting's mic
    /// track. A mic the person silenced from the pill stays silent when the dictation ends.
    pub fn set_meeting_mic_dictating(&self, dictating: bool) {
        // The loopback lock is held while the flag changes so that the mute applied last always
        // matches both flags, whichever of dictation and the pill's button came last.
        if let Ok(lb) = self.meeting_loopback.lock() {
            let muted = self.meeting_mic_mute.set_dictating(dictating);
            if let Some(ref sess) = *lb {
                sess.set_mic_muted(muted);
            }
        }
    }

    /// The mic button on the meeting pill: silences (or brings back) the meeting's mic track.
    /// Returns whether the person's own mute is now on.
    pub fn toggle_meeting_mic_mute(&self) -> bool {
        if !self.is_meeting_recording() {
            return false;
        }
        let manual = match self.meeting_loopback.lock() {
            Ok(lb) => {
                let manual = self.meeting_mic_mute.toggle_manual();
                if let Some(ref sess) = *lb {
                    sess.set_mic_muted(self.meeting_mic_mute.muted());
                }
                manual
            }
            Err(_) => return self.meeting_mic_mute.manual(),
        };
        info!(muted = manual, "meeting: mic button pressed on the pill");
        self.emit_meeting_indicator(0.0);
        manual
    }

    pub fn restore_indicator_after_transient(&self) {
        self.hide_indicator();
        if self.is_meeting_recording() {
            self.emit_meeting_indicator(0.0);
        }
    }

    pub fn refresh_active_indicator(&self) {
        let snap = self
            .dictation
            .try_lock()
            .ok()
            .map(|g| (g.phase.clone(), g.last_live_text.clone()));
        if let Some((phase, live_text)) = snap {
            if phase != "idle" {
                let st = if phase == "starting" { "recording" } else { phase.as_str() };
                self.update_indicator_from_settings("dictation", st, 0.0, live_text);
                return;
            }
        }
        let meeting_active = self
            .meeting
            .try_lock()
            .ok()
            .and_then(|m| m.phase)
            .is_some_and(|p| matches!(p, MeetingPhase::Starting | MeetingPhase::Recording));
        if meeting_active {
            self.emit_meeting_indicator(0.0);
        } else {
            self.hide_indicator();
        }
    }

    pub fn select_microphone_from_indicator(&self, selection: &str) -> Result<()> {
        let trimmed = selection.trim();
        self.settings.apply_settings_patch(&json!({
            "microphoneSelection": trimmed,
        }))?;
        let (devices, routing) = self.resolve_mic_routing();
        let mic_opts: Vec<IndicatorMicOption> = devices
            .into_iter()
            .filter(|d| d.is_available)
            .map(|d| IndicatorMicOption {
                id: d.id,
                name: d.name,
                is_default: d.is_default,
            })
            .collect();
        if let Ok(mut g) = self.dictation.lock() {
            g.mic_fallback = routing.is_fallback;
            g.mic_unavailable_name = routing.unavailable_name;
            g.available_mics = mic_opts;
            if let Some(name) = routing.resolved_device_name {
                g.active_mic_name = Some(name);
            }
        }
        self.push("settings.changed", serde_json::to_value(self.full_settings_dto()).unwrap_or(Value::Null));
        self.emit_host(HostEvent::RefreshTrayMenu);
        self.refresh_active_indicator();
        Ok(())
    }

    pub fn lock_dictation_hands_free(&self) {
        let should_refresh = if let Ok(mut g) = self.dictation.lock() {
            if g.is_recording {
                g.locked = true;
                true
            } else {
                false
            }
        } else {
            false
        };
        if should_refresh {
            self.refresh_active_indicator();
        }
    }

    pub fn paste_last_transcript(&self) -> Result<()> {
        let last = self
            .store
            .list_dictations(Some(1))?
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("Não há ditado recente para colar."))?;
        let s = self.settings.snapshot();
        let paste_mode = PasteDeliveryMode::from_wire(&s.paste_delivery_mode);
        let outcome = deliver_text(
            &last.text,
            true,
            s.copy_to_clipboard_enabled,
            false,
            paste_mode,
        )?;
        if !outcome.pasted && outcome.copied_to_clipboard {
            let _ = copy_to_clipboard(&last.text);
        }
        Ok(())
    }

    pub fn suppress_word_learn(&self, spoken: &str, written: &str) {
        let _ = self.store.insert_dictionary_word(&crate::db::DictionaryWordRecord {
            id: Uuid::new_v4().to_string(),
            spoken: spoken.trim().to_string(),
            written: written.trim().to_string(),
            auto_learned: true,
            suppressed: true,
            created_at: Utc::now().to_rfc3339(),
        });
        self.push("feed.changed", Value::Null);
        self.restore_indicator_after_transient();
    }

    pub fn undo_word_learn(&self, spoken: &str, written: &str) {
        if let Ok(words) = self.store.list_dictionary_words(true) {
            for w in words {
                if w.spoken.eq_ignore_ascii_case(spoken.trim())
                    && w.written.eq_ignore_ascii_case(written.trim())
                {
                    let _ = self.store.delete_dictionary_word(&w.id);
                }
            }
        }
        self.push("feed.changed", Value::Null);
        self.restore_indicator_after_transient();
    }

    pub fn show_dictation_done(self: &Arc<Self>, label: String) {
        let s = self.settings.snapshot();
        let vis = IndicatorVisualState {
            kind: "dictation".to_string(),
            style: s.dictation_indicator_style,
            state: "done".to_string(),
            hue: s.dictation_orb_hue,
            bottom_pill_layout: s.bottom_pill_layout,
            glass_orb_size: s.glass_orb_size,
            glass_orb_tint: s.glass_orb_tint,
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            done_text: Some(label),
            ..Default::default()
        };
        let epoch = self.emit_indicator(vis, true);
        let clear_state = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(1100)).await;
            let phase = clear_state
                .dictation
                .lock()
                .map(|g| g.phase.clone())
                .unwrap_or_default();
            if indicator_policy::should_auto_dismiss_transient(
                clear_state.indicator_epoch.load(Ordering::SeqCst),
                epoch,
                &phase,
            ) {
                clear_state.restore_indicator_after_transient();
            }
        });
    }

    pub fn show_dictation_error(self: &Arc<Self>, message: String) {
        let s = self.settings.snapshot();
        let lower = message.to_lowercase();
        let (title, action_label, action_kind) = if lower.contains("model") || lower.contains("download") || lower.contains("baix") {
            (
                "Falta o modelo de fala".to_string(),
                "Abrir modelos de fala".to_string(),
                "openModelsSettings".to_string(),
            )
        } else if lower.contains("microphone") || lower.contains("audio") || lower.contains("input") || lower.contains("microfone") || lower.contains("áudio") || lower.contains("entrada") {
            (
                "Problema no microfone".to_string(),
                "Escolher microfone".to_string(),
                "openAudioSettings".to_string(),
            )
        } else {
            (
                "Problema no ditado".to_string(),
                "Tentar de novo".to_string(),
                "retry".to_string(),
            )
        };
        let vis = IndicatorVisualState {
            kind: "dictation".to_string(),
            style: s.dictation_indicator_style.clone(),
            state: "error".to_string(),
            level: 0.0,
            hue: s.dictation_orb_hue,
            bottom_pill_layout: s.bottom_pill_layout.clone(),
            glass_orb_size: s.glass_orb_size.clone(),
            glass_orb_tint: s.glass_orb_tint.clone(),
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            error_message: Some(message),
            error_title: Some(title),
            error_action_label: Some(action_label),
            error_action_kind: Some(action_kind),
            ..Default::default()
        };
        let epoch = self.emit_indicator(vis, true);
        let clear_state = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(Duration::from_millis(4500)).await;
            let phase = clear_state
                .dictation
                .lock()
                .map(|g| g.phase.clone())
                .unwrap_or_default();
            if indicator_policy::should_auto_dismiss_transient(
                clear_state.indicator_epoch.load(Ordering::SeqCst),
                epoch,
                &phase,
            ) {
                clear_state.restore_indicator_after_transient();
            }
        });
    }

    pub fn show_paste_hint(self: &Arc<Self>, text: String) {
        self.show_hint(text, "clipboard");
    }

    /// A short notice in the pill; `kind` "clipboard" adds the Ctrl+V keys, "notice" doesn't.
    pub fn show_hint(self: &Arc<Self>, text: String, kind: &str) {
        let s = self.settings.snapshot();
        let vis = IndicatorVisualState {
            kind: "pasteHint".to_string(),
            style: s.dictation_indicator_style,
            state: "active".to_string(),
            text: Some(text),
            paste_hint_kind: Some(kind.to_string()),
            ..Default::default()
        };
        let epoch = self.emit_indicator(vis, true);
        let clear_state = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let phase = clear_state
                .dictation
                .lock()
                .map(|g| g.phase.clone())
                .unwrap_or_default();
            if indicator_policy::should_auto_dismiss_transient(
                clear_state.indicator_epoch.load(Ordering::SeqCst),
                epoch,
                &phase,
            ) {
                clear_state.restore_indicator_after_transient();
            }
        });
    }

    pub fn is_dictation_idle(&self) -> bool {
        self.dictation
            .lock()
            .map(|g| !g.is_recording && g.phase == "idle")
            .unwrap_or(false)
    }

    pub fn handle_pairing_completed(&self, payload: CommandPairingPayload) {
        self.emit_host(HostEvent::ShowMain {
            route: Some(json!({ "screen": "settings", "section": "commands" })),
        });
        self.push_to(
            Surface::Main,
            "commands.pairing",
            serde_json::to_value(payload).unwrap_or(Value::Null),
        );
    }

    pub fn handle_incoming_url(self: &Arc<Self>, raw_url: &str) {
        let trimmed = raw_url.trim();
        let lower = trimmed.to_ascii_lowercase();
        if !lower.starts_with("entrelinhas://") && !lower.starts_with("resonantmac://") {
            return;
        }
        if lower.contains("://commands") {
            match self.command_pairing.handle_deeplink_url(trimmed) {
                Ok(_) => {}
                Err(err) => {
                    warn!(error = %err, "Failed handling command pairing deep link");
                    self.emit_host(HostEvent::ShowMain {
                        route: Some(json!({ "screen": "settings", "section": "commands" })),
                    });
                }
            }
        } else {
            self.emit_host(HostEvent::ShowMain { route: None });
        }
    }

    pub fn show_command_thinking(
        &self,
        agent_name: &str,
        preset: Option<&str>,
        note: &str,
        step_count: usize,
        run_id: &str,
    ) {
        if !self.is_dictation_idle() {
            return;
        }
        let s = self.settings.snapshot();
        let vis = IndicatorVisualState {
            kind: "dictation".to_string(),
            style: s.dictation_indicator_style,
            state: "processing".to_string(),
            hue: s.dictation_orb_hue,
            bottom_pill_layout: s.bottom_pill_layout,
            glass_orb_size: s.glass_orb_size,
            glass_orb_tint: s.glass_orb_tint,
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            mode: Some("command".to_string()),
            processing_stage: Some(note.to_string()),
            command_agent_name: Some(agent_name.to_string()),
            command_agent_preset: preset.map(ToOwned::to_owned),
            command_step_note: Some(note.to_string()),
            command_step_count: Some(step_count),
            command_run_id: Some(run_id.to_string()),
            ..Default::default()
        };
        self.emit_indicator(vis, true);
    }

    pub fn show_command_reply(
        self: &Arc<Self>,
        agent_name: &str,
        preset: Option<&str>,
        reply_text: &str,
        item_id: &str,
        success: bool,
    ) {
        let trimmed = reply_text.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.last_command_reply.lock() {
            *guard = Some((item_id.to_string(), trimmed.to_string()));
        }
        let s = self.settings.snapshot();
        if success && s.ai_command_reply_mode == "openApp" {
            self.emit_host(HostEvent::ShowMain {
                route: Some(json!({ "screen": "commands", "itemId": item_id })),
            });
            if self.is_dictation_idle() {
                self.show_dictation_done(format!("{agent_name} respondeu"));
            }
            return;
        }
        if !self.is_dictation_idle() {
            return;
        }
        let is_long = trimmed.chars().count() > 180 || trimmed.lines().count() > 2;
        let vis = IndicatorVisualState {
            kind: "commandReply".to_string(),
            style: s.dictation_indicator_style,
            state: if success { "done" } else { "error" }.to_string(),
            hue: s.dictation_orb_hue,
            bottom_pill_layout: s.bottom_pill_layout,
            glass_orb_size: s.glass_orb_size,
            glass_orb_tint: s.glass_orb_tint,
            glass_orb_opacity: s.glass_orb_opacity,
            glass_orb_position_x: s.glass_orb_position_x,
            glass_orb_position_y: s.glass_orb_position_y,
            command_agent_name: Some(agent_name.to_string()),
            command_agent_preset: preset.map(ToOwned::to_owned),
            command_reply_text: Some(trimmed.to_string()),
            command_reply_is_long: Some(is_long),
            command_item_id: Some(item_id.to_string()),
            ..Default::default()
        };
        let epoch = self.emit_indicator(vis, true);
        let clear_state = Arc::clone(self);
        let expected_item = item_id.to_string();
        let wait_secs = if is_long { 30 } else { 20 };
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(wait_secs)).await;
            let still_same = clear_state
                .last_command_reply
                .lock()
                .map(|g| g.as_ref().is_some_and(|(id, _)| id == &expected_item))
                .unwrap_or(false);
            let phase = clear_state
                .dictation
                .lock()
                .map(|g| g.phase.clone())
                .unwrap_or_default();
            if still_same
                && indicator_policy::should_auto_dismiss_transient(
                    clear_state.indicator_epoch.load(Ordering::SeqCst),
                    epoch,
                    &phase,
                )
            {
                clear_state.restore_indicator_after_transient();
            }
        });
    }

    pub fn cancel_active_command_run(&self) {
        if let Ok(mut guard) = self.active_command_run.lock() {
            if let Some(run) = guard.take() {
                let _ = run.cancel_tx.send(true);
            }
        }
        if self.is_dictation_idle() {
            self.restore_indicator_after_transient();
        }
    }

    pub fn dismiss_command_reply_indicator(&self) {
        if let Ok(mut guard) = self.last_command_reply.lock() {
            *guard = None;
        }
        if self.is_dictation_idle() {
            self.restore_indicator_after_transient();
        }
    }

    pub fn copy_last_command_reply(&self) -> bool {
        let text = self
            .last_command_reply
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(_, t)| t.clone()));
        if let Some(text) = text {
            return copy_to_clipboard(&text).is_ok();
        }
        false
    }

    pub fn paste_last_command_reply(&self) -> bool {
        let text = self
            .last_command_reply
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(_, t)| t.clone()));
        if let Some(text) = text {
            if let Ok(outcome) = deliver_text(&text, true, true, false, PasteDeliveryMode::Automatic) {
                return outcome.pasted || outcome.copied_to_clipboard;
            }
        }
        false
    }

    pub fn open_command_reply_in_main(&self, item_id: Option<&str>) {
        let fallback_id = self
            .last_command_reply
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|(id, _)| id.clone()));
        let resolved_id = item_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or(fallback_id);
        let route = if let Some(id) = resolved_id {
            json!({ "screen": "commands", "itemId": id })
        } else {
            json!({ "screen": "commands" })
        };
        self.emit_host(HostEvent::ShowMain { route: Some(route) });
        if self.is_dictation_idle() {
            self.hide_indicator();
        }
    }

    pub fn show_word_learn(self: &Arc<Self>, spoken: String, written: String, count: u32) {
        let s = self.settings.snapshot();
        if s.hipaa_mode {
            return;
        }
        let vis = IndicatorVisualState {
            kind: "wordLearn".to_string(),
            style: s.dictation_indicator_style,
            state: "active".to_string(),
            spoken: Some(spoken),
            written: Some(written),
            count: Some(count),
            word_learn_kind: Some("confirm".to_string()),
            word_learn_duration_ms: Some(8000),
            ..Default::default()
        };
        let epoch = self.emit_indicator(vis, true);
        let clear_state = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(Duration::from_secs(8)).await;
            let phase = clear_state
                .dictation
                .lock()
                .map(|g| g.phase.clone())
                .unwrap_or_default();
            if indicator_policy::should_auto_dismiss_transient(
                clear_state.indicator_epoch.load(Ordering::SeqCst),
                epoch,
                &phase,
            ) {
                clear_state.restore_indicator_after_transient();
            }
        });
    }

    pub fn emit_meeting_indicator(&self, level: f64) {
        let s = self.settings.snapshot();
        if s.meeting_indicator_style == "screenEdge" {
            let companion_open = self
                .companion
                .try_lock()
                .map(|c| c.mode != CompanionMode::Closed)
                .unwrap_or(false);
            if companion_open {
                // Screen-edge meetings are rendered directly by the WebView2 Companion dock.
                return;
            }
        }
        let snap = self.meeting.try_lock().ok().and_then(|m| {
            let phase = m.phase?;
            if !matches!(phase, MeetingPhase::Starting | MeetingPhase::Recording) {
                return None;
            }
            let auto_stop_seconds = m
                .auto_stop_at
                .map(|deadline| (deadline - Utc::now()).num_seconds().max(0));
            Some((
                phase.wire().to_string(),
                m.title.clone(),
                m.active_seconds(),
                m.paused,
                auto_stop_seconds,
            ))
        });
        let Some((phase_str, title, duration_seconds, paused, auto_stop_seconds)) = snap else {
            return;
        };
        let muted_in_windows = self
            .meeting_loopback
            .try_lock()
            .ok()
            .and_then(|lb| lb.as_ref().map(|s| s.mic_muted_in_windows()))
            .unwrap_or(false);
        let vis = IndicatorVisualState {
            kind: "meeting".to_string(),
            style: s.meeting_indicator_style,
            state: "recording".to_string(),
            level: level.clamp(0.0, 1.0),
            phase: Some(phase_str),
            title,
            duration_seconds: Some(duration_seconds),
            muted: Some(self.meeting_mic_mute.muted() || muted_in_windows),
            mic_muted_by_hand: Some(self.meeting_mic_mute.manual()),
            mic_muted_in_windows: Some(muted_in_windows),
            paused: Some(paused),
            auto_stop_seconds,
            ..Default::default()
        };
        self.emit_indicator(vis, false);
    }

    pub fn resolve_mic_routing(&self) -> (Vec<AudioInputDevice>, MicrophoneRoutingResult) {
        let s = self.settings.snapshot();
        let devices = enumerate_capture_devices();
        let selection = if let Some(uid) = s.input_device_uid.as_deref().filter(|v| !v.is_empty()) {
            MicrophoneSelection::Device(uid.to_string())
        } else if s.follow_system_microphone {
            MicrophoneSelection::SystemDefault
        } else {
            MicrophoneSelection::from_setting_str(&s.microphone_selection)
        };
        let routing = resolve_microphone_routing(
            &devices,
            &selection,
            &s.microphone_priority_uids,
            &s.microphone_device_names,
        );
        (devices, routing)
    }

    pub fn full_settings_dto(&self) -> FullSettings {
        let s = self.settings.snapshot();
        let (devices, routing) = self.resolve_mic_routing();
        let available_mics: Vec<MicOption> = devices
            .iter()
            .filter(|d| d.is_available)
            .map(|d| MicOption {
                uid: d.id.clone(),
                name: d.name.clone(),
            })
            .collect();

        let templates: Vec<TemplateOption> = self
            .template_store
            .read()
            .map(|ts| {
                ts.all_templates()
                    .into_iter()
                    .map(|t| TemplateOption {
                        id: t.id,
                        name: t.name,
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Added up by the database: this runs at every focus of the window.
        let total_words: u64 = self.store.total_word_count().unwrap_or_default();

        let (local_api_port, local_api_running) = match self.local_api.lock() {
            Ok(g) => match &*g {
                Some(h) => (h.port, true),
                None => (crate::api::http_server::DEFAULT_LOCAL_API_PORT, false),
            },
            Err(_) => (crate::api::http_server::DEFAULT_LOCAL_API_PORT, false),
        };

        let ctx = FullSettingsRuntimeContext {
            available_mics,
            available_displays: crate::win32::window_chrome::enumerate_displays(),
            templates,
            calendar_authorized: s.meeting_use_calendar_hints,
            is_logged_in: false,
            has_hardware_notch: false,
            total_words,
            resolved_input_device_name: routing.resolved_device_name,
            input_routing_message: routing.input_routing_message,
            is_lid_closed: false,
            local_api_port,
            local_api_running,
        };
        self.settings.full_settings(&ctx)
    }

    pub fn ai_config(&self) -> AIEngineConfig {
        let s = self.settings.snapshot();
        let byok_api_key = self
            .settings
            .get_secret(SECRET_BYOK_API_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let local_api_key = self
            .settings
            .get_secret(SECRET_LOCAL_AI_API_KEY)
            .ok()
            .flatten()
            .unwrap_or_default();
        let local_preset = LocalAIProviderPreset::from_wire(&s.local_ai_provider_preset);
        let resolve_builtin =
            || crate::ai::local::Builtin::resolve(&s.local_ai_builtin_model, &self.paths.models_dir, &self.paths.logs_dir);
        let cloud_blocked = s.cloud_blocked();
        // With the cloud blocked, a key or a subscription CLI has no part: what is on this
        // computer answers, as in Automático.
        let mode = match AIProcessingMode::from_wire(&s.ai_processing_mode) {
            AIProcessingMode::Byok | AIProcessingMode::Cli if cloud_blocked => AIProcessingMode::Auto,
            mode => mode,
        };
        let server_allowed = !cloud_blocked
            || crate::ai::engine::stays_on_this_computer(&s.local_ai_endpoint_url, &s.local_ai_model_name);
        let builtin = if local_preset == LocalAIProviderPreset::Entrelinhas {
            Some(resolve_builtin())
        } else if mode == AIProcessingMode::Auto {
            // Automático promises the best AI there is: with a model downloaded and no
            // Ollama/LM Studio answering, that is the Entrelinhas' own, without having to pick it.
            Some(resolve_builtin())
                .filter(|b| {
                    b.missing.is_none()
                        && !(server_allowed && crate::ai::local::endpoint_answers(&s.local_ai_endpoint_url))
                })
        } else {
            None
        };
        AIEngineConfig {
            mode,
            dictation_cleanup_enabled: s.ai_dictation_cleanup_enabled,
            use_cli_in_auto: s.ai_use_cli_in_auto,
            preferred_cli: s.ai_preferred_cli,
            byok_provider: AIBYOKProvider::from_wire(&s.ai_byok_provider),
            byok_model: s.ai_byok_model,
            byok_base_url: s.ai_byok_base_url,
            byok_api_key,
            local_preset,
            local_endpoint_url: s.local_ai_endpoint_url,
            local_model_name: s.local_ai_model_name,
            local_api_key,
            builtin,
            cloud_blocked,
        }
    }

    /// The 100% local mode was turned on or off: what is using the cloud stops now (the meeting
    /// being recorded goes on, transcribed on this computer), and every screen hears about it.
    pub fn local_only_changed(self: &Arc<Self>) {
        let s = self.settings.snapshot();
        let blocked = s.cloud_blocked();
        info!(blocked, "100% local mode");
        self.captions_cloud_changed();
        if blocked {
            if let Ok(g) = self.meeting_loopback.lock() {
                if let Some(l) = g.as_ref() {
                    l.clear_tap();
                }
            }
            if let Ok(mut live) = self.meeting_live.lock() {
                *live = None;
            }
        }
        self.interpret_cloud_changed();
        self.analytics.sync_hipaa_mode(blocked);
        self.analytics
            .sync_extended_telemetry_state(s.effective_extended_telemetry_enabled());
        self.sync_local_api_server();
        AIEngineService::invalidate_probe_cache();
        self.push("meeting.changed", Value::Null);
    }

    pub fn sync_local_api_server(&self) {
        let s = self.settings.snapshot();
        // The agents that come through here hand what they read to an AI in the cloud.
        let wanted = s.local_api_enabled && !s.local_only_mode;
        if let Ok(mut guard) = self.local_api.lock() {
            if let Some(ref handle) = *guard {
                handle.set_hipaa_mode(s.hipaa_mode);
            }
            if wanted && guard.is_none() {
                let cfg = LocalApiConfig {
                    dot_resonant_dir: self.paths.user_dir.clone(),
                    db_path: self.paths.db_path.clone(),
                    archive_dir: self.paths.archive_dir.clone(),
                    hipaa_mode: s.hipaa_mode,
                    port: crate::api::http_server::DEFAULT_LOCAL_API_PORT,
                };
                let rt = self.tokio_rt.clone();
                let res = tokio::task::block_in_place(|| rt.block_on(start_local_api_server(cfg)));
                match res {
                    Ok(handle) => {
                        info!(port = handle.port, "Started Windows Local API server");
                        *guard = Some(handle);
                    }
                    Err(err) => {
                        warn!(error = %err, "Failed starting Local API server");
                    }
                }
            } else if !wanted && guard.is_some() {
                *guard = None;
                info!("Stopped Windows Local API server");
            }
        }
    }

    pub fn models_snapshot(&self) -> ModelsSnapshot {
        let (
            s,
            has_active_dictation_dl,
            dl_dict,
            dl_meet,
            dl_spk,
            is_meeting_downloading,
            dictation_active_ids,
            dictation_loading_id,
        ) = match self.downloads.lock() {
            Ok(d) => (
                self.settings.snapshot(),
                !d.dictation_active.is_empty(),
                d.dictation_status.clone(),
                d.meeting_status.clone(),
                d.speaker_status.clone(),
                !d.meeting_active.is_empty(),
                d.dictation_active.keys().cloned().collect::<HashSet<String>>(),
                d.dictation_loading.as_ref().map(|(id, _)| id.clone()),
            ),
            Err(_) => (
                self.settings.snapshot(),
                false,
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                false,
                HashSet::new(),
                None,
            ),
        };
        let active_id = if s.selected_model_id.is_empty() {
            None
        } else {
            Some(s.selected_model_id.clone())
        };
        let active_meeting_backend_id = if s.meeting_transcription_backend.is_empty() {
            DEFAULT_MEETING_BACKEND_ID.to_string()
        } else {
            s.meeting_transcription_backend.clone()
        };
        let is_dictation_busy = has_active_dictation_dl
            || self
                .dictation
                .lock()
                .map(|d| d.is_recording || d.phase == "transcribing")
                .unwrap_or(false);
        let is_meeting_recording = self
            .meeting
            .lock()
            .map(|m| m.is_recording())
            .unwrap_or(false);

        let dictation = dictation_model_catalog()
            .into_iter()
            .map(|spec| {
                let is_downloaded = is_dictation_model_downloaded(&self.paths.models_dir, spec.id);
                let is_loaded = self.stt.is_loaded(spec.id);
                let dl = dl_dict.get(spec.id);
                let is_loading = dictation_loading_id.as_deref() == Some(spec.id);
                let is_downloading = is_loading
                    || dictation_active_ids.contains(spec.id)
                    || dl
                        .map(|v| v.error.is_none() && v.status_text.is_some() && !is_downloaded)
                        .unwrap_or(false);
                DictationModelDTO {
                    id: spec.id.to_string(),
                    display_name: spec.display_name.to_string(),
                    description: spec.description.to_string(),
                    size_bytes: spec.size_bytes,
                    size_label: format_model_size(spec.size_bytes),
                    is_active: active_id.as_deref() == Some(spec.id),
                    is_downloaded,
                    is_loaded,
                    is_downloading,
                    download_progress: if is_downloaded {
                        1.0
                    } else {
                        dl.map(|v| v.progress).unwrap_or(0.0)
                    },
                    status_text: dl
                        .and_then(|v| v.status_text.clone())
                        .or_else(|| {
                            is_loading
                                .then(|| onboarding_gate::LOADING_MODEL_STATUS.to_string())
                        }),
                    error: dl.and_then(|v| v.error.clone()),
                    model_url: Some(spec.model_url.to_string()),
                    supported_language_count: spec.supported_languages.len(),
                    supports_auto_language: spec.supports_auto_language,
                    maker: spec.maker.to_string(),
                    supported_languages: spec
                        .supported_languages
                        .iter()
                        .map(|x| x.to_string())
                        .collect(),
                }
            })
            .collect();

        let suited = suited_meeting_backend(crate::ai::local::graphics());
        let meeting = meeting_backend_catalog()
            .into_iter()
            .map(|spec| {
                let is_downloaded =
                    is_meeting_backend_downloaded(&self.paths.models_dir, spec.id);
                let dl = dl_meet.get(spec.id);
                let is_downloading = self
                    .downloads
                    .lock()
                    .map(|d| d.meeting_active.contains_key(spec.id))
                    .unwrap_or(false);
                let supported_languages = spec
                    .shared_dictation_model_id
                    .and_then(dictation_model_spec)
                    .map(|d| {
                        d.supported_languages
                            .iter()
                            .map(|x| x.to_string())
                            .collect()
                    })
                    .unwrap_or_default();

                MeetingModelDTO {
                    id: spec.id.to_string(),
                    display_name: spec.display_name.to_string(),
                    description: spec.description.to_string(),
                    size_label: spec.size_label.to_string(),
                    is_active: active_meeting_backend_id == spec.id,
                    is_default: spec.id == suited,
                    is_downloaded,
                    is_downloading,
                    download_progress: if is_downloaded {
                        1.0
                    } else {
                        dl.map(|v| v.progress).unwrap_or(0.0)
                    },
                    shares_memory: spec.shares_memory,
                    unavailable_reason: spec.unavailable_reason.map(String::from),
                    note: spec.note.map(String::from),
                    error: dl.and_then(|v| v.error.clone()),
                    maker: spec.maker.to_string(),
                    supported_languages,
                }
            })
            .collect();

        let speakers = speaker_model_catalog()
            .into_iter()
            .map(|spec| {
                let is_downloaded =
                    is_speaker_model_downloaded(&self.paths.models_dir, spec.id);
                let dl = dl_spk.get(spec.id);
                let is_downloading = self
                    .downloads
                    .lock()
                    .map(|d| d.speaker_active.contains_key(spec.id))
                    .unwrap_or(false);
                SpeakerModelDTO {
                    id: spec.id.to_string(),
                    display_name: spec.display_name.to_string(),
                    description: spec.description.to_string(),
                    size_label: spec.size_label.to_string(),
                    is_downloaded,
                    is_downloading,
                    download_progress: if is_downloaded {
                        1.0
                    } else {
                        dl.map(|v| v.progress).unwrap_or(0.0)
                    },
                    error: dl.and_then(|v| v.error.clone()),
                }
            })
            .collect();

        ModelsSnapshot {
            active_dictation_model_id: active_id,
            is_dictation_busy,
            dictation,
            active_meeting_backend_id,
            is_meeting_recording,
            is_meeting_downloading,
            meeting,
            speakers,
        }
    }

    pub fn spawn_download_dictation_model(self: &Arc<Self>, model_id: &str) {
        self.spawn_download_dictation_model_with_source(
            model_id,
            indicator_policy::ModelPreparationSource::Settings,
        );
    }

    fn emit_model_prepare_started(
        &self,
        model_id: &str,
        source: indicator_policy::ModelPreparationSource,
        phase: &str,
        download_required: bool,
    ) {
        self.analytics.capture(
            "model_prepare_started",
            build_props([
                ("schema_version", json!(1)),
                (
                    "model_family",
                    json!(AnalyticsSanitizer::classify_model_family(model_id)),
                ),
                ("source", json!(source.as_analytics_str())),
                ("phase", json!(phase)),
                ("download_required", json!(download_required)),
            ]),
        );
    }

    fn emit_model_prepare_finished(
        &self,
        model_id: &str,
        source: indicator_policy::ModelPreparationSource,
        phase: &str,
        download_required: bool,
        download_performed: bool,
        started: Instant,
        error_kind: Option<&str>,
    ) {
        let duration_ms = started.elapsed().as_millis() as u64;
        let mut props = build_props([
            ("schema_version", json!(1)),
            (
                "model_family",
                json!(AnalyticsSanitizer::classify_model_family(model_id)),
            ),
            ("source", json!(source.as_analytics_str())),
            ("phase", json!(phase)),
            ("download_required", json!(download_required)),
            ("download_performed", json!(download_performed)),
            ("duration_ms", json!(duration_ms)),
        ]);
        if let Some(kind) = error_kind {
            props.insert("error_kind".to_string(), json!(kind));
            self.analytics.capture("model_prepare_failed", props);
        } else {
            self.analytics.capture("model_prepare_succeeded", props);
        }
    }

    fn reserve_preload_under_lock(
        &self,
        dl: &mut DownloadTrackingState,
        id: &str,
        source: indicator_policy::ModelPreparationSource,
    ) -> std::result::Result<Option<(u64, Option<bool>)>, String> {
        match self.stt.reserve_or_join_preload(id) {
            Ok(PreloadReservation::AlreadyLoaded(_)) => {
                dl.clear_dictation_ready_state(id);
                Ok(None)
            }
            Ok(PreloadReservation::Start {
                attempt_id,
                prefer_gpu,
            }) => {
                dl.set_dictation_loading_state(id, source, attempt_id);
                Ok(Some((attempt_id, Some(prefer_gpu))))
            }
            Ok(PreloadReservation::Join { attempt_id }) => {
                dl.set_dictation_loading_state(id, source, attempt_id);
                Ok(Some((attempt_id, None)))
            }
            Err(err) => {
                let msg = err.to_string();
                dl.record_dictation_load_error(id, msg.clone());
                Err(msg)
            }
        }
    }

    fn prepare_preload_after_download(
        &self,
        id: &str,
        source: indicator_policy::ModelPreparationSource,
        cancel: &DownloadCancelToken,
    ) -> DownloadPreloadPlan {
        let Ok(mut dl) = self.downloads.lock() else {
            return DownloadPreloadPlan::Failed("Downloads mutex poisoned".to_string());
        };
        let is_current = dl
            .dictation_active
            .get(id)
            .is_some_and(|cur| cur.is_same(cancel));
        if !is_current || cancel.is_cancelled() {
            return DownloadPreloadPlan::Skip;
        }
        dl.dictation_active.remove(id);
        if self.active_dictation_model_id() != id {
            dl.dictation_source.remove(id);
            dl.dictation_status.insert(
                id.to_string(),
                DownloadStatus {
                    progress: 1.0,
                    status_text: None,
                    error: None,
                    phase: DownloadPhase::Finalizing,
                },
            );
            return DownloadPreloadPlan::Skip;
        }
        match self.reserve_preload_under_lock(&mut dl, id, source) {
            Ok(None) => DownloadPreloadPlan::AlreadyLoaded,
            Ok(Some((attempt_id, prefer_gpu))) => DownloadPreloadPlan::Run {
                attempt_id,
                prefer_gpu,
            },
            Err(msg) => DownloadPreloadPlan::Failed(msg),
        }
    }

    fn record_dictation_download_progress(
        &self,
        id: &str,
        cancel: &DownloadCancelToken,
        prog: crate::models::DownloadProgress,
    ) -> bool {
        let Ok(mut dl) = self.downloads.lock() else {
            return false;
        };
        if cancel.is_cancelled()
            || !dl
                .dictation_active
                .get(id)
                .is_some_and(|cur| cur.is_same(cancel))
        {
            return false;
        }
        dl.dictation_status.insert(
            id.to_string(),
            DownloadStatus {
                progress: prog.fraction,
                status_text: Some(prog.status_text),
                error: None,
                phase: prog.phase,
            },
        );
        true
    }

    fn plan_preload_under_lock(
        &self,
        dl: &mut DownloadTrackingState,
        id: &str,
        source: indicator_policy::ModelPreparationSource,
    ) -> (SpawnPreloadPlan, Option<u64>) {
        let cancelled_other = dl.cancel_other_loading(id);
        let plan = if dl.dictation_active.contains_key(id)
            || dl
                .dictation_loading
                .as_ref()
                .is_some_and(|(cur, _)| cur == id)
        {
            SpawnPreloadPlan::AlreadyActiveOrLoading
        } else {
            match self.reserve_preload_under_lock(dl, id, source) {
                Ok(None) => SpawnPreloadPlan::AlreadyLoaded,
                Ok(Some((attempt_id, prefer_gpu))) => SpawnPreloadPlan::Run {
                    attempt_id,
                    prefer_gpu,
                },
                Err(msg) => SpawnPreloadPlan::Failed(msg),
            }
        };
        (plan, cancelled_other)
    }

    fn finish_spawn_preload_plan(
        self: &Arc<Self>,
        id: String,
        source: indicator_policy::ModelPreparationSource,
        plan: SpawnPreloadPlan,
    ) {
        match plan {
            SpawnPreloadPlan::StaleSelection => {}
            SpawnPreloadPlan::AlreadyActiveOrLoading => {
                self.push(
                    "models.changed",
                    serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null),
                );
                self.push_onboarding_changed();
                self.refresh_idle_indicator_if_applicable();
            }
            SpawnPreloadPlan::AlreadyLoaded => {
                self.mark_local_model_loaded();
                self.push(
                    "models.changed",
                    serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null),
                );
                self.push_onboarding_changed();
                self.refresh_idle_indicator_if_applicable();
            }
            SpawnPreloadPlan::Run {
                attempt_id,
                prefer_gpu,
            } => {
                self.push(
                    "models.changed",
                    serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null),
                );
                self.push_onboarding_changed();
                self.refresh_idle_indicator_if_applicable();

                let stt_this = Arc::clone(self);
                self.tokio_rt.spawn(async move {
                    stt_this
                        .run_preload_and_record(&id, source, attempt_id, prefer_gpu)
                        .await;
                    stt_this.push(
                        "models.changed",
                        serde_json::to_value(stt_this.models_snapshot()).unwrap_or(Value::Null),
                    );
                    stt_this.push_onboarding_changed();
                    stt_this.refresh_idle_indicator_if_applicable();
                });
            }
            SpawnPreloadPlan::Failed(msg) => {
                let started = Instant::now();
                let kind = AnalyticsSanitizer::classify_model_error_kind(&msg);
                self.emit_model_prepare_started(&id, source, "load", false);
                self.emit_model_prepare_finished(
                    &id,
                    source,
                    "load",
                    false,
                    false,
                    started,
                    Some(kind),
                );
                self.push(
                    "models.changed",
                    serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null),
                );
                self.push_onboarding_changed();
                self.refresh_idle_indicator_if_applicable();
            }
        }
    }

    pub fn spawn_download_dictation_model_with_source(
        self: &Arc<Self>,
        model_id: &str,
        source: indicator_policy::ModelPreparationSource,
    ) {
        let id = model_id.to_string();
        if dictation_model_spec(&id).is_none() {
            return;
        }

        let cancel = DownloadCancelToken::new();
        let (already_active, dl_snapshot) = {
            let mut dl = self.downloads.lock().expect("downloads lock poisoned");
            let _ = self.settings.update(|s| {
                s.selected_model_id = id.clone();
            });
            if let Some(attempt_id) = dl.cancel_other_loading(&id) {
                self.stt.cancel_preload_attempt(attempt_id);
            }
            if dl.dictation_active.contains_key(&id) {
                (true, ())
            } else {
                dl.dictation_active.insert(id.clone(), cancel.clone());
                dl.dictation_source.insert(id.clone(), source);
                dl.dictation_status.insert(
                    id.clone(),
                    DownloadStatus {
                        progress: 0.0,
                        status_text: Some("Iniciando o download…".to_string()),
                        error: None,
                        phase: DownloadPhase::Preparing,
                    },
                );
                (false, ())
            }
        };
        let _ = dl_snapshot;
        self.push("models.changed", serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null));
        self.push("onboarding.changed", serde_json::to_value(self.onboarding_snapshot_dto()).unwrap_or(Value::Null));
        self.refresh_idle_indicator_if_applicable();
        if already_active {
            return;
        }

        let this = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            this.emit_model_prepare_started(&id, source, "download", true);
            let dl_started = Instant::now();
            let progress_state = Arc::clone(&this);
            let progress_id = id.clone();
            let progress_cancel = cancel.clone();
            let throttle = Mutex::new((None::<Instant>, None::<DownloadPhase>));
            let cb = Arc::new(move |prog: crate::models::DownloadProgress| {
                let phase = prog.phase;
                let fraction = prog.fraction;
                if !progress_state.record_dictation_download_progress(
                    &progress_id,
                    &progress_cancel,
                    prog,
                ) {
                    return;
                }
                progress_state.push(
                    "models.changed",
                    serde_json::to_value(progress_state.models_snapshot()).unwrap_or(Value::Null),
                );
                progress_state.push(
                    "onboarding.changed",
                    serde_json::to_value(progress_state.onboarding_snapshot_dto()).unwrap_or(Value::Null),
                );
                progress_state.maybe_refresh_transfer_indicator(&throttle, phase, fraction);
            });

            let result = this
                .downloader
                .download_dictation_model(&id, cancel.clone(), Some(cb))
                .await;

            match result {
                Ok(_) => {
                    this.emit_model_prepare_finished(
                        &id,
                        source,
                        "download",
                        true,
                        true,
                        dl_started,
                        None,
                    );
                    match this.prepare_preload_after_download(&id, source, &cancel) {
                        DownloadPreloadPlan::Skip => {}
                        DownloadPreloadPlan::AlreadyLoaded => {
                            this.mark_local_model_loaded();
                        }
                        DownloadPreloadPlan::Run {
                            attempt_id,
                            prefer_gpu,
                        } => {
                            this.push(
                                "models.changed",
                                serde_json::to_value(this.models_snapshot()).unwrap_or(Value::Null),
                            );
                            this.push_onboarding_changed();
                            this.refresh_idle_indicator_if_applicable();
                            this.run_preload_and_record(&id, source, attempt_id, prefer_gpu)
                                .await;
                        }
                        DownloadPreloadPlan::Failed(msg) => {
                            let started = Instant::now();
                            let kind = AnalyticsSanitizer::classify_model_error_kind(&msg);
                            this.emit_model_prepare_started(&id, source, "load", false);
                            this.emit_model_prepare_finished(
                                &id,
                                source,
                                "load",
                                false,
                                false,
                                started,
                                Some(kind),
                            );
                        }
                    }
                }
                Err(err) => {
                    let err_kind = AnalyticsSanitizer::classify_model_error_kind(&err.to_string());
                    if !cancel.is_cancelled() {
                        send_windows_toast(
                            "Falha ao baixar o modelo de fala",
                            &format!("Não foi possível baixar {id}. {err}"),
                            None,
                        );
                    }
                    if let Ok(mut dl) = this.downloads.lock() {
                        if dl
                            .dictation_active
                            .get(&id)
                            .is_some_and(|cur| cur.is_same(&cancel))
                        {
                            dl.dictation_active.remove(&id);
                            dl.dictation_source.remove(&id);
                            dl.dictation_status.insert(
                                id.clone(),
                                DownloadStatus {
                                    progress: 0.0,
                                    status_text: None,
                                    error: Some(err.to_string()),
                                    phase: DownloadPhase::Preparing,
                                },
                            );
                        }
                    }
                    this.emit_model_prepare_finished(
                        &id,
                        source,
                        "download",
                        true,
                        true,
                        dl_started,
                        Some(err_kind),
                    );
                }
            }

            this.push("models.changed", serde_json::to_value(this.models_snapshot()).unwrap_or(Value::Null));
            this.push("onboarding.changed", serde_json::to_value(this.onboarding_snapshot_dto()).unwrap_or(Value::Null));
            this.refresh_idle_indicator_if_applicable();
        });
    }

    async fn run_preload_and_record(
        self: &Arc<Self>,
        id: &str,
        source: indicator_policy::ModelPreparationSource,
        attempt_id: u64,
        prefer_gpu: Option<bool>,
    ) -> bool {
        self.emit_model_prepare_started(id, source, "load", false);
        let load_started = Instant::now();
        let display_name = dictation_model_spec(id)
            .map(|s| s.display_name)
            .unwrap_or(id);

        let stt_this = Arc::clone(self);
        let load_id = id.to_string();
        let preload_res = onboarding_gate::preload_model_with_timeout(
            onboarding_gate::MODEL_LOAD_TIMEOUT,
            display_name,
            move || match prefer_gpu {
                Some(gpu) => stt_this.stt.preload_attempt(&load_id, attempt_id, gpu),
                None => stt_this.stt.wait_for_attempt_timeout(
                    &load_id,
                    attempt_id,
                    onboarding_gate::MODEL_LOAD_TIMEOUT,
                ),
            },
        )
        .await;
        if preload_res.is_err() {
            self.stt.cancel_preload_attempt(attempt_id);
        }
        let preload_ok = preload_res.is_ok();
        let preload_err_kind = preload_res.as_ref().err().map(|(kind, _)| *kind);
        let mut was_loading = false;
        if let Ok(mut dl) = self.downloads.lock() {
            was_loading = dl
                .dictation_loading
                .as_ref()
                .is_some_and(|(cur, _)| cur == id)
                && dl.dictation_loading_attempt == Some(attempt_id);
            if was_loading {
                dl.dictation_loading = None;
                dl.dictation_loading_attempt = None;
                dl.dictation_source.remove(id);
                let error = preload_res.err().map(|(_, msg)| msg);
                dl.dictation_status.insert(
                    id.to_string(),
                    DownloadStatus {
                        progress: 1.0,
                        status_text: None,
                        error,
                        phase: DownloadPhase::Finalizing,
                    },
                );
            }
        }
        self.emit_model_prepare_finished(
            id,
            source,
            "load",
            false,
            false,
            load_started,
            preload_err_kind,
        );
        if was_loading && preload_ok {
            self.mark_local_model_loaded();
        }
        was_loading && preload_ok
    }

    fn spawn_preload_model(
        self: &Arc<Self>,
        model_id: &str,
        source: indicator_policy::ModelPreparationSource,
    ) {
        let id = model_id.to_string();
        let plan = {
            let mut dl = self.downloads.lock().expect("downloads lock poisoned");
            if self.active_dictation_model_id() != id {
                SpawnPreloadPlan::StaleSelection
            } else {
                let (plan, cancelled_other) = self.plan_preload_under_lock(&mut dl, &id, source);
                if let Some(attempt_id) = cancelled_other {
                    self.stt.cancel_preload_attempt(attempt_id);
                }
                plan
            }
        };
        self.finish_spawn_preload_plan(id, source, plan);
    }

    /// The speech model leaves memory while the built-in AI runs (the 12B needs it: on a PC with
    /// 16 GB, both and a long meeting did not fit) and comes back when the AI stops.
    pub fn share_memory_with_local_ai(self: &Arc<Self>) {
        let (before, after) = (Arc::downgrade(self), Arc::downgrade(self));
        crate::ai::local::set_hooks(crate::ai::local::ServerHooks {
            before_start: Box::new(move || {
                if let Some(state) = before.upgrade() {
                    let _turn = state.stt_lock.lock().unwrap_or_else(|e| e.into_inner());
                    state.stt.unload();
                    info!("speech model unloaded while the local AI runs");
                }
            }),
            after_stop: Box::new(move || {
                if let Some(state) = after.upgrade() {
                    state.preload_active_model_on_launch();
                }
            }),
        });
    }

    pub fn preload_active_model_on_launch(self: &Arc<Self>) {
        let s = self.settings.snapshot();
        if !s.onboarding_completed {
            return;
        }
        let model_id = self.active_dictation_model_id();
        if !is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
            return;
        }
        self.spawn_preload_model(&model_id, indicator_policy::ModelPreparationSource::AppLaunch);
    }

    pub fn select_dictation_model(self: &Arc<Self>, model_id: &str) -> Result<()> {
        if dictation_model_spec(model_id).is_none() {
            return Err(anyhow!("Modelo de ditado desconhecido: {model_id}"));
        }
        let plan = {
            let mut dl = self.downloads.lock().expect("downloads lock poisoned");
            let is_downloaded = is_dictation_model_downloaded(&self.paths.models_dir, model_id);
            self.settings.update(|s| {
                s.selected_model_id = model_id.to_string();
            })?;
            if is_downloaded {
                let (plan, cancelled_other) = self.plan_preload_under_lock(
                    &mut dl,
                    model_id,
                    indicator_policy::ModelPreparationSource::Settings,
                );
                if let Some(attempt_id) = cancelled_other {
                    self.stt.cancel_preload_attempt(attempt_id);
                }
                Some(plan)
            } else {
                if let Some(attempt_id) = dl.cancel_other_loading(model_id) {
                    self.stt.cancel_preload_attempt(attempt_id);
                }
                None
            }
        };
        if let Some(plan) = plan {
            self.finish_spawn_preload_plan(
                model_id.to_string(),
                indicator_policy::ModelPreparationSource::Settings,
                plan,
            );
        } else {
            self.push(
                "models.changed",
                serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null),
            );
            self.push_onboarding_changed();
            self.refresh_idle_indicator_if_applicable();
        }
        Ok(())
    }

    pub fn delete_dictation_model(self: &Arc<Self>, model_id: &str) -> Result<()> {
        if dictation_model_spec(model_id).is_none() {
            return Err(anyhow!("Modelo de ditado desconhecido: {model_id}"));
        }
        if let Ok(mut dl) = self.downloads.lock() {
            if let Some(tok) = dl.dictation_active.remove(model_id) {
                tok.cancel();
            }
            dl.dictation_status.remove(model_id);
            dl.dictation_source.remove(model_id);
            if dl.dictation_loading.as_ref().is_some_and(|(cur, _)| cur == model_id) {
                dl.dictation_loading = None;
                if let Some(attempt_id) = dl.dictation_loading_attempt.take() {
                    self.stt.cancel_preload_attempt(attempt_id);
                }
            }
        }
        self.stt.unload_if(model_id);
        self.downloader.delete_dictation_model(model_id)?;
        self.push("models.changed", serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null));
        self.push("onboarding.changed", serde_json::to_value(self.onboarding_snapshot_dto()).unwrap_or(Value::Null));
        self.refresh_idle_indicator_if_applicable();
        Ok(())
    }

    pub fn spawn_download_meeting_backend(self: &Arc<Self>, backend_id: &str) {
        let Some(spec) = meeting_backend_catalog().into_iter().find(|m| m.id == backend_id) else {
            return;
        };
        let _ = self.settings.update(|s| {
            s.meeting_transcription_backend = backend_id.to_string();
        });
        let Some(dict_id) = spec.shared_dictation_model_id else {
            self.push("models.changed", serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null));
            return;
        };

        let cancel = DownloadCancelToken::new();
        let bid = backend_id.to_string();
        {
            let mut dl = self.downloads.lock().expect("downloads lock poisoned");
            if dl.meeting_active.contains_key(&bid) {
                return;
            }
            dl.meeting_active.insert(bid.clone(), cancel.clone());
            dl.meeting_status.insert(
                bid.clone(),
                DownloadStatus {
                    progress: 0.0,
                    status_text: Some("Baixando o modelo de reuniões…".to_string()),
                    error: None,
                    phase: DownloadPhase::Preparing,
                },
            );
        }
        self.push("models.changed", serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null));
        self.refresh_idle_indicator_if_applicable();

        let this = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let pstate = Arc::clone(&this);
            let pbid = bid.clone();
            let throttle = Mutex::new((None::<Instant>, None::<DownloadPhase>));
            let cb = Arc::new(move |prog: crate::models::DownloadProgress| {
                let phase = prog.phase;
                let fraction = prog.fraction;
                if let Ok(mut dl) = pstate.downloads.lock() {
                    dl.meeting_status.insert(
                        pbid.clone(),
                        DownloadStatus {
                            progress: fraction,
                            status_text: Some(prog.status_text),
                            error: None,
                            phase,
                        },
                    );
                }
                pstate.push(
                    "models.changed",
                    serde_json::to_value(pstate.models_snapshot()).unwrap_or(Value::Null),
                );
                pstate.maybe_refresh_transfer_indicator(&throttle, phase, fraction);
            });
            let res = this
                .downloader
                .download_dictation_model(dict_id, cancel, Some(cb))
                .await;
            if let Ok(mut dl) = this.downloads.lock() {
                dl.meeting_active.remove(&bid);
                match res {
                    Ok(_) => {
                        dl.meeting_status.insert(
                            bid.clone(),
                            DownloadStatus {
                                progress: 1.0,
                                status_text: None,
                                error: None,
                                phase: DownloadPhase::Finalizing,
                            },
                        );
                    }
                    Err(e) => {
                        send_windows_toast(
                            "Falha ao baixar o modelo de reuniões",
                            &format!("Não foi possível baixar {bid}. {e}"),
                            None,
                        );
                        dl.meeting_status.insert(
                            bid.clone(),
                            DownloadStatus {
                                progress: 0.0,
                                status_text: None,
                                error: Some(e.to_string()),
                                phase: DownloadPhase::Preparing,
                            },
                        );
                    }
                }
            }
            this.push("models.changed", serde_json::to_value(this.models_snapshot()).unwrap_or(Value::Null));
            this.refresh_idle_indicator_if_applicable();
        });
    }

    pub fn spawn_download_speaker_model(self: &Arc<Self>, speaker_id: &str) {
        if speaker_model_spec(speaker_id).is_none() {
            return;
        }
        let sid = speaker_id.to_string();
        let cancel = DownloadCancelToken::new();
        {
            let mut dl = self.downloads.lock().expect("downloads lock poisoned");
            if dl.speaker_active.contains_key(&sid) {
                return;
            }
            dl.speaker_active.insert(sid.clone(), cancel.clone());
            dl.speaker_status.insert(
                sid.clone(),
                DownloadStatus {
                    progress: 0.0,
                    status_text: Some("Baixando o modelo de participantes…".to_string()),
                    error: None,
                    phase: DownloadPhase::Preparing,
                },
            );
        }
        self.push("models.changed", serde_json::to_value(self.models_snapshot()).unwrap_or(Value::Null));

        let this = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let pstate = Arc::clone(&this);
            let psid = sid.clone();
            let cb = Arc::new(move |prog: crate::models::DownloadProgress| {
                if let Ok(mut dl) = pstate.downloads.lock() {
                    dl.speaker_status.insert(
                        psid.clone(),
                        DownloadStatus {
                            progress: prog.fraction,
                            status_text: Some(prog.status_text),
                            error: None,
                            phase: prog.phase,
                        },
                    );
                }
                pstate.push(
                    "models.changed",
                    serde_json::to_value(pstate.models_snapshot()).unwrap_or(Value::Null),
                );
            });
            let res = this
                .downloader
                .download_speaker_model(&sid, cancel, Some(cb))
                .await;
            if let Ok(mut dl) = this.downloads.lock() {
                dl.speaker_active.remove(&sid);
                match res {
                    Ok(_) => {
                        dl.speaker_status.insert(
                            sid.clone(),
                            DownloadStatus {
                                progress: 1.0,
                                status_text: None,
                                error: None,
                                phase: DownloadPhase::Finalizing,
                            },
                        );
                    }
                    Err(e) => {
                        send_windows_toast(
                            "Falha ao baixar o modelo de participantes",
                            &format!("Não foi possível baixar {sid}. {e}"),
                            None,
                        );
                        dl.speaker_status.insert(
                            sid.clone(),
                            DownloadStatus {
                                progress: 0.0,
                                status_text: None,
                                error: Some(e.to_string()),
                                phase: DownloadPhase::Preparing,
                            },
                        );
                    }
                }
            }
            this.push("models.changed", serde_json::to_value(this.models_snapshot()).unwrap_or(Value::Null));
            this.push("voice.enrollState", serde_json::to_value(this.voice_status_dto()).unwrap_or(Value::Null));
        });
    }

    pub fn voice_status_dto(&self) -> VoiceProfileStatusDTO {
        let s = self.settings.snapshot();
        let speaker_ready = is_speaker_model_downloaded(&self.paths.models_dir, "recording")
            || is_speaker_model_downloaded(&self.paths.models_dir, "room");
        let (_, routing) = self.resolve_mic_routing();
        self.voice_enrollment.status(
            s.meeting_voiceprint_learning_enabled,
            s.save_audio_enabled,
            speaker_ready,
            routing.resolved_device.is_some(),
        )
    }

    pub fn spawn_voice_enrollment_push_loop(self: &Arc<Self>) {
        if self.voice_enroll_push_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(80)).await;
                let st = this.voice_status_dto();
                let still_active = st.is_recording || st.is_saving;
                this.push(
                    "voice.enrollState",
                    serde_json::to_value(&st).unwrap_or(Value::Null),
                );
                if !still_active {
                    break;
                }
            }
            this.voice_enroll_push_running.store(false, Ordering::SeqCst);
        });
    }

    pub fn onboarding_snapshot_dto(&self) -> OnboardingSnapshotDTO {
        let (s, model_id, downloaded, is_dl, is_loading, st) = match self.downloads.lock() {
            Ok(d) => {
                let s = self.settings.snapshot();
                let model_id = if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id.clone()
                };
                let downloaded = is_dictation_model_downloaded(&self.paths.models_dir, &model_id);
                let is_dl = d.dictation_active.contains_key(&model_id);
                let is_loading = d
                    .dictation_loading
                    .as_ref()
                    .is_some_and(|(cur, _)| cur == &model_id);
                let st = d.dictation_status.get(&model_id).cloned();
                (s, model_id, downloaded, is_dl, is_loading, st)
            }
            Err(_) => {
                let s = self.settings.snapshot();
                let model_id = if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id.clone()
                };
                let downloaded = is_dictation_model_downloaded(&self.paths.models_dir, &model_id);
                (s, model_id, downloaded, false, false, None)
            }
        };
        let onb = self
            .onboarding
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let (devices, _routing) = self.resolve_mic_routing();
        let available_mics: Vec<MicOption> = devices
            .iter()
            .filter(|d| d.is_available)
            .map(|d| MicOption {
                uid: d.id.clone(),
                name: d.name.clone(),
            })
            .collect();

        let step = if s.onboarding_resume_step.trim().is_empty() {
            "welcome".to_string()
        } else {
            s.onboarding_resume_step.clone()
        };
        let step_index = onboarding_gate::step_index(&step);

        let display_name = dictation_model_spec(&model_id)
            .map(|m| m.display_name.to_string())
            .unwrap_or_else(|| "Parakeet v3".to_string());
        let status_text = st
            .as_ref()
            .and_then(|v| v.status_text.clone())
            .or_else(|| is_loading.then(|| onboarding_gate::LOADING_MODEL_STATUS.to_string()));
        let model_error = st.as_ref().and_then(|v| v.error.clone());
        let is_preparing = is_dl || is_loading;
        let ready = onboarding_gate::model_ready(
            downloaded,
            is_preparing,
            status_text.as_deref(),
            model_error.as_deref(),
        );

        let is_recording = self
            .dictation
            .lock()
            .map(|d| d.is_recording)
            .unwrap_or(false);
        let has_mic = !available_mics.is_empty();

        let mcp_snap = self.mcp_manager.clients_snapshot(s.mcp_server_enabled);
        let detected_agent_clients: Vec<String> = mcp_snap
            .clients
            .into_iter()
            .filter(|c| c.detected)
            .map(|c| c.name)
            .collect();

        OnboardingSnapshotDTO {
            step,
            local_only: s.local_only_mode,
            step_index,
            total_steps: 5,
            trigger_key: s.hotkey_trigger.clone(),
            trigger_key_label: hotkey_trigger_display_name(&s.hotkey_trigger),
            trigger_short_name: hotkey_trigger_keycap_name(&s.hotkey_trigger),
            hotkey_mode: s.hotkey_mode.clone(),
            trigger_options: hotkey_trigger_options(&s.hotkey_trigger, &s.hotkey_alternate_triggers),
            fn_fallback_reason: None,
            selected_mic: onboarding_gate::selected_mic(
                s.input_device_uid.as_deref(),
                s.follow_system_microphone,
                &s.microphone_selection,
            ),
            available_mics,
            permissions: OnboardingPermissionsDTO {
                microphone: has_mic,
                microphone_not_determined: false,
                accessibility: true,
                accessibility_prompt_fired: onb.accessibility_prompt_fired,
                input_monitoring: true,
                input_monitoring_prompt_fired: onb.input_monitoring_prompt_fired,
                all_granted: has_mic,
            },
            model: OnboardingModelDTO {
                id: model_id,
                display_name,
                ready,
                is_downloading: is_preparing,
                progress: if downloaded && !is_dl {
                    1.0
                } else {
                    st.as_ref().map(|v| v.progress).unwrap_or(0.0)
                },
                status_text,
                error: model_error.clone(),
            },
            is_recording,
            is_finishing_capture: onb.is_finishing_capture,
            practice_outcome: onb.practice_outcome.clone(),
            practice_preview: onb.practice_preview,
            delivered_app_name: onb.delivered_app_name,
            failed_attempts: onb.failed_attempts,
            last_failure_was_microphone_start: onb.last_failure_was_mic_start,
            skip_reason: onboarding_gate::skip_reason(
                onb.practice_outcome.as_deref(),
                model_error.is_some(),
                onb.failed_attempts,
                onb.skip_delay_elapsed,
            )
            .map(str::to_string),
            can_continue_practice: onboarding_gate::can_continue_practice(onb.practice_outcome.as_deref()),
            shows_microphone_picker: onboarding_gate::shows_microphone_picker(onb.practice_outcome.as_deref()),
            detected_agent_clients,
            agent_access_enabled: onboarding_gate::agent_access_default(onb.agent_access_default),
        }
    }

    /// Pushes a fresh onboarding snapshot to every surface listening for it.
    pub fn push_onboarding_changed(&self) {
        self.push(
            "onboarding.changed",
            serde_json::to_value(self.onboarding_snapshot_dto()).unwrap_or(Value::Null),
        );
    }

    /// Onboarding is open (first run, or reopened from Settings).
    pub fn onboarding_active(&self) -> bool {
        !self.settings.snapshot().onboarding_completed
    }

    /// Clears the practice outcome, counters and timer so a reopened
    /// onboarding starts clean. Prompt flags reset too: the user may need them again.
    pub fn reset_onboarding_runtime(&self) {
        let s = self.settings.snapshot();
        let reopened_with = s
            .onboarding_completed
            .then_some(s.agent_access_enabled || s.mcp_server_enabled || s.local_api_enabled);
        if let Ok(mut onb) = self.onboarding.lock() {
            let next_generation = onb.practice_timer_generation.wrapping_add(1);
            *onb = OnboardingRuntimeState::default();
            onb.practice_timer_generation = next_generation;
            onb.agent_access_default = reopened_with;
        }
    }

    /// Cancels a pending practice skip timer without touching the outcome.
    pub fn cancel_onboarding_practice_timer(&self) {
        if let Ok(mut onb) = self.onboarding.lock() {
            onb.practice_timer_generation = onb.practice_timer_generation.wrapping_add(1);
            onb.skip_delay_elapsed = false;
        }
    }

    /// Called whenever onboarding lands on a step: arms the practice gate on
    /// `practice` and cancels its timer everywhere else.
    pub fn onboarding_enter_step(self: &Arc<Self>, step: &str) {
        if step == "practice" {
            self.arm_onboarding_practice();
        } else {
            self.cancel_onboarding_practice_timer();
        }
    }

    /// Practice step entry: someone who already dictated on this PC can
    /// continue at once; everyone else gets a clean slate and a 30s timer
    /// after which "Skip for now" appears.
    pub fn arm_onboarding_practice(self: &Arc<Self>) {
        let existing_dictations = self.store.count_dictations().unwrap_or(0);
        let generation = {
            let Ok(mut onb) = self.onboarding.lock() else { return };
            onb.practice_timer_generation = onb.practice_timer_generation.wrapping_add(1);
            onb.skip_delay_elapsed = false;
            if onb.practice_outcome.is_some() {
                return;
            }
            onb.practice_preview = None;
            onb.delivered_app_name = None;
            if existing_dictations > 0 {
                onb.practice_outcome = Some("already_activated".to_string());
                return;
            }
            onb.practice_timer_generation
        };
        let this = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(onboarding_gate::SKIP_DELAY).await;
            let fire = match this.onboarding.lock() {
                Ok(mut onb) if onb.practice_timer_generation == generation => {
                    onb.skip_delay_elapsed = true;
                    true
                }
                _ => false,
            };
            if fire {
                this.push_onboarding_changed();
            }
        });
    }

    /// A practice attempt ended without a transcript. `mic_start` marks a
    /// recording that never opened the microphone, so the hint points there.
    pub fn record_onboarding_practice_failure(&self, mic_start: bool) {
        if !self.onboarding_active() {
            return;
        }
        if let Ok(mut onb) = self.onboarding.lock() {
            onb.is_finishing_capture = false;
            if onb.practice_outcome.is_none() {
                onb.failed_attempts += 1;
                onb.last_failure_was_mic_start = mic_start;
            }
        }
        self.push_onboarding_changed();
    }

    /// First run on a fresh PC: fetch the default speech model in the
    /// background while the user reads the welcome step, like macOS does.
    /// Called from the GUI entry point only, so `AppState::new` (and every
    /// unit test) never starts a network download.
    pub fn prefetch_onboarding_model_if_needed(self: &Arc<Self>) {
        self.suit_meeting_model_to_this_computer();
        let s = self.settings.snapshot();
        if s.onboarding_completed {
            return;
        }
        let model_id = self.active_dictation_model_id();
        if is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
            self.spawn_preload_model(
                &model_id,
                indicator_policy::ModelPreparationSource::OnboardingPrefetch,
            );
            return;
        }
        let already = self
            .downloads
            .lock()
            .map(|d| d.dictation_active.contains_key(&model_id))
            .unwrap_or(true);
        if !already {
            info!(model = %model_id, "Prefetching speech model during onboarding");
            self.spawn_download_dictation_model_with_source(
                &model_id,
                indicator_policy::ModelPreparationSource::OnboardingPrefetch,
            );
        }
    }

    pub fn run_post_processing(
        &self,
        raw_text: &str,
        timings: &[TranscriptTokenTiming],
        ctx: Option<&ActiveWindowContext>,
        language: Option<&str>,
    ) -> crate::text_processing::PostProcessingResult {
        let s = self.settings.snapshot();
        let cfg = PostProcessingConfiguration {
            remove_fillers_enabled: s.remove_fillers_enabled,
            remove_false_starts_enabled: s.remove_false_starts_enabled,
            itn_enabled: s.itn_enabled,
            auto_punctuation_enabled: s.auto_punctuation_enabled,
            bullet_points_enabled: s.bullet_points_enabled,
            ..Default::default()
        };

        let corrections: Vec<DictionaryCorrectionSnapshot> = self
            .store
            .list_dictionary_words(false)
            .unwrap_or_default()
            .into_iter()
            .map(|w| DictionaryCorrectionSnapshot::new(w.spoken, w.written))
            .collect();

        let smart_links: Vec<SmartLink> = self
            .store
            .list_smart_links()
            .unwrap_or_default()
            .into_iter()
            .map(|sl| SmartLink {
                trigger: sl.trigger,
                url: sl.url,
                label: if sl.label.trim().is_empty() {
                    None
                } else {
                    Some(sl.label)
                },
                is_enabled: sl.is_enabled,
            })
            .collect();

        let mut full_cfg = cfg;
        full_cfg.smart_links = smart_links;

        let packet = ctx.map(|c| ContextPacket {
            app_name: Some(c.app_name.clone()),
            window_title: Some(c.window_title.clone()),
            entities: Vec::<ContextEntity>::new(),
        });

        PostProcessor::run(
            raw_text,
            &full_cfg,
            &corrections,
            packet.as_ref(),
            timings,
            language,
        )
    }

    pub fn build_context_json(ctx: Option<&ActiveWindowContext>, hipaa_mode: bool) -> Option<String> {
        let c = ctx?;
        if hipaa_mode || c.is_excluded {
            return None;
        }
        let mut entities: Vec<(&str, ContextEntityKind)> = Vec::new();
        if !c.window_title.trim().is_empty() {
            entities.push((c.window_title.as_str(), ContextEntityKind::AppTerm));
        }
        let _ = entities;
        serde_json::to_string(&json!({
            "appName": c.app_name,
            "bundleId": c.bundle_id,
            "windowTitle": c.window_title,
            "url": c.url_hint,
        }))
        .ok()
    }

    /// Starts dictation or voice memo capture (`mode`: `"dictation" | "command" | "memo"`).
    pub fn start_dictation(self: Arc<Self>, mode: &str) -> Result<Value> {
        let mode_str = mode.to_string();
        let s = self.settings.snapshot();
        let new_session_id = Uuid::new_v4().to_string();
        let started_at_iso = Utc::now().to_rfc3339();
        {
            let mut guard = self.dictation.lock().expect("dictation lock poisoned");
            if guard.is_recording || matches!(guard.phase.as_str(), "starting" | "transcribing") {
                if mode_str == "memo"
                    && guard.mode == "dictation"
                    && guard
                        .started_instant
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(600))
                {
                    guard.mode = "memo".to_string();
                    let payload = json!({
                        "isRecording": guard.is_recording,
                        "startedAt": guard.started_at_iso,
                        "source": guard.mode,
                        "micName": guard.active_mic_name,
                    });
                    drop(guard);
                    self.push("recording.changed", payload.clone());
                    self.refresh_active_indicator();
                    return Ok(payload);
                }
                return Ok(json!({
                    "isRecording": guard.is_recording,
                    "startedAt": guard.started_at_iso,
                    "source": guard.mode,
                    "micName": guard.active_mic_name,
                }));
            }
            guard.phase = "starting".to_string();
            guard.is_recording = true;
            guard.capture_generation = guard.capture_generation.wrapping_add(1);
            guard.session_id = Some(new_session_id.clone());
            guard.mode = mode_str.clone();
            guard.locked = false;
            guard.started_at_iso = Some(started_at_iso.clone());
            guard.started_instant = Some(Instant::now());
            guard.active_mic_name = None;
            guard.mic_fallback = false;
            guard.mic_unavailable_name = None;
            guard.available_mics.clear();
            guard.target_context = None;
            guard.target_caret = None;
            guard.target_window_rect = None;
            guard.last_live_text = None;
        }

        // Show the recording pill/indicator at trigger press before UIA, mic routing,
        // cue playback, audio ducking, or WASAPI session startup, and dismiss any error.
        self.mark_overlay_user_triggered();
        self.dismiss_error_immediately();
        if indicator_policy::shows_instant_trigger_overlay(&s.dictation_indicator_style) {
            self.update_indicator_from_settings("dictation", "recording", 0.0, None);
        }

        crate::win32::spacing::note_dictation_target();
        let target_context = if s.context_metadata_enabled && !s.hipaa_mode && mode_str != "memo" {
            Some(capture_active_window_context(
                &s.ambient_excluded_bundle_ids,
                s.selection_transform_enabled || mode_str == "command",
            ))
        } else {
            None
        };
        let target_hwnd = target_context.as_ref().map(|c| c.hwnd).unwrap_or(0);
        let target_window_rect = active_window_rect(target_hwnd);
        let target_caret = target_context
            .as_ref()
            .and_then(|c| c.caret_rect.as_ref())
            .map(|cr| IndicatorPoint {
                x: cr.x + cr.width,
                y: cr.y,
            })
            .or_else(|| active_caret_point(target_hwnd));

        let (devices, routing) = self.resolve_mic_routing();
        let device_uid = routing.resolved_device.as_ref().map(|d| d.id.clone());
        let mic_name = routing.resolved_device_name.clone();
        let mic_fallback = routing.is_fallback;
        let mic_unavailable_name = routing.unavailable_name.clone();
        let mic_opts: Vec<IndicatorMicOption> = devices
            .into_iter()
            .filter(|d| d.is_available)
            .map(|d| IndicatorMicOption {
                id: d.id,
                name: d.name,
                is_default: d.is_default,
            })
            .collect();
        if let Ok(mut guard) = self.dictation.lock() {
            if guard.session_id.as_deref() == Some(&new_session_id) {
                guard.active_mic_name = mic_name.clone();
                guard.mic_fallback = mic_fallback;
                guard.mic_unavailable_name = mic_unavailable_name;
                guard.available_mics = mic_opts;
                guard.target_caret = target_caret;
                guard.target_window_rect = target_window_rect;
            }
        }

        let save_wav_path = if s.save_audio_enabled && !s.hipaa_mode {
            Some(crate::recordings::dictation_path(&self.paths.audio_dir, &new_session_id))
        } else {
            None
        };

        play_cue(
            AudioCueKind::Start,
            s.sounds_enabled,
            s.sounds_volume as f32,
        );

        let meeting_active = self.is_meeting_recording();
        let ducker = if s.duck_system_audio_while_recording && !meeting_active {
            let mut d = SystemAudioDucker::new();
            if d.duck(0.25).is_ok() {
                Some(d)
            } else {
                None
            }
        } else {
            None
        };
        if meeting_active {
            self.set_meeting_mic_dictating(true);
        }

        let state_lvl = Arc::clone(&self);
        let mode_lvl = mode_str.clone();
        let mic_lvl = mic_name.clone();
        let on_level = Arc::new(move |snap: CaptureLevelSnapshot| {
            state_lvl.push(
                "mic.level",
                json!({
                    "level": snap.level,
                    "active": true,
                    "source": mode_lvl,
                    "micName": mic_lvl,
                }),
            );
            state_lvl.update_indicator_from_settings("dictation", "recording", snap.level, None);
        });

        let active_model_id = if s.selected_model_id.is_empty() {
            crate::models::DEFAULT_DICTATION_MODEL_ID
        } else {
            s.selected_model_id.as_str()
        };
        let model_family = AnalyticsSanitizer::classify_model_family(active_model_id);

        let session = match AudioCaptureSession::start(
            CaptureConfig {
                device_uid,
                save_wav_path,
                level_push_hz: 15,
                max_duration_secs: Some(if mode_str == "memo" { MEMO_MAX_SECS } else { DICTATION_MAX_SECS }),
            },
            Some(on_level),
            None,
        ) {
            Ok(sess) => sess,
            Err(err) => {
                self.set_meeting_mic_dictating(false);
                let mut cleared_current = false;
                if let Ok(mut guard) = self.dictation.lock() {
                    if guard.session_id.as_deref() == Some(&new_session_id) {
                        guard.phase = "idle".to_string();
                        guard.is_recording = false;
                        guard.session_id = None;
                        guard.started_at_iso = None;
                        guard.started_instant = None;
                        cleared_current = true;
                    }
                }
                drop(ducker);
                if cleared_current {
                    // The pill already shows "recording" from the trigger press. Go straight
                    // to the error state instead of idle: an idle refresh hides the window and
                    // the caller's error re-shows it, which flickers the overlay.
                    self.show_dictation_error(err.to_string());
                }
                self.record_onboarding_practice_failure(true);
                let err_event = if mode_str == "memo" {
                    "memo_error"
                } else {
                    "dictation_error"
                };
                self.analytics.capture(
                    err_event,
                    build_props([
                        ("stage", json!("start")),
                        (
                            "error_kind",
                            json!(AnalyticsSanitizer::classify_dictation_error_kind(
                                &err.to_string()
                            )),
                        ),
                        ("model_family", json!(model_family)),
                        ("mode", json!(mode_str)),
                    ]),
                );
                return Err(err);
            }
        };

        let resolved_mic_name = Some(session.device_name())
            .filter(|v| !v.is_empty())
            .or(mic_name);

        let committed = {
            let mut guard = self.dictation.lock().expect("dictation lock poisoned");
            if guard.session_id.as_deref() != Some(&new_session_id) {
                false
            } else {
                guard.phase = "recording".to_string();
                guard.is_recording = true;
                guard.active_mic_name = resolved_mic_name.clone();
                guard.session = Some(session);
                guard.ducker = ducker;
                guard.target_context = target_context;
                guard.target_caret = target_caret;
                guard.target_window_rect = target_window_rect;
                true
            }
        };
        if !committed {
            self.set_meeting_mic_dictating(false);
            return Ok(json!({
                "isRecording": false,
                "startedAt": null,
                "source": null,
                "micName": null,
            }));
        }

        self.emit_host(HostEvent::TrayState(TrayVisualState::Recording));
        self.update_indicator_from_settings("dictation", "recording", 0.0, None);
        let payload = json!({
            "isRecording": true,
            "startedAt": started_at_iso,
            "source": mode_str,
            "micName": resolved_mic_name,
        });
        self.push("recording.changed", payload.clone());
        if let Ok(hh) = self.hotkey_handle.lock() {
            if let Some(ref h) = *hh {
                h.sync_recording_active(true);
            }
        }
        Arc::clone(&self).watch_dictation_capture(new_session_id.clone(), mode_str == "memo");
        if !s.onboarding_completed {
            self.push_onboarding_changed();
        }
        if mode_str == "dictation" {
            self.analytics.capture(
                "dictation_started",
                build_props([
                    ("mode", json!(mode_str)),
                    ("model_family", json!(model_family)),
                    ("hotkey_mode", json!(s.hotkey_mode)),
                    ("mic_fallback", json!(mic_fallback)),
                ]),
            );
        }
        Ok(payload)
    }

    /// A command said over a selection ("deixa mais curto", "traduz para o inglês") that the
    /// fast path doesn't know, carried out by the AI on the selected text.
    fn rewrite_selection_with_ai(&self, command: &str, selected: &str, ai_cfg: &AIEngineConfig) -> SelectionRewrite {
        const NOT_A_COMMAND: &str = "NAO_E_COMANDO";
        if ai_cfg.mode == AIProcessingMode::Offline {
            return SelectionRewrite::Failed(
                "Para reescrever com um pedido assim, é preciso uma IA (Configurações › IA). Sem IA, dá para pedir: maiúsculas, minúsculas, lista com marcadores, lista numerada, ordem alfabética, um parágrafo só, tirar os emojis.".to_string(),
            );
        }
        let system = format!(
            "Você edita um trecho de texto seguindo um pedido falado. Aplique só o que o pedido diz, \
             mantenha o idioma do texto (a não ser que o pedido seja traduzir) e devolva apenas o texto \
             final, sem aspas, sem comentários, sem explicar. Se a fala não for um pedido para mudar o \
             texto (por exemplo, uma frase para ficar no lugar dele), responda só {NOT_A_COMMAND}."
        );
        let user = format!("Pedido: {command}\n\nTexto selecionado:\n{selected}");
        let max_tokens = (selected.chars().count() / 2 + 400).min(4000) as u32;
        let rt = self.tokio_rt.clone();
        let answer = tokio::task::block_in_place(|| {
            rt.block_on(async {
                // The built-in AI may have to start its model first.
                tokio::time::timeout(
                    Duration::from_secs(90),
                    AIEngineService::complete_explained(&system, &user, AITaskKind::SelectionTransform, ai_cfg, max_tokens),
                )
                .await
            })
        });
        match answer {
            Ok(Ok((text, _))) => {
                let text = text.trim().trim_matches('"').trim();
                if text.is_empty() {
                    SelectionRewrite::Failed("A IA respondeu vazio. Tente de novo.".to_string())
                } else if text.contains(NOT_A_COMMAND) {
                    SelectionRewrite::NotACommand
                } else {
                    SelectionRewrite::Done(text.to_string())
                }
            }
            Ok(Err(None)) => SelectionRewrite::Failed(
                "Nenhuma IA está pronta para isso. Confira Configurações › IA.".to_string(),
            ),
            Ok(Err(Some(why))) => SelectionRewrite::Failed(format!("A IA não respondeu ({why}). Tente de novo.")),
            Err(_) => SelectionRewrite::Failed("A IA demorou demais para responder. Tente de novo.".to_string()),
        }
    }

    /// Deletes what is older than the history limit (`days`; 0 keeps everything), with its
    /// recordings and Markdown copies. True when something was deleted.
    fn prune_expired_history(&self, days: i32) -> bool {
        if days <= 0 {
            return false;
        }
        match self.store.prune_by_retention(i64::from(days)) {
            Ok(report) => {
                let deleted = report.dictations_deleted + report.memos_deleted + report.meetings_deleted;
                crate::recordings::erase_pruned(&self.store, &self.archive, &self.paths.audio_dir, &report);
                if deleted > 0 {
                    self.store.flush_deleted();
                    tracing::info!(deleted, days, "expired history cleared");
                }
                deleted > 0
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not clear the expired history");
                false
            }
        }
    }

    /// The microphone can stop on its own (the length limit, a device unplugged): the screen
    /// would go on saying "gravando" while nothing more is heard. This notices it, finishes the
    /// dictation with what was heard so far (pasted as usual) and says why it stopped.
    fn watch_dictation_capture(self: Arc<Self>, session_id: String, memo: bool) {
        let spawned = std::thread::Builder::new().name("dictation-watch".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let stopped_alone = {
                let Ok(guard) = self.dictation.lock() else { return };
                if guard.session_id.as_deref() != Some(session_id.as_str()) || !guard.is_recording {
                    return;
                }
                match guard.session.as_ref() {
                    Some(sess) if !sess.is_running() => Some(sess.last_error()),
                    Some(_) => None,
                    None => return,
                }
            };
            let Some(error) = stopped_alone else { continue };
            let what = if memo { "O memo" } else { "O ditado" };
            let body = match &error {
                Some(err) => {
                    warn!(error = %err, "dictation: the microphone stopped during the recording");
                    format!("{what} parou porque o microfone deixou de responder ({err}). O que foi dito até ali foi salvo.")
                }
                None => {
                    let mins = (if memo { MEMO_MAX_SECS } else { DICTATION_MAX_SECS } / 60.0).round();
                    format!("{what} chegou ao limite de {mins} minutos e parou. O que foi dito até ali foi salvo; para continuar, comece outro.")
                }
            };
            if let Err(err) = Arc::clone(&self).stop_dictation() {
                warn!(error = %err, "dictation: could not finish after the microphone stopped");
            }
            send_windows_toast("Gravação encerrada", &body, None);
            return;
        });
        if let Err(err) = spawned {
            warn!(error = %err, "dictation: could not watch the microphone");
        }
    }

    /// Stops dictation / memo recording, runs local ONNX STT + ITN + post-processing + paste,
    /// and saves the entry cleanly to SQLite & Markdown archive.
    pub fn stop_dictation(self: Arc<Self>) -> Result<Value> {
        let (session, ducker, mode, started_iso, elapsed_fallback, target_ctx, sess_id) = {
            let mut guard = self.dictation.lock().expect("dictation lock poisoned");
            if !guard.is_recording {
                return Ok(json!({
                    "isRecording": false,
                    "startedAt": null,
                    "source": null,
                    "micName": null,
                }));
            }
            guard.is_recording = false;
            guard.phase = "transcribing".to_string();
            let sess = guard.session.take();
            let duck = guard.ducker.take();
            let md = guard.mode.clone();
            let iso = guard.started_at_iso.take();
            let el = guard
                .started_instant
                .take()
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0);
            let ctx = guard.target_context.take();
            let sid = guard.session_id.clone();
            (sess, duck, md, iso, el, ctx, sid)
        };

        self.set_meeting_mic_dictating(false);
        if let Ok(hh) = self.hotkey_handle.lock() {
            if let Some(ref h) = *hh {
                h.sync_recording_active(false);
            }
        }

        let s = self.settings.snapshot();
        play_cue(
            AudioCueKind::Stop,
            s.sounds_enabled,
            s.sounds_volume as f32,
        );
        if let Some(mut d) = ducker {
            let _ = d.restore();
        }

        self.update_indicator_from_settings("dictation", "transcribing", 0.0, None);
        self.emit_host(HostEvent::TrayState(if self.is_meeting_recording() {
            TrayVisualState::Meeting
        } else {
            TrayVisualState::Idle
        }));

        let idle_payload = json!({
            "isRecording": false,
            "startedAt": null,
            "source": null,
            "micName": null,
        });

        let onboarding_open = !s.onboarding_completed;
        let Some(sess) = session else {
            if let Ok(mut g) = self.dictation.lock() {
                if g.session_id == sess_id {
                    g.phase = "idle".to_string();
                    g.session_id = None;
                }
            }
            self.restore_indicator_after_transient();
            self.push("recording.changed", idle_payload.clone());
            if onboarding_open {
                if let Ok(mut onb) = self.onboarding.lock() {
                    onb.is_finishing_capture = false;
                }
                self.push_onboarding_changed();
            }
            return Ok(idle_payload);
        };

        // Onboarding shows "Transcribing…" from key release until the text lands.
        if onboarding_open {
            if let Ok(mut onb) = self.onboarding.lock() {
                onb.is_finishing_capture = true;
            }
            self.push_onboarding_changed();
        }
        // Dictating into Entrelinhas's own onboarding window (its practice pad, or
        // nowhere in particular) is not delivery to another app.
        let own_pid = std::process::id();
        let self_targeted = target_ctx.as_ref().is_some_and(|c| c.pid == own_pid);
        let external_app_name = target_ctx
            .as_ref()
            .filter(|c| c.pid != own_pid && !c.app_name.trim().is_empty())
            .map(|c| c.app_name.clone());

        let model_id = if s.selected_model_id.is_empty() {
            crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
        } else {
            s.selected_model_id.clone()
        };
        let model_family = AnalyticsSanitizer::classify_model_family(&model_id);
        let pipeline_started = Instant::now();

        struct DictationStopTelemetry {
            final_text: String,
            show_clipboard_hint: bool,
            // A command said over a selection that nothing carried out: nothing was pasted.
            kept_selection: bool,
            duration_secs: f64,
            transcription_ms: u64,
            post_process_ms: u64,
            cleanup_ms: u64,
            paste_ms: u64,
            did_paste: bool,
            copied_to_clipboard: bool,
            auto_sent: bool,
            paste_method_used: Option<&'static str>,
            used_cleanup: bool,
            cleanup_engine: Option<String>,
            used_transform: bool,
            cleanup_attempted: bool,
            transform_attempted: bool,
        }

        let result: Result<DictationStopTelemetry> = (|| {
            let capture = sess.stop()?;
            let duration_secs = capture.duration_secs.max(elapsed_fallback);

            let lang = if s.transcription_language == "auto" {
                None
            } else {
                Some(s.transcription_language.as_str())
            };

            if !is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
                return Err(anyhow!(
                    "O modelo de fala '{model_id}' ainda não foi baixado. Abra Configurações > Modelos de fala para baixá-lo."
                ));
            }
            struct SttWaitGuard<'a>(&'a AtomicBool);
            impl Drop for SttWaitGuard<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let stt_started = Instant::now();
            let stt_out = {
                self.dictation_waiting_stt.store(true, Ordering::Release);
                let wait_guard = SttWaitGuard(&self.dictation_waiting_stt);
                let _lock = self.stt_lock.lock().expect("stt lock poisoned");
                drop(wait_guard);
                let cohere_style = if s.remove_fillers_enabled && s.remove_false_starts_enabled {
                    crate::models::transcribe_ffi::TranscriptStyle::Clean
                } else {
                    crate::models::transcribe_ffi::TranscriptStyle::Verbatim
                };
                self.stt.transcribe_samples_with_options(
                    &model_id,
                    &capture.samples_16k,
                    lang,
                    &s.primed_languages,
                    cohere_style,
                )?
            };
            let transcription_ms = stt_started.elapsed().as_millis() as u64;
            self.mark_local_model_loaded();

            let timings: Vec<TranscriptTokenTiming> = stt_out
                .tokens
                .iter()
                .map(|t| TranscriptTokenTiming::new(t.text.clone(), t.start as f64, t.end as f64))
                .collect();

            let post_started = Instant::now();
            let post = self.run_post_processing(
                &stt_out.text,
                &timings,
                target_ctx.as_ref(),
                lang,
            );
            let post_process_ms = post_started.elapsed().as_millis() as u64;
            let mut final_text = post.text.trim().to_string();

            let mut transform_attempted = false;
            let mut used_transform = false;
            let mut cleanup_attempted = false;
            let mut used_cleanup = false;
            let mut cleanup_engine: Option<String> = None;
            let mut cleanup_ms: u64 = 0;
            // Said as a command over a selection that nothing could carry out: the selected
            // text stays as it was (pasting the command over it would erase it), and this says why.
            let mut not_pasted: Option<String> = None;

            if !final_text.is_empty() {
                let ai_cfg = self.ai_config();
                if s.selection_transform_enabled || mode == "command" {
                    if let Some(selected) = target_ctx
                        .as_ref()
                        .and_then(|c| c.selected_text.as_deref())
                        .filter(|t| !t.trim().is_empty())
                    {
                        transform_attempted = true;
                        let command = SelectionTransformSupport::command_safe_transcript(&stt_out.text, &final_text);
                        if let Some(fp) =
                            SelectionTransformSupport::apply_local_fast_path(&command, selected)
                                .or_else(|| SelectionTransformSupport::apply_local_fast_path(&final_text, selected))
                        {
                            final_text = fp.text;
                            used_transform = true;
                        } else if mode == "dictation"
                            && crate::text_processing::selection_transform::looks_like_spoken_command(&command)
                        {
                            match self.rewrite_selection_with_ai(&command, selected, &ai_cfg) {
                                SelectionRewrite::Done(text) => {
                                    final_text = text;
                                    used_transform = true;
                                }
                                // Words to put in its place after all: pasted as said.
                                SelectionRewrite::NotACommand => {}
                                SelectionRewrite::Failed(why) => {
                                    if ai_cfg.mode != AIProcessingMode::Offline
                                        || crate::text_processing::selection_transform::surely_spoken_command(&command)
                                    {
                                        not_pasted = Some(why);
                                    }
                                }
                            }
                        }
                    }
                }
                if ai_cfg.dictation_cleanup_enabled
                    && ai_cfg.mode != AIProcessingMode::Offline
                    && !used_transform
                    && not_pasted.is_none()
                {
                    cleanup_attempted = true;
                    let terms: Vec<String> = self
                        .store
                        .list_dictionary_words(false)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|w| w.written)
                        .collect();
                    let ctx_hint = target_ctx.as_ref().map(|c| c.app_name.clone());
                    let rt = self.tokio_rt.clone();
                    let cleanup_started = Instant::now();
                    let cleaned_opt = tokio::task::block_in_place(|| {
                        rt.block_on(AIEngineService::cleanup_dictation(
                            &final_text,
                            ctx_hint.as_deref(),
                            &terms,
                            &ai_cfg,
                        ))
                    });
                    cleanup_ms = cleanup_started.elapsed().as_millis() as u64;
                    if let Some((cleaned, engine)) = cleaned_opt {
                        if !cleaned.trim().is_empty() {
                            final_text = cleaned.trim().to_string();
                            used_cleanup = true;
                            cleanup_engine = Some(engine);
                        }
                    }
                }
            }

            let word_count = final_text.split_whitespace().count() as i64;
            let created_at = started_iso.unwrap_or_else(|| Utc::now().to_rfc3339());
            let id = Uuid::new_v4().to_string();
            let title = make_short_title(
                &final_text,
                if mode == "memo" {
                    "Memo de voz"
                } else if mode == "command" {
                    "Comando de voz"
                } else {
                    "Ditado"
                },
            );
            let audio_path_str = capture.wav_path.as_ref().map(|p| p.to_string_lossy().to_string());

            let mut show_clipboard_hint = false;
            let mut paste_ms: u64 = 0;
            let mut did_paste = false;
            let mut copied_to_clipboard = false;
            let mut auto_sent = false;
            let mut paste_method_used: Option<&'static str> = None;
            if !final_text.is_empty() {
                if mode == "memo" {
                    let memo = MemoRecord {
                        id: id.clone(),
                        title,
                        text: final_text.clone(),
                        created_at,
                        duration_seconds: duration_secs,
                        word_count,
                        audio_path: audio_path_str,
                        tags: Vec::new(),
                    };
                    self.store.insert_memo(&memo)?;
                    let _ = self.archive.write_memo(&memo);
                    self.memory.index_memo(&memo);
                } else if mode == "command" {
                    // Handled asynchronously below via `run_ai_command` so Command Mode
                    // never pastes into the active application or blocks subsequent captures.
                } else {
                    let rec = DictationRecord {
                        id: id.clone(),
                        title,
                        text: final_text.clone(),
                        raw_text: Some(stt_out.text.clone()),
                        created_at,
                        app_name: target_ctx.as_ref().map(|c| c.app_name.clone()),
                        bundle_id: target_ctx.as_ref().map(|c| c.bundle_id.clone()),
                        url: target_ctx.as_ref().and_then(|c| c.url_hint.clone()),
                        duration_seconds: duration_secs,
                        word_count,
                        folder_path: None,
                        audio_path: audio_path_str,
                        tags: Vec::new(),
                        context_json: Self::build_context_json(target_ctx.as_ref(), s.hipaa_mode),
                        mode: mode.clone(),
                        external_id: None,
                    };
                    let paste_mode = PasteDeliveryMode::from_wire(&s.paste_delivery_mode);
                    let paste_started = Instant::now();
                    // A space before it when it follows our own last paste in the same field
                    // (the saved dictation stays without it).
                    crate::win32::spacing::return_to_dictation_target();
                    let to_paste = crate::win32::spacing::spaced_for_paste(&final_text);
                    let outcome = if let Some(why) = not_pasted.as_deref() {
                        send_windows_toast("O texto selecionado ficou como estava", why, None);
                        None
                    } else {
                        deliver_text(
                            &to_paste,
                            true,
                            s.copy_to_clipboard_enabled,
                            s.auto_send_enabled,
                            paste_mode,
                        )
                        .ok()
                    };
                    if outcome.as_ref().is_some_and(|o| o.pasted) {
                        crate::win32::spacing::remember_paste(&to_paste);
                    }
                    paste_ms = paste_started.elapsed().as_millis() as u64;
                    did_paste = outcome.as_ref().is_some_and(|o| o.pasted);
                    copied_to_clipboard = outcome.as_ref().is_some_and(|o| o.copied_to_clipboard);
                    auto_sent = outcome.as_ref().is_some_and(|o| o.auto_sent);
                    paste_method_used = outcome.as_ref().map(|o| o.method_used);
                    show_clipboard_hint = outcome
                        .as_ref()
                        .is_some_and(|o| !o.pasted && o.copied_to_clipboard);

                    // Saved once it is pasted: a database that fails (locked, disk full) must
                    // not take the words with it. Not pasted either: they stay on the clipboard.
                    let _ = self.archive.write_dictation(&rec);
                    match self.store.insert_dictation(&rec) {
                        Ok(()) => self.memory.index_dictation(&rec),
                        Err(err) => {
                            warn!(error = %err, "dictation: delivered but not saved to the history");
                            let on_clipboard = copied_to_clipboard
                                || (!did_paste && not_pasted.is_none() && crate::win32::paste::copy_to_clipboard(&final_text).is_ok());
                            let where_it_is = match (did_paste, on_clipboard) {
                                (true, _) => "O texto foi colado",
                                (false, true) => "O texto está na área de transferência",
                                (false, false) => "O texto não pôde ser colado nem copiado",
                            };
                            send_windows_toast(
                                "O ditado não entrou no histórico",
                                &format!("{where_it_is}, mas não foi salvo no Entrelinhas ({err})."),
                                None,
                            );
                        }
                    }

                    // Schedule post-paste learning only if paste succeeded and target stays focused.
                    if did_paste && s.auto_learn_vocabulary_enabled && !s.hipaa_mode {
                        if let Some(ref ctx) = target_ctx {
                            if !ctx.is_excluded && ctx.hwnd != 0 {
                                let learn_state = Arc::clone(&self);
                                let pasted_copy = final_text.clone();
                                let expected_hwnd = ctx.hwnd;
                                let expected_pid = ctx.pid;
                                let app_name_copy = ctx.app_name.clone();
                                let bundle_copy = ctx.bundle_id.clone();
                                self.tokio_rt.spawn(async move {
                                    tokio::time::sleep(Duration::from_secs(4)).await;
                                    let fresh = learn_state.settings.snapshot();
                                    if !fresh.auto_learn_vocabulary_enabled || fresh.hipaa_mode {
                                        return;
                                    }
                                    let snap = capture_active_window_context(
                                        &fresh.ambient_excluded_bundle_ids,
                                        true,
                                    );
                                    if snap.is_excluded
                                        || snap.hwnd != expected_hwnd
                                        || (expected_pid != 0 && snap.pid != expected_pid)
                                        || !snap.bundle_id.eq_ignore_ascii_case(&bundle_copy)
                                    {
                                        return;
                                    }
                                    if let Some(after) = snap.surrounding_text.as_deref() {
                                        let known_words = learn_state
                                            .store
                                            .list_dictionary_words(true)
                                            .unwrap_or_default();
                                        let mut shown_card = false;
                                        for (spoken, corrected) in
                                            extract_post_paste_corrections(&pasted_copy, after)
                                        {
                                            let already_known = known_words.iter().any(|w| {
                                                w.spoken.eq_ignore_ascii_case(&spoken)
                                                    && w.written.eq_ignore_ascii_case(&corrected)
                                            });
                                            let _ = learn_state.store.insert_correction_event(
                                                &CorrectionEventRecord {
                                                    id: Uuid::new_v4().to_string(),
                                                    spoken: spoken.clone(),
                                                    corrected: corrected.clone(),
                                                    app_name: Some(app_name_copy.clone()),
                                                    bundle_id: Some(bundle_copy.clone()),
                                                    created_at: Utc::now().to_rfc3339(),
                                                },
                                            );
                                            if !already_known && !shown_card {
                                                let count = learn_state
                                                    .store
                                                    .list_correction_events(Some(50))
                                                    .unwrap_or_default()
                                                    .into_iter()
                                                    .filter(|e| {
                                                        e.spoken.eq_ignore_ascii_case(&spoken)
                                                            && e.corrected
                                                                .eq_ignore_ascii_case(&corrected)
                                                    })
                                                    .count()
                                                    .max(1) as u32;
                                                learn_state.show_word_learn(
                                                    spoken,
                                                    corrected,
                                                    count,
                                                );
                                                shown_card = true;
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                }
            }

            Ok(DictationStopTelemetry {
                kept_selection: not_pasted.is_some(),
                final_text,
                show_clipboard_hint,
                duration_secs,
                transcription_ms,
                post_process_ms,
                cleanup_ms,
                paste_ms,
                did_paste,
                copied_to_clipboard,
                auto_sent,
                paste_method_used,
                used_cleanup,
                cleanup_engine,
                used_transform,
                cleanup_attempted,
                transform_attempted,
            })
        })();
        // It failed, came out empty or was a command: no item keeps the recording.
        self.erase_loose_dictation(sess_id.as_deref());

        let mut cmd_gen: u64 = 0;
        if let Ok(mut guard) = self.dictation.lock() {
            cmd_gen = guard.capture_generation;
            if guard.session_id == sess_id {
                guard.phase = "idle".to_string();
                guard.is_recording = false;
                guard.locked = false;
                guard.session_id = None;
                guard.target_caret = None;
                guard.target_window_rect = None;
            }
        }
        self.push("recording.changed", idle_payload.clone());
        self.emit_host(HostEvent::RefreshTrayMenu);

        let telemetry = match result {
            Ok(t) => t,
            Err(err) => {
                if let Ok(mut onb) = self.onboarding.lock() {
                    onb.is_finishing_capture = false;
                }
                if onboarding_open && mode != "command" {
                    self.record_onboarding_practice_failure(false);
                } else if onboarding_open {
                    self.push_onboarding_changed();
                }
                let err_event = if mode == "memo" {
                    "memo_error"
                } else {
                    "dictation_error"
                };
                self.analytics.capture(
                    err_event,
                    build_props([
                        ("stage", json!("finish")),
                        (
                            "error_kind",
                            json!(AnalyticsSanitizer::classify_dictation_error_kind(
                                &err.to_string()
                            )),
                        ),
                        ("model_family", json!(model_family)),
                        ("mode", json!(mode)),
                    ]),
                );
                self.show_dictation_error(err.to_string());
                return Err(err);
            }
        };
        let final_text = telemetry.final_text;
        let show_clipboard_hint = telemetry.show_clipboard_hint;
        let duration_secs = telemetry.duration_secs;

        if mode == "command" {
            if let Ok(mut onb) = self.onboarding.lock() {
                onb.is_finishing_capture = false;
            }
            if onboarding_open {
                self.push_onboarding_changed();
            }
            if final_text.trim().is_empty() {
                self.restore_indicator_after_transient();
                return Ok(idle_payload);
            }
            let st = Arc::clone(&self);
            let ctx = target_ctx.map(|c| CommandExecutionContext {
                folder_path: None,
                app_name: Some(c.app_name),
                bundle_id: Some(c.bundle_id),
                window_title: if c.is_excluded { None } else { Some(c.window_title) },
                selected_text: if c.is_excluded { None } else { c.selected_text },
            });
            self.tokio_rt.spawn(async move {
                let outcome = st
                    .run_ai_command(&final_text, None, None, duration_secs, ctx, true)
                    .await;
                let still_current = st
                    .dictation
                    .lock()
                    .map(|g| {
                        g.capture_generation == cmd_gen && !g.is_recording && g.phase == "idle"
                    })
                    .unwrap_or(false);
                if still_current {
                    if outcome.opened {
                        if let Some(reply) = outcome.reply_text {
                            let item_id = outcome.item_id.unwrap_or_default();
                            st.show_command_reply(&outcome.client_name, None, &reply, &item_id, true);
                        } else if outcome.method != "webhook" {
                            if let Some(msg) = outcome.message {
                                st.show_paste_hint(msg);
                            }
                        } else if outcome.steps.as_ref().is_some_and(|v| !v.is_empty()) {
                            st.show_dictation_done(format!("{} concluiu", outcome.client_name));
                        } else {
                            st.show_dictation_done(format!("Enviado para {}", outcome.client_name));
                        }
                    } else if let Some(msg) = outcome.message {
                        if msg.to_lowercase().contains("cancelled") || msg.to_lowercase().contains("cancelado") {
                            st.restore_indicator_after_transient();
                        } else {
                            st.show_dictation_error(msg);
                        }
                    } else {
                        st.restore_indicator_after_transient();
                    }
                }
            });
            return Ok(idle_payload);
        }

        // Onboarding practice in Entrelinhas's own window: the text shows in the
        // practice card, so a "Copied. Press Ctrl+V" toast would only confuse.
        let onboarding_self_target = onboarding_open && self_targeted;
        let has_text = !final_text.trim().is_empty();
        if telemetry.kept_selection {
            // Not "Colado": the selection was left as it was, and the notice says why.
            self.show_hint("Nada colado. A seleção ficou como estava.".to_string(), "notice");
        } else if show_clipboard_hint && !onboarding_self_target {
            self.show_paste_hint("Copiado. Aperte Ctrl+V para colar.".to_string());
        } else if has_text {
            let label = if mode == "memo" {
                "Memo salvo"
            } else if onboarding_self_target {
                "Capturado"
            } else {
                "Colado"
            };
            self.show_dictation_done(label.to_string());
        } else {
            self.restore_indicator_after_transient();
        }

        let total_ms = pipeline_started.elapsed().as_millis() as u64;
        let duration_ms = (duration_secs.max(0.0) * 1000.0).round() as u64;
        if !has_text {
            self.analytics.capture(
                "dictation_audio_unrecognized",
                build_props([
                    ("duration_ms", json!(duration_ms)),
                    ("model_family", json!(model_family)),
                    ("mode", json!(mode)),
                ]),
            );
        } else {
            let word_count = final_text.split_whitespace().count() as u64;
            if mode == "memo" {
                self.analytics.capture(
                    "memo_saved",
                    build_props([
                        ("duration_ms", json!(duration_ms)),
                        ("duration_seconds", json!(duration_secs)),
                        ("word_count", json!(word_count)),
                        ("save_audio_enabled", json!(s.save_audio_enabled)),
                        ("transcription_ms", json!(telemetry.transcription_ms)),
                        ("model_family", json!(model_family)),
                    ]),
                );
            } else {
                let (total_dictations_lifetime, is_first_dictation) =
                    self.analytics.record_dictation_completed(word_count);
                let length_bucket =
                    AnalyticsSanitizer::length_bucket(final_text.chars().count());
                let completed_props = build_props([
                    ("mode", json!(mode)),
                    ("model_family", json!(model_family)),
                    ("auto_paste_enabled", json!(true)),
                    ("auto_send_enabled", json!(s.auto_send_enabled)),
                    ("auto_pasted", json!(telemetry.did_paste)),
                    ("auto_sent", json!(telemetry.auto_sent)),
                    ("copy_to_clipboard_enabled", json!(s.copy_to_clipboard_enabled)),
                    ("copied_to_clipboard", json!(telemetry.copied_to_clipboard)),
                    ("paste_delivery_mode", json!(s.paste_delivery_mode)),
                    (
                        "paste_method_used",
                        telemetry
                            .paste_method_used
                            .map(|m| json!(m))
                            .unwrap_or(Value::Null),
                    ),
                    ("selection_transform_used", json!(telemetry.used_transform)),
                    ("ai_cleanup_used", json!(telemetry.used_cleanup)),
                    (
                        "ai_engine",
                        telemetry
                            .cleanup_engine
                            .as_deref()
                            .map(|e| json!(e))
                            .unwrap_or(Value::Null),
                    ),
                    ("duration_ms", json!(duration_ms)),
                    ("duration_seconds", json!(duration_secs)),
                    ("word_count", json!(word_count)),
                    ("pasted_length_bucket", json!(length_bucket)),
                    ("total_ms", json!(total_ms)),
                    ("transcription_ms", json!(telemetry.transcription_ms)),
                    ("post_process_ms", json!(telemetry.post_process_ms)),
                    ("cleanup_ms", json!(telemetry.cleanup_ms)),
                    ("paste_ms", json!(telemetry.paste_ms)),
                    ("is_first_dictation", json!(is_first_dictation)),
                    (
                        "total_dictations_lifetime",
                        json!(total_dictations_lifetime),
                    ),
                    ("self_targeted", json!(self_targeted)),
                ]);
                self.analytics
                    .capture("dictation_completed", completed_props.clone());
                if is_first_dictation {
                    self.analytics
                        .capture("first_dictation_completed", completed_props);
                }

                let delivery_status = if telemetry.did_paste {
                    "pasted"
                } else if show_clipboard_hint {
                    "clipboard_fallback"
                } else {
                    "failed"
                };
                let cleanup_status = if !telemetry.cleanup_attempted {
                    "not_run"
                } else if telemetry.used_cleanup {
                    "applied"
                } else {
                    "failed"
                };
                let transform_status = if !telemetry.transform_attempted {
                    "not_run"
                } else if telemetry.used_transform {
                    "applied"
                } else {
                    "no_change"
                };
                self.analytics.capture(
                    "dictation_quality_v1",
                    build_props([
                        ("schema_version", json!(4)),
                        ("pipeline_name", json!("dictation_quality")),
                        ("measurement_point", json!("windows_delivery")),
                        ("delivery_status", json!(delivery_status)),
                        ("mode", json!(mode)),
                        ("model_family", json!(model_family)),
                        ("paste_delivery_mode", json!(s.paste_delivery_mode)),
                        ("auto_paste_enabled", json!(true)),
                        ("auto_send_enabled", json!(s.auto_send_enabled)),
                        ("copy_to_clipboard_enabled", json!(s.copy_to_clipboard_enabled)),
                        ("cloud_processing_enabled", json!(false)),
                        ("low_latency_mode", json!(false)),
                        ("selection_transform_used", json!(telemetry.used_transform)),
                        ("cleanup_status", json!(cleanup_status)),
                        ("cleanup_attempted", json!(telemetry.cleanup_attempted)),
                        ("transform_status", json!(transform_status)),
                        ("transform_attempted", json!(telemetry.transform_attempted)),
                        ("readback_status", json!("unavailable")),
                        ("quality_evaluable", json!(false)),
                        ("readback_evaluable", json!(false)),
                        ("accepted_readback", json!(false)),
                        ("corrected_readback", json!(false)),
                        ("zero_edit_proxy", json!(false)),
                        ("pasted_length_bucket", json!(length_bucket)),
                        ("total_ms", json!(total_ms)),
                        ("transcription_ms", json!(telemetry.transcription_ms)),
                        ("post_process_ms", json!(telemetry.post_process_ms)),
                        ("cloud_cleanup_ms", json!(telemetry.cleanup_ms)),
                        ("paste_ms", json!(telemetry.paste_ms)),
                    ]),
                );

                if !telemetry.did_paste {
                    let delivery_event = if show_clipboard_hint {
                        "dictation_delivery_recovered"
                    } else {
                        "dictation_delivery_failed"
                    };
                    self.analytics.capture(
                        delivery_event,
                        build_props([
                            ("paste_delivery_mode", json!(s.paste_delivery_mode)),
                            (
                                "paste_method_used",
                                telemetry
                                    .paste_method_used
                                    .map(|m| json!(m))
                                    .unwrap_or(Value::Null),
                            ),
                            ("auto_send_enabled", json!(s.auto_send_enabled)),
                            ("copy_to_clipboard_enabled", json!(s.copy_to_clipboard_enabled)),
                            ("copied_fallback", json!(show_clipboard_hint)),
                            ("word_count", json!(word_count)),
                            ("mode", json!(mode)),
                            ("model_family", json!(model_family)),
                        ]),
                    );
                }
            }
        }

        if onboarding_open {
            if has_text {
                if let Ok(mut onb) = self.onboarding.lock() {
                    onb.is_finishing_capture = false;
                    // A fresh transcript replaces "already activated" too, so a
                    // reopened onboarding shows the new test.
                    if onb.practice_outcome.as_deref() != Some("skipped") {
                        onb.practice_outcome = Some("transcribed".to_string());
                    }
                    onb.practice_preview = Some(final_text.trim().to_string());
                    onb.delivered_app_name = external_app_name;
                }
            } else {
                // Too short, silent, or nothing recognised.
                self.record_onboarding_practice_failure(false);
            }
        }

        self.push("feed.changed", Value::Null);
        self.push_onboarding_changed();
        Ok(idle_payload)
    }

    /// Erases what a dictation recorded, unless it was saved as an item.
    fn erase_loose_dictation(&self, session_id: Option<&str>) {
        let Some(id) = session_id else { return };
        let path = crate::recordings::dictation_path(&self.paths.audio_dir, id);
        crate::recordings::erase(&self.store, &self.paths.audio_dir, path.to_str());
    }

    pub fn cancel_dictation(self: &Arc<Self>) {
        let (sess, ducker, sess_id) = {
            let mut guard = self.dictation.lock().expect("dictation lock poisoned");
            guard.is_recording = false;
            guard.locked = false;
            guard.phase = "idle".to_string();
            let sess_id = guard.session_id.take();
            guard.target_context = None;
            guard.target_caret = None;
            guard.target_window_rect = None;
            (guard.session.take(), guard.ducker.take(), sess_id)
        };
        self.set_meeting_mic_dictating(false);
        if let Ok(hh) = self.hotkey_handle.lock() {
            if let Some(ref h) = *hh {
                h.sync_recording_active(false);
            }
        }
        if let Some(s) = sess {
            let _ = s.stop();
            self.erase_loose_dictation(sess_id.as_deref());
        }
        if let Some(mut d) = ducker {
            let _ = d.restore();
        }
        self.emit_host(HostEvent::TrayState(if self.is_meeting_recording() {
            TrayVisualState::Meeting
        } else {
            TrayVisualState::Idle
        }));
        self.restore_indicator_after_transient();
        self.push(
            "recording.changed",
            json!({ "isRecording": false, "startedAt": null, "source": null, "micName": null }),
        );
        if let Ok(mut onb) = self.onboarding.lock() {
            onb.is_finishing_capture = false;
        }
        self.push_onboarding_changed();
    }

    /// CLI helper for `--transcribe-file <wav>`: downloads the ONNX model if requested & missing,
    /// transcribes with `LocalSttEngine`, runs full `PostProcessor::run`, and optionally saves.
    pub fn transcribe_wav_file_cli(
        self: &Arc<Self>,
        wav_path: &Path,
        model_id: Option<&str>,
        download_if_missing: bool,
        save_to_store: bool,
    ) -> Result<CliTranscriptionReport> {
        let s = self.settings.snapshot();
        let target_model = model_id
            .filter(|m| !m.trim().is_empty())
            .map(String::from)
            .unwrap_or_else(|| {
                if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id.clone()
                }
            });

        if !is_dictation_model_downloaded(&self.paths.models_dir, &target_model) {
            if download_if_missing {
                info!(model = %target_model, "Downloading missing ONNX STT model for CLI transcription");
                let dl = &self.downloader;
                let cancel = DownloadCancelToken::new();
                let rt = self.tokio_rt.clone();
                tokio::task::block_in_place(|| {
                    rt.block_on(dl.download_dictation_model(&target_model, cancel, None))
                })
                .map_err(|e| anyhow!("Falha ao baixar {target_model}: {e}"))?;
            } else {
                return Err(anyhow!(
                    "O modelo '{target_model}' não foi baixado em {}",
                    self.paths.models_dir.display()
                ));
            }
        }

        let lang = if s.transcription_language == "auto" {
            None
        } else {
            Some(s.transcription_language.as_str())
        };
        let cohere_style = if s.remove_fillers_enabled && s.remove_false_starts_enabled {
            crate::models::transcribe_ffi::TranscriptStyle::Clean
        } else {
            crate::models::transcribe_ffi::TranscriptStyle::Verbatim
        };
        let out = self.stt.transcribe_wav_file_with_options(
            &target_model,
            wav_path,
            lang,
            &s.primed_languages,
            cohere_style,
        )?;
        let timings: Vec<TranscriptTokenTiming> = out
            .tokens
            .iter()
            .map(|t| TranscriptTokenTiming::new(t.text.clone(), t.start as f64, t.end as f64))
            .collect();
        let post = self.run_post_processing(&out.text, &timings, None, lang);
        let processed = post.text.trim().to_string();
        let word_count = processed.split_whitespace().count();

        let saved_id = if save_to_store {
            let id = Uuid::new_v4().to_string();
            let rec = DictationRecord {
                id: id.clone(),
                title: make_short_title(&processed, "Transcrição pela linha de comando"),
                text: processed.clone(),
                raw_text: Some(out.text.clone()),
                created_at: Utc::now().to_rfc3339(),
                app_name: Some("CLI".to_string()),
                bundle_id: Some("win.entrelinhas-cli.exe".to_string()),
                url: None,
                duration_seconds: out.duration_seconds,
                word_count: word_count as i64,
                folder_path: None,
                audio_path: Some(wav_path.to_string_lossy().to_string()),
                tags: vec!["cli".to_string()],
                context_json: None,
                mode: "dictation".to_string(),
                external_id: None,
            };
            self.store.insert_dictation(&rec)?;
            let _ = self.archive.write_dictation(&rec);
            self.memory.index_dictation(&rec);
            Some(id)
        } else {
            None
        };

        Ok(CliTranscriptionReport {
            raw_text: out.text,
            processed_text: processed,
            model_id: out.model_id,
            backend: out.backend,
            duration_seconds: out.duration_seconds,
            word_count,
            saved_id,
        })
    }

    pub fn meetings_today_dto(&self) -> Value {
        let s = self.settings.snapshot();
        let events: Vec<Value> = if s.meeting_use_calendar_hints {
            self.calendar
                .todays_events()
                .into_iter()
                .map(|ev| {
                    json!({
                        "id": ev.id,
                        "title": ev.title,
                        "start": ev.start,
                        "end": ev.end,
                        "url": ev.url,
                        "attendees": ev.attendees,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };

        let mics: Vec<MicSummary> = enumerate_capture_devices()
            .into_iter()
            .filter(|d| d.is_available)
            .map(|d| MicSummary {
                uid: d.id,
                name: d.name,
            })
            .collect();

        let mut raw_audio_health: Option<crate::audio::MeetingAudioHealth> = None;
        let live = self
            .meeting
            .lock()
            .ok()
            .and_then(|g| g.snapshot(mics))
            .map(|mut snap| {
                if snap.phase == "recording" {
                    let soniox = self
                        .meeting_live
                        .lock()
                        .ok()
                        .is_some_and(|g| g.as_ref().is_some_and(|l| !l.is_broken()));
                    snap.live_transcriber = Some(if soniox { "soniox" } else { "local" }.to_string());
                }
                if snap.phase == "recording" && !snap.paused {
                    raw_audio_health = self
                        .meeting_loopback
                        .lock()
                        .ok()
                        .and_then(|g| g.as_ref().map(|l| l.health()));
                    snap.audio_health = raw_audio_health.as_ref().and_then(|h| match h {
                        crate::audio::MeetingAudioHealth::DeviceLost(_)
                        | crate::audio::MeetingAudioHealth::BothSilent => h.as_status_string(),
                        _ => None,
                    });
                }
                snap
            })
            .or_else(|| {
                if !s.meeting_join_prompt_enabled {
                    return None;
                }
                let det = detect_running_meeting()?;
                let dismissed = self
                    .dismissed_meeting_keys
                    .lock()
                    .ok()
                    .map(|g| g.contains(&det.app_name))
                    .unwrap_or(false);
                if dismissed {
                    return None;
                }
                Some(crate::meetings::LiveMeetingSnapshot {
                    phase: "detecting".to_string(),
                    meeting_id: None,
                    title: Some(det.window_title),
                    app_name: Some(det.app_name),
                    started_at: None,
                    status: None,
                    audio_health: None,
                    error: None,
                    mic_name: None,
                    system_audio: None,
                    notes: None,
                    processing: None,
                    paused: false,
                    active_seconds: None,
                    clock_started_at: None,
                    event_id: None,
                    can_start_room_mode: true,
                    mics: None,
                    mic_uid: None,
                    active_mic_uid: None,
                    detect_url: det.conferencing_url,
                    auto_stop_at: None,
                    auto_stop_reason: None,
                    saved_meeting_id: None,
                    saved_folder_id: None,
                    saved_folder_name: None,
                    saved_filed_reason: None,
                    saved_folders: None,
                    saved_filing_dismissed: None,
                    ai_engine_id: None,
                    ai_engine_label: None,
                    live_transcriber: None,
                })
            });

        if let Some(health) = raw_audio_health {
            let new_kind: Option<&'static str> = match health {
                crate::audio::MeetingAudioHealth::SystemSilent => Some("system_silent"),
                crate::audio::MeetingAudioHealth::BothSilent => Some("both_silent"),
                crate::audio::MeetingAudioHealth::DeviceLost(_) => Some("device_lost"),
                crate::audio::MeetingAudioHealth::Healthy
                | crate::audio::MeetingAudioHealth::MicSilent => None,
            };
            let transition = self.meeting.lock().ok().and_then(|mut m| {
                if !m.is_recording() || m.paused {
                    return None;
                }
                let prev = m.last_audio_health_alert.clone();
                let next_str = new_kind.map(str::to_string);
                if prev == next_str {
                    return None;
                }
                m.last_audio_health_alert = next_str;
                match (prev, new_kind) {
                    (_, Some(kind)) => Some(("meeting_system_audio_silent", kind.to_string())),
                    (Some(prev_kind), None) => Some(("meeting_system_audio_recovered", prev_kind)),
                    (None, None) => None,
                }
            });
            if let Some((ev, kind)) = transition {
                self.analytics
                    .capture(ev, build_props([("health_kind", json!(kind))]));
            }
        }

        json!({
            "calendarAccess": s.meeting_use_calendar_hints,
            "events": events,
            "live": live,
        })
    }

    pub async fn live_ai_engine_summary(&self) -> (String, String) {
        let cfg = self.ai_config();
        let caps = AIEngineService::probe_capabilities_cached(&cfg).await;
        let res = AIEngineService::resolve(&cfg, &caps, AITaskKind::MeetingEnhancement);
        (res.engine_id, res.label)
    }

    pub fn start_meeting(
        self: Arc<Self>,
        event_id: Option<&str>,
        room_mode: bool,
    ) -> Result<Value> {
        let s = self.settings.snapshot();
        let cal_ev = event_id.and_then(|eid| {
            self.calendar
                .todays_events()
                .into_iter()
                .find(|e| e.id == eid)
        });
        let detected = detect_running_meeting();

        let title = cal_ev
            .as_ref()
            .map(|e| e.title.clone())
            .or_else(|| detected.as_ref().map(|d| d.window_title.clone()))
            .unwrap_or_else(|| {
                if room_mode {
                    "Conversa presencial".to_string()
                } else {
                    "Reunião".to_string()
                }
            });
        let app_name = detected.as_ref().map(|d| d.app_name.clone());
        let resumed_app_name = app_name.clone();
        let process_hint = detected.as_ref().map(|d| d.process_hint.clone());
        let detect_url = cal_ev
            .as_ref()
            .and_then(|e| e.url.clone())
            .or_else(|| detected.as_ref().and_then(|d| d.conferencing_url.clone()));

        let (_, routing) = self.resolve_mic_routing();
        let mic_uid = routing.resolved_device.as_ref().map(|d| d.id.clone());
        let mic_name = routing.resolved_device_name.clone();

        let normalized_app =
            AnalyticsSanitizer::normalize_meeting_app_name(app_name.as_deref(), room_mode);
        let is_calendar_backed = cal_ev.is_some();
        let capture_mode = if room_mode { "room" } else { "meeting" };

        let (session_id, prior_auto_stop) = {
            let mut m = self.meeting.lock().expect("meeting lock poisoned");
            if m.phase == Some(MeetingPhase::Processing) {
                drop(m);
                return Err(anyhow!(
                    "A transcrição e a ata da reunião anterior ainda estão sendo feitas. Espere terminar ou, na reunião, use “Parar a IA” para liberar a gravação."
                ));
            }
            if m.is_active_or_starting() {
                drop(m);
                return Ok(self.meetings_today_dto());
            }
            if m.phase == Some(MeetingPhase::Error) && m.pending_retry.is_some() {
                drop(m);
                return Err(anyhow!(
                    "A transcrição da reunião anterior falhou e há áudio não salvo. Tente transcrever de novo ou descarte essa reunião antes de começar uma nova gravação."
                ));
            }
            m.mic_uid = mic_uid.clone();
            m.mic_name = mic_name.clone();
            let sid = m.start_session(
                title,
                app_name,
                event_id.map(String::from),
                detect_url,
                room_mode,
            );
            m.tracked_process_hint = process_hint;
            m.phase = Some(MeetingPhase::Starting);
            let prior_auto_stop = m.last_auto_stopped.take();
            (sid, prior_auto_stop)
        };
        if let Some((stopped_at, prior_reason, prior_app)) = prior_auto_stop {
            if stopped_at.elapsed().as_secs_f64() <= 300.0
                && (prior_app == "unknown" || resumed_app_name.as_deref().is_none_or(|a| a == prior_app))
            {
                self.analytics.capture(
                    "meeting_resumed_after_auto_stop",
                    build_props([
                        ("seconds_since_auto_stop", json!(stopped_at.elapsed().as_secs())),
                        ("prior_reason", json!(prior_reason)),
                        ("app_name", json!(prior_app)),
                        ("smart_auto_stop_enabled", json!(s.labs_smart_auto_stop_enabled)),
                        ("start_origin", json!(if room_mode { "room" } else { "manual" })),
                    ]),
                );
            }
        }
        if let Ok(mut sh) = self.auto_stop_shadow.lock() {
            sh.reset(room_mode);
        }

        // The recording goes to disk as the meeting happens even when the audio is not kept, so a
        // crash or a forced close does not lose the meeting; it is deleted once the meeting is
        // saved (see `finalize_meeting_in_background`). Never in HIPAA mode.
        let wav_path = if !s.hipaa_mode {
            Some(crate::meetings::scratch::wav_path(&self.paths.audio_dir, &session_id))
        } else {
            None
        };

        let paused_media = if s.pause_media_while_recording {
            toggle_media_play_pause().is_ok()
        } else {
            false
        };

        let lvl_state = Arc::clone(&self);
        let tick_ctr = Arc::new(AtomicU64::new(0));
        let on_levels = Arc::new(move |lv: MeetingLevels| {
            lvl_state.push(
                "meeting.level",
                json!({ "me": lv.me, "them": lv.them }),
            );
            let n = tick_ctr.fetch_add(1, Ordering::Relaxed);
            if n % 3 == 0 {
                let is_dict_busy = lvl_state
                    .dictation
                    .try_lock()
                    .map(|d| d.is_recording || d.phase != "idle")
                    .unwrap_or(false);
                if !is_dict_busy {
                    lvl_state.emit_meeting_indicator(lv.me.max(lv.them));
                }
            }
        });

        let loopback = match MeetingLoopbackSession::start(
            LoopbackConfig {
                mic_device_uid: mic_uid,
                capture_system_audio: !room_mode,
                save_stereo_wav_path: wav_path,
                level_push_hz: 15,
            },
            Some(on_levels),
        ) {
            Ok(lb) => lb,
            Err(err) => {
                if let Ok(mut m) = self.meeting.lock() {
                    if m.session_id.as_deref() == Some(&session_id) {
                        m.reset_to_idle();
                    }
                }
                if paused_media {
                    let _ = toggle_media_play_pause();
                }
                self.analytics.capture(
                    "meeting_recording_error",
                    build_props([
                        ("phase", json!("start")),
                        (
                            "error_kind",
                            json!(AnalyticsSanitizer::classify_meeting_error_kind(
                                &err.to_string()
                            )),
                        ),
                        ("backend", json!(s.meeting_transcription_backend)),
                    ]),
                );
                self.push("meeting.changed", Value::Null);
                return Err(err);
            }
        };

        // Soniox hears the meeting live, mic and call apart, when there is a key.
        let live = if s.meetings_live_soniox { self.soniox_key() } else { None }.map(|key| {
            let weak = Arc::downgrade(&self);
            let session = session_id.clone();
            let on_line: crate::meetings::live::OnLine = Arc::new(move |line| {
                let Some(state) = weak.upgrade() else { return };
                let Ok(mut m) = state.meeting.lock() else { return };
                if m.session_id.as_deref() == Some(session.as_str()) && m.is_recording() {
                    m.utterances.push(crate::meetings::recorder::MeetingUtterance {
                        speaker: line.speaker_label,
                        text: line.text,
                        offset_seconds: line.offset_seconds,
                        source: "soniox".into(),
                    });
                }
            });
            let hints = ["pt", "en", "es"].iter().map(|h| h.to_string()).collect();
            let (live, tap) =
                crate::meetings::live::LiveTranscriber::start(&self.tokio_rt, key, hints, room_mode, on_line);
            loopback.set_tap(tap);
            live
        });
        if let Ok(mut slot) = self.meeting_live.lock() {
            *slot = live;
        }

        // Atomically install the loopback session and transition to Recording under one
        // `meeting` -> `meeting_loopback` lock order. If cancelled/superseded during startup,
        // keep `Processing` ownership until `loopback.stop()` joins cleanly before emitting Idle.
        let cancelled_lb = {
            let mut m = self.meeting.lock().expect("meeting lock poisoned");
            if m.session_id.as_deref() == Some(&session_id)
                && m.phase == Some(MeetingPhase::Starting)
                && !m.cancel_requested
            {
                if let Ok(mut lb) = self.meeting_loopback.lock() {
                    let dictating =
                        self.dictation.try_lock().map(|d| d.is_recording).unwrap_or(false);
                    self.meeting_mic_mute.reset(dictating);
                    loopback.set_mic_muted(self.meeting_mic_mute.muted());
                    *lb = Some(loopback);
                    m.phase = Some(MeetingPhase::Recording);
                    m.paused_media = paused_media;
                    if !s.hipaa_mode {
                        crate::meetings::scratch::write(
                            &self.paths.audio_dir,
                            &crate::meetings::scratch::MeetingNote {
                                id: session_id.clone(),
                                title: m.title.clone().unwrap_or_default(),
                                app_name: m.app_name.clone(),
                                started_at: m.started_at_iso.clone().unwrap_or_else(|| Utc::now().to_rfc3339()),
                                user_notes: String::new(),
                                room_mode,
                                recovery_attempts: 0,
                                bookmarks: Vec::new(),
                                event_id: m.event_id.clone(),
                                detect_url: m.detect_url.clone(),
                            },
                        );
                    }
                    None
                } else {
                    m.phase = Some(MeetingPhase::Processing);
                    Some((true, loopback))
                }
            } else {
                let owned = m.session_id.as_deref() == Some(&session_id);
                if owned {
                    m.phase = Some(MeetingPhase::Processing);
                }
                Some((owned, loopback))
            }
        };

        if let Some((owned, lb)) = cancelled_lb {
            let _ = lb.stop();
            // A start that was cancelled leaves no meeting, so no recording either.
            let _ = std::fs::remove_file(crate::meetings::scratch::wav_path(&self.paths.audio_dir, &session_id));
            if let Ok(mut slot) = self.meeting_live.lock() {
                slot.take();
            }
            let emit_idle = if owned {
                let mut m = self.meeting.lock().expect("meeting lock poisoned");
                if m.session_id.as_deref() == Some(&session_id) {
                    m.reset_to_idle();
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if paused_media {
                let _ = toggle_media_play_pause();
            }
            if emit_idle {
                self.emit_host(HostEvent::TrayState(TrayVisualState::Idle));
                self.hide_indicator();
                self.push("meeting.changed", Value::Null);
            }
            return Ok(self.meetings_today_dto());
        }

        self.emit_host(HostEvent::TrayState(TrayVisualState::Meeting));
        self.emit_host(HostEvent::RefreshTrayMenu);
        if s.meeting_indicator_style == "screenEdge" {
            if let Ok(mut c) = self.companion.lock() {
                c.set_mode("dock");
                c.dismissed_until_new_meeting = false;
            }
            self.emit_host(HostEvent::SetCompanionMode("dock".to_string()));
            self.push_to(Surface::Companion, "companion.mode", json!({ "mode": "dock" }));
            self.hide_indicator();
        } else {
            // The bar shows the meeting; a "meeting detected" card or pill left open would repeat it.
            let fold = self
                .companion
                .lock()
                .map(|mut c| {
                    let fold = matches!(c.mode, CompanionMode::Detect | CompanionMode::Dock | CompanionMode::DockOpen);
                    if fold {
                        c.set_mode("closed");
                    }
                    fold
                })
                .unwrap_or(false);
            if fold {
                self.emit_host(HostEvent::SetCompanionMode("closed".to_string()));
            }
            self.emit_meeting_indicator(0.0);
        }
        self.push("meeting.changed", Value::Null);
        self.analytics.capture(
            "meeting_recording_started",
            build_props([
                ("app_name", json!(normalized_app)),
                ("capture_mode", json!(capture_mode)),
                ("backend", json!(s.meeting_transcription_backend)),
                ("is_calendar_backed", json!(is_calendar_backed)),
                ("room_mode", json!(room_mode)),
            ]),
        );
        Ok(self.meetings_today_dto())
    }

    pub fn toggle_meeting_pause(&self) -> bool {
        let paused_now = if let Ok(mut m) = self.meeting.lock() {
            m.toggle_pause();
            m.paused
        } else {
            false
        };
        if let Ok(lb) = self.meeting_loopback.lock() {
            if let Some(ref s) = *lb {
                s.set_paused(paused_now);
            }
        }
        self.emit_meeting_indicator(0.0);
        self.push("meeting.changed", Value::Null);
        paused_now
    }

    fn close_companion_immediately(&self) {
        if let Ok(mut c) = self.companion.lock() {
            c.set_mode("closed");
        }
        self.emit_host(HostEvent::SetCompanionMode("closed".to_string()));
    }

    /// The voices the diarizer hears in `samples` (`(voice, start, end)`, seconds), or None
    /// without its model, with too little audio, or when it fails.
    /// Who spoke when, told by voice. Takes the audio: the diarizer keeps its own copy of it.
    fn hear_voices(&self, samples: Vec<f32>) -> Option<Vec<(usize, f64, f64)>> {
        if !self.diarizer.is_model_available() || samples.len() < 16_000 * 2 {
            return None;
        }
        let started = Instant::now();
        let out = self.diarizer.diarize_owned(samples, parakeet_rs::sortformer::StreamingProfile::offline());
        self.diarizer.unload();
        match out {
            Ok(d) if !d.turns.is_empty() => {
                info!(voices = d.speaker_count, ms = started.elapsed().as_millis() as u64, "meeting: voices told apart");
                Some(d.turns.iter().map(|t| (t.speaker_id, t.start_secs, t.end_secs)).collect())
            }
            Ok(_) => None,
            Err(e) => {
                warn!(error = %e, "meeting: the diarizer failed, speakers stay as heard");
                None
            }
        }
    }

    fn transcribe_meeting_chunked(
        &self,
        model_id: &str,
        mixed: &[f32],
    ) -> Result<crate::models::TranscriptionOutput> {
        let s = self.settings.snapshot();
        let is_cohere2 = model_id.starts_with("cohere-transcribe-2");
        let lang = if is_cohere2
            && s.transcription_language != "auto"
            && !s.transcription_language.trim().is_empty()
        {
            Some(s.transcription_language.as_str())
        } else {
            None
        };
        // Cut in pauses, and a side alone (the mic, the call) often silent for long stretches
        // is heard only where someone speaks (see meetings::pieces).
        let mut texts = Vec::new();
        let mut tokens = Vec::new();
        let mut backend = String::new();
        let mut execution_backend = crate::models::ExecutionBackend::Cpu;
        for (start, end) in crate::meetings::pieces::speech_pieces(mixed) {
            if self.dictation_waiting_stt.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(25));
            }
            let chunk_offset_secs = start as f32 / 16_000.0;
            let out = {
                let _lock = self.stt_lock.lock().expect("stt lock poisoned");
                self.stt.transcribe_samples_with_options(
                    model_id,
                    &mixed[start..end],
                    lang,
                    &s.primed_languages,
                    crate::models::transcribe_ffi::TranscriptStyle::Verbatim,
                )?
            };
            backend = out.backend;
            execution_backend = out.execution_backend;
            let trimmed = out.text.trim();
            if !trimmed.is_empty() {
                texts.push(trimmed.to_string());
            }
            for mut tok in out.tokens {
                tok.start += chunk_offset_secs;
                tok.end += chunk_offset_secs;
                tokens.push(tok);
            }
        }
        let joined = if is_cohere2 {
            crate::models::transcribe_ffi::join_chunk_texts(&texts)
        } else {
            texts.join(" ")
        };
        Ok(crate::models::TranscriptionOutput {
            text: joined,
            tokens,
            duration_seconds: mixed.len() as f64 / 16_000.0,
            backend,
            model_id: model_id.to_string(),
            execution_backend,
        })
    }

    pub fn stop_meeting(self: Arc<Self>) -> Result<Value> {
        self.stop_meeting_with_reason(false)
    }

    pub fn stop_meeting_with_reason(self: Arc<Self>, auto_stopped: bool) -> Result<Value> {
        let retry_payload = {
            let mut m = self.meeting.lock().expect("meeting lock poisoned");
            if m.phase == Some(MeetingPhase::Error) && m.pending_retry.is_some() {
                m.phase = Some(MeetingPhase::Processing);
                m.set_processing_stage(0);
                m.error_message = None;
                m.auto_stop_at = None;
                m.auto_stop_reason = None;
                m.paused = false;
                m.pending_retry.take()
            } else {
                None
            }
        };

        let s = self.settings.snapshot();
        let job = if let Some(retry) = retry_payload {
            FinalizableMeetingJob {
                id: retry.session_id,
                title: retry.title,
                app_name: retry.app_name,
                started_at: retry.started_at,
                ended_at: retry.ended_at,
                fallback_secs: retry.duration_secs,
                user_notes: retry.user_notes,
                bookmarks_vec: retry.bookmarks,
                event_id: retry.event_id,
                detect_url: retry.detect_url,
                retry_mixed: Some(retry.mixed_16k),
                retry_wav: retry.wav_path,
                loopback: None,
                room_mode: false,
                interpreted: retry.interpreted,
                live: None,
            }
        } else {
            let (snapshot, loopback, paused_media, cancelled_starting) = {
                let mut m = self.meeting.lock().expect("meeting lock poisoned");
                if m.phase == Some(MeetingPhase::Starting) {
                    m.cancel_requested = true;
                    let pm = std::mem::take(&mut m.paused_media);
                    (None, None, pm, true)
                } else if !m.is_recording() {
                    let pm = std::mem::take(&mut m.paused_media);
                    drop(m);
                    if pm {
                        let _ = toggle_media_play_pause();
                    }
                    self.close_companion_immediately();
                    return Ok(self.meetings_today_dto());
                } else {
                    m.phase = Some(MeetingPhase::Processing);
                    m.set_processing_stage(0);
                    m.error_message = None;
                    m.auto_stop_at = None;
                    m.auto_stop_reason = None;
                    let pm = std::mem::take(&mut m.paused_media);
                    let snap = (
                        m.session_id
                            .clone()
                            .unwrap_or_else(|| Uuid::new_v4().to_string()),
                        m.title.clone().unwrap_or_else(|| "Reunião".to_string()),
                        m.app_name.clone(),
                        m.started_at_iso
                            .clone()
                            .unwrap_or_else(|| Utc::now().to_rfc3339()),
                        m.active_seconds(),
                        m.notes.clone(),
                        m.bookmarks.clone(),
                        m.event_id.clone(),
                        m.detect_url.clone(),
                        !m.system_audio_enabled,
                        m.utterances.clone(),
                    );
                    let lb = self
                        .meeting_loopback
                        .lock()
                        .ok()
                        .and_then(|mut g| g.take());
                    (Some(snap), lb, pm, false)
                }
            };

            if cancelled_starting {
                if paused_media {
                    let _ = toggle_media_play_pause();
                }
                self.close_companion_immediately();
                self.push("meeting.changed", Value::Null);
                return Ok(self.meetings_today_dto());
            }

            let (id, title, app_name, started_at, fallback_secs, user_notes, bookmarks_vec, event_id, detect_url, room_mode, interpreted) =
                snapshot.expect("recording snapshot");
            if paused_media {
                let _ = toggle_media_play_pause();
            }
            if !s.labs_smart_auto_stop_enabled
                && s.meeting_auto_stop_enabled
                && self.analytics.is_extended_telemetry_allowed()
            {
                if let Ok(sh) = self.auto_stop_shadow.lock() {
                    let props = sh.finalize_props(
                        Instant::now(),
                        fallback_secs,
                        app_name.as_deref(),
                        auto_stopped,
                    );
                    drop(sh);
                    self.analytics.capture("meeting_auto_stop_shadow", props);
                }
            }
            FinalizableMeetingJob {
                id,
                title,
                app_name,
                started_at,
                ended_at: Utc::now().to_rfc3339(),
                fallback_secs,
                user_notes,
                bookmarks_vec,
                event_id,
                detect_url,
                retry_mixed: None,
                retry_wav: None,
                live: if loopback.is_some() { self.meeting_live.lock().ok().and_then(|mut g| g.take()) } else { None },
                loopback,
                room_mode,
                interpreted,
            }
        };

        // Close floating companion immediately and clear live recording indicators.
        self.close_companion_immediately();
        self.emit_host(HostEvent::TrayState(TrayVisualState::Idle));
        self.emit_host(HostEvent::RefreshTrayMenu);
        self.hide_indicator();

        let open_main = s.meeting_auto_open_enhanced_notes;
        Arc::clone(&self).start_finalizing(job, auto_stopped, open_main);
        Ok(self.meetings_today_dto())
    }

    /// Saves the meeting as it stands, opens it when asked, and finishes the transcript and the
    /// ata in the background (the meeting shows each step while it does).
    fn start_finalizing(self: Arc<Self>, job: FinalizableMeetingJob, auto_stopped: bool, open_main: bool) {
        // Persist provisional record immediately so Main App opens directly to this meeting
        // while transcription and AI enhancement finish inline in the background.
        let provisional_bookmarks: Vec<Bookmark> = job
            .bookmarks_vec
            .iter()
            .map(|b| Bookmark {
                label: b.label.clone(),
                seconds: b.seconds,
            })
            .collect();
        let provisional = MeetingRecord {
            id: job.id.clone(),
            title: job.title.clone(),
            started_at: job.started_at.clone(),
            ended_at: Some(job.ended_at.clone()),
            scheduled_start: None,
            scheduled_end: None,
            duration_seconds: job.fallback_secs,
            word_count: 0,
            app_name: job.app_name.clone(),
            conferencing_url: job.detect_url.clone(),
            organizer: None,
            calendar_name: None,
            location: None,
            calendar_account: None,
            is_recurring: false,
            summary: None,
            enhanced_notes: None,
            user_notes: if job.user_notes.trim().is_empty() {
                None
            } else {
                Some(job.user_notes.clone())
            },
            post_meeting_notes: None,
            action_items: Vec::new(),
            bookmarks: provisional_bookmarks,
            people: Vec::<Person>::new(),
            transcript_md: None,
            refined_transcript_md: None,
            speaker_aliases: HashMap::new(),
            has_audio: job.retry_wav.is_some(),
            audio_path: job
                .retry_wav
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            folder_id: None,
            pinned: false,
            template_id: None,
            active_jsonl_path: None,
            tags: Vec::new(),
            enhanced_notes_engine: None,
        };
        let _ = self.store.insert_meeting(&provisional);
        if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
            set.insert(job.id.clone());
        }
        self.push("feed.changed", Value::Null);
        self.push("meeting.changed", Value::Null);

        if open_main {
            let route = json!({ "screen": "meetings", "itemId": job.id });
            if auto_stopped {
                self.emit_host(HostEvent::ShowMainBackground { route: Some(route) });
            } else {
                self.emit_host(HostEvent::ShowMain { route: Some(route) });
            }
        }

        let st = Arc::clone(&self);
        self.tokio_rt.spawn_blocking(move || {
            st.finalize_meeting_in_background(job);
        });
    }

    fn finalize_meeting_in_background(self: Arc<Self>, mut job: FinalizableMeetingJob) {
        let s = self.settings.snapshot();
        let id = job.id.clone();
        let room_mode = job.room_mode;

        // Each side alone (mic, call), when there was a call: from the capture, or on a retry
        // from the saved stereo recording.
        let (mut mixed, tracks, duration_secs, wav_path_opt) = if let Some(pre_mixed) = job.retry_mixed.take() {
            let wav = job.retry_wav.take();
            let tracks = if room_mode { None } else { wav.as_deref().and_then(read_stereo_tracks) };
            // A capture that could not be closed left nothing in memory: the recording written
            // to disk as the meeting went has it.
            // With each side read, the mix is not needed (the sides are transcribed).
            let (pre_mixed, secs) = match (pre_mixed.is_empty() && tracks.is_none(), wav.as_deref()) {
                (true, Some(path)) => match crate::importers::decode_wav(path) {
                    Ok(d) => {
                        let secs = d.duration_seconds.max(job.fallback_secs);
                        let mono = if d.sample_rate == 16_000 {
                            d.samples_mono
                        } else {
                            crate::importers::resample_mono(&d.samples_mono, d.sample_rate, 16_000)
                        };
                        (mono, secs)
                    }
                    Err(err) => {
                        warn!(error = %err, "meeting retry: could not read the recording back");
                        (pre_mixed, job.fallback_secs)
                    }
                },
                _ => (pre_mixed, job.fallback_secs),
            };
            (pre_mixed, tracks, secs, wav)
        } else if let Some(lb) = job.loopback.take() {
            match lb.stop() {
                Ok(cap) => (
                    cap.mixed_16k,
                    (!cap.system_i16.is_empty()).then_some((cap.mic_i16, cap.system_i16)),
                    cap.duration_secs.max(job.fallback_secs),
                    cap.wav_path,
                ),
                Err(err) => {
                    if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
                        set.remove(&id);
                    }
                    let err_msg = format!(
                        "Não foi possível finalizar a captura de áudio ({err}). Tente de novo para salvar suas anotações e marcadores, ou descarte."
                    );
                    // The recording went to disk as the meeting went: a retry reads it from there.
                    let saved_wav = crate::meetings::scratch::wav_path(&self.paths.audio_dir, &id);
                    let saved_wav = crate::meetings::scratch::wav_has_audio(&saved_wav).then_some(saved_wav);
                    if let Ok(mut m) = self.meeting.lock() {
                        m.phase = Some(MeetingPhase::Error);
                        m.error_message = Some(err_msg);
                        m.notes = job.user_notes.clone();
                        m.bookmarks = job.bookmarks_vec.clone();
                        m.pending_retry = Some(crate::meetings::recorder::PendingMeetingRetry {
                            session_id: id,
                            title: job.title,
                            app_name: job.app_name,
                            started_at: job.started_at,
                            ended_at: job.ended_at,
                            duration_secs: job.fallback_secs,
                            user_notes: job.user_notes,
                            bookmarks: job.bookmarks_vec,
                            event_id: job.event_id,
                            detect_url: job.detect_url,
                            mixed_16k: Vec::new(),
                            wav_path: saved_wav,
                            interpreted: job.interpreted.clone(),
                        });
                    }
                    self.analytics.capture(
                        "meeting_recording_error",
                        build_props([
                            ("phase", json!("finalize")),
                            (
                                "error_kind",
                                json!(AnalyticsSanitizer::classify_meeting_error_kind(
                                    &err.to_string()
                                )),
                            ),
                            ("backend", json!(s.meeting_transcription_backend)),
                        ]),
                    );
                    self.push("meeting.changed", Value::Null);
                    self.push("feed.changed", Value::Null);
                    return;
                }
            }
        } else {
            (Vec::new(), None, job.fallback_secs, None)
        };

        let model_id = meeting_backend_catalog()
            .into_iter()
            .find(|b| b.id == s.meeting_transcription_backend)
            .and_then(|b| b.shared_dictation_model_id)
            .unwrap_or(crate::models::DEFAULT_DICTATION_MODEL_ID)
            .to_string();

        let mut transcript_lines = Vec::new();
        let mut word_count: i64 = 0;
        let mut used_diarizer = false;
        let mut transcription_ms: u64 = 0;
        // The recording is on disk: a retry reads the audio back from it, so none of it is kept
        // in memory past its use (two hours of a call were ~1 GB here, with the local AI to come).
        let audio_on_disk = wav_path_opt.as_deref().is_some_and(crate::meetings::scratch::wav_has_audio);
        let for_voices = |mixed: &mut Vec<f32>| if audio_on_disk { std::mem::take(mixed) } else { mixed.clone() };

        // Heard live by Soniox: that is the transcript, unless a stream broke for good.
        let live_lines = job
            .live
            .take()
            .and_then(|live| live.finish(Duration::from_secs(20)))
            .filter(|lines| !lines.is_empty());
        // Who spoke is told by voice: the call alone (everyone on the mic, in a room).
        use crate::meetings::live::{Side, drop_echo, label_lines, lines_from_tokens, split_by_voices};
        let voice_side = if room_mode { Side::Mic } else { Side::Call };
        if let Some(lines) = live_lines {
            if let Ok(mut m) = self.meeting.lock() {
                m.set_processing_stage(1);
            }
            self.push("meeting.changed", Value::Null);
            let voices = match &tracks {
                Some((_, call)) => self.hear_voices(i16_to_f32(call)),
                None if room_mode => self.hear_voices(for_voices(&mut mixed)),
                None => None,
            };
            used_diarizer = voices.is_some();
            let lines = match &voices {
                Some(turns) => split_by_voices(lines, voice_side, turns),
                None => lines,
            };
            for line in label_lines(lines, room_mode) {
                let clean = self.run_post_processing(&line.text, &[], None, None).text;
                word_count += clean.split_whitespace().count() as i64;
                transcript_lines.push(MeetingTranscriptLine { text: clean, ..line });
            }
            info!(lines = transcript_lines.len(), voices = used_diarizer, "meeting: transcript heard live by Soniox");
        } else if !mixed.is_empty() || tracks.is_some() {
            if let Ok(mut m) = self.meeting.lock() {
                m.set_processing_stage(1);
            }
            self.push("meeting.changed", Value::Null);
            if !is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
                if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
                    set.remove(&id);
                }
                let err_msg = format!(
                    "O modelo de transcrição de reuniões '{model_id}' ainda não foi baixado. Baixe-o em Configurações > Modelos de fala e tente de novo."
                );
                if let Ok(mut m) = self.meeting.lock() {
                    m.phase = Some(MeetingPhase::Error);
                    m.error_message = Some(err_msg);
                    m.pending_retry = Some(crate::meetings::recorder::PendingMeetingRetry {
                        session_id: id,
                        title: job.title,
                        app_name: job.app_name,
                        started_at: job.started_at,
                        ended_at: job.ended_at,
                        duration_secs,
                        user_notes: job.user_notes,
                        bookmarks: job.bookmarks_vec,
                        event_id: job.event_id,
                        detect_url: job.detect_url,
                        mixed_16k: mixed,
                        wav_path: wav_path_opt,
                        interpreted: job.interpreted.clone(),
                    });
                }
                self.analytics.capture(
                    "meeting_recording_error",
                    build_props([
                        ("phase", json!("model_missing")),
                        ("error_kind", json!("model_unavailable")),
                        ("backend", json!(s.meeting_transcription_backend)),
                    ]),
                );
                self.push("meeting.changed", Value::Null);
                self.push("feed.changed", Value::Null);
                return;
            }
            let tx_started = Instant::now();
            // Each side alone when there was a call: the mic is me (its echo of the call
            // dropped), the call is told apart by voice.
            // One side at a time, each made f32 only while it is heard.
            let stt_res = match &tracks {
                Some((mic, call)) => {
                    let mine = { let side = i16_to_f32(mic); self.transcribe_meeting_chunked(&model_id, &side) };
                    mine.and_then(|mine| {
                        let theirs = { let side = i16_to_f32(call); self.transcribe_meeting_chunked(&model_id, &side)? };
                        let mut lines = lines_from_tokens(Side::Mic, &mine.tokens);
                        lines.extend(lines_from_tokens(Side::Call, &theirs.tokens));
                        let mut lines = drop_echo(lines);
                        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
                        Ok(lines)
                    })
                }
                None => self
                    .transcribe_meeting_chunked(&model_id, &mixed)
                    .map(|out| lines_from_tokens(voice_side, &out.tokens)),
            };
            match stt_res {
                Ok(lines) => {
                    self.mark_local_model_loaded();
                    let voices = if lines.is_empty() {
                        None
                    } else {
                        match &tracks {
                            Some((_, call)) => self.hear_voices(i16_to_f32(call)),
                            None => self.hear_voices(for_voices(&mut mixed)),
                        }
                    };
                    used_diarizer = voices.is_some();
                    let lines = match &voices {
                        Some(turns) => split_by_voices(lines, voice_side, turns),
                        None => lines,
                    };
                    for line in label_lines(lines, room_mode) {
                        let clean = self.run_post_processing(&line.text, &[], None, None).text;
                        word_count += clean.split_whitespace().count() as i64;
                        transcript_lines.push(MeetingTranscriptLine { text: clean, ..line });
                    }
                }
                Err(err) => {
                    warn!(error = format!("{err:#}"), "meeting: transcription failed");
                    if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
                        set.remove(&id);
                    }
                    let err_msg = format!(
                        "A transcrição da reunião falhou ({err}). Tente de novo ou descarte sem perder as anotações."
                    );
                    if let Ok(mut m) = self.meeting.lock() {
                        m.phase = Some(MeetingPhase::Error);
                        m.error_message = Some(err_msg);
                        m.pending_retry = Some(crate::meetings::recorder::PendingMeetingRetry {
                            session_id: id,
                            title: job.title,
                            app_name: job.app_name,
                            started_at: job.started_at,
                            ended_at: job.ended_at,
                            duration_secs,
                            user_notes: job.user_notes,
                            bookmarks: job.bookmarks_vec,
                            event_id: job.event_id,
                            detect_url: job.detect_url,
                            mixed_16k: if audio_on_disk { Vec::new() } else { mixed },
                            wav_path: wav_path_opt,
                            interpreted: job.interpreted.clone(),
                        });
                    }
                    self.analytics.capture(
                        "meeting_recording_error",
                        build_props([
                            ("phase", json!("transcribe")),
                            (
                                "error_kind",
                                json!(AnalyticsSanitizer::classify_meeting_error_kind(
                                    &err.to_string()
                                )),
                            ),
                            ("backend", json!(s.meeting_transcription_backend)),
                        ]),
                    );
                    self.push("meeting.changed", Value::Null);
                    self.push("feed.changed", Value::Null);
                    return;
                }
            }
            transcription_ms = tx_started.elapsed().as_millis() as u64;
        }

        // What the interpreter said for me, in the room's language, where I said it.
        crate::meetings::recorder::add_interpreted(&mut transcript_lines, &job.interpreted);

        // The live subtitles' translation, kept with the transcript (not given to the notes).
        let mut kept_lines = transcript_lines.clone();
        crate::meetings::recorder::add_captions(&mut kept_lines, &job.interpreted);
        let transcript_md = if kept_lines.is_empty() {
            None
        } else {
            Some(
                kept_lines
                    .iter()
                    .map(|l| {
                        format!(
                            "**{}** ({})\n{}",
                            l.speaker_label,
                            crate::meetings::format_citation(l.offset_seconds),
                            l.text
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n"),
            )
        };

        if let Ok(mut m) = self.meeting.lock() {
            m.set_processing_stage(2);
        }
        self.push("meeting.changed", Value::Null);

        let tpl = self
            .template_store
            .read()
            .map(|ts| ts.suggested_template(&job.title, &s.meeting_default_template_id))
            .unwrap_or_else(|_| crate::meetings::MeetingTemplate::built_in_templates().remove(0));

        // A recording made only as a safety net (the user does not keep meeting audio) goes away
        // once the meeting is saved. Only our own file for a meeting we recorded: never an
        // imported one.
        let scratch_wav = crate::meetings::scratch::wav_path(&self.paths.audio_dir, &id);
        let drop_recording = !(s.meeting_save_audio && !s.hipaa_mode)
            && wav_path_opt.as_deref() == Some(scratch_wav.as_path())
            && crate::meetings::scratch::note_path(&self.paths.audio_dir, &id).exists();

        // The audio was heard: what is left of it goes before the notes, where the local AI may
        // need the memory. A retry after a failed save reads it back from the recording.
        drop(tracks);
        if audio_on_disk {
            mixed = Vec::new();
        }
        let synth_started = Instant::now();
        let synth = self.synthesize_meeting_notes_sync(
            &job.title,
            &transcript_lines,
            &job.user_notes,
            &tpl,
            MeetingSummaryStyle::from_wire(&s.meeting_summary_style),
        );
        let summary_ms = synth_started.elapsed().as_millis() as u64;
        let summary_length = synth.summary.chars().count() as u64;
        let action_item_count = synth.action_items.len() as u64;
        let summary_engine = synth.engine_name.clone();
        let has_notes = !job.user_notes.trim().is_empty();
        let utterance_count = transcript_lines.len() as u64;
        let speaker_count = transcript_lines
            .iter()
            .map(|l| l.speaker_label.as_str())
            .collect::<HashSet<_>>()
            .len() as u64;

        let bookmarks: Vec<Bookmark> = job
            .bookmarks_vec
            .iter()
            .map(|b| Bookmark {
                label: b.label.clone(),
                seconds: b.seconds,
            })
            .collect();
        let action_items: Vec<ActionItem> = synth
            .action_items
            .into_iter()
            .map(|a| ActionItem {
                id: Some(a.id),
                text: a.text,
                owner: a.owner,
                due: a.due,
                done: a.done,
                seconds: a.seconds,
            })
            .collect();

        let mut rec = MeetingRecord {
            id: id.clone(),
            title: synth.suggested_title.clone().unwrap_or_else(|| job.title.clone()),
            started_at: job.started_at.clone(),
            ended_at: Some(job.ended_at.clone()),
            scheduled_start: None,
            scheduled_end: None,
            duration_seconds: duration_secs,
            word_count,
            app_name: job.app_name.clone(),
            conferencing_url: job.detect_url.clone(),
            organizer: None,
            calendar_name: None,
            location: None,
            calendar_account: None,
            is_recurring: false,
            summary: Some(synth.summary),
            enhanced_notes: Some(synth.enhanced_notes),
            user_notes: if job.user_notes.trim().is_empty() {
                None
            } else {
                Some(job.user_notes.clone())
            },
            post_meeting_notes: None,
            action_items,
            bookmarks,
            people: Vec::<Person>::new(),
            transcript_md,
            refined_transcript_md: None,
            speaker_aliases: HashMap::new(),
            has_audio: wav_path_opt.is_some() && !drop_recording,
            audio_path: wav_path_opt
                .as_ref()
                .filter(|_| !drop_recording)
                .map(|p| p.to_string_lossy().to_string()),
            folder_id: None,
            pinned: false,
            template_id: Some(tpl.id.clone()),
            active_jsonl_path: None,
            tags: Vec::new(),
            enhanced_notes_engine: synth.engine_name.clone(),
        };
        // The meeting was open while this ran (title, notes, folder, pin, tags, tasks may have
        // changed): what the user did meanwhile stays.
        if let Ok(Some(current)) = self.store.get_meeting(&id) {
            crate::meetings::keep::keep_user_fields(&mut rec, &current, &job.title);
        }

        if let Err(err) = self.store.insert_meeting(&rec) {
            if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
                set.remove(&id);
            }
            let err_msg = format!(
                "Falha ao salvar a reunião ({err}). Tente de novo ou descarte sem perder as anotações."
            );
            if let Ok(mut m) = self.meeting.lock() {
                m.phase = Some(MeetingPhase::Error);
                m.error_message = Some(err_msg);
                m.pending_retry = Some(crate::meetings::recorder::PendingMeetingRetry {
                    session_id: rec.id,
                    title: rec.title,
                    app_name: rec.app_name,
                    started_at: rec.started_at,
                    ended_at: rec.ended_at.unwrap_or_else(|| Utc::now().to_rfc3339()),
                    duration_secs: rec.duration_seconds,
                    user_notes: rec.user_notes.unwrap_or_default(),
                    bookmarks: job.bookmarks_vec,
                    event_id: job.event_id,
                    detect_url: rec.conferencing_url,
                    mixed_16k: mixed,
                    wav_path: wav_path_opt,
                    interpreted: job.interpreted.clone(),
                });
            }
            self.analytics.capture(
                "meeting_recording_error",
                build_props([
                    ("phase", json!("save")),
                    (
                        "error_kind",
                        json!(AnalyticsSanitizer::classify_meeting_error_kind(
                            &err.to_string()
                        )),
                    ),
                    ("backend", json!(s.meeting_transcription_backend)),
                ]),
            );
            self.push("meeting.changed", Value::Null);
            self.push("feed.changed", Value::Null);
            return;
        }
        let _ = self.archive.write_meeting(&rec);
        self.memory.index_meeting(&rec);
        if drop_recording {
            let _ = std::fs::remove_file(&scratch_wav);
        }
        crate::meetings::scratch::remove(&self.paths.audio_dir, &id);

        self.analytics.capture(
            "meeting_recording_completed",
            build_props([
                (
                    "app_name",
                    json!(AnalyticsSanitizer::normalize_meeting_app_name(
                        rec.app_name.as_deref(),
                        room_mode,
                    )),
                ),
                ("duration_seconds", json!(rec.duration_seconds)),
                ("word_count", json!(rec.word_count)),
                ("has_notes", json!(has_notes)),
                (
                    "summarization_enabled",
                    json!(s.meeting_summarization_enabled),
                ),
                ("backend", json!(s.meeting_transcription_backend)),
                ("speaker_count", json!(speaker_count)),
                ("utterance_count", json!(utterance_count)),
                ("used_diarizer", json!(used_diarizer)),
                ("transcription_ms", json!(transcription_ms)),
                ("summary_ms", json!(summary_ms)),
                ("has_audio", json!(rec.has_audio)),
                ("room_mode", json!(room_mode)),
            ]),
        );
        if s.meeting_summarization_enabled {
            self.analytics.capture(
                "meeting_summary_generated",
                build_props([
                    ("duration_seconds", json!(rec.duration_seconds)),
                    ("word_count", json!(rec.word_count)),
                    ("summary_length", json!(summary_length)),
                    (
                        "engine",
                        summary_engine
                            .as_deref()
                            .map(|e| json!(e))
                            .unwrap_or(Value::Null),
                    ),
                    ("latency_ms", json!(summary_ms)),
                    ("action_item_count", json!(action_item_count)),
                ]),
            );
        }

        let saved_id = rec.id.clone();
        let saved_title = rec.title.clone();
        let live_s = self.settings.snapshot();
        if live_s.meeting_webhook_allowed() {
            let wh_state = Arc::clone(&self);
            let url = live_s.meeting_webhook_url.clone();
            let wh_meeting_id = saved_id.clone();
            let secret = self
                .settings
                .get_secret(SECRET_MEETING_WEBHOOK)
                .ok()
                .flatten()
                .unwrap_or_default();
            let payload = json!({
                "event": "meeting.saved",
                "meeting": rec.to_detail(),
            });
            self.tokio_rt.spawn(async move {
                let fresh = wh_state.settings.snapshot();
                if !fresh.meeting_webhook_allowed()
                    || fresh.meeting_webhook_url.trim() != url.trim()
                {
                    return;
                }
                let d = wh_state
                    .webhooks
                    .deliver(&url, &secret, "meeting.saved", &payload)
                    .await;
                let _ = wh_state.store.upsert_webhook_delivery(&WebhookDeliveryDTO {
                    id: d.id,
                    meeting_id: Some(wh_meeting_id),
                    event: d.event,
                    webhook_url: d.webhook_url,
                    state: d.state,
                    attempts: d.attempts as i64,
                    last_error: d.last_error,
                    last_status_code: d.last_status_code.map(|c| c as i64),
                    created_at: d.created_at,
                    last_attempt_at: d.last_attempt_at,
                    next_attempt_at: d.next_attempt_at,
                });
            });
        }

        if let Ok(mut set) = self.enhancing_meeting_ids.lock() {
            set.remove(&saved_id);
        }
        let residual_paused_media = if let Ok(mut m) = self.meeting.lock() {
            let pm = std::mem::take(&mut m.paused_media);
            m.reset_to_idle();
            pm
        } else {
            false
        };
        if residual_paused_media {
            let _ = toggle_media_play_pause();
        }
        send_windows_toast(
            "Reunião salva",
            &format!("{}: a ata e a transcrição estão prontas.", saved_title),
            None,
        );
        self.emit_host(HostEvent::RefreshTrayMenu);
        self.push("meeting.changed", Value::Null);
        self.push("feed.changed", Value::Null);
    }

    pub fn ask_meeting(
        &self,
        question: Option<&str>,
        recipe_raw: Option<&str>,
        meeting_id: Option<&str>,
    ) -> Result<AskResult> {
        let custom_tpl = recipe_raw.and_then(|id| {
            self.ask_template_store
                .read()
                .ok()
                .and_then(|s| s.template_for(id))
        });
        let recipe = recipe_raw.and_then(MeetingAskRecipe::from_wire);
        let display_title = question
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| custom_tpl.as_ref().map(|t| t.title.clone()))
            .or_else(|| recipe.map(|r| r.title().to_string()))
            .unwrap_or_else(|| "Resumir os pontos principais".to_string());
        let q = question
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or_else(|| custom_tpl.as_ref().map(|t| t.prompt.clone()))
            .or_else(|| recipe.map(|r| r.prompt().to_string()))
            .unwrap_or_else(|| "Resumir os pontos principais".to_string());

        let ctx = if let Some(mid) = meeting_id.filter(|s| !s.trim().is_empty()) {
            let rec = self
                .store
                .get_meeting(mid)?
                .ok_or_else(|| anyhow!("Reunião não encontrada"))?;
            // The same transcript "Refazer" and the export read: the refined one when there is.
            let lines = rec
                .refined_transcript_md
                .as_deref()
                .or(rec.transcript_md.as_deref())
                .map(|md| parse_transcript_markdown(md, &rec.speaker_aliases))
                .unwrap_or_default();
            MeetingQAContext {
                title: rec.title,
                duration_seconds: rec.duration_seconds,
                attendees: rec.people.iter().map(|p| p.display_name()).collect(),
                human_notes: rec.user_notes.unwrap_or_default(),
                enhanced_notes: rec.enhanced_notes,
                transcript_lines: lines,
                bookmarks: rec
                    .bookmarks
                    .into_iter()
                    .map(|b| crate::meetings::MeetingBookmark {
                        label: b.label,
                        seconds: b.seconds,
                    })
                    .collect(),
            }
        } else {
            let m = self.meeting.lock().expect("meeting lock poisoned");
            MeetingQAContext {
                title: m.title.clone().unwrap_or_else(|| "Reunião em andamento".to_string()),
                duration_seconds: m.active_seconds(),
                attendees: Vec::new(),
                human_notes: m.notes.clone(),
                enhanced_notes: None,
                transcript_lines: m
                    .utterances
                    .iter()
                    .map(|u| MeetingTranscriptLine {
                        speaker_label: u.speaker.clone(),
                        text: u.text.clone(),
                        offset_seconds: u.offset_seconds,
                    })
                    .collect(),
                bookmarks: m.bookmarks.clone(),
            }
        };

        let ai_cfg = self.ai_config();
        let caps = tokio::task::block_in_place(|| {
            self.tokio_rt
                .block_on(AIEngineService::probe_capabilities(&ai_cfg))
        });
        let res = AIEngineService::resolve(&ai_cfg, &caps, AITaskKind::MeetingAsk);
        if res.is_available && res.engine_id != "offline" {
            let local_size = if ai_cfg.builtin_ready().is_some() { crate::ai::local::question_budget() } else { 24_000 };
            let size = if res.engine_id == "local_ai" { local_size } else { 160_000 };
            let ask = |size: usize| {
                let user_prompt = crate::meetings::ask::request(&q, recipe, &ctx, size);
                tokio::task::block_in_place(|| {
                    self.tokio_rt.block_on(AIEngineService::complete_explained(
                        crate::meetings::ask::SYSTEM,
                        &user_prompt,
                        AITaskKind::MeetingAsk,
                        &ai_cfg,
                        1500,
                    ))
                })
            };
            let mut answered = ask(size);
            // Without its key's service (no internet, say), Auto turns to the local AI, which
            // can't take as much at once.
            if answered.is_err() && res.engine_id == "byok" && ai_cfg.mode == AIProcessingMode::Auto && caps.local_reachable {
                answered = ask(local_size);
            }
            match answered {
                Ok((answer, engine)) => {
                    let (answer, citations) = crate::meetings::ask::sources(&answer, &ctx.transcript_lines);
                    return Ok(AskResult { question: display_title, answer, citations, engine });
                }
                Err(reason) => tracing::warn!(?reason, "meeting question: the AI gave nothing; answering with the closest lines"),
            }
        }

        let mut local = LocalMeetingQAEngine::answer(&q, recipe, &ctx);
        local.question = display_title;
        Ok(local)
    }

    /// Imports a WAV as a meeting and finishes it the way a recording is finished: the meeting
    /// opens at once and shows each step, each side is heard alone when the file is one of our
    /// stereo recordings (mic | call), voices are told apart, and the ata is written. A file this
    /// app recorded (`meeting_<id>.wav`) fills its own meeting again instead of making a copy.
    /// Quitting (or the window loop ending) with a meeting being recorded: close the recording
    /// properly and keep the notes, so the next launch finishes the meeting
    /// (`recover_interrupted_meetings`). Transcribing here would hold the exit for minutes.
    pub fn secure_meeting_before_exit(&self) {
        let Some(lb) = self.meeting_loopback.lock().ok().and_then(|mut g| g.take()) else { return };
        if let Ok(m) = self.meeting.lock() {
            if let Some(id) = m.session_id.as_deref() {
                if let Some(mut note) = crate::meetings::scratch::read(&self.paths.audio_dir, id) {
                    note.user_notes = m.notes.clone();
                    note.bookmarks = m.bookmarks.clone();
                    note.title = m.title.clone().unwrap_or(note.title);
                    crate::meetings::scratch::write(&self.paths.audio_dir, &note);
                }
            }
        }
        match lb.stop() {
            Ok(_) => tracing::info!("meeting recording closed before exit; it is finished at the next launch"),
            Err(err) => tracing::warn!(error = %err, "could not close the meeting recording before exit"),
        }
    }

    /// Keeps the recovery note's copy of what the user typed and marked during the meeting.
    pub fn save_meeting_notes_for_recovery(&self) {
        let Ok(m) = self.meeting.lock() else { return };
        let Some(id) = m.session_id.clone() else { return };
        let (notes, bookmarks, dir) = (m.notes.clone(), m.bookmarks.clone(), self.paths.audio_dir.clone());
        drop(m);
        if let Some(mut note) = crate::meetings::scratch::read(&dir, &id) {
            if note.user_notes != notes || note.bookmarks != bookmarks {
                note.user_notes = notes;
                note.bookmarks = bookmarks;
                crate::meetings::scratch::write(&dir, &note);
            }
        }
    }

    /// Meetings that were being recorded when the app died or was closed: rebuilds each from its
    /// recording, one at a time, in the background. Called once after launch.
    /// The new-version notice as the interface reads it (`app.updateState`, `update.changed`).
    pub fn update_state_dto(&self) -> Value {
        let u = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let newer = u.newer.as_ref();
        json!({
            "available": newer.is_some(),
            "version": newer.map(|r| r.version.clone()),
            "displayVersion": crate::updates::current_version(),
            "phase": newer.map(|_| "available"),
            "title": newer.map(|r| format!("Versão {} disponível", r.version)),
            "subtitle": Value::Null,
            "canRelaunch": false,
            "url": newer.map(|r| r.url.clone()),
            "checkedAt": u.checked_at,
            "checking": u.checking,
            "error": u.error,
            "enabled": self.settings.snapshot().check_updates,
        })
    }

    /// Asks for the latest release now and tells the interface what came back.
    pub async fn check_for_updates(self: &Arc<Self>) {
        {
            let mut u = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if u.checking {
                return;
            }
            u.checking = true;
        }
        self.push("update.changed", self.update_state_dto());
        let found = crate::updates::fetch_latest().await;
        {
            let mut u = self.update.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            u.checking = false;
            match found {
                Ok(latest) => {
                    u.newer = latest.filter(|r| crate::updates::is_newer(&r.version, crate::updates::current_version()));
                    u.checked_at = Some(Utc::now().to_rfc3339());
                    u.error = None;
                    tracing::info!(newer = ?u.newer.as_ref().map(|r| r.version.as_str()), "update check done");
                }
                Err(e) => {
                    tracing::warn!(error = %e, "update check failed");
                    u.error = Some(e.to_string());
                }
            }
        }
        self.push("update.changed", self.update_state_dto());
    }

    /// Looks for a newer version a little after launch and then once a day, while the setting
    /// is on.
    pub fn start_update_checks(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(crate::updates::FIRST_CHECK_AFTER).await;
            loop {
                let Some(st) = weak.upgrade() else { return };
                let s = st.settings.snapshot();
                // Only when asked for, in the 100% local mode: nothing goes out by itself.
                if s.check_updates && !s.cloud_blocked() {
                    st.check_for_updates().await;
                }
                drop(st);
                tokio::time::sleep(crate::updates::CHECK_EVERY).await;
            }
        });
    }

    /// Meetings being recorded, saved or having their ata written now: deleting one would lose
    /// what is still to be saved, or bring it back when that ends.
    pub fn busy_meeting_ids(&self) -> HashSet<String> {
        let mut ids = self.enhancing_meeting_ids.lock().map(|s| s.clone()).unwrap_or_default();
        if let Ok(m) = self.meeting.lock() {
            if m.is_active_or_starting() {
                ids.extend(m.session_id.clone());
            }
        }
        ids
    }

    /// Gives up on retrying a meeting that failed to be saved (all of them when `id` is None),
    /// because it is being deleted.
    pub fn drop_failed_meeting(&self, id: Option<&str>) {
        let dropped = self.meeting.lock().is_ok_and(|mut m| {
            let failed = m.phase == Some(MeetingPhase::Error)
                && m.pending_retry.as_ref().is_some_and(|r| id.is_none_or(|id| r.session_id == id));
            if failed {
                m.clear_error();
            }
            failed
        });
        if dropped {
            self.push("meeting.changed", Value::Null);
        }
    }

    pub fn recover_interrupted_meetings(self: &Arc<Self>) {
        let st = Arc::clone(self);
        std::thread::Builder::new()
            .name("meeting-recovery".into())
            .spawn(move || {
                let dir = st.paths.audio_dir.clone();
                for mut note in crate::meetings::scratch::interrupted(&dir) {
                    if note.recovery_attempts >= crate::meetings::scratch::MAX_RECOVERY_ATTEMPTS {
                        tracing::warn!(id = %note.id, "interrupted meeting was tried before and failed; its recording stays in the audio folder");
                        continue;
                    }
                    // Wait for whatever is using the meeting pipeline (a previous recovery).
                    let free = (0..900).any(|_| {
                        let busy = st
                            .meeting
                            .lock()
                            .map(|m| m.is_active_or_starting() || m.phase == Some(MeetingPhase::Error))
                            .unwrap_or(true);
                        if busy {
                            std::thread::sleep(Duration::from_secs(2));
                        }
                        !busy
                    });
                    if !free {
                        return;
                    }
                    note.recovery_attempts += 1;
                    crate::meetings::scratch::write(&dir, &note);
                    match st.recover_meeting(&note) {
                        Ok(()) => tracing::info!(id = %note.id, "recovering an interrupted meeting"),
                        Err(err) => {
                            // Not counted: nothing was tried (model missing, pipeline busy).
                            note.recovery_attempts -= 1;
                            crate::meetings::scratch::write(&dir, &note);
                            tracing::warn!(id = %note.id, error = %err, "could not recover an interrupted meeting now");
                        }
                    }
                }
            })
            .ok();
    }

    fn recover_meeting(self: &Arc<Self>, note: &crate::meetings::scratch::MeetingNote) -> Result<()> {
        let s = self.settings.snapshot();
        let model_id = meeting_backend_catalog()
            .into_iter()
            .find(|b| b.id == s.meeting_transcription_backend)
            .and_then(|b| b.shared_dictation_model_id)
            .unwrap_or(crate::models::DEFAULT_DICTATION_MODEL_ID)
            .to_string();
        if !is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
            return Err(anyhow!("o modelo de transcrição de reuniões não está baixado"));
        }
        let path = crate::meetings::scratch::wav_path(&self.paths.audio_dir, &note.id);
        // Only its length is read here: the finishing reads the audio itself, once (each side
        // apart, after a call).
        let reader = hound::WavReader::open(&path).map_err(|e| anyhow!("{e}"))?;
        let duration = reader.duration() as f64 / reader.spec().sample_rate.max(1) as f64;
        drop(reader);
        if !crate::meetings::scratch::wav_has_audio(&path) {
            return Err(anyhow!("a gravação está vazia"));
        }
        let started = chrono::DateTime::parse_from_rfc3339(&note.started_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now() - chrono::Duration::milliseconds((duration * 1000.0) as i64));
        let ended = started + chrono::Duration::milliseconds((duration * 1000.0) as i64);
        let title = if note.title.trim().is_empty() { "Reunião recuperada".to_string() } else { note.title.clone() };
        let job = FinalizableMeetingJob {
            id: note.id.clone(),
            title: title.clone(),
            app_name: note.app_name.clone(),
            started_at: started.to_rfc3339(),
            ended_at: ended.to_rfc3339(),
            fallback_secs: duration,
            user_notes: note.user_notes.clone(),
            bookmarks_vec: note.bookmarks.clone(),
            event_id: note.event_id.clone(),
            detect_url: note.detect_url.clone(),
            retry_mixed: Some(Vec::new()),
            retry_wav: Some(path),
            loopback: None,
            room_mode: note.room_mode,
            interpreted: Vec::new(),
            live: None,
        };
        {
            let mut m = self.meeting.lock().map_err(|_| anyhow!("meeting lock poisoned"))?;
            if m.is_active_or_starting() || m.phase == Some(MeetingPhase::Error) {
                return Err(anyhow!("há outra reunião em andamento"));
            }
            m.reset_to_idle();
            m.phase = Some(MeetingPhase::Processing);
            m.session_id = Some(note.id.clone());
            m.title = Some(title.clone());
            m.set_processing_stage(0);
        }
        send_windows_toast(
            "Reunião recuperada",
            &format!("{title}: a gravação foi interrompida. O Entrelinhas está terminando a transcrição e a ata."),
            None,
        );
        self.push("meeting.changed", Value::Null);
        Arc::clone(self).start_finalizing(job, false, false);
        Ok(())
    }

    pub fn import_audio_meeting_from_path(self: &Arc<Self>, path: &Path) -> Result<String> {
        let s = self.settings.snapshot();
        let model_id = meeting_backend_catalog()
            .into_iter()
            .find(|b| b.id == s.meeting_transcription_backend)
            .and_then(|b| b.shared_dictation_model_id)
            .unwrap_or(crate::models::DEFAULT_DICTATION_MODEL_ID)
            .to_string();
        if !is_dictation_model_downloaded(&self.paths.models_dir, &model_id) {
            return Err(anyhow!(
                "Baixe o modelo de transcrição de reuniões em Configurações > Modelos de fala antes de importar o áudio."
            ));
        }
        if !matches!(AudioFormat::from_path(path), Some(AudioFormat::Wav)) {
            return Err(anyhow!("Por enquanto, só arquivos WAV podem ser importados como áudio de reunião."));
        }
        let busy = |m: &crate::meetings::recorder::MeetingRecorderState| {
            m.is_active_or_starting() || m.phase == Some(MeetingPhase::Error)
        };
        if self.meeting.lock().map(|m| busy(&m)).unwrap_or(true) {
            return Err(anyhow!(
                "Há uma reunião em andamento ou sendo finalizada. Espere ela terminar para importar o áudio."
            ));
        }

        let decoded = crate::importers::decode_wav(path).map_err(|e| anyhow!("{e}"))?;
        let mixed = crate::importers::resample_mono(&decoded.samples_mono, decoded.sample_rate, 16_000);
        if mixed.is_empty() {
            return Err(anyhow!("O arquivo não tem áudio."));
        }
        let duration = decoded.duration_seconds;

        let own_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("meeting_"))
            .and_then(|s| Uuid::parse_str(s).ok())
            .map(|u| u.to_string());
        let id = own_id
            .clone()
            .unwrap_or_else(|| crate::importers::stable_import_uuid(&path.to_string_lossy()).to_string());
        let existing = self.store.get_meeting(&id).ok().flatten();

        let ended_at = std::fs::metadata(path)
            .and_then(|m| m.modified())
            .map(chrono::DateTime::<Utc>::from)
            .unwrap_or_else(|_| Utc::now());
        let started_at = ended_at - chrono::Duration::milliseconds((duration * 1000.0) as i64);
        let title = existing.as_ref().map(|r| r.title.clone()).unwrap_or_else(|| {
            match (&own_id, path.file_stem().and_then(|s| s.to_str())) {
                (None, Some(stem)) if !stem.trim().is_empty() => stem.to_string(),
                _ => "Reunião importada".to_string(),
            }
        });

        let job = FinalizableMeetingJob {
            id: id.clone(),
            title: title.clone(),
            app_name: existing
                .as_ref()
                .and_then(|r| r.app_name.clone())
                .or_else(|| Some("Áudio importado".to_string())),
            started_at: existing
                .as_ref()
                .map(|r| r.started_at.clone())
                .unwrap_or_else(|| started_at.to_rfc3339()),
            ended_at: existing
                .as_ref()
                .and_then(|r| r.ended_at.clone())
                .unwrap_or_else(|| ended_at.to_rfc3339()),
            fallback_secs: duration,
            user_notes: existing.as_ref().and_then(|r| r.user_notes.clone()).unwrap_or_default(),
            bookmarks_vec: existing
                .as_ref()
                .map(|r| {
                    r.bookmarks
                        .iter()
                        .map(|b| crate::meetings::MeetingBookmark {
                            label: b.label.clone(),
                            seconds: b.seconds,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            event_id: None,
            detect_url: existing.as_ref().and_then(|r| r.conferencing_url.clone()),
            retry_mixed: Some(mixed),
            retry_wav: Some(path.to_path_buf()),
            loopback: None,
            room_mode: false,
            interpreted: Vec::new(),
            live: None,
        };

        {
            let mut m = self.meeting.lock().map_err(|_| anyhow!("meeting lock poisoned"))?;
            if busy(&m) {
                return Err(anyhow!(
                    "Há uma reunião em andamento ou sendo finalizada. Espere ela terminar para importar o áudio."
                ));
            }
            m.reset_to_idle();
            m.phase = Some(MeetingPhase::Processing);
            m.session_id = Some(id.clone());
            m.title = Some(title);
            m.set_processing_stage(0);
        }
        self.push("meeting.changed", Value::Null);
        Arc::clone(self).start_finalizing(job, false, true);
        Ok(id)
    }

    /// Says, on the meeting being finished, what the AI step is doing now. Nothing when no
    /// meeting is being finished (an ata being redone has its own banner).
    fn note_meeting_stage(&self, detail: &str) {
        let Ok(mut m) = self.meeting.lock() else { return };
        if m.phase != Some(MeetingPhase::Processing) {
            return;
        }
        m.set_processing_detail(detail);
        drop(m);
        self.push("meeting.changed", Value::Null);
    }

    /// On a new installation, meetings start with the model this computer can run. Looking at the
    /// graphics takes a moment, so it is done aside.
    fn suit_meeting_model_to_this_computer(self: &Arc<Self>) {
        let this = Arc::clone(self);
        self.tokio_rt.spawn_blocking(move || {
            let suited = suited_meeting_backend(crate::ai::local::graphics());
            let now = this.settings.snapshot().meeting_transcription_backend;
            if now == suited || now != DEFAULT_MEETING_BACKEND_ID || is_meeting_backend_downloaded(&this.paths.models_dir, &now) {
                return;
            }
            tracing::info!(suited, "no graphics card for the big model: meetings start with the light one");
            let _ = this.settings.update(|s| s.meeting_transcription_backend = suited.to_string());
            this.push("models.changed", serde_json::to_value(this.models_snapshot()).unwrap_or(Value::Null));
        });
    }

    /// Keeps `stage` up to date with how far the Entrelinhas' own AI is ("escrevendo · 120
    /// palavras"): on a computer without a good graphics card each step takes minutes. Never ends
    /// by itself; it runs beside the request.
    async fn follow_stage(&self, stage: &str) {
        let mut said = String::new();
        loop {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let Some(now) = crate::ai::local::progress_text() else { continue };
            if now != said {
                self.note_meeting_stage(&format!("{stage} · {now}"));
                said = now;
            }
        }
    }

    pub async fn synthesize_meeting_notes_async(
        &self,
        title: &str,
        lines: &[MeetingTranscriptLine],
        user_notes: &str,
        template: &MeetingTemplate,
        style: MeetingSummaryStyle,
    ) -> SynthesizedNotes {
        let synth = self.synthesize_meeting_notes_as(title, lines, user_notes, template, style, false).await;
        // In Auto, a cloud key that fails (no internet, say) hands the request to the local AI,
        // which can't take a long meeting at once: the ata is written again the local way, in
        // parts its size. The same as "Perguntar" does. Not when the user stopped it.
        let failed = synth
            .engine_name
            .as_deref()
            .and_then(|e| e.strip_prefix(AI_NOTES_FAILED))
            .is_some_and(|why| why != NOTES_STOPPED);
        if failed {
            let ai_cfg = self.ai_config();
            let caps = AIEngineService::probe_capabilities_cached(&ai_cfg).await;
            let resolved = AIEngineService::resolve(&ai_cfg, &caps, AITaskKind::MeetingEnhancement);
            if resolved.engine_id == "byok" && ai_cfg.mode == AIProcessingMode::Auto && caps.local_reachable {
                tracing::info!("meeting notes: the cloud failed; writing them again the local AI's way");
                return self.synthesize_meeting_notes_as(title, lines, user_notes, template, style, true).await;
            }
        }
        synth
    }

    /// The ata as `synthesize_meeting_notes_async` writes it; `as_local` writes it the local AI's
    /// way (its size, its steps) whatever Auto resolves to.
    async fn synthesize_meeting_notes_as(
        &self,
        title: &str,
        lines: &[MeetingTranscriptLine],
        user_notes: &str,
        template: &MeetingTemplate,
        style: MeetingSummaryStyle,
        as_local: bool,
    ) -> SynthesizedNotes {
        // The subtitles' translation sits in the transcript as its own "speaker"; the ata is
        // written from what was said, so it doesn't count it as a participant or say it twice.
        let spoken_only: Vec<MeetingTranscriptLine> = lines
            .iter()
            .filter(|l| l.speaker_label != crate::captions::control::MEETING_SPEAKER)
            .cloned()
            .collect();
        let lines: &[MeetingTranscriptLine] = if spoken_only.is_empty() { lines } else { &spoken_only };
        let mut synth = LocalMeetingNoteSynthesizer::synthesize(
            title, lines, user_notes, template, style,
        );
        let s = self.settings.snapshot();
        if !s.meeting_summarization_enabled || (lines.is_empty() && user_notes.trim().is_empty()) {
            return synth;
        }
        let ai_cfg = self.ai_config();
        if ai_cfg.mode == AIProcessingMode::Offline {
            return synth;
        }

        let sections_spec: String = template
            .sections
            .iter()
            .map(|sec| format!("- ## {}: {}", sec.title, sec.guidance))
            .collect::<Vec<_>>()
            .join("\n");
        let style_hint = match style {
            MeetingSummaryStyle::BriefBullets => "Tópicos curtos, fáceis de bater o olho.",
            MeetingSummaryStyle::ExecutiveSummary => {
                "Foque no que um gestor precisa saber: conclusões, decisões e responsáveis."
            }
            MeetingSummaryStyle::DetailedNotes => {
                "Anotações detalhadas e bem organizadas, preservando os detalhes importantes e os momentos [M:SS]."
            }
        };
        // Nothing said (or nothing recorded), only typed: the ata is written from the typed notes.
        if lines.is_empty() {
            let system = format!(
                "{}\n- Não há transcrição desta reunião: escreva a ata só a partir das anotações do \
                 usuário, sem momentos [M:SS].",
                meeting_notes_system_prompt(&template.name, style_hint, &sections_spec)
            );
            let user = format!("Título da reunião: {title}\n\nAnotações do usuário:\n{}", user_notes.trim());
            let cancelled = crate::ai::local::notes_cancelled();
            cancelled.store(false, Ordering::SeqCst);
            self.note_meeting_stage("escrevendo");
            let answer = tokio::select! {
                r = AIEngineService::complete_explained(&system, &user, AITaskKind::MeetingEnhancement, &ai_cfg, 2000) => r,
                () = stop_asked(cancelled) => Err(Some(NOTES_STOPPED.to_string())),
            };
            match answer {
                Ok((md, engine)) if !md.trim().is_empty() => {
                    // With nothing to cite, a model still puts "[Não informado]" where a moment goes.
                    let md = without_empty_citations(&crate::meetings::long_notes::clean_answer(&md));
                    if let Some(first) = md
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("- ["))
                    {
                        synth.summary = first.trim_start_matches("- ").trim().chars().take(280).collect();
                    }
                    let tasks = extract_markdown_action_items(&md);
                    if !tasks.is_empty() {
                        synth.action_items = tasks;
                    }
                    synth.enhanced_notes = md;
                    synth.engine_name = Some(engine);
                    if crate::meetings::synthesizer::is_placeholder_title(title) && !cancelled.load(Ordering::SeqCst) {
                        synth.suggested_title = self.suggest_meeting_title(&ai_cfg, &synth.summary, cancelled).await;
                    }
                }
                Err(Some(reason)) => synth.engine_name = Some(format!("{AI_NOTES_FAILED}{reason}")),
                _ => {}
            }
            return synth;
        }
        // A local model's context is usually small; the cloud ones take an hour or two at once.
        // Longer meetings are noted in parts and joined (meetings::long_notes). Whether it's local
        // is what Auto resolves to, not only the mode picked.
        let caps = AIEngineService::probe_capabilities_cached(&ai_cfg).await;
        let resolved = AIEngineService::resolve(&ai_cfg, &caps, AITaskKind::MeetingEnhancement);
        let local = as_local || resolved.engine_id == "local_ai";
        // The Entrelinhas' own model: its context is known, and it gets two extra steps (who is
        // who first, and the tasks checked against the transcript after; see meetings::local_notes).
        let builtin = if local { ai_cfg.builtin_ready().cloned() } else { None };
        let budget = if builtin.is_some() {
            crate::ai::local::TRANSCRIPT_BUDGET
        } else if local {
            24_000
        } else {
            160_000
        };
        let cancelled = crate::ai::local::notes_cancelled();
        cancelled.store(false, Ordering::SeqCst);
        let mut people = String::new();
        let named: Vec<MeetingTranscriptLine> = match &builtin {
            Some(b) => {
                self.note_meeting_stage(if crate::ai::local::is_running() {
                    "vendo quem fala"
                } else {
                    "abrindo o modelo (pode levar um minuto)"
                });
                let stage = "vendo quem fala";
                let text = crate::meetings::local_notes::transcript_for_names(lines, budget);
                let answer = tokio::select! {
                    r = crate::ai::local::complete(b, crate::meetings::local_notes::WHO_SYSTEM, &text, 800, true) => r,
                    () = self.follow_stage(stage) => return synth,
                    () = stop_asked(cancelled) => {
                        synth.engine_name = Some(format!("{AI_NOTES_FAILED}{NOTES_STOPPED}"));
                        return synth;
                    }
                };
                match answer {
                    Ok(raw) => {
                        let found = crate::meetings::local_notes::parse_people(&raw);
                        tracing::info!(people = found.len(), "meeting notes: names found");
                        people = crate::meetings::local_notes::people_block(&found);
                        crate::meetings::local_notes::rename(lines, &found)
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "meeting notes: the names step failed");
                        lines.to_vec()
                    }
                }
            }
            None => lines.to_vec(),
        };
        let lines: &[MeetingTranscriptLine] = &named;
        let mut system = meeting_notes_system_prompt(&template.name, style_hint, &sections_spec);
        if builtin.is_some() {
            system.push_str(crate::meetings::local_notes::LOCAL_RULES);
        }
        let ask = |part: &crate::meetings::long_notes::Part, which: Option<(usize, usize)>, source_label: &str, earlier: &[String]| {
            let mut user = format!("Título da reunião: {title}\n");
            if !user_notes.trim().is_empty() {
                user.push_str(&format!("\nAnotações do usuário (da reunião inteira):\n{}\n", user_notes.trim()));
            }
            if let Some((i, n)) = which {
                user.push_str(&format!(
                    "\nA reunião foi longa e é anotada em partes. Esta é a parte {i} de {n} \
                     ({} a {}): escreva a ata só desta parte, com as mesmas seções.\n",
                    crate::meetings::format_citation(part.start),
                    crate::meetings::format_citation(part.end),
                ));
            }
            // The parts are joined by subject name: one that goes on keeps the name it had.
            if !earlier.is_empty() {
                user.push_str(&format!(
                    "\nAssuntos já anotados nas partes anteriores: {}. Um assunto que continua nesta parte \
                     leva exatamente o mesmo título; um assunto novo, um título novo.\n",
                    earlier.join("; ")
                ));
            }
            user.push_str(&people);
            user.push_str(&format!("\n{source_label}\n{}", part.text));
            user
        };
        let mut budget_now = budget;
        // The facts of a meeting whose writing was cut: the smaller parts are written from them,
        // regrouped by time, instead of listing them all again (minutes more on a CPU).
        let mut facts_listed: Option<Vec<(f64, String)>> = None;
        let (parts, mut noted, engine_used) = 'budget: loop {
        let parts = crate::meetings::long_notes::split(lines, budget_now);
        let n = parts.len();
        // Facts first: every part's facts listed, then each part's ata written from its own facts and
        // joined as usual. One ata from all the facts of a long meeting came out squeezed.
        let mut facts: Option<Vec<String>> = None;
        let regrouped = facts_listed
            .as_deref()
            .map(|listed| crate::meetings::long_notes::regroup_facts(listed, &parts))
            .filter(|by_part| by_part.iter().all(|f| !f.is_empty()));
        if let Some(by_part) = regrouped {
            tracing::info!(parts = n, "meeting notes: the facts listed before, regrouped in smaller parts");
            facts = Some(by_part);
        } else if let Some(b) = builtin.as_ref().filter(|b| crate::meetings::local_notes::facts_first(&b.model_id)) {
            let mut all: Vec<String> = Vec::with_capacity(n);
            let mut count = 0;
            for (i, part) in parts.iter().enumerate() {
                let stage = if n > 1 { format!("anotando os fatos, parte {} de {n}", i + 1) } else { "anotando os fatos".to_string() };
                self.note_meeting_stage(&stage);
                let mut user = String::new();
                if n > 1 {
                    user.push_str(&format!(
                        "A reunião foi longa: este é o trecho {} de {} ({} a {}).\n",
                        i + 1,
                        n,
                        crate::meetings::format_citation(part.start),
                        crate::meetings::format_citation(part.end),
                    ));
                }
                user.push_str(&people);
                user.push_str(&format!("\nTranscrição ([M:SS] quem fala: texto):\n{}", part.text));
                let answer = tokio::select! {
                    r = crate::ai::local::complete(b, crate::meetings::local_notes::FACTS_SYSTEM, &user, 8000, false) => r,
                    () = self.follow_stage(&stage) => return synth,
                    () = stop_asked(cancelled) => {
                        synth.engine_name = Some(format!("{AI_NOTES_FAILED}{NOTES_STOPPED}"));
                        return synth;
                    }
                };
                match answer {
                    Ok(raw) => {
                        let found = crate::meetings::local_notes::fact_lines(&raw);
                        if found.is_empty() {
                            tracing::warn!(part = i + 1, "meeting notes: no facts listed");
                            break;
                        }
                        count += found.len();
                        all.push(found.join("\n"));
                    }
                    Err(err) => {
                        let reason = err.to_string();
                        if budget_now == budget && crate::ai::local::wants_smaller_parts(&reason) {
                            tracing::info!(part = i + 1, parts = n, "meeting notes: too many facts at once; redoing in smaller parts");
                            budget_now = budget / 2;
                            continue 'budget;
                        }
                        tracing::warn!(error = %reason, part = i + 1, "meeting notes: the facts step failed");
                        break;
                    }
                }
            }
            tracing::info!(facts = count, parts = n, "meeting notes: facts listed");
            // Any part without facts: the whole ata is written from the transcript instead.
            facts = (all.len() == n).then_some(all);
        }
        let from_facts = facts.is_some();
        let parts: Vec<crate::meetings::long_notes::Part> = match facts {
            Some(listed) => parts
                .into_iter()
                .zip(listed)
                .map(|(part, text)| crate::meetings::long_notes::Part { text, ..part })
                .collect(),
            None => parts,
        };
        let (system, source_label) = if from_facts {
            (
                format!("{system}{}", crate::meetings::local_notes::FROM_FACTS),
                "Fatos anotados da reunião, em ordem ([M:SS] é o momento da fala):",
            )
        } else {
            (system.clone(), "Transcrição ([M:SS] quem fala: texto):")
        };
        // Written from the facts, a long meeting's ata runs past 4000 tokens (the E4B's always did).
        let max_tokens = if local && builtin.is_none() { 1800 } else if from_facts { 8000 } else { 4000 };
        let mut noted: Vec<String> = Vec::with_capacity(n);
        let mut engine_used = None;
        let mut parts_failed = 0usize;
        let mut last_failure = None;
        let order: Vec<String> = template.sections.iter().map(|s| s.title.clone()).collect();
        let topics_title = template.sections.iter().find(|s| s.kind == SectionKind::Topics).map(|s| s.title.as_str());
        for (i, part) in parts.iter().enumerate() {
            let earlier = crate::meetings::long_notes::subjects_so_far(&noted, &order, topics_title);
            let user = ask(part, (n > 1).then_some((i + 1, n)), source_label, &earlier);
            let mut got = None;
            let mut why = None;
            // One retry: a long meeting shouldn't lose its notes to one failed request.
            let stage = if n > 1 { format!("escrevendo, parte {} de {n}", i + 1) } else { "escrevendo".to_string() };
            self.note_meeting_stage(&stage);
            for _ in 0..2 {
                // "Parar a IA": the request under way is dropped, and the simple notes stand.
                let answer = tokio::select! {
                    r = AIEngineService::complete_explained(&system, &user, AITaskKind::MeetingEnhancement, &ai_cfg, max_tokens) => r,
                    () = self.follow_stage(&stage), if builtin.is_some() => return synth,
                    () = stop_asked(cancelled) => Err(Some(NOTES_STOPPED.to_string())),
                };
                match answer {
                    Ok((md, engine)) if !md.trim().is_empty() => {
                        got = Some((md, engine));
                        break;
                    }
                    Ok(_) => why = Some("a IA respondeu vazio".to_string()),
                    // No AI set up: the built-in notes are what was asked for; no retry.
                    Err(None) => break,
                    Err(Some(reason)) => {
                        // Asking again for the same thing would fail the same way.
                        let again = reason != NOTES_STOPPED && !crate::ai::local::wants_smaller_parts(&reason);
                        why = Some(reason);
                        if !again {
                            break;
                        }
                    }
                }
            }
            if got.is_none()
                && budget_now == budget
                && why.as_deref().is_some_and(crate::ai::local::wants_smaller_parts)
            {
                tracing::info!(part = i + 1, parts = n, "meeting notes: too much at once; redoing in smaller parts");
                if from_facts {
                    facts_listed = Some(crate::meetings::long_notes::timed_facts(&parts));
                }
                budget_now = budget / 2;
                continue 'budget;
            }
            let Some((md, engine)) = got else {
                // A long meeting keeps the parts the AI did write: this stretch is said to be
                // missing in the ata, and the others go on. Stopped by the user, with no AI set
                // up, or with a single part, the simple notes stand as before.
                if let Some(reason) = why.as_deref().filter(|r| n > 1 && *r != NOTES_STOPPED) {
                    tracing::warn!(part = i + 1, parts = n, reason, "meeting notes: one part failed; going on with the others");
                    noted.push(crate::meetings::long_notes::part_not_noted(part.start, part.end, reason));
                    parts_failed += 1;
                    last_failure = Some(reason.to_string());
                    continue;
                }
                tracing::warn!(part = i + 1, parts = n, reason = why.as_deref().unwrap_or("none"), "meeting notes: the AI gave nothing; keeping the local notes");
                // Said on the ata (see `AI_NOTES_FAILED`), so a silent fallback can't pass for
                // the AI's work.
                if let Some(reason) = why {
                    synth.engine_name = Some(format!("{AI_NOTES_FAILED}{reason}"));
                }
                return synth;
            };
            noted.push(crate::meetings::long_notes::fix_moments(&crate::meetings::long_notes::clean_answer(&md)));
            engine_used = Some(engine);
        }
        if parts_failed == n {
            if let Some(reason) = last_failure {
                synth.engine_name = Some(format!("{AI_NOTES_FAILED}{reason}"));
            }
            return synth;
        }
        break (parts, noted, engine_used);
        };
        let n = parts.len();
        self.note_meeting_stage("conferindo");
        let section_of = |kind: SectionKind| template.sections.iter().find(|s| s.kind == kind).map(|s| s.title.as_str());
        let topics = section_of(SectionKind::Topics);
        let joined = if n == 1 {
            noted.remove(0)
        } else {
            let summaries: Vec<String> = noted
                .iter()
                .map(|p| crate::meetings::long_notes::sections(p).summary)
                .filter(|s| !s.is_empty())
                .collect();
            let asked = format!(
                "Resumos das {n} partes de uma reunião, em ordem:\n{}\n\nEscreva 1 ou 2 frases sobre a reunião inteira.",
                summaries.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect::<Vec<_>>().join("\n")
            );
            // "Parar a IA" here keeps the parts written: the summary is then theirs, joined.
            let summary = tokio::select! {
                r = AIEngineService::complete(
                    "Você resume reuniões em português do Brasil, em 1 ou 2 frases, sem inventar nada.",
                    &asked,
                    AITaskKind::MeetingEnhancement,
                    &ai_cfg,
                    300,
                ) => r,
                () = stop_asked(cancelled) => None,
            }
            .map(|(s, _)| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| summaries.join(" "));
            let order: Vec<String> = template.sections.iter().map(|s| s.title.clone()).collect();
            let starts: Vec<f64> = parts.iter().map(|p| p.start).collect();
            crate::meetings::long_notes::join(&noted, &starts, &order, topics, &summary)
        };
        let joined = crate::meetings::long_notes::tidy(&joined, topics, section_of(SectionKind::Decisions).is_some());
        let spoken: Vec<f64> = lines.iter().map(|l| l.offset_seconds).collect();
        let (checked, dropped) = crate::meetings::long_notes::drop_unsupported(&joined, &spoken);
        tracing::info!(parts = n, dropped, chars = checked.len(), "meeting notes written");
        let checked = if builtin.is_some() {
            let (md, tasks_dropped) = crate::meetings::local_notes::filter_tasks(&checked, lines);
            for why in &tasks_dropped {
                tracing::info!(task = %why, "meeting notes: task dropped");
            }
            md
        } else {
            checked
        };

        let trimmed = checked.trim();
        if !trimmed.is_empty() {
            if let Some(summary_line) = trimmed
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("- ["))
            {
                let clean_summary = summary_line.trim_start_matches("- ").trim();
                if !clean_summary.is_empty() {
                    synth.summary = clean_summary.chars().take(280).collect();
                }
            }
            synth.enhanced_notes = trimmed.to_string();
            synth.engine_name = engine_used;
            // Stopped by then, the meeting keeps its title.
            if crate::meetings::synthesizer::is_placeholder_title(title) && !cancelled.load(Ordering::SeqCst) {
                synth.suggested_title = self.suggest_meeting_title(&ai_cfg, &synth.summary, cancelled).await;
            }
            let parsed_actions = extract_markdown_action_items(trimmed);
            // With no task in the AI's notes, the built-in guesses (every "preciso", "temos que"…)
            // stay; the Entrelinhas' own AI checked its tasks, so none means none.
            if !parsed_actions.is_empty() || builtin.is_some() {
                synth.action_items = parsed_actions;
            }
        }
        synth
    }

    /// A short name for a meeting from its summary, or none if the AI gives none or is stopped.
    async fn suggest_meeting_title(
        &self,
        ai_cfg: &AIEngineConfig,
        summary: &str,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Option<String> {
        let asked = format!("Resumo da reunião:\n{summary}");
        tokio::select! {
            r = AIEngineService::complete(
                "Você dá nomes curtos a reuniões, em português do Brasil: de 2 a 7 palavras, \
                 sem aspas, sem ponto final, sem data, só o assunto. Responda só com o nome.",
                &asked,
                AITaskKind::MeetingEnhancement,
                ai_cfg,
                40,
            ) => r,
            () = stop_asked(cancelled) => None,
        }
        .and_then(|(t, _)| meeting_title_from_ai(&t))
    }

    pub fn synthesize_meeting_notes_sync(
        &self,
        title: &str,
        lines: &[MeetingTranscriptLine],
        user_notes: &str,
        template: &MeetingTemplate,
        style: MeetingSummaryStyle,
    ) -> SynthesizedNotes {
        tokio::task::block_in_place(|| {
            self.tokio_rt.block_on(self.synthesize_meeting_notes_async(
                title, lines, user_notes, template, style,
            ))
        })
    }

    /// Starts global WH_KEYBOARD_LL hotkey listener, meeting detector, and optional ambient sampler.
    pub fn start_background_monitors(self: &Arc<Self>) {
        let cfg = self.capture_trigger_config();
        match HotkeyListenerHandle::start(cfg) {
            Ok((handle, mut rx)) => {
                if let Ok(mut g) = self.hotkey_handle.lock() {
                    *g = Some(handle);
                }
                let state = Arc::clone(self);
                self.tokio_rt.spawn(async move {
                    // One key action at a time, and a start finishes before the next action is
                    // read: a quick tap used to stop before the microphone had opened, so the stop
                    // found nothing recording and the dictation then ran on until the next press.
                    // Stops and cancels still run in the background (transcribing takes seconds).
                    while let Some(act) = rx.recv().await {
                        let s = Arc::clone(&state);
                        match act {
                            CaptureTriggerAction::StartDictation => {
                                let _ = tokio::task::spawn_blocking(move || {
                                    if let Err(err) = s.clone().start_dictation("dictation") {
                                        warn!(error = %err, "Failed starting dictation");
                                        s.show_dictation_error(err.to_string());
                                    }
                                })
                                .await;
                            }
                            CaptureTriggerAction::StartMemo => {
                                let _ = tokio::task::spawn_blocking(move || {
                                    if let Err(err) = s.clone().start_dictation("memo") {
                                        warn!(error = %err, "Failed starting voice memo");
                                        s.show_dictation_error(err.to_string());
                                    }
                                })
                                .await;
                            }
                            CaptureTriggerAction::StartOrToggleCommand => {
                                let _ = tokio::task::spawn_blocking(move || {
                                    if let Err(err) = s.clone().start_dictation("command") {
                                        warn!(error = %err, "Failed starting voice command");
                                        s.show_dictation_error(err.to_string());
                                    }
                                })
                                .await;
                            }
                            CaptureTriggerAction::StopDictation
                            | CaptureTriggerAction::StopMemo
                            | CaptureTriggerAction::EndCommand => {
                                tokio::task::spawn_blocking(move || {
                                    if let Err(err) = s.stop_dictation() {
                                        warn!(error = %err, "Failed stopping dictation");
                                    }
                                });
                            }
                            CaptureTriggerAction::LockHandsFree => {
                                info!("Hands-free dictation locked");
                                let _ = tokio::task::spawn_blocking(move || {
                                    let is_idle = s
                                        .dictation
                                        .lock()
                                        .map(|d| !d.is_recording && d.phase == "idle")
                                        .unwrap_or(false);
                                    if is_idle {
                                        if let Err(err) = s.clone().start_dictation("dictation") {
                                            warn!(error = %err, "Failed starting locked dictation");
                                            s.show_dictation_error(err.to_string());
                                            return;
                                        }
                                    }
                                    s.lock_dictation_hands_free();
                                })
                                .await;
                            }
                            CaptureTriggerAction::CancelDictation => {
                                tokio::task::spawn_blocking(move || {
                                    s.cancel_dictation();
                                });
                            }
                        }
                    }
                });
            }
            Err(err) => {
                warn!(error = %err, "Could not start Windows global hotkey hook");
            }
        }

        // Background meeting app detector + join prompt + auto-start / auto-stop loop.
        let meet_state = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let mut last_prompted_key: Option<String> = None;
            let mut last_auto_started_app: Option<String> = None;
            let mut pending_auto_stop_source: Option<WindowsAutoStopSource> = None;
            let mut notified_cal_ids: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let s = meet_state.settings.snapshot();
                if s.meeting_use_calendar_hints && s.meeting_join_prompt_enabled {
                    let now_utc = Utc::now();
                    for ev in meet_state.calendar.todays_events() {
                        if notified_cal_ids.contains(&ev.id) {
                            continue;
                        }
                        if let Ok(start_dt) = chrono::DateTime::parse_from_rfc3339(&ev.start) {
                            let secs = (start_dt.with_timezone(&Utc) - now_utc).num_seconds();
                            if (0..=120).contains(&secs) {
                                notified_cal_ids.insert(ev.id.clone());
                                send_windows_toast(
                                    &ev.title,
                                    "Começa em breve. Abra o Entrelinhas para entrar e gravar.",
                                    None,
                                );
                            }
                        }
                    }
                }
                if !s.meeting_recording_enabled {
                    last_prompted_key = None;
                    last_auto_started_app = None;
                    continue;
                }
                let detected = tokio::task::spawn_blocking(detect_running_meeting)
                    .await
                    .ok()
                    .flatten();

                let (
                    mut is_active,
                    is_recording,
                    mut has_app_name,
                    mut tracked_hint,
                    mut tracked_app_name,
                    mut observed_app_audio,
                    room_mode,
                    paused,
                    suppress_auto_stop,
                    auto_stop_at,
                    elapsed_secs,
                ) = meet_state
                    .meeting
                    .lock()
                    .map(|m| {
                        (
                            m.is_active_or_starting() || m.phase == Some(MeetingPhase::Error),
                            m.is_recording(),
                            m.app_name.is_some(),
                            m.tracked_process_hint.clone().or_else(|| m.app_name.clone()),
                            m.app_name.clone(),
                            m.observed_tracked_app_audio,
                            !m.system_audio_enabled,
                            m.paused,
                            m.suppress_auto_stop,
                            m.auto_stop_at,
                            m.active_seconds(),
                        )
                    })
                    .unwrap_or((
                        false, false, false, None, None, false, false, false, false, None, 0.0,
                    ));

                if let Some(ref det) = detected {
                    if is_recording {
                        // Lazy lifecycle attachment for manually started calls.
                        if !has_app_name || tracked_hint.is_none() {
                            let mut changed = false;
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                if m.app_name.is_none() {
                                    m.app_name = Some(det.app_name.clone());
                                    has_app_name = true;
                                    tracked_app_name = Some(det.app_name.clone());
                                    changed = true;
                                }
                                if m.tracked_process_hint.is_none() {
                                    m.tracked_process_hint = Some(det.process_hint.clone());
                                    tracked_hint = Some(det.process_hint.clone());
                                    changed = true;
                                }
                            }
                            if changed {
                                meet_state.push("meeting.changed", Value::Null);
                            }
                        }
                    } else if !is_active {
                        is_active = false;
                        let is_dismissed = meet_state
                            .dismissed_meeting_keys
                            .lock()
                            .map(|g| g.contains(&det.app_name))
                            .unwrap_or(false);
                        if !is_dismissed {
                            if s.meeting_auto_start_enabled {
                                if last_auto_started_app.as_deref() != Some(&det.app_name) {
                                    last_auto_started_app = Some(det.app_name.clone());
                                    last_prompted_key = None;
                                    let st = Arc::clone(&meet_state);
                                    tokio::task::spawn_blocking(move || {
                                        if st.clone().start_meeting(None, false).is_ok() {
                                            if let Ok(mut m) = st.meeting.lock() {
                                                m.auto_started = true;
                                            }
                                        }
                                    });
                                }
                            } else if s.meeting_join_prompt_enabled {
                                let key = format!("{}::{}", det.app_name, det.window_title);
                                if last_prompted_key.as_deref() != Some(&key) {
                                    last_prompted_key = Some(key);
                                    if let Ok(mut c) = meet_state.companion.lock() {
                                        if matches!(c.mode, CompanionMode::Closed) {
                                            c.set_mode("detect");
                                        }
                                    }
                                    send_windows_toast(
                                        &format!("Reunião detectada no {}", det.app_name),
                                        &format!(
                                            "{}. Clique em Gravar no Entrelinhas para fazer a ata.",
                                            det.window_title
                                        ),
                                        None,
                                    );
                                    meet_state.emit_host(HostEvent::SetCompanionMode(
                                        "detect".to_string(),
                                    ));
                                    meet_state.push_to(
                                        Surface::Companion,
                                        "companion.mode",
                                        json!({ "mode": "detect" }),
                                    );
                                    meet_state.push("meeting.changed", Value::Null);
                                }
                            }
                        }
                    }
                }

                if is_recording {
                    let (sys_silent_secs, mic_silent_secs, any_audio_silent_secs) = meet_state
                        .meeting_loopback
                        .lock()
                        .ok()
                        .and_then(|lb| {
                            lb.as_ref().map(|sess| {
                                (
                                    sess.seconds_since_system_audible(),
                                    sess.seconds_since_mic_audible(),
                                    sess.seconds_since_last_audible(),
                                )
                            })
                        })
                        .unwrap_or((0.0, 0.0, 0.0));
                    let app_audio = if let Some(hint) =
                        tracked_hint.clone().filter(|_| has_app_name && !room_mode)
                    {
                        tokio::task::spawn_blocking(move || inspect_tracked_app_audio_activity(&hint))
                            .await
                            .unwrap_or_default()
                    } else {
                        TrackedAppAudioActivity::default()
                    };
                    if (app_audio.mic_active == Some(true) || app_audio.output_active == Some(true))
                        && !observed_app_audio
                    {
                        observed_app_audio = true;
                        if let Ok(mut m) = meet_state.meeting.lock() {
                            m.observed_tracked_app_audio = true;
                        }
                    }
                    let (effective_mic_active, effective_output_active) = if observed_app_audio {
                        (app_audio.mic_active, app_audio.output_active)
                    } else {
                        (
                            app_audio.mic_active.filter(|&v| v),
                            app_audio.output_active.filter(|&v| v),
                        )
                    };
                    let pending_src = if auto_stop_at.is_some() {
                        Some(pending_auto_stop_source.unwrap_or(WindowsAutoStopSource::WindowGone))
                    } else {
                        pending_auto_stop_source = None;
                        None
                    };
                    let deadline_reached = auto_stop_at.is_some_and(|d| Utc::now() >= d);
                    let input = WindowsAutoStopInput {
                        auto_stop_enabled: s.meeting_auto_stop_enabled,
                        is_paused: paused,
                        suppress_auto_stop,
                        room_mode,
                        smart_auto_stop_enabled: s.labs_smart_auto_stop_enabled,
                        has_tracked_app: has_app_name,
                        app_detected: detected.is_some(),
                        tracked_app_mic_active: effective_mic_active,
                        tracked_app_output_active: effective_output_active,
                        pending_deadline_reached: deadline_reached,
                        pending_source: pending_src,
                        system_silent_secs: sys_silent_secs,
                        mic_silent_secs,
                        any_audio_silent_secs,
                        elapsed_secs,
                    };
                    if !s.labs_smart_auto_stop_enabled && s.meeting_auto_stop_enabled {
                        if let Ok(mut sh) = meet_state.auto_stop_shadow.lock() {
                            sh.evaluate(input, tracked_app_name.as_deref());
                        }
                    }
                    match evaluate_windows_auto_stop_v2(input) {
                        WindowsAutoStopDecision::ClearPending => {
                            pending_auto_stop_source = None;
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                m.auto_stop_at = None;
                                m.auto_stop_reason = None;
                            }
                            meet_state.push("meeting.changed", Value::Null);
                        }
                        WindowsAutoStopDecision::ArmWindowGone => {
                            let src = WindowsAutoStopSource::WindowGone;
                            pending_auto_stop_source = Some(src);
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                m.auto_stop_at =
                                    Some(Utc::now() + chrono::Duration::seconds(src.countdown_secs()));
                                m.auto_stop_reason = Some(src.reason_str().to_string());
                            }
                            meet_state.push("meeting.changed", Value::Null);
                        }
                        WindowsAutoStopDecision::ArmTrackedAppAudioEnded => {
                            let src = WindowsAutoStopSource::TrackedAppAudioEnded;
                            pending_auto_stop_source = Some(src);
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                m.auto_stop_at =
                                    Some(Utc::now() + chrono::Duration::seconds(src.countdown_secs()));
                                m.auto_stop_reason = Some(src.reason_str().to_string());
                            }
                            meet_state.push("meeting.changed", Value::Null);
                        }
                        WindowsAutoStopDecision::ArmExtendedSilence => {
                            let src = WindowsAutoStopSource::ExtendedSilence;
                            pending_auto_stop_source = Some(src);
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                m.auto_stop_at =
                                    Some(Utc::now() + chrono::Duration::seconds(src.countdown_secs()));
                                m.auto_stop_reason = Some(src.reason_str().to_string());
                            }
                            meet_state.push("meeting.changed", Value::Null);
                        }
                        WindowsAutoStopDecision::TriggerStop => {
                            let trigger_reason = pending_src
                                .map(|p| p.reason_str())
                                .unwrap_or("unknown");
                            pending_auto_stop_source = None;
                            if let Ok(mut m) = meet_state.meeting.lock() {
                                m.auto_stop_at = None;
                                m.auto_stop_reason = None;
                                m.last_auto_stopped = Some((
                                    Instant::now(),
                                    trigger_reason.to_string(),
                                    tracked_app_name.clone().unwrap_or_else(|| "unknown".to_string()),
                                ));
                            }
                            let mut stop_props = build_props([
                                (
                                    "app_name",
                                    json!(tracked_app_name.as_deref().unwrap_or("unknown")),
                                ),
                                ("reason", json!(trigger_reason)),
                                (
                                    "smart_auto_stop_enabled",
                                    json!(s.labs_smart_auto_stop_enabled),
                                ),
                                ("system_audio_silent", json!(sys_silent_secs >= 15.0)),
                            ]);
                            if let Some(mic_active) = effective_mic_active {
                                stop_props
                                    .insert("tracked_app_mic_active".to_string(), json!(mic_active));
                            }
                            if let Some(output_active) = effective_output_active {
                                stop_props.insert(
                                    "tracked_app_output_active".to_string(),
                                    json!(output_active),
                                );
                            }
                            meet_state
                                .analytics
                                .capture("meeting_auto_stopped", stop_props);
                            let st = Arc::clone(&meet_state);
                            tokio::task::spawn_blocking(move || {
                                let _ = st.stop_meeting_with_reason(true);
                            });
                        }
                        WindowsAutoStopDecision::NoChange => {}
                    }
                } else {
                    pending_auto_stop_source = None;
                    if !is_active && detected.is_none() {
                        last_prompted_key = None;
                        last_auto_started_app = None;
                        let had_dismissed = meet_state
                            .dismissed_meeting_keys
                            .lock()
                            .map(|mut d| {
                                let had = !d.is_empty();
                                d.clear();
                                had
                            })
                            .unwrap_or(false);
                        let was_detect = meet_state
                            .companion
                            .lock()
                            .map(|mut c| {
                                if c.mode == CompanionMode::Detect {
                                    c.set_mode("closed");
                                    true
                                } else {
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if was_detect {
                            meet_state.emit_host(HostEvent::SetCompanionMode("closed".to_string()));
                        }
                        if had_dismissed || was_detect {
                            meet_state.push("meeting.changed", Value::Null);
                        }
                    }
                }
            }
        });

        let amb_state = Arc::clone(self);
        let amb = AmbientCollectorHandle::start(60, move |sample| {
            let s = amb_state.settings.snapshot();
            if !s.ambient_context_enabled || s.hipaa_mode {
                return;
            }
            let lower_bundle = sample.bundle_id.to_ascii_lowercase();
            let lower_app = sample.app_name.to_ascii_lowercase();
            if s.ambient_excluded_bundle_ids.iter().any(|ex| {
                let le = ex.to_ascii_lowercase();
                lower_bundle.contains(&le) || lower_app.contains(&le)
            }) {
                return;
            }
            let _ = amb_state.store.insert_ambient_snapshot(&AmbientSnapshotRecord {
                id: Uuid::new_v4().to_string(),
                captured_at: sample.captured_at,
                app_name: sample.app_name,
                process_name: sample.bundle_id,
                window_title: if sample.window_title.is_empty() {
                    None
                } else {
                    Some(sample.window_title)
                },
                url: sample.url,
                text_snippet: sample.text_snippet,
                duration_seconds: 60.0,
            });
        });
        if let Ok(mut g) = self.ambient_handle.lock() {
            *g = Some(amb);
        }
    }

    pub fn capture_trigger_config(&self) -> CaptureTriggerConfig {
        let s = self.settings.snapshot();
        CaptureTriggerConfig {
            primary: HotkeyTrigger::from_wire(&s.hotkey_trigger),
            alternates: s
                .hotkey_alternate_triggers
                .iter()
                .map(|x| HotkeyTrigger::from_wire(x))
                .collect(),
            mode: if s.hotkey_mode == "toggle" {
                HotkeyMode::Toggle
            } else {
                HotkeyMode::Hold
            },
            hold_lock_enabled: s.hotkey_hold_lock_enabled,
            double_tap_lock_enabled: s.hotkey_double_tap_lock_enabled,
            has_command_shortcut: s.ai_commands_enabled && s.command_shortcut_enabled,
            has_memo_shortcut: true,
        }
    }

    pub async fn run_ai_command(
        self: &Arc<Self>,
        prompt: &str,
        bot_id: Option<&str>,
        folder_path: Option<&str>,
        duration_secs: f64,
        ctx: Option<CommandExecutionContext>,
        show_overlay: bool,
    ) -> CommandLaunchOutcome {
        let s = self.settings.snapshot();
        let route = resolve_command_route(
            prompt,
            bot_id,
            folder_path,
            &s.ai_command_default_folder,
            &s.ai_command_folder_bindings,
            &s.ai_command_default_bot_id,
            &s.ai_command_webhooks,
        );

        if route.effective_prompt.is_empty() {
            return CommandLaunchOutcome {
                opened: false,
                client_id: route.bot_id.clone(),
                client_name: route
                    .matched_webhook
                    .map(|w| w.name.clone())
                    .unwrap_or(route.bot_id),
                method: "empty".to_string(),
                copied_to_clipboard: false,
                message: Some("Nenhum texto de comando foi informado.".to_string()),
                reply_text: None,
                steps: None,
                item_id: None,
                delivered_prompt: false,
            };
        }

        let item_id = Uuid::new_v4().to_string();
        let mut async_callback_watch: Option<(
            String,
            String,
            String,
            tokio::sync::mpsc::UnboundedReceiver<CommandStreamEvent>,
        )> = None;

        let outcome = if let Some(webhook) = route
            .matched_webhook
            .or_else(|| {
                s.ai_command_webhooks
                    .iter()
                    .find(|w| is_valid_webhook_id(&w.id) && w.id == route.bot_id)
            })
            .filter(|w| is_valid_webhook_id(&w.id))
        {
            if !webhook.enabled {
                let copied = copy_to_clipboard(&route.effective_prompt).is_ok();
                CommandLaunchOutcome {
                    opened: false,
                    client_id: webhook.id.clone(),
                    client_name: webhook.name.clone(),
                    method: "webhook".to_string(),
                    copied_to_clipboard: copied,
                    message: Some(if copied {
                        format!("{} está desativado. O comando foi copiado para a área de transferência.", webhook.name)
                    } else {
                        format!("{} está desativado.", webhook.name)
                    }),
                    reply_text: None,
                    steps: None,
                    item_id: Some(item_id.clone()),
                    delivered_prompt: false,
                }
            } else {
                let secret = self
                    .settings
                    .get_secret(&command_webhook_secret_name(&webhook.id))
                    .ok()
                    .flatten();
                let extra_headers_res: Result<HashMap<String, String>, String> = match self
                    .settings
                    .get_secret(&command_webhook_headers_secret_name(&webhook.id))
                {
                    Ok(Some(raw)) => serde_json::from_str(&raw)
                        .map_err(|_| format!("Não foi possível ler os cabeçalhos salvos de {}.", webhook.name)),
                    Ok(None) if webhook.extra_header_names.is_empty() => Ok(HashMap::new()),
                    Ok(None) => Err(format!("Os cabeçalhos salvos de {} não foram encontrados.", webhook.name)),
                    Err(_) if webhook.extra_header_names.is_empty() => Ok(HashMap::new()),
                    Err(_) => Err(format!("Não foi possível ler os cabeçalhos salvos de {}.", webhook.name)),
                };
                match extra_headers_res {
                    Err(err_msg) => {
                        let copied = copy_to_clipboard(&route.effective_prompt).is_ok();
                        CommandLaunchOutcome {
                            opened: false,
                            client_id: webhook.id.clone(),
                            client_name: webhook.name.clone(),
                            method: "webhook".to_string(),
                            copied_to_clipboard: copied,
                            message: Some(if copied {
                                format!("{err_msg} Copiado para a área de transferência.")
                            } else {
                                err_msg
                            }),
                            reply_text: None,
                            steps: None,
                            item_id: Some(item_id.clone()),
                            delivered_prompt: false,
                        }
                    }
                    Ok(extra_headers) => {
                        let mut effective_ctx = ctx.unwrap_or_default();
                        if effective_ctx.folder_path.is_none() {
                            effective_ctx.folder_path = route.folder_path.clone();
                        }

                        let delivery_id = Uuid::new_v4().to_string();
                        let (cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
                        if let Ok(mut guard) = self.active_command_run.lock() {
                            if let Some(prev) = guard.take() {
                                let _ = prev.cancel_tx.send(true);
                            }
                            *guard = Some(ActiveCommandRunState {
                                run_id: delivery_id.clone(),
                                cancel_tx,
                            });
                        }

                        let is_local = validate_webhook_url(&webhook.url)
                            .map(|(_, _, local)| local)
                            .unwrap_or(false);
                        let mut callback_pair: Option<(String, String)> = None;
                        let mut callback_rx: Option<
                            tokio::sync::mpsc::UnboundedReceiver<CommandStreamEvent>,
                        > = None;
                        if is_local {
                            let mut secrets_for_scrub: Vec<String> = Vec::new();
                            if let Some(ref sec) = secret {
                                if !sec.trim().is_empty() {
                                    secrets_for_scrub.push(sec.clone());
                                }
                            }
                            for v in extra_headers.values() {
                                if !v.trim().is_empty() {
                                    secrets_for_scrub.push(v.clone());
                                }
                            }
                            if let Ok((cb_url, cb_tok, rx)) = self
                                .command_pairing
                                .register_run_callback(&delivery_id, secrets_for_scrub, &self.tokio_rt)
                                .await
                            {
                                callback_pair = Some((cb_url, cb_tok));
                                callback_rx = Some(rx);
                            }
                        }

                        let agent_name = webhook.name.clone();
                        let preset_wire = webhook.preset.wire().to_string();
                        if show_overlay {
                            let initial_note = format!("Enviando para {}…", agent_name);
                            self.show_command_thinking(
                                &agent_name,
                                Some(&preset_wire),
                                &initial_note,
                                0,
                                &delivery_id,
                            );
                        }

                        let cb_ref = callback_pair
                            .as_ref()
                            .map(|(u, t)| (u.as_str(), t.as_str()));
                        let st_progress = Arc::clone(self);
                        let agent_prog = agent_name.clone();
                        let preset_prog = preset_wire.clone();
                        let del_prog = delivery_id.clone();
                        let mut prog_step_count = 0usize;

                        let res = self
                            .command_webhooks
                            .send_streaming(
                                webhook,
                                &route.effective_prompt,
                                secret.as_deref(),
                                &extra_headers,
                                s.cloud_blocked(),
                                Some(&effective_ctx),
                                &delivery_id,
                                cb_ref,
                                Some(cancel_rx),
                                |ev| {
                                    if let CommandStreamEvent::Step(note) = ev {
                                        prog_step_count += 1;
                                        if show_overlay {
                                            st_progress.show_command_thinking(
                                                &agent_prog,
                                                Some(&preset_prog),
                                                &note,
                                                prog_step_count,
                                                &del_prog,
                                            );
                                        }
                                    }
                                },
                            )
                            .await;

                        if let Ok(mut guard) = self.active_command_run.lock() {
                            if guard.as_ref().is_some_and(|r| r.run_id == delivery_id) {
                                *guard = None;
                            }
                        }

                        if res.ok && res.is_async_ack {
                            if let Some(rx) = callback_rx {
                                async_callback_watch = Some((
                                    delivery_id.clone(),
                                    agent_name.clone(),
                                    preset_wire.clone(),
                                    rx,
                                ));
                            } else {
                                self.command_pairing.unregister_run_callback(&delivery_id);
                            }
                        } else {
                            self.command_pairing.unregister_run_callback(&delivery_id);
                        }

                        if res.ok {
                            CommandLaunchOutcome {
                                opened: true,
                                client_id: webhook.id.clone(),
                                client_name: webhook.name.clone(),
                                method: "webhook".to_string(),
                                copied_to_clipboard: false,
                                message: Some(if res.reply_text.is_some() {
                                    format!("{} respondeu.", webhook.name)
                                } else {
                                    format!("Enviado para {}.", webhook.name)
                                }),
                                reply_text: res.reply_text,
                                steps: if res.steps.is_empty() {
                                    None
                                } else {
                                    Some(res.steps)
                                },
                                item_id: Some(item_id.clone()),
                                delivered_prompt: true,
                            }
                        } else {
                            let copied = copy_to_clipboard(&route.effective_prompt).is_ok();
                            CommandLaunchOutcome {
                                opened: false,
                                client_id: webhook.id.clone(),
                                client_name: webhook.name.clone(),
                                method: "webhook".to_string(),
                                copied_to_clipboard: copied,
                                message: Some(if copied {
                                    format!("{} Copiado para a área de transferência.", res.message)
                                } else {
                                    res.message
                                }),
                                reply_text: None,
                                steps: if res.steps.is_empty() {
                                    None
                                } else {
                                    Some(res.steps)
                                },
                                item_id: Some(item_id.clone()),
                                delivered_prompt: false,
                            }
                        }
                    }
                }
            }
        } else {
            let copied = copy_to_clipboard(&route.effective_prompt).is_ok();
            let clis = AIEngineService::detect_subscription_clis();
            let name = clis
                .iter()
                .find(|c| c.id == route.bot_id)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| match route.bot_id.as_str() {
                    "claude-code" => "Claude Code".to_string(),
                    "codex" => "OpenAI Codex CLI".to_string(),
                    "gemini" => "Gemini CLI".to_string(),
                    other => other.to_string(),
                });
            CommandLaunchOutcome {
                opened: copied,
                client_id: route.bot_id.clone(),
                client_name: name,
                method: "clipboard".to_string(),
                copied_to_clipboard: copied,
                message: Some("Comando copiado para a área de transferência para você colar na sua CLI.".to_string()),
                reply_text: None,
                steps: None,
                item_id: Some(item_id.clone()),
                delivered_prompt: copied,
            }
        };

        let context_json = build_command_context_json(
            outcome.reply_text.as_deref(),
            outcome.steps.as_deref(),
        );

        let word_count = route.effective_prompt.split_whitespace().count() as i64;
        let rec = DictationRecord {
            id: item_id.clone(),
            title: make_short_title(&route.effective_prompt, "Comando de voz"),
            text: route.effective_prompt.clone(),
            raw_text: None,
            created_at: Utc::now().to_rfc3339(),
            app_name: Some(outcome.client_name.clone()),
            bundle_id: Some(outcome.client_id.clone()),
            url: None,
            duration_seconds: duration_secs,
            word_count,
            folder_path: route.folder_path.clone(),
            audio_path: None,
            tags: Vec::new(),
            context_json,
            mode: "command".to_string(),
            external_id: None,
        };
        if self.store.insert_dictation(&rec).is_ok() {
            let _ = self.archive.write_dictation(&rec);
            self.push("feed.changed", Value::Null);
        }

        if let Some((delivery_id, agent_name, preset_wire, mut rx)) = async_callback_watch {
            let st_cb = Arc::clone(self);
            let item_id_cb = item_id;
            self.tokio_rt.spawn(async move {
                let mut steps: Vec<String> = Vec::new();
                let mut delta_acc = String::new();
                let mut explicit_reply: Option<String> = None;
                let mut err_msg: Option<String> = None;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(120);

                loop {
                    let now = tokio::time::Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let wait = (deadline - now).min(Duration::from_secs(60));
                    match tokio::time::timeout(wait, rx.recv()).await {
                        Ok(Some(ev)) => match ev {
                            CommandStreamEvent::Step(note) => {
                                if let Some(norm) = normalize_step_note(&note) {
                                    if steps.last().map(String::as_str) != Some(norm.as_str())
                                        && steps.len() < 24
                                    {
                                        steps.push(norm.clone());
                                    }
                                    if show_overlay {
                                        st_cb.show_command_thinking(
                                            &agent_name,
                                            Some(&preset_wire),
                                            &norm,
                                            steps.len(),
                                            &delivery_id,
                                        );
                                    }
                                }
                            }
                            CommandStreamEvent::Delta(chunk) => {
                                delta_acc.push_str(&chunk);
                                if show_overlay {
                                    if let Some(norm) = normalize_step_note(&delta_acc) {
                                        st_cb.show_command_thinking(
                                            &agent_name,
                                            Some(&preset_wire),
                                            &norm,
                                            steps.len(),
                                            &delivery_id,
                                        );
                                    }
                                }
                            }
                            CommandStreamEvent::Reply(reply) => {
                                if !reply.trim().is_empty() {
                                    explicit_reply = Some(reply);
                                }
                                break;
                            }
                            CommandStreamEvent::Error(err) => {
                                err_msg = Some(err);
                                break;
                            }
                            CommandStreamEvent::Done => break,
                        },
                        Ok(None) | Err(_) => break,
                    }
                }

                st_cb.command_pairing.unregister_run_callback(&delivery_id);
                let final_reply = explicit_reply.or_else(|| {
                    let trimmed = delta_acc.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                });
                let updated_ctx = build_command_context_json(
                    final_reply.as_deref(),
                    if steps.is_empty() { None } else { Some(&steps) },
                );
                if updated_ctx.is_some() {
                    let _ = st_cb
                        .store
                        .update_dictation_context_json(&item_id_cb, updated_ctx.as_deref());
                    st_cb.push("feed.changed", Value::Null);
                }
                if show_overlay {
                    if let Some(reply) = final_reply {
                        st_cb.show_command_reply(
                            &agent_name,
                            Some(&preset_wire),
                            &reply,
                            &item_id_cb,
                            true,
                        );
                    } else if let Some(err) = err_msg {
                        st_cb.show_command_reply(
                            &agent_name,
                            Some(&preset_wire),
                            &err,
                            &item_id_cb,
                            false,
                        );
                    }
                }
            });
        }

        outcome
    }

    pub fn sync_hotkey_config(&self) {
        if let Ok(g) = self.hotkey_handle.lock() {
            if let Some(ref h) = *g {
                h.update_config(self.capture_trigger_config());
            }
        }
    }

    pub fn start_mic_test(self: &Arc<Self>) -> Result<()> {
        let (_, routing) = self.resolve_mic_routing();
        let uid = routing.resolved_device.map(|d| d.id);
        let st = Arc::clone(self);
        let cb = Arc::new(move |lv: crate::audio::MicTestLevel| {
            st.push_to(
                Surface::Main,
                "mic.testLevel",
                json!({ "level": lv.level, "status": lv.status }),
            );
        });
        if let Ok(mut guard) = self.mic_monitor.lock() {
            guard.start(uid, Some(cb));
        }
        Ok(())
    }

    pub fn stop_mic_test(&self) {
        if let Ok(mut guard) = self.mic_monitor.lock() {
            guard.stop();
        }
    }
}

fn build_command_context_json(
    reply_text: Option<&str>,
    steps: Option<&[String]>,
) -> Option<String> {
    let reply = reply_text.map(str::trim).filter(|s| !s.is_empty());
    let clean_steps: Vec<&str> = steps
        .unwrap_or(&[])
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if reply.is_none() && clean_steps.is_empty() {
        return None;
    }
    let mut obj = serde_json::Map::new();
    if let Some(r) = reply {
        obj.insert("commandReply".to_string(), Value::String(r.to_string()));
    }
    if !clean_steps.is_empty() {
        obj.insert(
            "commandSteps".to_string(),
            Value::Array(
                clean_steps
                    .into_iter()
                    .map(|s| Value::String(s.to_string()))
                    .collect(),
            ),
        );
    }
    serde_json::to_string(&Value::Object(obj)).ok()
}

/// The instructions for the meeting notes ("ata"), in Brazilian Portuguese. Resonant's notes with
/// the old Entrelinhas' rules that made its notes better: names fixed from context, people called
/// by name, nothing the transcript doesn't say, and Portuguese even when the meeting wasn't.
pub fn meeting_notes_system_prompt(template: &str, style: &str, sections: &str) -> String {
    format!(
        "Você escreve atas de reunião precisas e bem organizadas, em Markdown e em português do Brasil.\n\
         Modelo: {template}\n\
         Estilo: {style}\n\
         Comece com um parágrafo de 1 ou 2 frases resumindo a reunião; depois, as seções pedidas, \
         cada uma com um título `## Nome da seção`:\n{sections}\n\n\
         Regras:\n\
         - Escreva tudo em português do Brasil, mesmo quando a reunião foi em outro idioma. Nomes \
         próprios, de produtos e termos técnicos ficam como foram ditos.\n\
         - Tarefas sempre como `- [ ] Responsável: tarefa [M:SS]`, com o momento em que foi \
         combinada; sem responsável claro, `- [ ] tarefa [M:SS]`. Só tarefas de verdade (muitas \
         vezes não há nenhuma).\n\
         - Cite o momento [M:SS] das falas que sustentam cada ponto importante.\n\
         - \"Você\" na transcrição é o dono destas anotações; \"Você (intérprete, …)\" é o que o \
         intérprete falou por ele. \"Participante N\" é outra pessoa, separada pela voz (pode \
         errar). Chame as pessoas pelo nome quando a transcrição disser; senão, \"o participante\".\n\
         - O reconhecimento de fala erra, principalmente nomes: corrija pelo contexto e escreva o \
         nome de figuras públicas como a imprensa escreve.\n\
         - Nunca afirme o que a transcrição e as anotações do usuário não dizem. Uma seção sem \
         conteúdo fica com \"Nada registrado.\"\n\
         - Fale do que foi dito, nunca da qualidade da transcrição."
    )
}

/// The ata without the "[Não informado]", "[sem momento]" a model writes where it has no moment
/// to cite: brackets of a few words with no digit in them. Tasks' "[ ]" and "[x]" stay.
fn without_empty_citations(md: &str) -> String {
    static EMPTY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\s?\[[^\[\]\d]{2,30}\](\()?").expect("empty citation regex")
    });
    md.lines()
        // A link's "[text](" stays.
        .map(|line| EMPTY.replace_all(line, |c: &regex::Captures| if c.get(1).is_some() { c[0].to_string() } else { String::new() }).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A task's "[M:SS]" (or "[H:MM:SS]"): the time it was agreed, taken out of its text.
fn take_citation(text: &str) -> (String, Option<f64>) {
    let Some(open) = text.rfind('[') else { return (text.to_string(), None) };
    let Some(len) = text[open..].find(']') else { return (text.to_string(), None) };
    let inner = &text[open + 1..open + len];
    let parts: Vec<&str> = inner.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return (text.to_string(), None);
    }
    let secs = parts.iter().fold(0.0, |acc, p| acc * 60.0 + p.parse::<f64>().unwrap_or(0.0));
    let rest = format!("{}{}", &text[..open], &text[open + len + 1..]);
    let rest = rest.trim().trim_end_matches(['.', ',']).trim().to_string();
    (if rest.is_empty() { text.to_string() } else { rest }, Some(secs))
}

/// The tasks once the notes were edited by hand: the `- [ ]` items the notes now have, each
/// keeping what the old list knew of it (done, id, due, time) when its text is the same. None when
/// the edited notes have no task items, so the list stays as it was.
pub fn tasks_after_edit(old: &[ActionItem], md: &str) -> Option<Vec<ActionItem>> {
    let parsed = extract_markdown_action_items(md);
    if parsed.is_empty() {
        return None;
    }
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    Some(
        parsed
            .into_iter()
            .map(|p| match old.iter().find(|o| same(&o.text, &p.text)) {
                Some(o) => ActionItem {
                    id: o.id.clone(),
                    text: p.text,
                    owner: p.owner.or_else(|| o.owner.clone()),
                    due: o.due.clone(),
                    done: p.done || o.done,
                    seconds: p.seconds.or(o.seconds),
                },
                None => ActionItem {
                    id: Some(p.id),
                    text: p.text,
                    owner: p.owner,
                    due: p.due,
                    done: p.done,
                    seconds: p.seconds,
                },
            })
            .collect(),
    )
}

pub fn extract_markdown_action_items(md: &str) -> Vec<ExtractedActionItem> {
    let mut items = Vec::new();
    for raw in md.lines() {
        let trimmed = raw.trim();
        let (done, rest) = if let Some(r) = trimmed.strip_prefix("- [ ] ") {
            (false, r)
        } else if let Some(r) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            (true, r)
        } else {
            continue;
        };
        let body = rest.trim();
        if body.is_empty() {
            continue;
        }
        let (owner, text) = if let Some(after_bold) = body.strip_prefix("**") {
            if let Some(end) = after_bold.find("**") {
                let own = after_bold[..end].trim();
                let rem = after_bold[end + 2..].trim_start_matches([':', ' ']).trim();
                (
                    (!own.is_empty()).then(|| own.to_string()),
                    if rem.is_empty() {
                        body.to_string()
                    } else {
                        rem.to_string()
                    },
                )
            } else {
                (None, body.to_string())
            }
        } else if let Some((left, right)) = body.split_once(": ") {
            if !left.trim().is_empty() && left.len() <= 32 && !right.trim().is_empty() {
                (Some(left.trim().to_string()), right.trim().to_string())
            } else {
                (None, body.to_string())
            }
        } else {
            (None, body.to_string())
        };

        let (text, seconds) = take_citation(&text);
        items.push(ExtractedActionItem {
            id: Uuid::new_v4().to_string(),
            text,
            owner,
            due: None,
            done,
            seconds,
        });
        if items.len() >= 25 {
            break;
        }
    }
    items
}

pub fn make_short_title(text: &str, fallback: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    let first_line = trimmed.lines().next().unwrap_or(trimmed).trim();
    let chars: Vec<char> = first_line.chars().collect();
    if chars.len() <= 56 {
        first_line.to_string()
    } else {
        let prefix: String = chars[..55].iter().collect();
        format!("{prefix}…")
    }
}

pub fn play_wav_file_background(wav_path: &Path) {
    if !wav_path.exists() {
        return;
    }
    let path_str = wav_path.to_string_lossy().to_string();
    std::thread::spawn(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "$p = $env:ENTRELINHAS_PLAY_WAV; if ($p) { (New-Object Media.SoundPlayer $p).PlaySync() }",
            ])
            .env("ENTRELINHAS_PLAY_WAV", path_str)
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn instant_trigger_overlay_skips_caret_anchored_styles() {
        use super::indicator_policy::shows_instant_trigger_overlay as f;
        assert!(f("bottomPill"));
        assert!(f("notch"));
        assert!(f("glassOrb"));
        assert!(f("bezelSlit"));
        assert!(!f("caretDot"));
        assert!(!f("windowCornerPip"));
    }

    use super::*;

    #[test]
    fn an_ata_from_typed_notes_loses_its_empty_citations() {
        let md = "## Decisões\n- Adiado para abril [Não informado].\n- Custo de [12:05] ficou alto.\n- [ ] Bruno: cronograma\n- [x] Feito\n- Ver [o site](https://exemplo.com) [sem momento]";
        assert_eq!(
            without_empty_citations(md),
            "## Decisões\n- Adiado para abril.\n- Custo de [12:05] ficou alto.\n- [ ] Bruno: cronograma\n- [x] Feito\n- Ver [o site](https://exemplo.com)"
        );
    }

    #[test]
    fn parses_markdown_action_items_with_owners() {
        let md = "## Discussion\n- Discussed DirectML.\n\n## Next Steps\n- [ ] **Maya Patel**: Ship the ZIP bundle\n- [x] Alex: Verify ITN rules\n";
        let items = extract_markdown_action_items(md);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].owner.as_deref(), Some("Maya Patel"));
        assert_eq!(items[0].text, "Ship the ZIP bundle");
        assert!(!items[0].done);
        assert_eq!(items[1].owner.as_deref(), Some("Alex"));
        assert_eq!(items[1].text, "Verify ITN rules");
        assert!(items[1].done);
    }

    #[test]
    fn editing_the_notes_keeps_what_the_tasks_knew() {
        let old = vec![
            ActionItem { id: Some("a".into()), text: "Enviar a proposta".into(), owner: Some("Ana".into()), due: Some("sexta".into()), done: true, seconds: Some(60.0) },
            ActionItem { id: Some("b".into()), text: "Revisar o contrato".into(), owner: None, due: None, done: false, seconds: None },
        ];
        let md = "## Próximos passos\n- [ ] Ana: enviar a proposta\n- [ ] Bruno: ligar para o fornecedor [3:00]";
        let new = tasks_after_edit(&old, md).unwrap();
        assert_eq!(new.len(), 2);
        assert_eq!((new[0].id.as_deref(), new[0].done, new[0].due.as_deref(), new[0].seconds), (Some("a"), true, Some("sexta"), Some(60.0)));
        assert_eq!((new[1].owner.as_deref(), new[1].done, new[1].seconds), (Some("Bruno"), false, Some(180.0)));
        assert!(tasks_after_edit(&old, "## Notas\n- só texto").is_none());
    }

    #[test]
    fn ai_meeting_titles_are_tidied_and_sentences_refused() {
        assert_eq!(meeting_title_from_ai("\"Podcast de inglês: ficar relaxado.\"
"), Some("Podcast de inglês: ficar relaxado".into()));
        assert_eq!(meeting_title_from_ai("## Revisão do plano de vendas"), Some("Revisão do plano de vendas".into()));
        assert_eq!(meeting_title_from_ai("   "), None);
        let rambling = "Esta reunião foi um trecho de podcast em que dois apresentadores falam sobre como ficar relaxado";
        assert_eq!(meeting_title_from_ai(rambling), None);
        assert!(crate::meetings::synthesizer::is_placeholder_title(" Reunião "));
        assert!(!crate::meetings::synthesizer::is_placeholder_title("1:1 com a Ana"));
    }

    #[test]
    fn a_task_keeps_the_time_it_was_agreed() {
        let md = "## Próximos passos\n- [ ] Ana: enviar a proposta revisada [12:05]\n- [ ] revisar o contrato [1:02:30].\n- [ ] ver o item [a] depois\n";
        let items = extract_markdown_action_items(md);
        assert_eq!(items[0].owner.as_deref(), Some("Ana"));
        assert_eq!((items[0].text.as_str(), items[0].seconds), ("enviar a proposta revisada", Some(725.0)));
        assert_eq!((items[1].text.as_str(), items[1].seconds), ("revisar o contrato", Some(3750.0)));
        assert_eq!((items[2].text.as_str(), items[2].seconds), ("ver o item [a] depois", None));
        let prompt = meeting_notes_system_prompt("Resumo geral", "curto", "- ## Decisões: …");
        assert!(prompt.contains("português do Brasil") && prompt.contains("- ## Decisões"));
    }

    use super::onboarding_gate as gate;

    #[test]
    fn onboarding_gate_continue_and_picker_follow_outcome() {
        assert!(!gate::can_continue_practice(None));
        assert!(gate::can_continue_practice(Some("transcribed")));
        assert!(gate::can_continue_practice(Some("already_activated")));
        assert!(gate::can_continue_practice(Some("skipped")));
        assert!(gate::shows_microphone_picker(None));
        assert!(!gate::shows_microphone_picker(Some("transcribed")));
    }

    #[test]
    fn onboarding_gate_skip_reason_precedence() {
        assert_eq!(gate::skip_reason(None, false, 0, false), None);
        assert_eq!(gate::skip_reason(None, false, 1, false), None);
        assert_eq!(gate::skip_reason(None, false, 0, true), Some("timeout"));
        assert_eq!(gate::skip_reason(None, false, 2, true), Some("attempt_failed"));
        assert_eq!(gate::skip_reason(None, true, 2, true), Some("model_error"));
        assert_eq!(gate::skip_reason(Some("transcribed"), true, 5, true), None);
    }

    #[test]
    fn onboarding_gate_model_ready_only_when_idle_and_clean() {
        assert!(gate::model_ready(true, false, None, None));
        assert!(!gate::model_ready(false, false, None, None));
        assert!(!gate::model_ready(true, true, None, None));
        assert!(!gate::model_ready(true, false, Some(gate::LOADING_MODEL_STATUS), None));
        assert!(!gate::model_ready(true, false, None, Some("preload failed")));
    }

    #[test]
    fn onboarding_gate_selected_mic_matches_select_options() {
        assert_eq!(gate::selected_mic(None, false, "automatic"), "automatic");
        assert_eq!(gate::selected_mic(None, false, ""), "automatic");
        assert_eq!(gate::selected_mic(None, true, "automatic"), "systemDefault");
        assert_eq!(gate::selected_mic(Some("uid-7"), true, "systemDefault"), "uid-7");
        assert_eq!(gate::selected_mic(Some(""), false, "systemDefault"), "systemDefault");
    }

    #[test]
    fn onboarding_gate_step_index_and_agent_default() {
        assert_eq!(gate::step_index("welcome"), 0);
        assert_eq!(gate::step_index("permissions"), 1);
        assert_eq!(gate::step_index("local"), 2);
        assert_eq!(gate::step_index("practice"), 3);
        assert_eq!(gate::step_index("done"), 4);
        assert_eq!(gate::step_index("nonsense"), 0);
        assert!(gate::agent_access_default(None));
        assert!(!gate::agent_access_default(Some(false)));
    }

    use super::indicator_policy as ind;

    #[test]
    fn indicator_policy_overlay_readiness_matches_mac_rules() {
        assert!(!ind::is_overlay_ready(false, false, false));
        assert!(ind::is_overlay_ready(true, false, false));
        assert!(ind::is_overlay_ready(false, true, false));
        assert!(ind::is_overlay_ready(false, false, true));
    }

    #[test]
    fn indicator_policy_should_show_hides_idle_before_ready_unless_transfer_or_active() {
        // Before launch readiness: idle glassOrb and idle bottomPill stay hidden.
        assert!(!ind::should_show_indicator("dictation", "idle", "glassOrb", false, true, false, false));
        assert!(!ind::should_show_indicator("dictation", "idle", "bottomPill", false, true, false, false));

        // Once ready (and not notchHidden), idle glassOrb and idle bottomPill (when notchIdleVisible) show.
        assert!(ind::should_show_indicator("dictation", "idle", "glassOrb", false, false, true, false));
        assert!(ind::should_show_indicator("dictation", "idle", "bottomPill", false, true, true, false));
        assert!(!ind::should_show_indicator("dictation", "idle", "bottomPill", false, false, true, false));
        assert!(!ind::should_show_indicator("dictation", "idle", "glassOrb", true, true, true, false));

        // Active dictation states and other overlay kinds always show even before launch readiness.
        for st in ["recording", "transcribing", "processing", "done", "error"] {
            assert!(ind::should_show_indicator("dictation", st, "bottomPill", true, false, false, false));
        }
        for kind in ["meeting", "wordLearn", "pasteHint", "commandReply"] {
            assert!(ind::should_show_indicator(kind, "active", "bottomPill", true, false, false, false));
        }
        assert!(!ind::should_show_indicator("hidden", "recording", "bottomPill", false, true, true, true));

        // Active model transfer forces idle indicators to show even before overlay_ready or notchIdleVisible.
        assert!(ind::should_show_indicator("dictation", "idle", "bottomPill", false, false, false, true));
        assert!(ind::should_show_indicator("dictation", "idle", "glassOrb", false, false, false, true));
        assert!(ind::should_show_indicator("dictation", "idle", "notch", false, false, false, true));
        assert!(!ind::should_show_indicator("dictation", "idle", "notch", true, false, false, true));
    }

    #[test]
    fn indicator_policy_clean_model_name_and_resolver_match_mac_cases() {
        assert_eq!(ind::clean_model_name(None), None);
        assert_eq!(ind::clean_model_name(Some("   ")), None);
        assert_eq!(ind::clean_model_name(Some("Cohere Transcribe (Beta)")), Some("Cohere Transcribe".to_string()));
        assert_eq!(ind::clean_model_name(Some("Nemotron 3.5 Lite (beta) ")), Some("Nemotron 3.5 Lite".to_string()));
        assert_eq!(ind::clean_model_name(Some("(Beta)")), None);

        // Active model downloading with Preparing / Downloading / Finalizing phases.
        let prep = ind::resolve_model_transfer(
            true,
            Some("Cohere Transcribe (Beta)"),
            ind::ModelPreparationState::Downloading(0.15),
            true,
            0.10,
            DownloadPhase::Preparing,
            Some(ind::ModelPreparationSource::Settings),
            None,
            0.0,
        )
        .unwrap();
        assert_eq!(prep.model_name, "Cohere Transcribe");
        assert_eq!(prep.status_text, "Baixando Cohere Transcribe…");
        assert_eq!(prep.detail_text.as_deref(), Some("Conectando…"));
        assert_eq!(prep.progress, Some(0.15));
        assert!(!prep.is_loading);

        let dl = ind::resolve_model_transfer(
            true,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Downloading(0.45),
            true,
            0.55,
            DownloadPhase::Downloading,
            Some(ind::ModelPreparationSource::Settings),
            None,
            0.0,
        )
        .unwrap();
        assert_eq!(dl.detail_text, None);
        assert_eq!(dl.progress, Some(0.55));

        let fin = ind::resolve_model_transfer(
            true,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Downloading(1.2),
            true,
            0.99,
            DownloadPhase::Finalizing,
            Some(ind::ModelPreparationSource::Settings),
            None,
            0.0,
        )
        .unwrap();
        assert_eq!(fin.detail_text.as_deref(), Some("Preparando os arquivos…"));
        assert_eq!(fin.progress, Some(1.0));

        // Loading shows for Settings, suppressed for AppLaunch and OnboardingPrefetch.
        let loading = ind::resolve_model_transfer(
            true,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Loading,
            false,
            1.0,
            DownloadPhase::Finalizing,
            Some(ind::ModelPreparationSource::Settings),
            None,
            0.0,
        )
        .unwrap();
        assert_eq!(loading.status_text, "Carregando Parakeet Ultra…");
        assert!(loading.is_loading);
        assert_eq!(loading.progress, None);

        assert!(ind::resolve_model_transfer(
            true,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Loading,
            false,
            1.0,
            DownloadPhase::Finalizing,
            Some(ind::ModelPreparationSource::AppLaunch),
            None,
            0.0,
        )
        .is_none());
        assert!(ind::resolve_model_transfer(
            true,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Loading,
            false,
            1.0,
            DownloadPhase::Finalizing,
            Some(ind::ModelPreparationSource::OnboardingPrefetch),
            None,
            0.0,
        )
        .is_none());

        // Meeting backend download shows when dictation is ready/idle, even during onboarding.
        let meeting = ind::resolve_model_transfer(
            true,
            Some("Parakeet v3"),
            ind::ModelPreparationState::Ready,
            false,
            1.0,
            DownloadPhase::Downloading,
            None,
            Some("Qwen3 ASR"),
            0.65,
        )
        .unwrap();
        assert_eq!(meeting.status_text, "Baixando Qwen3 ASR…");
        assert_eq!(meeting.progress, Some(0.65));

        // Onboarding incomplete hides active dictation model transfer.
        assert!(ind::resolve_model_transfer(
            false,
            Some("Parakeet Ultra"),
            ind::ModelPreparationState::Downloading(0.5),
            true,
            0.5,
            DownloadPhase::Downloading,
            Some(ind::ModelPreparationSource::OnboardingDownload),
            None,
            0.0,
        )
        .is_none());
    }

    #[test]
    fn indicator_policy_throttle_and_transient_epoch_guards() {
        let t0 = Instant::now();
        let interval = Duration::from_millis(200);
        assert!(ind::should_emit_transfer_refresh(None, None, t0, DownloadPhase::Preparing, 0.0, interval));
        assert!(!ind::should_emit_transfer_refresh(
            Some(t0),
            Some(DownloadPhase::Downloading),
            t0 + Duration::from_millis(50),
            DownloadPhase::Downloading,
            0.25,
            interval
        ));
        assert!(ind::should_emit_transfer_refresh(
            Some(t0),
            Some(DownloadPhase::Preparing),
            t0 + Duration::from_millis(10),
            DownloadPhase::Downloading,
            0.05,
            interval
        ));
        assert!(ind::should_emit_transfer_refresh(
            Some(t0),
            Some(DownloadPhase::Downloading),
            t0 + Duration::from_millis(20),
            DownloadPhase::Downloading,
            1.0,
            interval
        ));
        assert!(ind::should_emit_transfer_refresh(
            Some(t0),
            Some(DownloadPhase::Downloading),
            t0 + Duration::from_millis(210),
            DownloadPhase::Downloading,
            0.5,
            interval
        ));

        assert!(ind::should_auto_dismiss_transient(5, 5, "idle"));
        assert!(!ind::should_auto_dismiss_transient(6, 5, "idle"));
        assert!(!ind::should_auto_dismiss_transient(5, 5, "recording"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn app_state_immediate_recording_pill_and_model_readiness_refresh() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        state
            .settings
            .update(|s| {
                s.sounds_enabled = false;
                s.context_metadata_enabled = false;
                s.duck_system_audio_while_recording = false;
                s.save_audio_enabled = false;
            })
            .unwrap();

        let emitted: Arc<Mutex<Vec<IndicatorVisualState>>> = Arc::new(Mutex::new(Vec::new()));
        let sink_buf = Arc::clone(&emitted);
        state.set_host_sink(Some(Arc::new(move |ev| {
            if let HostEvent::IndicatorUpdate(vis) = ev {
                sink_buf.lock().unwrap().push(vis);
            }
        })));

        assert!(!state.is_overlay_ready());
        state.mark_local_model_loaded();
        assert!(state.is_overlay_ready());
        {
            let events = emitted.lock().unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].state, "idle");
        }

        // Simulate showing an error, then immediately starting dictation.
        emitted.lock().unwrap().clear();
        state.show_dictation_error("Microphone error".to_string());
        let epoch_after_err = state.indicator_epoch.load(Ordering::SeqCst);

        let st_clone = Arc::clone(&state);
        let res = tokio::task::spawn_blocking(move || st_clone.start_dictation("dictation"))
            .await
            .unwrap();

        assert!(state.indicator_epoch.load(Ordering::SeqCst) > epoch_after_err);
        {
            let events = emitted.lock().unwrap();
            assert!(events.len() >= 2, "expected error then immediate recording");
            assert_eq!(events[0].state, "error");
            assert_eq!(events[1].state, "recording");
            assert_eq!(events[1].level, 0.0);
            if res.is_err() {
                // A failed start goes recording -> error with no idle (hidden) frame between.
                assert_eq!(events.last().unwrap().state, "error");
                assert!(events[1..].iter().all(|e| e.state != "idle"));
            }
        }
        if res.is_ok() {
            state.cancel_dictation();
        }
    }

    #[test]
    fn windows_auto_stop_guards_against_tab_switch_and_supports_silence_failsafe() {
        // Tab switched away from Google Meet while call audio is still flowing: do NOT auto-stop.
        assert_eq!(
            evaluate_windows_auto_stop(true, false, false, true, false, false, None, 2.0, 2.0, 120.0),
            WindowsAutoStopDecision::NoChange
        );
        // Presenter talking in another tab while others listen quietly keeps recording even after 20s system silence.
        assert_eq!(
            evaluate_windows_auto_stop(true, false, false, true, false, false, None, 25.0, 1.0, 120.0),
            WindowsAutoStopDecision::NoChange
        );
        // Active audio clears an existing WindowGone countdown even if window is hidden.
        assert_eq!(
            evaluate_windows_auto_stop(
                true,
                false,
                false,
                true,
                false,
                false,
                Some(WindowsAutoStopSource::WindowGone),
                1.5,
                1.5,
                120.0
            ),
            WindowsAutoStopDecision::ClearPending
        );
        // Window gone + 20s both-channel silence arms WindowGone countdown.
        assert_eq!(
            evaluate_windows_auto_stop(true, false, false, true, false, false, None, 20.0, 20.0, 120.0),
            WindowsAutoStopDecision::ArmWindowGone
        );
        // Deadline reached while still silent triggers stop.
        assert_eq!(
            evaluate_windows_auto_stop(
                true,
                false,
                false,
                true,
                false,
                true,
                Some(WindowsAutoStopSource::WindowGone),
                35.0,
                35.0,
                135.0
            ),
            WindowsAutoStopDecision::TriggerStop
        );
        // 4-minute waiting room silence does NOT trip the 15-minute silence failsafe.
        assert_eq!(
            evaluate_windows_auto_stop(true, false, false, false, false, false, None, 240.0, 240.0, 245.0),
            WindowsAutoStopDecision::NoChange
        );
        // Manual recording without tracked app stops after 15 min (900s) continuous silence failsafe.
        assert_eq!(
            evaluate_windows_auto_stop(
                true,
                false,
                false,
                false,
                false,
                false,
                None,
                WINDOWS_EXTENDED_SILENCE_SECS,
                WINDOWS_EXTENDED_SILENCE_SECS,
                WINDOWS_EXTENDED_SILENCE_SECS + 5.0
            ),
            WindowsAutoStopDecision::ArmExtendedSilence
        );
        // Speech cancels ExtendedSilence countdown even if window is still open.
        assert_eq!(
            evaluate_windows_auto_stop(
                true,
                false,
                false,
                true,
                true,
                false,
                Some(WindowsAutoStopSource::ExtendedSilence),
                910.0,
                1.0,
                915.0
            ),
            WindowsAutoStopDecision::ClearPending
        );
        // Pause clears pending countdown.
        assert_eq!(
            evaluate_windows_auto_stop(
                true,
                true,
                false,
                true,
                false,
                false,
                Some(WindowsAutoStopSource::WindowGone),
                20.0,
                20.0,
                140.0
            ),
            WindowsAutoStopDecision::ClearPending
        );
    }

    #[test]
    fn windows_smart_auto_stop_isolates_app_audio_and_tracks_shadow() {
        let base_input = WindowsAutoStopInput {
            auto_stop_enabled: true,
            is_paused: false,
            suppress_auto_stop: false,
            room_mode: false,
            smart_auto_stop_enabled: true,
            has_tracked_app: true,
            app_detected: false,
            tracked_app_mic_active: Some(false),
            tracked_app_output_active: Some(false),
            pending_deadline_reached: false,
            pending_source: None,
            // Spotify playing loudly on global loopback while tracked meeting app ended:
            system_silent_secs: 0.5,
            mic_silent_secs: 35.0,
            any_audio_silent_secs: 0.5,
            elapsed_secs: 300.0,
        };
        assert_eq!(
            evaluate_windows_auto_stop_v2(base_input),
            WindowsAutoStopDecision::ArmTrackedAppAudioEnded
        );

        // If the tracked app still holds the mic, never arm WindowGone even when hidden.
        let mut mic_held = base_input;
        mic_held.tracked_app_mic_active = Some(true);
        mic_held.system_silent_secs = 30.0;
        mic_held.any_audio_silent_secs = 30.0;
        assert_eq!(
            evaluate_windows_auto_stop_v2(mic_held),
            WindowsAutoStopDecision::NoChange
        );

        // Resuming tracked app output cancels TrackedAppAudioEnded countdown.
        let mut resumed = base_input;
        resumed.pending_source = Some(WindowsAutoStopSource::TrackedAppAudioEnded);
        resumed.tracked_app_output_active = Some(true);
        assert_eq!(
            evaluate_windows_auto_stop_v2(resumed),
            WindowsAutoStopDecision::ClearPending
        );

        // Visibly open call window / waiting room keeps recording even without app audio or speech,
        // and clears any pending TrackedAppAudioEnded countdown if the window returns.
        let mut open_window = base_input;
        open_window.app_detected = true;
        assert_eq!(
            evaluate_windows_auto_stop_v2(open_window),
            WindowsAutoStopDecision::NoChange
        );
        open_window.pending_source = Some(WindowsAutoStopSource::TrackedAppAudioEnded);
        assert_eq!(
            evaluate_windows_auto_stop_v2(open_window),
            WindowsAutoStopDecision::ClearPending
        );

        // Room mode ignores app audio and only uses 15m ExtendedSilence.
        let mut room = base_input;
        room.room_mode = true;
        assert_eq!(
            evaluate_windows_auto_stop_v2(room),
            WindowsAutoStopDecision::NoChange
        );
        room.elapsed_secs = WINDOWS_EXTENDED_SILENCE_SECS + 10.0;
        room.any_audio_silent_secs = WINDOWS_EXTENDED_SILENCE_SECS;
        assert_eq!(
            evaluate_windows_auto_stop_v2(room),
            WindowsAutoStopDecision::ArmExtendedSilence
        );

        // Shadow tracker captures hypothetical stop and flags post-stop speech as false positive.
        let mut shadow = WindowsAutoStopShadowTracker::default();
        shadow.reset(false);
        let t0_inst = Instant::now();
        let t0_utc = Utc::now();
        shadow.evaluate_at(base_input, Some("Zoom"), t0_inst, t0_utc);
        shadow.evaluate_at(
            base_input,
            Some("Zoom"),
            t0_inst + Duration::from_secs(31),
            t0_utc + chrono::Duration::seconds(31),
        );
        let mut spoke_after = base_input;
        spoke_after.mic_silent_secs = 1.0;
        shadow.evaluate_at(
            spoke_after,
            Some("Zoom"),
            t0_inst + Duration::from_secs(45),
            t0_utc + chrono::Duration::seconds(45),
        );
        let props = shadow.finalize_props(
            t0_inst + Duration::from_secs(90),
            390.0,
            Some("Zoom"),
            false,
        );
        assert_eq!(props.get("would_have_stopped"), Some(&json!(true)));
        assert_eq!(
            props.get("would_stop_reason"),
            Some(&json!("tracked_app_audio_ended"))
        );
        assert_eq!(props.get("speech_after_would_stop"), Some(&json!(true)));
        assert_eq!(props.get("lead_time_seconds"), Some(&json!(59)));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn app_state_analytics_session_and_hipaa_gate() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();

        state.begin_gui_analytics_session();
        // Unit tests disable live PostHog transport via cfg!(test).
        assert!(!state.analytics.is_configured());
        assert!(!state.analytics.is_telemetry_allowed());
        assert!(state.analytics.distinct_id().is_none());

        let state_file = state.paths.data_root.join("analytics_state.json");
        let after_start: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
        assert_eq!(after_start["launchCount"], 1);
        assert_eq!(after_start["lastSessionCleanExit"], false);

        state
            .settings
            .update(|s| {
                s.hipaa_mode = true;
            })
            .unwrap();
        state.analytics.sync_hipaa_mode(true);
        assert!(!state.analytics.is_telemetry_allowed());

        state.finish_gui_analytics_session();
        let after_finish: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&state_file).unwrap()).unwrap();
        assert_eq!(after_finish["lastSessionCleanExit"], true);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn preload_model_with_timeout_reports_load_timed_out_and_success() {
        let timed_out = onboarding_gate::preload_model_with_timeout(
            Duration::from_millis(25),
            "Cohere Transcribe 2 Nano",
            || {
                std::thread::sleep(Duration::from_millis(200));
                Ok(ExecutionBackend::Cpu)
            },
        )
        .await;
        assert!(matches!(
            timed_out,
            Err(("load_timed_out", ref msg)) if msg.contains("Cohere Transcribe 2 Nano")
        ));

        let succeeded = onboarding_gate::preload_model_with_timeout(
            Duration::from_millis(250),
            "Cohere Transcribe 2 Nano",
            || Ok(ExecutionBackend::Cpu),
        )
        .await;
        assert!(matches!(succeeded, Ok(ExecutionBackend::Cpu)));
    }

    /// Stages a model file as downloaded. Cohere GGUF files only count at their exact size,
    /// so the file is sized with `set_len` (no bytes written) instead of a short stub.
    ///
    /// The file is marked sparse first: NTFS otherwise reserves the whole size on disk (2.3 GB
    /// for the Q8 model), and a test that ends while a background load still holds the file
    /// leaves its temp folder behind. A sparse file left behind costs nothing.
    fn stage_model_file(p: &std::path::Path, expected_bytes: u64) {
        drop(std::fs::File::create(p).unwrap());
        let _ = std::process::Command::new("fsutil")
            .args(["sparse", "setflag"])
            .arg(p)
            .output();
        let file = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        file.set_len(expected_bytes.max(4)).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn models_snapshot_marks_loading_model_as_downloading_with_loading_status() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        let model_id = "cohere-transcribe-2-q8";
        let spec = dictation_model_spec(model_id).unwrap();
        let model_dir = crate::models::model_dir_for(&state.paths.models_dir, model_id);
        for f in &spec.files {
            let p = model_dir.join(&f.relative_path);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            stage_model_file(&p, f.expected_bytes);
        }
        state.settings.update(|s| {
            s.selected_model_id = model_id.to_string();
        }).unwrap();
        {
            let mut dl = state.downloads.lock().unwrap();
            dl.dictation_loading = Some((
                model_id.to_string(),
                indicator_policy::ModelPreparationSource::Settings,
            ));
        }

        let snap = state.models_snapshot();
        let row = snap.dictation.iter().find(|m| m.id == model_id).unwrap();
        assert!(row.is_active);
        assert!(row.is_downloaded);
        assert!(!row.is_loaded);
        assert!(row.is_downloading);
        assert_eq!(row.status_text.as_deref(), Some(onboarding_gate::LOADING_MODEL_STATUS));

        let onb = state.onboarding_snapshot_dto();
        assert!(!onb.model.ready);
        assert!(onb.model.is_downloading);
        assert_eq!(onb.model.status_text.as_deref(), Some(onboarding_gate::LOADING_MODEL_STATUS));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn older_download_completion_does_not_steal_slot_from_newer_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        let old_id = "cohere-transcribe-2-nano-q8";
        let new_id = "cohere-transcribe-2-q8";
        let cancel_old = DownloadCancelToken::new();
        {
            let mut dl = state.downloads.lock().unwrap();
            dl.dictation_active.insert(old_id.to_string(), cancel_old.clone());
            dl.dictation_source.insert(
                old_id.to_string(),
                indicator_policy::ModelPreparationSource::Settings,
            );
        }
        state
            .settings
            .update(|s| {
                s.selected_model_id = new_id.to_string();
            })
            .unwrap();
        let PreloadReservation::Start {
            attempt_id: new_attempt,
            ..
        } = state.stt.reserve_or_join_preload(new_id).unwrap()
        else {
            panic!("expected Start reservation for newer model");
        };
        {
            let mut dl = state.downloads.lock().unwrap();
            dl.set_dictation_loading_state(
                new_id,
                indicator_policy::ModelPreparationSource::Settings,
                new_attempt,
            );
        }

        let plan = state.prepare_preload_after_download(
            old_id,
            indicator_policy::ModelPreparationSource::Settings,
            &cancel_old,
        );
        assert_eq!(plan, DownloadPreloadPlan::Skip);

        let dl = state.downloads.lock().unwrap();
        assert!(!dl.dictation_active.contains_key(old_id));
        assert!(!dl.dictation_source.contains_key(old_id));
        assert_eq!(
            dl.dictation_loading.as_ref().map(|(id, _)| id.as_str()),
            Some(new_id)
        );
        assert_eq!(dl.dictation_loading_attempt, Some(new_attempt));
        assert!(matches!(
            state.stt.reserve_or_join_preload(new_id).unwrap(),
            PreloadReservation::Join { attempt_id } if attempt_id == new_attempt
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn select_dictation_model_publishes_preparing_onboarding_snapshot_first() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        let model_id = "cohere-transcribe-2-q8";
        let spec = dictation_model_spec(model_id).unwrap();
        let model_dir = crate::models::model_dir_for(&state.paths.models_dir, model_id);
        for f in &spec.files {
            let p = model_dir.join(&f.relative_path);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            stage_model_file(&p, f.expected_bytes);
        }

        let events = Arc::new(Mutex::new(Vec::<(String, serde_json::Value)>::new()));
        let recorded = Arc::clone(&events);
        state.set_host_sink(Some(Arc::new(move |ev| {
            if let HostEvent::Push { name, payload, .. } = ev {
                recorded.lock().unwrap().push((name, payload));
            }
        })));

        state.select_dictation_model(model_id).unwrap();

        let captured = events.lock().unwrap().clone();
        let first_onb = captured
            .iter()
            .find(|(name, _)| name == "onboarding.changed")
            .map(|(_, payload)| payload)
            .expect("expected onboarding.changed push");
        assert_eq!(first_onb["model"]["id"].as_str(), Some(model_id));
        assert_eq!(first_onb["model"]["ready"].as_bool(), Some(false));
        assert_eq!(first_onb["model"]["isDownloading"].as_bool(), Some(true));
        assert_eq!(
            first_onb["model"]["statusText"].as_str(),
            Some(onboarding_gate::LOADING_MODEL_STATUS)
        );

        let first_models = captured
            .iter()
            .find(|(name, _)| name == "models.changed")
            .map(|(_, payload)| payload)
            .expect("expected models.changed push");
        let row = first_models["dictation"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"].as_str() == Some(model_id))
            .unwrap();
        assert_eq!(row["isActive"].as_bool(), Some(true));
        assert_eq!(row["isDownloaded"].as_bool(), Some(true));
        assert_eq!(row["isDownloading"].as_bool(), Some(true));
        assert_eq!(
            row["statusText"].as_str(),
            Some(onboarding_gate::LOADING_MODEL_STATUS)
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn late_download_progress_after_delete_does_not_reinsert_status_or_mark_downloading() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        let model_id = "cohere-transcribe-2-nano-q8";
        let stale_cancel = DownloadCancelToken::new();
        {
            let mut dl = state.downloads.lock().unwrap();
            dl.dictation_active
                .insert(model_id.to_string(), stale_cancel.clone());
            dl.dictation_source.insert(
                model_id.to_string(),
                indicator_policy::ModelPreparationSource::Settings,
            );
            dl.dictation_status.insert(
                model_id.to_string(),
                DownloadStatus {
                    progress: 0.25,
                    status_text: Some("Downloading…".to_string()),
                    error: None,
                    phase: DownloadPhase::Downloading,
                },
            );
        }

        state.delete_dictation_model(model_id).unwrap();

        let recorded = state.record_dictation_download_progress(
            model_id,
            &stale_cancel,
            crate::models::DownloadProgress {
                fraction: 0.5,
                completed_bytes: 512,
                total_bytes: 1024,
                current_file: "model.gguf".to_string(),
                status_text: "Downloading…".to_string(),
                phase: DownloadPhase::Downloading,
            },
        );
        assert!(!recorded);

        let dl = state.downloads.lock().unwrap();
        assert!(!dl.dictation_status.contains_key(model_id));
        drop(dl);

        let snap = state.models_snapshot();
        let row = snap.dictation.iter().find(|m| m.id == model_id).unwrap();
        assert!(!row.is_downloading);
        assert!(row.status_text.is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn concurrent_select_dictation_model_never_publishes_torn_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        let model_a = "cohere-transcribe-2-q8";
        let model_b = "cohere-transcribe-2-nano-q8";
        for model_id in [model_a, model_b] {
            let spec = dictation_model_spec(model_id).unwrap();
            let model_dir = crate::models::model_dir_for(&state.paths.models_dir, model_id);
            for f in &spec.files {
                let p = model_dir.join(&f.relative_path);
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent).unwrap();
                }
                stage_model_file(&p, f.expected_bytes);
            }
            assert!(is_dictation_model_downloaded(&state.paths.models_dir, model_id));
        }
        state.select_dictation_model(model_a).unwrap();

        let stop = Arc::new(AtomicBool::new(false));
        let torn = Arc::new(AtomicBool::new(false));

        let st_poll = Arc::clone(&state);
        let stop_poll = Arc::clone(&stop);
        let torn_poll = Arc::clone(&torn);
        let poll_handle = std::thread::spawn(move || {
            while !stop_poll.load(Ordering::Acquire) {
                let onb = st_poll.onboarding_snapshot_dto();
                if onb.model.ready && !st_poll.stt.is_loaded(&onb.model.id) {
                    torn_poll.store(true, Ordering::Release);
                    break;
                }
            }
        });

        let st_a = Arc::clone(&state);
        let t_a = std::thread::spawn(move || {
            for _ in 0..25 {
                let _ = st_a.select_dictation_model(model_a);
            }
        });
        let st_b = Arc::clone(&state);
        let t_b = std::thread::spawn(move || {
            for _ in 0..25 {
                let _ = st_b.select_dictation_model(model_b);
            }
        });

        t_a.join().unwrap();
        t_b.join().unwrap();
        stop.store(true, Ordering::Release);
        poll_handle.join().unwrap();

        assert!(
            !torn.load(Ordering::Acquire),
            "concurrent select_dictation_model must never publish ready == true before loading state is recorded"
        );
    }
}

fn i16_to_f32(samples: &[i16]) -> Vec<f32> {
    let inv = 1.0 / i16::MAX as f32;
    samples.iter().map(|&v| v as f32 * inv).collect()
}

/// The mic (left) and the call (right) of a saved stereo meeting recording.
fn read_stereo_tracks(path: &std::path::Path) -> Option<(Vec<i16>, Vec<i16>)> {
    let mut reader = hound::WavReader::open(path).ok()?;
    let spec = reader.spec();
    if spec.channels != 2 || spec.sample_rate != 16_000 || spec.bits_per_sample != 16 {
        return None;
    }
    let frames = reader.duration() as usize;
    let (mut mic, mut call) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    for (i, v) in reader.samples::<i16>().enumerate() {
        let v = v.ok()?;
        if i % 2 == 0 { mic.push(v) } else { call.push(v) }
    }
    Some((mic, call))
}
