//! Model catalog and WebUI DTOs matching `ModelRegistry.swift`,
//! `WebUIBridge+Models.swift`, `MeetingBackendDownloader.swift`, and `WebUI/src/modelCatalog.ts`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Default local dictation speech model ID on Windows.
pub const DEFAULT_DICTATION_MODEL_ID: &str = "cohere-transcribe-2-nano-q8";
/// Default meeting transcription backend ID on Windows.
pub const DEFAULT_MEETING_BACKEND_ID: &str = "cohere2";
/// The one for computers without a good graphics card: the dictation model, already there.
pub const LIGHT_MEETING_BACKEND_ID: &str = "cohere2Nano";

/// Which ONNX inference engine runs a cataloged dictation/meeting model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SttEngineKind {
    /// NVIDIA Parakeet FastConformer-TDT (`parakeet_rs::ParakeetTDT`).
    ParakeetTdt,
    /// NVIDIA Parakeet/Nemotron Unified RNNT (`parakeet_rs::ParakeetUnified`).
    ParakeetUnified,
    /// NVIDIA Nemotron streaming ASR (`parakeet_rs::Nemotron`).
    NemotronStreaming,
    /// Cohere Transcribe 2B Conformer + Transformer decoder (`parakeet_rs::CohereASR`).
    CohereTranscribe,
    /// Cohere Transcribe 2 / 2 Nano GGUF via `transcribe.cpp` (`transcribe.dll`).
    CohereTranscribe2,
    /// Qwen3 ASR catalog entry (uses Parakeet TDT local fallback on Windows when ONNX weights are absent).
    Qwen3Fallback,
}

/// One downloadable artifact belonging to a model bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFileSpec {
    /// Relative path inside the model's local directory (may include subdirectories like `onnx/...`).
    pub relative_path: String,
    /// Direct HuggingFace resolve URL for streaming/resumable download.
    pub url: String,
    /// Approximate expected byte size for progress weighting and disk-space checks.
    pub expected_bytes: u64,
    /// Optional SHA-256 hex digest when pinned.
    pub sha256: Option<String>,
}

/// Static specification of a local dictation model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationModelSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub size_bytes: u64,
    pub model_url: &'static str,
    pub maker: &'static str,
    pub engine: SttEngineKind,
    pub supports_auto_language: bool,
    pub supported_languages: &'static [&'static str],
    pub files: Vec<ModelFileSpec>,
}

/// Static specification of a meeting transcription backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingBackendSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub size_label: &'static str,
    pub is_default: bool,
    pub shares_memory: bool,
    pub shared_dictation_model_id: Option<&'static str>,
    pub unavailable_reason: Option<&'static str>,
    pub note: Option<&'static str>,
    pub maker: &'static str,
    pub is_cloud: bool,
}

/// Static specification of an optional speaker diarization model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakerModelSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub size_bytes: u64,
    pub size_label: &'static str,
    pub files: Vec<ModelFileSpec>,
}

