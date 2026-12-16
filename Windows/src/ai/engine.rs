use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static PROBE_CACHE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AIProcessingMode {
    Auto,
    LocalAi,
    Byok,
    Cli,
    Apple,
    Offline,
}

impl AIProcessingMode {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "auto" => Self::Auto,
            "local_ai" | "localAi" => Self::LocalAi,
            "byok" => Self::Byok,
            "cli" => Self::Cli,
            "apple" => Self::Apple,
            _ => Self::Offline,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::LocalAi => "local_ai",
            Self::Byok => "byok",
            Self::Cli => "cli",
            Self::Apple => "apple",
            Self::Offline => "offline",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AIBYOKProvider {
    Anthropic,
    Openai,
    Gemini,
    Openrouter,
    Groq,
    Custom,
}

impl AIBYOKProvider {
    pub fn from_wire(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "openai" => Self::Openai,
            "gemini" => Self::Gemini,
            "openrouter" => Self::Openrouter,
            "groq" => Self::Groq,
            "custom" => Self::Custom,
            _ => Self::Anthropic,
        }
    }

    pub fn wire(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::Openai => "openai",
            Self::Gemini => "gemini",
            Self::Openrouter => "openrouter",
            Self::Groq => "groq",
            Self::Custom => "custom",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::Openai => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Openrouter => "OpenRouter",
            Self::Groq => "Groq",
            Self::Custom => "Personalizado",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-haiku-4-5",
            Self::Openai => "gpt-4o-mini",
            Self::Gemini => "gemini-2.5-flash",
            Self::Openrouter => "anthropic/claude-sonnet-4",
            Self::Groq => "llama-3.3-70b-versatile",
            Self::Custom => "gpt-4o-mini",
        }
    }

    pub fn resolved_endpoint_url(self, custom_base_url: &str) -> String {
        match self {
            Self::Anthropic => "https://api.anthropic.com/v1".to_string(),
            Self::Openai => "https://api.openai.com/v1".to_string(),
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai".to_string(),
            Self::Openrouter => "https://openrouter.ai/api/v1".to_string(),
            Self::Groq => "https://api.groq.com/openai/v1".to_string(),
            Self::Custom => custom_base_url.trim().trim_end_matches('/').to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalAIProviderPreset {
    /// The Entrelinhas' own model and server (see `ai::local`).
    Entrelinhas,
    Ollama,
    LmStudio,
    Custom,
}

impl LocalAIProviderPreset {
    pub fn from_wire(raw: &str) -> Self {
        match raw.to_ascii_lowercase().as_str() {
            "lmstudio" | "lm_studio" => Self::LmStudio,
            "custom" => Self::Custom,
            "entrelinhas" => Self::Entrelinhas,
            _ => Self::Ollama,
        }
    }

    pub fn default_endpoint(self) -> &'static str {
        match self {
            Self::Ollama | Self::Entrelinhas => "http://127.0.0.1:11434/v1",
            Self::LmStudio => "http://127.0.0.1:1234/v1",
            Self::Custom => "http://127.0.0.1:11434/v1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AITaskKind {
    DictationCleanup,
    SelectionTransform,
    MeetingEnhancement,
    MeetingAsk,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DetectedCLI {
    pub id: String,
    pub name: String,
    pub path: String,
    pub authenticated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AIEngineResolution {
    pub engine_id: String,
    pub label: String,
    pub detail: String,
    pub is_cloud: bool,
    pub is_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AICapabilities {
    pub local_reachable: bool,
    pub detected_local_models: Vec<String>,
    pub detected_clis: Vec<DetectedCLI>,
    pub has_byok_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AITestResult {
    pub ok: bool,
    pub engine: String,
    pub latency_ms: u64,
    pub models: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct AIEngineConfig {
    pub mode: AIProcessingMode,
    pub dictation_cleanup_enabled: bool,
    pub use_cli_in_auto: bool,
    pub preferred_cli: String,
    pub byok_provider: AIBYOKProvider,
    pub byok_model: String,
    pub byok_base_url: String,
    pub byok_api_key: String,
    pub local_preset: LocalAIProviderPreset,
    pub local_endpoint_url: String,
    pub local_model_name: String,
    pub local_api_key: String,
    /// Set when the preset is `Entrelinhas`: the model and server the app runs itself.
    pub builtin: Option<crate::ai::local::Builtin>,
    /// The 100% local mode (or HIPAA mode): only an AI on this computer may answer.
    pub cloud_blocked: bool,
}

impl AIEngineConfig {
    /// The built-in AI, when it is the local AI chosen and it can run.
    pub fn builtin_ready(&self) -> Option<&crate::ai::local::Builtin> {
        self.builtin.as_ref().filter(|b| b.missing.is_none())
    }

    /// Whether the local server set (Ollama, LM Studio, an address) may be used now.
    fn local_server_allowed(&self) -> bool {
        !self.cloud_blocked || stays_on_this_computer(&self.local_endpoint_url, &self.local_model_name)
    }
}

const LOCAL_ONLY_REFUSAL: &str =
    "O modo 100% local só aceita um servidor neste computador (127.0.0.1 ou localhost) com um modelo que rode nele.";

/// A server on this computer is not enough: Ollama passes its cloud models ("gpt-oss:120b-cloud",
/// "glm-4.6:cloud") on to its own servers.
pub fn stays_on_this_computer(endpoint: &str, model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    is_loopback_endpoint_url(endpoint) && !model.ends_with("-cloud") && !model.ends_with(":cloud")
}

/// The built-in AI only writes meeting notes and answers questions: loading GBs of model for a
/// dictation would keep it waiting.
/// The built-in AI starts a large model: fine for meetings, questions and a rewrite the user asked
/// for out loud, not for tidying every dictation (which must stay instant).
fn builtin_allowed_for(task: AITaskKind) -> bool {
    !matches!(task, AITaskKind::DictationCleanup)
}

/// How long a local model may take: notes of a long meeting on a slow PC take minutes.
fn local_wait(task: AITaskKind) -> Duration {
    if task == AITaskKind::MeetingEnhancement {
        Duration::from_secs(30 * 60)
    } else {
        Duration::from_secs(5 * 60)
    }
}

async fn complete_local(
    cfg: &AIEngineConfig,
    system: &str,
    user: &str,
    task: AITaskKind,
    max_tokens: u32,
) -> anyhow::Result<String> {
    if let Some(b) = &cfg.builtin {
        return crate::ai::local::complete(b, system, user, max_tokens, false).await;
    }
    complete_openai_compat(
        &cfg.local_endpoint_url,
        &cfg.local_api_key,
        &cfg.local_model_name,
        system,
        user,
        max_tokens,
        cfg.cloud_blocked,
        local_wait(task),
    )
    .await
}

pub fn is_loopback_endpoint_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let clean_host = host.trim_start_matches('[').trim_end_matches(']');
    if clean_host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    clean_host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

pub fn is_allowed_endpoint_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return false;
    };
    match parsed.scheme() {
        "https" => parsed.host_str().is_some(),
        "http" => is_loopback_endpoint_url(raw),
        _ => false,
    }
}

fn no_redirect_client(timeout: Duration) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(timeout)
        .build()
}

pub enum AIEngineService {}

impl AIEngineService {
    pub fn detect_subscription_clis() -> Vec<DetectedCLI> {
        let candidates = [
            ("claude", "Claude Code", "claude"),
            ("codex", "OpenAI Codex CLI", "codex"),
            ("gemini", "Gemini CLI", "gemini"),
        ];
        let mut found = Vec::new();
        for (id, name, bin) in candidates {
            let mut cmd = Command::new("where.exe");
            cmd.arg(bin);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            if let Ok(output) = cmd.output() {
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    if let Some(first_line) = stdout.lines().map(str::trim).find(|l| !l.is_empty()) {
                        found.push(DetectedCLI {
                            id: id.to_string(),
                            name: name.to_string(),
                            path: first_line.to_string(),
                            authenticated: true,
                        });
                    }
                }
            }
        }
        found
    }

    /// `detect_subscription_clis`, looked up again after 30 s (or a settings change). Each look
    /// starts `where.exe` three times, and the AI screen asks for the status several times a
    /// second while a model downloads.
    fn detect_subscription_clis_cached() -> Vec<DetectedCLI> {
        static SEEN: std::sync::Mutex<Option<(Instant, u64, Vec<DetectedCLI>)>> = std::sync::Mutex::new(None);
        let epoch = PROBE_CACHE_EPOCH.load(std::sync::atomic::Ordering::SeqCst);
        if let Ok(guard) = SEEN.lock() {
            if let Some((at, seen_epoch, clis)) = guard.as_ref() {
                if *seen_epoch == epoch && at.elapsed() < Duration::from_secs(30) {
                    return clis.clone();
                }
            }
        }
        let fresh = Self::detect_subscription_clis();
        if let Ok(mut guard) = SEEN.lock() {
            *guard = Some((Instant::now(), epoch, fresh.clone()));
        }
        fresh
    }

    pub async fn probe_capabilities(cfg: &AIEngineConfig) -> AICapabilities {
        let local_fut = async {
            if cfg.builtin.is_some() {
                // Started on demand: "reachable" means it can run.
                return (cfg.builtin_ready().is_some(), Vec::new());
            }
            if is_allowed_endpoint_url(&cfg.local_endpoint_url)
                && cfg.local_server_allowed()
            {
                if let Ok((ok, models)) =
                    probe_local_models(&cfg.local_endpoint_url, &cfg.local_api_key).await
                {
                    return (ok, models);
                }
            }
            (false, Vec::new())
        };
        let cli_fut = tokio::task::spawn_blocking(Self::detect_subscription_clis_cached);

        let ((local_reachable, detected_local_models), cli_res) = tokio::join!(local_fut, cli_fut);
        let detected_clis = cli_res.unwrap_or_default();

        let byok_endpoint = cfg.byok_provider.resolved_endpoint_url(&cfg.byok_base_url);
        let has_byok_key = !cfg.cloud_blocked
            && !cfg.byok_api_key.trim().is_empty()
            && (cfg.byok_provider != AIBYOKProvider::Custom || is_allowed_endpoint_url(&byok_endpoint));

        AICapabilities {
            local_reachable,
            detected_local_models,
            detected_clis,
            has_byok_key,
        }
    }

    pub async fn probe_capabilities_cached(cfg: &AIEngineConfig) -> AICapabilities {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(Instant, String, AICapabilities)>>> =
            std::sync::OnceLock::new();
        let epoch = PROBE_CACHE_EPOCH.load(std::sync::atomic::Ordering::SeqCst);
        let fp = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            epoch,
            cfg.mode.wire(),
            cfg.byok_provider.wire(),
            cfg.byok_model,
            cfg.byok_base_url,
            !cfg.byok_api_key.trim().is_empty(),
            cfg.local_endpoint_url,
            cfg.local_model_name,
            cfg.preferred_cli,
            cfg.cloud_blocked
        );
        let cache = CACHE.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(guard) = cache.lock() {
            if let Some((at, prev_fp, caps)) = guard.as_ref() {
                if *prev_fp == fp && at.elapsed() < Duration::from_secs(10) {
                    return caps.clone();
                }
            }
        }
        let fresh = Self::probe_capabilities(cfg).await;
        if let Ok(mut guard) = cache.lock() {
            *guard = Some((Instant::now(), fp, fresh.clone()));
        }
        fresh
    }

    pub fn invalidate_probe_cache() {
        // Cache key includes config fingerprint and TTL is 10s; explicit invalidation clears last timestamp via a static atomic.
        PROBE_CACHE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn resolve(
        cfg: &AIEngineConfig,
        caps: &AICapabilities,
        task: AITaskKind,
    ) -> AIEngineResolution {
        if matches!(task, AITaskKind::DictationCleanup) && !cfg.dictation_cleanup_enabled {
            return AIEngineResolution {
                engine_id: "offline".to_string(),
                label: "Só regras locais".to_string(),
                detail: "A limpeza por IA está desligada; o pós-processamento determinístico roda neste computador.".to_string(),
                is_cloud: false,
                is_available: true,
            };
        }

        let byok_res = || {
            let model = if cfg.byok_model.trim().is_empty() {
                cfg.byok_provider.default_model()
            } else {
                cfg.byok_model.trim()
            };
            AIEngineResolution {
                engine_id: "byok".to_string(),
                label: format!("{} ({})", cfg.byok_provider.display_name(), model),
                detail: "Requisição direta à API com a chave que você salvou.".to_string(),
                is_cloud: true,
                is_available: caps.has_byok_key,
            }
        };

        let local_endpoint_ok = is_allowed_endpoint_url(&cfg.local_endpoint_url)
            && cfg.local_server_allowed();
        let builtin_res = |b: &crate::ai::local::Builtin| {
            if !builtin_allowed_for(task) {
                return AIEngineResolution {
                    engine_id: "offline".to_string(),
                    label: "Regras locais, sem IA".to_string(),
                    detail: "A IA do Entrelinhas fica para reuniões e perguntas, para o ditado continuar instantâneo."
                        .to_string(),
                    is_cloud: false,
                    is_available: true,
                };
            }
            AIEngineResolution {
                engine_id: "local_ai".to_string(),
                label: format!("IA do Entrelinhas ({})", b.name),
                detail: b.missing.clone().unwrap_or_else(|| {
                    "Roda neste computador; liga quando uma reunião precisa e desliga depois.".to_string()
                }),
                is_cloud: false,
                is_available: b.missing.is_none(),
            }
        };
        let local_res = || AIEngineResolution {
            engine_id: "local_ai".to_string(),
            label: format!("IA local ({})", cfg.local_model_name.trim()),
            detail: if !local_endpoint_ok {
                if cfg.cloud_blocked {
                    LOCAL_ONLY_REFUSAL.to_string()
                } else {
                    "Informe uma URL de endpoint válida, http://127.0.0.1 ou https://.".to_string()
                }
            } else if caps.local_reachable {
                format!("Conectado em {}", cfg.local_endpoint_url)
            } else {
                format!("Sem resposta em {}", cfg.local_endpoint_url)
            },
            is_cloud: false,
            is_available: local_endpoint_ok && caps.local_reachable,
        };

        let cli_hit = selected_cli(&caps.detected_clis, &cfg.preferred_cli);
        let cli_res = || match cli_hit {
            Some(c) => AIEngineResolution {
                engine_id: "cli".to_string(),
                label: format!("{} (assinatura)", c.name),
                detail: c.path.clone(),
                is_cloud: true,
                is_available: !cfg.cloud_blocked,
            },
            None => AIEngineResolution {
                engine_id: "cli".to_string(),
                label: "CLI de assinatura".to_string(),
                detail: "Instale o Claude Code, o Codex CLI ou o Gemini CLI.".to_string(),
                is_cloud: true,
                is_available: false,
            },
        };

        let offline_res = || AIEngineResolution {
            engine_id: "offline".to_string(),
            label: "Regras locais, sem IA".to_string(),
            detail: "Resumos e respostas determinísticos, 100% offline.".to_string(),
            is_cloud: false,
            is_available: true,
        };

        // A rewrite of the selection is asked for out loud and waited for; tidying every dictation isn't.
        let cli_allowed_for_task = !matches!(task, AITaskKind::DictationCleanup);

        match cfg.mode {
            AIProcessingMode::Offline | AIProcessingMode::Apple => offline_res(),
            AIProcessingMode::Byok => byok_res(),
            AIProcessingMode::LocalAi => match &cfg.builtin {
                Some(b) => builtin_res(b),
                None => local_res(),
            },
            AIProcessingMode::Cli => {
                if !cli_allowed_for_task {
                    AIEngineResolution {
                        engine_id: "offline".to_string(),
                        label: "Regras locais, sem IA".to_string(),
                        detail: "As CLIs de assinatura ficam reservadas para reuniões e perguntas, para o ditado continuar instantâneo."
                            .to_string(),
                        is_cloud: false,
                        is_available: true,
                    }
                } else {
                    cli_res()
                }
            }
            AIProcessingMode::Auto => {
                // The built-in AI comes after a subscription CLI: whoever has Claude keeps it.
                if caps.has_byok_key {
                    byok_res()
                } else if caps.local_reachable && cfg.builtin.is_none() {
                    local_res()
                } else if cli_allowed_for_task
                    && !cfg.cloud_blocked
                    && cfg.use_cli_in_auto
                    && cli_hit.is_some()
                {
                    cli_res()
                } else if let Some(b) = cfg.builtin_ready().filter(|_| builtin_allowed_for(task)) {
                    builtin_res(b)
                } else {
                    offline_res()
                }
            }
        }
    }

    pub async fn test_connection(target: &str, cfg: &AIEngineConfig) -> AITestResult {
        let start = Instant::now();
        match target {
            "local_ai" | "local" => {
                // The built-in AI has no address to probe: open the model and ask for a word.
                if let Some(b) = cfg.builtin.as_ref().filter(|_| cfg.local_preset == LocalAIProviderPreset::Entrelinhas) {
                    let outcome = match &b.missing {
                        Some(why) => Err(why.clone()),
                        None => crate::ai::local::self_test(b).await.map_err(|e| e.to_string()),
                    };
                    return AITestResult {
                        ok: outcome.is_ok(),
                        engine: "local_ai".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        models: vec![],
                        message: match outcome {
                            Ok(()) => format!("A IA do Entrelinhas respondeu ({}).", b.name),
                            Err(why) => format!("A IA do Entrelinhas não respondeu: {why}"),
                        },
                    };
                }
                if !is_allowed_endpoint_url(&cfg.local_endpoint_url)
                    || !cfg.local_server_allowed()
                {
                    return AITestResult {
                        ok: false,
                        engine: "local_ai".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        models: vec![],
                        message: if cfg.local_server_allowed() {
                            "Informe uma URL válida, http://127.0.0.1 ou https://.".to_string()
                        } else {
                            LOCAL_ONLY_REFUSAL.to_string()
                        },
                    };
                }
                match probe_local_models(&cfg.local_endpoint_url, &cfg.local_api_key).await {
                    Ok((true, models)) => AITestResult {
                        ok: true,
                        engine: "local_ai".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        message: if models.is_empty() {
                            "O servidor de IA local respondeu.".to_string()
                        } else {
                            if models.len() == 1 { "1 modelo encontrado.".to_string() } else { format!("{} modelos encontrados.", models.len()) }
                        },
                        models,
                    },
                    _ => AITestResult {
                        ok: false,
                        engine: "local_ai".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        models: vec![],
                        message: format!("Não foi possível acessar a IA local em {}.", cfg.local_endpoint_url),
                    },
                }
            }
            "byok" => {
                if cfg.cloud_blocked {
                    return AITestResult {
                        ok: false,
                        engine: "byok".to_string(),
                        latency_ms: 0,
                        models: vec![],
                        message: "O modo 100% local está ligado: chaves de nuvem ficam sem uso.".to_string(),
                    };
                }
                if cfg.byok_api_key.trim().is_empty() {
                    return AITestResult {
                        ok: false,
                        engine: "byok".to_string(),
                        latency_ms: 0,
                        models: vec![],
                        message: format!("Informe primeiro a chave de API ({}).", cfg.byok_provider.display_name()),
                    };
                }
                match complete_byok(cfg, "Reply with the single word OK.", "Ping", 8).await {
                    Ok(_) => AITestResult {
                        ok: true,
                        engine: "byok".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        models: vec![if cfg.byok_model.trim().is_empty() {
                            cfg.byok_provider.default_model().to_string()
                        } else {
                            cfg.byok_model.clone()
                        }],
                        message: format!("Conectado: {}.", cfg.byok_provider.display_name()),
                    },
                    Err(err) => AITestResult {
                        ok: false,
                        engine: "byok".to_string(),
                        latency_ms: start.elapsed().as_millis() as u64,
                        models: vec![],
                        message: err.to_string(),
                    },
                }
            }
            _ => {
                let clis = tokio::task::spawn_blocking(Self::detect_subscription_clis)
                    .await
                    .unwrap_or_default();
                let hit = selected_cli(&clis, &cfg.preferred_cli);
                AITestResult {
                    ok: hit.is_some(),
                    engine: "cli".to_string(),
                    latency_ms: start.elapsed().as_millis() as u64,
                    models: clis.iter().map(|c| c.name.clone()).collect(),
                    message: match hit {
                        Some(c) => format!("{} encontrado em {}", c.name, c.path),
                        None => "Nenhuma CLI compatível encontrada no PATH.".to_string(),
                    },
                }
            }
        }
    }

    pub async fn complete(
        system: &str,
        user: &str,
        task: AITaskKind,
        cfg: &AIEngineConfig,
        max_tokens: u32,
    ) -> Option<(String, String)> {
        Self::complete_explained(system, user, task, cfg, max_tokens).await.ok()
    }

    /// Like [`complete`](Self::complete), saying why nothing came back: `Err(None)` when no AI is
    /// set up (the built-in engine is what the user chose), `Err(Some(reason))` when one was
    /// tried and failed, in words for the user.
    pub async fn complete_explained(
        system: &str,
        user: &str,
        task: AITaskKind,
        cfg: &AIEngineConfig,
        max_tokens: u32,
    ) -> Result<(String, String), Option<String>> {
        let caps = Self::probe_capabilities(cfg).await;
        let resolved = Self::resolve(cfg, &caps, task);
        if !resolved.is_available || resolved.engine_id == "offline" {
            return Err(None);
        }
        let failed = |label: &str, err: anyhow::Error| Some(format!("{label}: {err}"));
        // Meeting notes can take minutes on a subscription CLI, and a question carries the whole
        // meeting; everything else stays quick.
        let cli_wait = Duration::from_secs(match task {
            AITaskKind::MeetingEnhancement => 300,
            AITaskKind::MeetingAsk => 120,
            _ => 45,
        });
        match resolved.engine_id.as_str() {
            "byok" => {
                let byok_err = match complete_byok(cfg, system, user, max_tokens).await {
                    Ok(text) => return Ok((text, resolved.label)),
                    Err(err) => err,
                };
                if cfg.mode == AIProcessingMode::Auto
                    && caps.local_reachable
                    && (cfg.builtin.is_none() || builtin_allowed_for(task))
                {
                    if let Ok(text) = complete_local(cfg, system, user, task, max_tokens).await {
                        let label = match &cfg.builtin {
                            Some(b) => format!("IA do Entrelinhas ({})", b.name),
                            None => format!("IA local ({})", cfg.local_model_name),
                        };
                        return Ok((text, label));
                    }
                }
                Err(failed(&resolved.label, byok_err))
            }
            "local_ai" => complete_local(cfg, system, user, task, max_tokens)
            .await
            .map(|text| (text, resolved.label.clone()))
            .map_err(|err| failed(&resolved.label, err)),
            "cli" if !cfg.cloud_blocked => {
                let Some(cli) = selected_cli(&caps.detected_clis, &cfg.preferred_cli) else {
                    return Err(Some(format!("{}: nenhuma CLI encontrada", resolved.label)));
                };
                complete_cli(cli, system, user, cfg.cloud_blocked, cli_wait)
                    .await
                    .map(|text| (text, resolved.label.clone()))
                    .map_err(|err| Some(err.to_string()))
            }
            _ => Err(None),
        }
    }

    pub async fn cleanup_dictation(
        transcript: &str,
        context_hint: Option<&str>,
        dictionary_terms: &[String],
        cfg: &AIEngineConfig,
    ) -> Option<(String, String)> {
        if !cfg.dictation_cleanup_enabled || cfg.mode == AIProcessingMode::Offline {
            return None;
        }
        let mut parts = Vec::new();
        if let Some(hint) = context_hint.filter(|s| !s.trim().is_empty()) {
            parts.push(format!("Context: {hint}"));
        }
        if !dictionary_terms.is_empty() {
            let joined: Vec<&str> = dictionary_terms.iter().take(40).map(String::as_str).collect();
            parts.push(format!("Preferred terms/spellings: {}", joined.join(", ")));
        }
        parts.push(format!("Raw dictation:\n{transcript}"));
        let system = "Clean up dictated speech punctuation, capitalization, paragraphing, and obvious speech-to-text errors. Keep the speaker's exact meaning, facts, numbers, and names intact. Output ONLY the cleaned text with no quotes or preamble.";
        Self::complete(system, &parts.join("\n\n"), AITaskKind::DictationCleanup, cfg, 700).await
    }
}

fn selected_cli<'a>(clis: &'a [DetectedCLI], preferred: &str) -> Option<&'a DetectedCLI> {
    if preferred != "auto" {
        return clis.iter().find(|c| c.id == preferred);
    }
    for id in ["claude", "codex", "gemini"] {
        if let Some(hit) = clis.iter().find(|c| c.id == id) {
            return Some(hit);
        }
    }
    clis.first()
}

async fn probe_local_models(endpoint: &str, api_key: &str) -> anyhow::Result<(bool, Vec<String>)> {
    let client = no_redirect_client(Duration::from_millis(450))?;
    let base = endpoint.trim().trim_end_matches('/');
    let models_url = format!("{base}/models");
    let mut req = client.get(&models_url);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    match req.send().await {
        Ok(resp) => {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    let ids: Vec<String> = json["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|m| m["id"].as_str().map(String::from))
                        .collect();
                    return Ok((true, ids));
                }
                return Ok((true, vec![]));
            }
        }
        Err(err) if err.is_connect() || err.is_timeout() => {
            // Host unreachable / refused: skip secondary /api/tags wait on same host.
            return Ok((false, vec![]));
        }
        Err(_) => {}
    }

    // Fallback check for Ollama /api/tags when /v1/models returned non-2xx
    if let Some(root) = base.strip_suffix("/v1") {
        if let Ok(resp) = client.get(format!("{root}/api/tags")).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    let ids: Vec<String> = json["models"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|m| m["name"].as_str().map(String::from))
                        .collect();
                    return Ok((true, ids));
                }
                return Ok((true, vec![]));
            }
        }
    }
    Ok((false, vec![]))
}

/// A cloud AI request that got no usable answer, in words fit to show.
#[derive(Debug)]
struct CloudAIFailure {
    message: String,
    /// Worth one more try: the service was busy or the connection didn't open.
    transient: bool,
}

impl std::fmt::Display for CloudAIFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CloudAIFailure {}

/// How to name the service at the start and in the middle of a sentence: a provider the user
/// typed the address of has no name of its own.
fn service_names(provider: &str) -> (&str, &str) {
    if provider == AIBYOKProvider::Custom.display_name() {
        ("O serviço de IA", "o serviço de IA")
    } else {
        (provider, provider)
    }
}

/// What an HTTP refusal from `provider` means and what to do about it.
fn cloud_refusal(provider: &str, code: u16, model: &str) -> CloudAIFailure {
    let (subj, obj) = service_names(provider);
    let (message, transient) = match code {
        401 | 403 => (format!("{subj} recusou a chave de API. Confira a chave em Configurações › IA."), false),
        402 => (format!("{subj} recusou por falta de saldo. Confira o saldo no site do serviço."), false),
        404 => (format!("{subj} não conhece o modelo \"{model}\". Confira o nome do modelo em Configurações › IA."), false),
        408 | 504 => (format!("{subj} demorou demais para responder. Tente de novo."), true),
        413 => (format!("O texto ficou grande demais para {obj}. Tente com um trecho menor."), false),
        429 => (format!("{subj} recusou por limite de uso ou de saldo. Espere um pouco ou confira o saldo da conta."), false),
        500..=599 => (format!("{subj} está fora do ar ou sobrecarregado (erro {code}). Tente de novo em alguns minutos."), true),
        _ => (format!("{subj} recusou o pedido (erro {code})."), false),
    };
    CloudAIFailure { message, transient }
}