// MARK: - WebUI Bridge DTOs (exact parity with WebUIBridge+Models.swift & WebUI/src/bridge.ts)

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DictationModelDTO {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub size_bytes: u64,
    pub size_label: String,
    pub is_active: bool,
    pub is_downloaded: bool,
    pub is_loaded: bool,
    pub is_downloading: bool,
    pub download_progress: f64,
    pub status_text: Option<String>,
    pub error: Option<String>,
    pub model_url: Option<String>,
    pub supported_language_count: usize,
    pub supports_auto_language: bool,
    pub maker: String,
    pub supported_languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MeetingModelDTO {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub size_label: String,
    pub is_active: bool,
    pub is_default: bool,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub download_progress: f64,
    pub shares_memory: bool,
    pub unavailable_reason: Option<String>,
    pub note: Option<String>,
    pub error: Option<String>,
    pub maker: String,
    pub supported_languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerModelDTO {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub size_label: String,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub download_progress: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelsSnapshot {
    pub active_dictation_model_id: Option<String>,
    pub is_dictation_busy: bool,
    pub dictation: Vec<DictationModelDTO>,
    pub active_meeting_backend_id: String,
    pub is_meeting_recording: bool,
    pub is_meeting_downloading: bool,
    pub meeting: Vec<MeetingModelDTO>,
    pub speakers: Vec<SpeakerModelDTO>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProfileStatusDTO {
    pub has_voice_profile: bool,
    pub is_recording: bool,
    pub is_saving: bool,
    pub level: f64,
    pub elapsed: f64,
    pub progress: f64,
    pub can_stop_and_save: bool,
    pub minimum_duration: f64,
    pub error_message: Option<String>,
    pub voiceprint_count: usize,
    pub is_vault_corrupt: bool,
    pub learning_enabled: bool,
    pub save_audio_enabled: bool,
    pub speaker_model_ready: bool,
    pub selected_input_device_available: bool,
}

// Language tables matching Swift adapters & WebUI/src/modelCatalog.ts.
const COHERE_LANGS: &[&str] = &[
    "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh",
];
/// Returns the default local directory where Entrelinhas stores downloaded ONNX models on Windows.
pub fn default_models_root() -> PathBuf {
    if let Some(dirs) = directories::ProjectDirs::from("com", "LuisHSJ", "Entrelinhas") {
        return dirs.data_local_dir().join("models");
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("Entrelinhas").join("models");
    }
    std::env::temp_dir().join("Entrelinhas").join("models")
}

/// Returns the on-disk cache directory for a given dictation or speaker model ID.
pub fn model_dir_for(models_root: &Path, model_id: &str) -> PathBuf {
    models_root.join(model_id)
}

/// Formats a byte count into a human label matching Swift `formatModelSize`.
pub fn format_model_size(bytes: u64) -> String {
    if bytes == 0 {
        return "Integrado".to_string();
    }
    let gb = bytes as f64 / 1_000_000_000.0;
    if gb >= 1.0 {
        return format!("~{gb:.1} GB").replace('.', ",");
    }
    let mb = ((bytes as f64 / 1_000_000.0).round() as u64).max(1);
    format!("~{mb} MB")
}

/// Maps a model ID to its maker brand badge (`nvidia`, `qwen`, `cohere`, `deepgram`, etc.).
pub fn model_maker(id: &str) -> &'static str {
    let lower = id.to_ascii_lowercase();
    if lower.contains("parakeet") || lower.contains("nemotron") {
        "nvidia"
    } else if lower.contains("qwen") {
        "qwen"
    } else if lower.contains("cohere") {
        "cohere"
    } else if lower.contains("deepgram") {
        "deepgram"
    } else if lower.contains("apple") {
        "apple"
    } else {
        "fluid"
    }
}

/// Full local dictation model catalog for Entrelinhas Windows.
pub fn dictation_model_catalog() -> Vec<DictationModelSpec> {
    // Only what won the comparison on real pt/es/en audio (8/12/2026): Nano for dictation
    // (8% error, 0,13 s), the full model for meetings. Parakeet, Qwen3, Nemotron and Cohere 1
    // lost on accuracy or speed and were dropped.
    vec![
        DictationModelSpec {
            id: "cohere-transcribe-2-nano-q8",
            display_name: "Cohere Transcribe 2 Nano",
            description: "O do ditado: o mais rápido e preciso no teste com falas curtas em português, espanhol e inglês. Detecta o idioma sozinho · ~530 MB",
            size_bytes: 527_797_280,
            model_url: "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano",
            maker: "cohere",
            engine: SttEngineKind::CohereTranscribe2,
            supports_auto_language: true,
            supported_languages: COHERE_LANGS,
            files: vec![ModelFileSpec {
                relative_path: "cohere-transcribe-2.0-nano-Q8_0.gguf".into(),
                url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf".into(),
                expected_bytes: 527_797_280,
                sha256: Some(
                    "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89".into(),
                ),
            }],
        },
        DictationModelSpec {
            id: "cohere-transcribe-2-q8",
            display_name: "Cohere Transcribe 2",
            description: "O das reuniões: o mais preciso dos locais, inclusive com idiomas misturados. Mais lento no ditado · ~2,4 GB",
            size_bytes: 2_352_361_856,
            model_url: "https://huggingface.co/CohereLabs/cohere-transcribe-2.0",
            maker: "cohere",
            engine: SttEngineKind::CohereTranscribe2,
            supports_auto_language: true,
            supported_languages: COHERE_LANGS,
            files: vec![ModelFileSpec {
                relative_path: "cohere-transcribe-2.0-Q8_0.gguf".into(),
                url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf".into(),
                expected_bytes: 2_352_361_856,
                sha256: Some(
                    "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca".into(),
                ),
            }],
        },
    ]
}

/// Meeting transcription backend catalog matching `MeetingBackendKind` & `WebUIBridge+Models.swift`.
pub fn meeting_backend_catalog() -> Vec<MeetingBackendSpec> {
    vec![
        MeetingBackendSpec {
            id: "cohere2",
            display_name: "Cohere Transcribe 2",
            description: "O mais preciso dos locais no teste em português, espanhol e inglês, inclusive misturados. Detecta o idioma sozinho.",
            size_label: "~2,4 GB",
            is_default: true,
            shares_memory: false,
            shared_dictation_model_id: Some("cohere-transcribe-2-q8"),
            unavailable_reason: None,
            note: None,
            maker: "cohere",
            is_cloud: false,
        },
        MeetingBackendSpec {
            id: LIGHT_MEETING_BACKEND_ID,
            display_name: "Cohere Transcribe 2 Nano",
            description: "O mesmo modelo do ditado: bem mais leve, para computadores sem uma boa placa de vídeo. Erra um pouco mais.",
            size_label: "~528 MB",
            is_default: false,
            shares_memory: true,
            shared_dictation_model_id: Some(DEFAULT_DICTATION_MODEL_ID),
            unavailable_reason: None,
            note: None,
            maker: "cohere",
            is_cloud: false,
        },
    ]
}

/// Speaker diarization model catalog matching `WebUIBridge+Models.swift` (`room`, `recording`, `offline`).
pub fn speaker_model_catalog() -> Vec<SpeakerModelSpec> {
    vec![
        SpeakerModelSpec {
            id: "room",
            display_name: "Modelo de participantes presenciais",
            description: "Separa quem fala, ao vivo, em reuniões presenciais (modo sala).",
            size_bytes: 402_167_515,
            size_label: "~402 MB",
            files: vec![ModelFileSpec {
                relative_path: "nemotron3_diar_v3.onnx".into(),
                url: "https://huggingface.co/altunenes/parakeet-rs/resolve/6dc29320cd91b7f89552bd27cf2042faebc65f70/nemotron-3-diarization/nemotron3_diar_v3.onnx".into(),
                expected_bytes: 402_167_515,
                sha256: Some("c32d6056f1ca52bdd50a74e1e7c66d91e5147bc29f19ffa4c39cbe5452397d15".into()),
            }],
        },
        SpeakerModelSpec {
            id: "recording",
            display_name: "Modelo de participantes para chamadas e gravações",
            description: "NVIDIA Nemotron 3. Separa até 8 participantes em chamadas e gravações importadas.",
            size_bytes: 402_167_515,
            size_label: "~402 MB",
            files: vec![ModelFileSpec {
                relative_path: "nemotron3_diar_v3.onnx".into(),
                url: "https://huggingface.co/altunenes/parakeet-rs/resolve/6dc29320cd91b7f89552bd27cf2042faebc65f70/nemotron-3-diarization/nemotron3_diar_v3.onnx".into(),
                expected_bytes: 402_167_515,
                sha256: Some("c32d6056f1ca52bdd50a74e1e7c66d91e5147bc29f19ffa4c39cbe5452397d15".into()),
            }],
        },
        SpeakerModelSpec {
            id: "offline",
            display_name: "Reconhecimento avançado de participantes e vozes",
            description: "Sortformer v3 + impressões de voz. Separa bem quem fala no Zoom, Teams, Meet e em áudio importado.",
            size_bytes: 402_167_515,
            size_label: "~402 MB",
            files: vec![ModelFileSpec {
                relative_path: "nemotron3_diar_v3.onnx".into(),
                url: "https://huggingface.co/altunenes/parakeet-rs/resolve/6dc29320cd91b7f89552bd27cf2042faebc65f70/nemotron-3-diarization/nemotron3_diar_v3.onnx".into(),
                expected_bytes: 402_167_515,
                sha256: Some("c32d6056f1ca52bdd50a74e1e7c66d91e5147bc29f19ffa4c39cbe5452397d15".into()),
            }],
        },
    ]
}

pub fn dictation_model_spec(id: &str) -> Option<DictationModelSpec> {
    dictation_model_catalog().into_iter().find(|m| m.id == id)
}

pub fn meeting_backend_spec(id: &str) -> Option<MeetingBackendSpec> {
    meeting_backend_catalog().into_iter().find(|m| m.id == id)
}

pub fn speaker_model_spec(id: &str) -> Option<SpeakerModelSpec> {
    speaker_model_catalog().into_iter().find(|m| m.id == id)
}

/// Checks whether all required files for a dictation model exist and are non-empty on disk.
pub fn is_dictation_model_downloaded(models_root: &Path, model_id: &str) -> bool {
    let Some(spec) = dictation_model_spec(model_id) else {
        return false;
    };
    let dir = model_dir_for(models_root, model_id);
    if !dir.is_dir() {
        return false;
    }

    // GGUF models require exact verified file size (partial downloads never count as ready).
    if spec.engine == SttEngineKind::CohereTranscribe2 {
        return !spec.files.is_empty()
            && spec.files.iter().all(|f| {
                std::fs::metadata(dir.join(&f.relative_path))
                    .map(|m| m.is_file() && m.len() == f.expected_bytes)
                    .unwrap_or(false)
            });
    }

    // Primary check: every file declared in the spec is present and non-empty.
    if all_spec_files_present(&dir, &spec.files) {
        return true;
    }

    // Models whose weights live in external `.onnx.data` / `.onnx_data` shards cannot load without all shards.
    let requires_external_data = spec.files.iter().any(|f| {
        f.relative_path.ends_with(".onnx.data") || f.relative_path.contains(".onnx_data")
    });
    if requires_external_data {
        return false;
    }

    // Also accept fp32 exports placed manually in the model folder (matching parakeet-rs loaders).
    match spec.engine {
        SttEngineKind::ParakeetTdt | SttEngineKind::Qwen3Fallback => {
            let has_enc = non_empty(&dir.join("encoder-model.onnx"))
                || non_empty(&dir.join("encoder.onnx"))
                || non_empty(&dir.join("encoder-model.int8.onnx"));
            let has_dec = non_empty(&dir.join("decoder_joint-model.onnx"))
                || non_empty(&dir.join("decoder_joint-model.int8.onnx"))
                || non_empty(&dir.join("decoder_joint.onnx"));
            has_enc && has_dec && non_empty(&dir.join("vocab.txt"))
        }
        SttEngineKind::ParakeetUnified => {
            let has_enc = non_empty(&dir.join("encoder.onnx"))
                || non_empty(&dir.join("encoder.int8.onnx"))
                || non_empty(&dir.join("encoder-model.onnx"));
            let has_dec = non_empty(&dir.join("decoder_joint.onnx"))
                || non_empty(&dir.join("decoder_joint.int8.onnx"))
                || non_empty(&dir.join("decoder_joint-model.onnx"));
            has_enc && has_dec && non_empty(&dir.join("tokenizer.model"))
        }
        SttEngineKind::NemotronStreaming => {
            non_empty(&dir.join("encoder.onnx"))
                && non_empty(&dir.join("decoder_joint.onnx"))
                && non_empty(&dir.join("tokenizer.model"))
        }
        SttEngineKind::CohereTranscribe => {
            let has_enc = non_empty(&dir.join("onnx/encoder_model_quantized.onnx"))
                || non_empty(&dir.join("encoder_model_quantized.onnx"))
                || non_empty(&dir.join("onnx/encoder_model.onnx"))
                || non_empty(&dir.join("encoder_model.onnx"));
            let has_dec = non_empty(&dir.join("onnx/decoder_model_merged_quantized.onnx"))
                || non_empty(&dir.join("decoder_model_merged_quantized.onnx"))
                || non_empty(&dir.join("onnx/decoder_model_merged.onnx"))
                || non_empty(&dir.join("decoder_model_merged.onnx"));
            has_enc && has_dec && non_empty(&dir.join("tokenizer.json"))
        }
        SttEngineKind::CohereTranscribe2 => false,
    }
}

/// Checks whether a meeting backend's underlying model weights are downloaded (cloud backends return `true`).
pub fn is_meeting_backend_downloaded(models_root: &Path, backend_id: &str) -> bool {
    let Some(spec) = meeting_backend_spec(backend_id) else {
        return false;
    };
    if spec.is_cloud {
        return true;
    }
    match spec.shared_dictation_model_id {
        Some(dictation_id) => is_dictation_model_downloaded(models_root, dictation_id),
        None => false,
    }
}

/// Checks whether a speaker diarization model (`room`, `recording`, `offline`) is downloaded on disk.
///
/// All three speaker slots can share a single downloaded `nemotron3_diar_v3.onnx` under
/// `<models_root>/speakers/recording/` or their own slot directory so users don't download
/// the Sortformer model twice.
pub fn is_speaker_model_downloaded(models_root: &Path, speaker_id: &str) -> bool {
    if speaker_model_spec(speaker_id).is_none() {
        return false;
    }
    speaker_model_onnx_path(models_root, speaker_id).is_some()
}

/// Locates the downloaded Sortformer `.onnx` file for a speaker model ID, if available.
pub fn speaker_model_onnx_path(models_root: &Path, speaker_id: &str) -> Option<PathBuf> {
    let candidates = [
        models_root
            .join("speakers")
            .join(speaker_id)
            .join("nemotron3_diar_v3.onnx"),
        models_root
            .join("speakers")
            .join("recording")
            .join("nemotron3_diar_v3.onnx"),
        models_root
            .join("nemotron-3-diarization")
            .join("nemotron3_diar_v3.onnx"),
    ];
    candidates.into_iter().find(|p| non_empty(p))
}

fn all_spec_files_present(dir: &Path, files: &[ModelFileSpec]) -> bool {
    !files.is_empty() && files.iter().all(|f| non_empty(&dir.join(&f.relative_path)))
}

fn non_empty(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_holds_only_the_models_that_won() {
        let dictation = dictation_model_catalog();
        let ids: Vec<&str> = dictation.iter().map(|m| m.id).collect();
        assert_eq!(ids, vec!["cohere-transcribe-2-nano-q8", "cohere-transcribe-2-q8"]);
        assert_eq!(DEFAULT_DICTATION_MODEL_ID, "cohere-transcribe-2-nano-q8");

        for id in ids {
            let m = dictation_model_spec(id).unwrap();
            assert_eq!(m.maker, "cohere");
            assert!(m.supports_auto_language);
            assert_eq!(m.supported_languages.len(), 14);
            assert_eq!(m.files.len(), 1);
            assert!(m.files[0].sha256.is_some());
        }

        let meetings = meeting_backend_catalog();
        let meeting_ids: Vec<&str> = meetings.iter().map(|m| m.id).collect();
        assert_eq!(meeting_ids, vec!["cohere2", "cohere2Nano"]);
        assert_eq!(meetings[1].shared_dictation_model_id, Some(DEFAULT_DICTATION_MODEL_ID));
        assert_eq!(DEFAULT_MEETING_BACKEND_ID, "cohere2");
        assert!(meeting_backend_spec("parakeet").is_none());

        let speakers = speaker_model_catalog();
        let speaker_ids: Vec<&str> = speakers.iter().map(|s| s.id).collect();
        assert_eq!(speaker_ids, vec!["room", "recording", "offline"]);
        assert_eq!(speakers[0].size_label, "~402 MB");
        assert_eq!(speakers[1].size_label, "~402 MB");

    }

    #[test]
    fn cohere2_partial_gguf_is_not_marked_downloaded() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("cohere-transcribe-2-nano-q8");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cohere-transcribe-2.0-nano-Q8_0.gguf"), b"partial").unwrap();
        assert!(!is_dictation_model_downloaded(
            tmp.path(),
            "cohere-transcribe-2-nano-q8"
        ));
    }

    #[test]
    fn format_model_size_matches_swift_formatting() {
        assert_eq!(format_model_size(0), "Integrado");
        assert_eq!(format_model_size(500_000_000), "~500 MB");
        assert_eq!(format_model_size(1_300_000_000), "~1,3 GB");
        assert_eq!(format_model_size(2_000_000_000), "~2,0 GB");
    }

    #[test]
    fn dto_serializes_camel_case_matching_webui_bridge() {
        let dto = DictationModelDTO {
            id: "parakeet-tdt-0.6b-v3".into(),
            display_name: "Parakeet v3".into(),
            description: "Best accuracy".into(),
            size_bytes: 670_000_000,
            size_label: "~670 MB".into(),
            is_active: true,
            is_downloaded: false,
            is_loaded: false,
            is_downloading: false,
            download_progress: 0.0,
            status_text: None,
            error: None,
            model_url: Some("https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx".into()),
            supported_language_count: 18,
            supports_auto_language: true,
            maker: "nvidia".into(),
            supported_languages: vec!["en".into()],
        };
        let v = serde_json::to_value(&dto).unwrap();
        assert_eq!(v["displayName"], "Parakeet v3");
        assert_eq!(v["sizeBytes"], 670_000_000);
        assert_eq!(v["sizeLabel"], "~670 MB");
        assert_eq!(v["isActive"], true);
        assert_eq!(v["supportedLanguageCount"], 18);
        assert_eq!(v["supportsAutoLanguage"], true);
    }
}