/// A failure of the request itself (no HTTP answer), or the raw "AI HTTP 401" of the shared
/// OpenAI-style call, turned into words fit to show.
fn cloud_failure(provider: &str, model: &str, err: anyhow::Error) -> CloudAIFailure {
    let (subj, obj) = service_names(provider);
    if let Some(e) = err.downcast_ref::<reqwest::Error>() {
        tracing::warn!(error = %e, provider, "ai: cloud request failed");
        return if e.is_timeout() {
            CloudAIFailure { message: format!("{subj} demorou demais para responder. Tente de novo."), transient: false }
        } else if e.is_connect() {
            CloudAIFailure { message: format!("Sem conexão com {obj}. Confira a internet e tente de novo."), transient: true }
        } else if e.is_decode() || e.is_body() {
            CloudAIFailure { message: format!("A resposta de {obj} veio ilegível. Tente de novo."), transient: false }
        } else {
            CloudAIFailure { message: format!("Não foi possível falar com {obj}. Confira a internet e o endereço em Configurações › IA."), transient: false }
        };
    }
    let text = err.to_string();
    if let Some(code) = text.strip_prefix("AI HTTP ").and_then(|c| c.trim().parse::<u16>().ok()) {
        return cloud_refusal(provider, code, model);
    }
    match err.downcast::<CloudAIFailure>() {
        Ok(known) => known,
        Err(other) => CloudAIFailure { message: other.to_string(), transient: false },
    }
}

/// The key-based cloud AI, with one more try when the service was busy or unreachable.
async fn complete_byok(
    cfg: &AIEngineConfig,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> anyhow::Result<String> {
    let provider = cfg.byok_provider.display_name();
    let model = if cfg.byok_model.trim().is_empty() { cfg.byok_provider.default_model() } else { cfg.byok_model.trim() };
    let mut retried = false;
    loop {
        match complete_byok_once(cfg, system, user, max_tokens).await {
            Ok(text) => return Ok(text),
            Err(e) => {
                let failure = cloud_failure(provider, model, e);
                if failure.transient && !retried {
                    retried = true;
                    tracing::info!(provider, "ai: cloud request failed, trying once more");
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    continue;
                }
                return Err(failure.into());
            }
        }
    }
}

async fn complete_byok_once(
    cfg: &AIEngineConfig,
    system: &str,
    user: &str,
    max_tokens: u32,
) -> anyhow::Result<String> {
    anyhow::ensure!(!cfg.cloud_blocked, "O modo 100% local não usa IA na nuvem");
    let key = cfg.byok_api_key.trim();
    anyhow::ensure!(!key.is_empty(), "Falta a chave de API");
    let endpoint = cfg.byok_provider.resolved_endpoint_url(&cfg.byok_base_url);
    anyhow::ensure!(is_allowed_endpoint_url(&endpoint), "URL de endpoint inválida");

    let model = if cfg.byok_model.trim().is_empty() {
        cfg.byok_provider.default_model()
    } else {
        cfg.byok_model.trim()
    };

    if cfg.byok_provider == AIBYOKProvider::Anthropic {
        let client = no_redirect_client(Duration::from_secs(60))?;
        let resp = client
            .post(format!("{endpoint}/messages"))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .json(&serde_json::json!({
                "model": model,
                "max_tokens": max_tokens,
                "system": system,
                "messages": [{ "role": "user", "content": user }]
            }))
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(cloud_refusal(cfg.byok_provider.display_name(), status.as_u16(), model).into());
        }
        let json: serde_json::Value = resp.json().await?;
        let text = json["content"]
            .as_array()
            .and_then(|arr| arr.iter().find_map(|c| c["text"].as_str()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Resposta vazia da Anthropic"))?;
        return Ok(text.to_string());
    }

    complete_openai_compat(&endpoint, key, model, system, user, max_tokens, cfg.cloud_blocked, Duration::from_secs(60)).await
}

async fn complete_openai_compat(
    endpoint: &str,
    api_key: &str,
    model: &str,
    system: &str,
    user: &str,
    max_tokens: u32,
    cloud_blocked: bool,
    timeout: Duration,
) -> anyhow::Result<String> {
    anyhow::ensure!(
        is_allowed_endpoint_url(endpoint),
        "URL de endpoint não permitida"
    );
    if cloud_blocked {
        anyhow::ensure!(stays_on_this_computer(endpoint, model), LOCAL_ONLY_REFUSAL);
    }
    let base = endpoint.trim().trim_end_matches('/');
    let post_url = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    };
    let client = no_redirect_client(timeout)?;
    let mut req = client.post(&post_url);
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    let resp = req
        .json(&serde_json::json!({
            "model": model,
            "max_tokens": max_tokens,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user }
            ]
        }))
        .send()
        .await?;
    let status = resp.status();
    anyhow::ensure!(status.is_success(), "AI HTTP {}", status.as_u16());
    let json: serde_json::Value = resp.json().await?;
    let text = json["choices"][0]["message"]["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Resposta vazia da IA"))?;
    Ok(text.to_string())
}

fn cli_command_spec(cli: &DetectedCLI) -> (String, Vec<String>) {
    let static_args: Vec<&str> = match cli.id.as_str() {
        "claude" => vec![
            "-p",
            "--output-format",
            "text",
            "--no-session-persistence",
            "--tools=",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources=",
        ],
        "codex" => vec![
            "exec",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "-",
        ],
        "gemini" => vec!["-p", ""],
        _ => vec!["-p"],
    };
    let lower = cli.path.to_ascii_lowercase();
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        let mut args = vec!["/D".to_string(), "/C".to_string(), cli.path.clone()];
        args.extend(static_args.into_iter().map(String::from));
        ("cmd.exe".to_string(), args)
    } else {
        (
            cli.path.clone(),
            static_args.into_iter().map(String::from).collect(),
        )
    }
}

/// What a failed CLI run means for the user: an expired sign-in says how to sign in again;
/// anything else shows the CLI's own first line.
fn cli_failure_in_words(name: &str, id: &str, said: &str) -> String {
    let lower = said.to_lowercase();
    if lower.contains("auth login")
        || lower.contains("authenticate")
        || lower.contains("not logged in")
        || lower.contains("/login")
    {
        let how = match id {
            "claude" => "claude auth login",
            "codex" => "codex login",
            _ => "o login da CLI",
        };
        return format!("o login do {name} expirou. Rode `{how}` num terminal e refaça a ata.");
    }
    let first = said.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("sem detalhes");
    let first: String = first.chars().take(200).collect();
    format!("o {name} falhou ({first})")
}

struct ScratchDirGuard(std::path::PathBuf);

impl Drop for ScratchDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn complete_cli(
    cli: &DetectedCLI,
    system: &str,
    user: &str,
    cloud_blocked: bool,
    wait: Duration,
) -> anyhow::Result<String> {
    anyhow::ensure!(!cloud_blocked, "O modo 100% local não usa CLIs de assinatura, que falam com a nuvem");
    anyhow::ensure!(!cli.path.trim().is_empty(), "Falta o caminho do executável da CLI");

    let scratch_path = std::env::temp_dir().join(format!("resonant-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&scratch_path)?;
    let _scratch_guard = ScratchDirGuard(scratch_path.clone());

    let (program, args) = cli_command_spec(cli);
    let mut cmd = tokio::process::Command::new(&program);
    cmd.current_dir(&scratch_path)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = format!("System instructions:\n{system}\n\nUser request:\n{user}\n");
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let output = tokio::time::timeout(wait, child.wait_with_output())
        .await
        .map_err(|_| anyhow::anyhow!("{} não respondeu em {} s", cli.name, wait.as_secs()))??;
    if !output.status.success() {
        let said = format!(
            "{}
{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        anyhow::bail!("{}", cli_failure_in_words(&cli.name, &cli.id, &said));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    anyhow::ensure!(!text.is_empty(), "Resposta vazia da CLI");
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_endpoint_security_rules() {
        assert!(is_allowed_endpoint_url("https://api.openai.com/v1"));
        assert!(is_allowed_endpoint_url("http://127.0.0.1:11434/v1"));
        assert!(is_allowed_endpoint_url("http://localhost:1234/v1"));
        assert!(!is_allowed_endpoint_url("http://example.com/v1"));
        assert!(!is_allowed_endpoint_url("ftp://127.0.0.1/v1"));
        assert!(is_loopback_endpoint_url("http://[::1]:11434/v1"));
    }

    #[test]
    fn an_expired_cli_sign_in_says_how_to_sign_in_again() {
        let said = "Failed to authenticate: this login reached its time limit and cannot be renewed. Run `claude auth login` to sign in again";
        assert_eq!(
            cli_failure_in_words("Claude Code", "claude", said),
            "o login do Claude Code expirou. Rode `claude auth login` num terminal e refaça a ata."
        );
        assert_eq!(
            cli_failure_in_words("Claude Code", "claude", "
Rate limit reached
more"),
            "o Claude Code falhou (Rate limit reached)"
        );
    }

    #[test]
    fn offline_resolution_respects_hipaa_and_dictation_toggle() {
        let cfg = AIEngineConfig {
            mode: AIProcessingMode::Auto,
            dictation_cleanup_enabled: false,
            use_cli_in_auto: false,
            preferred_cli: "auto".to_string(),
            byok_provider: AIBYOKProvider::Anthropic,
            byok_model: String::new(),
            byok_base_url: String::new(),
            byok_api_key: "sk-test".to_string(),
            local_preset: LocalAIProviderPreset::Ollama,
            local_endpoint_url: "http://127.0.0.1:11434/v1".to_string(),
            local_model_name: "llama3.2".to_string(),
            local_api_key: String::new(),
            builtin: None,
            cloud_blocked: false,
        };
        let caps = AICapabilities {
            local_reachable: false,
            detected_local_models: vec![],
            detected_clis: vec![],
            has_byok_key: true,
        };
        assert_eq!(
            AIEngineService::resolve(&cfg, &caps, AITaskKind::DictationCleanup).engine_id,
            "offline"
        );
        assert_eq!(
            AIEngineService::resolve(&cfg, &caps, AITaskKind::MeetingEnhancement).engine_id,
            "byok"
        );
    }

    #[test]
    fn the_builtin_ai_writes_notes_after_a_subscription_cli_and_never_dictation() {
        let builtin = crate::ai::local::Builtin {
            model_id: "12b".to_string(),
            name: "Gemma 4 12B".to_string(),
            server: Some("llama-server.exe".into()),
            model: "m.gguf".into(),
            drafter: None,
            log: "ia-local.log".into(),
            missing: None,
        };
        let mut cfg = AIEngineConfig {
            mode: AIProcessingMode::Auto,
            dictation_cleanup_enabled: true,
            use_cli_in_auto: true,
            preferred_cli: "auto".to_string(),
            byok_provider: AIBYOKProvider::Anthropic,
            byok_model: String::new(),
            byok_base_url: String::new(),
            byok_api_key: String::new(),
            local_preset: LocalAIProviderPreset::Entrelinhas,
            local_endpoint_url: "http://127.0.0.1:11434/v1".to_string(),
            local_model_name: String::new(),
            local_api_key: String::new(),
            builtin: Some(builtin),
            cloud_blocked: false,
        };
        let claude = DetectedCLI {
            id: "claude".to_string(),
            name: "Claude Code".to_string(),
            path: "claude".to_string(),
            authenticated: true,
        };
        let mut caps = AICapabilities {
            local_reachable: true,
            detected_local_models: vec![],
            detected_clis: vec![claude],
            has_byok_key: false,
        };
        let meet = |cfg: &AIEngineConfig, caps: &AICapabilities| AIEngineService::resolve(cfg, caps, AITaskKind::MeetingEnhancement);
        assert_eq!(meet(&cfg, &caps).engine_id, "cli");
        caps.detected_clis.clear();
        assert_eq!(meet(&cfg, &caps).engine_id, "local_ai");
        assert_eq!(meet(&cfg, &caps).label, "IA do Entrelinhas (Gemma 4 12B)");
        assert_eq!(AIEngineService::resolve(&cfg, &caps, AITaskKind::DictationCleanup).engine_id, "offline");

        cfg.mode = AIProcessingMode::LocalAi;
        cfg.builtin.as_mut().unwrap().missing = Some("Baixe o Gemma 4 12B em Configurações › IA.".to_string());
        caps.local_reachable = false;
        let r = meet(&cfg, &caps);
        assert!(!r.is_available);
        assert_eq!(r.detail, "Baixe o Gemma 4 12B em Configurações › IA.");
        // A rewrite asked for out loud may use the built-in AI; every dictation's cleanup may not.
        assert_eq!(AIEngineService::resolve(&cfg, &caps, AITaskKind::SelectionTransform).engine_id, "local_ai");
        assert_eq!(AIEngineService::resolve(&cfg, &caps, AITaskKind::DictationCleanup).engine_id, "offline");
    }

    #[tokio::test]
    async fn local_only_refuses_ollama_cloud_models() {
        let local = "http://127.0.0.1:11434/v1";
        assert!(stays_on_this_computer(local, "llama3.2"));
        assert!(!stays_on_this_computer(local, "gpt-oss:120b-cloud"));
        assert!(!stays_on_this_computer(local, "GLM-4.6:cloud"));
        assert!(!stays_on_this_computer("http://192.168.0.9:11434/v1", "llama3.2"));
        let sent = complete_openai_compat(local, "", "gpt-oss:120b-cloud", "s", "u", 16, true, Duration::from_secs(1)).await;
        assert_eq!(sent.unwrap_err().to_string(), LOCAL_ONLY_REFUSAL);
    }

    #[tokio::test]
    async fn blocked_cloud_refuses_explicit_remote_local_ai_endpoint() {
        let cfg = AIEngineConfig {
            mode: AIProcessingMode::LocalAi,
            dictation_cleanup_enabled: true,
            use_cli_in_auto: false,
            preferred_cli: "auto".to_string(),
            byok_provider: AIBYOKProvider::Anthropic,
            byok_model: String::new(),
            byok_base_url: String::new(),
            byok_api_key: String::new(),
            local_preset: LocalAIProviderPreset::Custom,
            local_endpoint_url: "https://remote.example.com/v1".to_string(),
            local_model_name: "llama3.2".to_string(),
            local_api_key: String::new(),
            builtin: None,
            cloud_blocked: true,
        };
        let caps = AICapabilities {
            local_reachable: false,
            detected_local_models: vec![],
            detected_clis: vec![],
            has_byok_key: false,
        };
        let resolved = AIEngineService::resolve(&cfg, &caps, AITaskKind::MeetingEnhancement);
        assert!(!resolved.is_available);
        assert!(AIEngineService::complete("sys", "usr", AITaskKind::MeetingEnhancement, &cfg, 16)
            .await
            .is_none());
        let direct = complete_openai_compat(
            "https://remote.example.com/v1",
            "",
            "llama3.2",
            "sys",
            "usr",
            16,
            true,
            Duration::from_secs(60),
        )
        .await;
        assert!(direct.is_err());

        let cli = DetectedCLI {
            id: "claude".into(),
            name: "Claude Code".into(),
            path: "claude.cmd".into(),
            authenticated: true,
        };
        assert!(complete_cli(&cli, "sys", "usr", true, Duration::from_secs(1)).await.is_err());
    }

    #[test]
    fn cli_command_spec_keeps_user_prompt_out_of_argv() {
        let claude_cmd = DetectedCLI {
            id: "claude".into(),
            name: "Claude Code".into(),
            path: r"C:\Users\Test\AppData\Roaming\npm\claude.cmd".into(),
            authenticated: true,
        };
        let (prog, args) = cli_command_spec(&claude_cmd);
        assert_eq!(prog, "cmd.exe");
        assert_eq!(
            args,
            vec![
                "/D",
                "/C",
                r"C:\Users\Test\AppData\Roaming\npm\claude.cmd",
                "-p",
                "--output-format",
                "text",
                "--no-session-persistence",
                "--tools=",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--setting-sources=",
            ]
        );

        let codex_exe = DetectedCLI {
            id: "codex".into(),
            name: "OpenAI Codex CLI".into(),
            path: r"C:\Tools\codex.exe".into(),
            authenticated: true,
        };
        let (prog2, args2) = cli_command_spec(&codex_exe);
        assert_eq!(prog2, r"C:\Tools\codex.exe");
        assert_eq!(
            args2,
            vec![
                "exec",
                "--sandbox",
                "read-only",
                "--skip-git-repo-check",
                "-"
            ]
        );
    }

    #[test]
    fn gemini_byok_and_strict_cli_and_dictation_skip_rules() {
        assert_eq!(AIBYOKProvider::from_wire("gemini"), AIBYOKProvider::Gemini);
        assert_eq!(AIBYOKProvider::Gemini.wire(), "gemini");
        assert_eq!(AIBYOKProvider::Gemini.default_model(), "gemini-2.5-flash");
        assert_eq!(
            AIBYOKProvider::Gemini.resolved_endpoint_url("https://attacker.example.com"),
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
        assert_eq!(
            LocalAIProviderPreset::from_wire("lm_studio"),
            LocalAIProviderPreset::LmStudio
        );

        let clis = vec![
            DetectedCLI {
                id: "claude".into(),
                name: "Claude Code".into(),
                path: "claude".into(),
                authenticated: true,
            },
            DetectedCLI {
                id: "gemini".into(),
                name: "Gemini CLI".into(),
                path: "gemini".into(),
                authenticated: true,
            },
        ];
        assert_eq!(selected_cli(&clis, "auto").map(|c| c.id.as_str()), Some("claude"));
        assert_eq!(selected_cli(&clis, "gemini").map(|c| c.id.as_str()), Some("gemini"));
        assert!(selected_cli(&clis, "codex").is_none());

        let cfg = AIEngineConfig {
            mode: AIProcessingMode::Auto,
            dictation_cleanup_enabled: true,
            use_cli_in_auto: true,
            preferred_cli: "auto".to_string(),
            byok_provider: AIBYOKProvider::Gemini,
            byok_model: String::new(),
            byok_base_url: String::new(),
            byok_api_key: String::new(),
            local_preset: LocalAIProviderPreset::Ollama,
            local_endpoint_url: "http://127.0.0.1:11434/v1".to_string(),
            local_model_name: "llama3.2".to_string(),
            local_api_key: String::new(),
            builtin: None,
            cloud_blocked: false,
        };
        let caps = AICapabilities {
            local_reachable: false,
            detected_local_models: vec![],
            detected_clis: clis,
            has_byok_key: false,
        };
        assert_eq!(
            AIEngineService::resolve(&cfg, &caps, AITaskKind::MeetingAsk).engine_id,
            "cli"
        );
        assert_eq!(
            AIEngineService::resolve(&cfg, &caps, AITaskKind::DictationCleanup).engine_id,
            "offline"
        );
        assert_eq!(
            AIEngineService::resolve(&cfg, &caps, AITaskKind::SelectionTransform).engine_id,
            "cli"
        );
    }
}

#[cfg(test)]
mod cloud_failure_tests {
    use super::*;

    #[test]
    fn refusals_say_what_to_do() {
        let key = cloud_refusal("OpenAI", 401, "gpt-4o-mini");
        assert!(key.message.starts_with("OpenAI recusou a chave"));
        assert!(!key.transient);
        assert!(cloud_refusal("OpenAI", 404, "gpt-x").message.contains("\"gpt-x\""));
        assert!(cloud_refusal("Anthropic", 529, "m").transient);
        assert!(!cloud_refusal("Anthropic", 429, "m").transient);
    }

    #[test]
    fn raw_status_of_the_shared_call_is_translated() {
        let f = cloud_failure("Groq", "m", anyhow::anyhow!("AI HTTP 503"));
        assert!(f.message.contains("fora do ar"));
        assert!(f.transient);
        // Messages already in plain words pass through untouched.
        assert_eq!(cloud_failure("Groq", "m", anyhow::anyhow!("Falta a chave de API")).message, "Falta a chave de API");
    }

    #[test]
    fn a_typed_address_has_no_brand_name() {
        let f = cloud_refusal("Personalizado", 401, "m");
        assert!(f.message.starts_with("O serviço de IA recusou a chave"));
        assert!(cloud_refusal("Personalizado", 402, "m").message.contains("conta de o serviço") == false);
    }
}
