//! Soniox real-time speech recognition and translation over one WebSocket
//! (docs.soniox.com/stt/api-reference/websocket-api): a JSON config, then raw 16 kHz mono PCM
//! as binary frames; responses stream back as the audio is heard, provisional words first. An
//! empty text frame ends the stream; Soniox answers `finished` and closes. Ported from the old
//! Entrelinhas (C#) `Soniox.cs`.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};
use tracing::{debug, warn};

pub const URL: &str = "wss://stt-rt.soniox.com/transcribe-websocket";
pub const MODEL: &str = "stt-rt-v6";
pub const SAMPLE_RATE: u32 = 16_000;

/// One piece of what Soniox heard: a word or part of one, in the spoken language (status
/// "original", or "none" when not translated) or translated ("translation", no timings).
/// `<end>` marks where Soniox decided a stretch of speech ended; `<fin>` answers a finalize.
#[derive(Debug, Clone, PartialEq)]
pub struct SonioxToken {
    pub text: String,
    pub is_final: bool,
    pub status: String,
    pub language: Option<String>,
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    /// Who spoke ("1", "2"…), when the stream separates speakers.
    pub speaker: Option<String>,
}

impl SonioxToken {
    pub fn is_end(&self) -> bool {
        self.text == "<end>"
    }
    pub fn is_mark(&self) -> bool {
        self.text == "<end>" || self.text == "<fin>"
    }
    pub fn is_translation(&self) -> bool {
        self.status == "translation"
    }
}

/// A response: the tokens that just became final (sent once, never change) and every token
/// still provisional (each response replaces the last one's).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SonioxUpdate {
    pub final_tokens: Vec<SonioxToken>,
    pub pending: Vec<SonioxToken>,
}

/// Why the stream broke: `kind` is Soniox's error_type ("unauthenticated", "limit_exceeded"…)
/// or "network" / "closed".
#[derive(Debug, Clone, PartialEq)]
pub struct SonioxError {
    pub kind: String,
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for SonioxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kind.as_str() {
            "unauthenticated" => write!(f, "O Soniox recusou a chave. Confira a chave em Configurações › Ao vivo."),
            "limit_exceeded" | "payment_required" => write!(f, "O Soniox recusou por limite ou saldo da conta. Confira o saldo no painel do Soniox."),
            "timeout" => write!(f, "O Soniox não respondeu a tempo. Confira a internet e tente de novo."),
            "network" => write!(f, "A conexão com o Soniox caiu. Confira a internet e tente de novo."),
            "closed" => write!(f, "O Soniox fechou a conexão. Tente de novo."),
            "too_many_requests" | "rate_limited" => write!(f, "O Soniox recebeu pedidos demais desta conta. Espere um pouco e tente de novo."),
            "unavailable" | "internal" | "service_unavailable" | "internal_error" => {
                write!(f, "O Soniox está fora do ar no momento. Tente de novo em alguns minutos.")
            }
            _ if self.code >= 500 => write!(f, "O Soniox está com problema no momento (erro {}). Tente de novo em alguns minutos.", self.code),
            _ => write!(f, "O Soniox recusou o pedido (erro {} {}).", self.code, self.kind),
        }
    }
}

impl std::error::Error for SonioxError {}

#[derive(Debug, Clone, Default)]
pub struct SonioxConfig {
    pub key: String,
    /// A translation code ("pt", "en"…) turns on one-way translation into it; None transcribes only.
    pub target: Option<String>,
    /// The languages likely to be spoken.
    pub hints: Vec<String>,
    /// Tells the speakers apart (each token gets a `speaker`).
    pub speakers: bool,
}

/// Builds the first message Soniox expects.
pub fn config_message(config: &SonioxConfig) -> Value {
    let mut msg = json!({
        "model": MODEL,
        "audio_format": "pcm_s16le",
        "sample_rate": SAMPLE_RATE,
        "num_channels": 1,
        "enable_language_identification": true,
        "enable_endpoint_detection": true,
        "client_reference_id": "entrelinhas-windows",
    });
    if !config.hints.is_empty() {
        msg["language_hints"] = json!(config.hints);
    }
    if config.speakers {
        msg["enable_speaker_diarization"] = json!(true);
    }
    if let Some(target) = &config.target {
        msg["translation"] = json!({ "type": "one_way", "target_language": target });
    }
    msg
}

/// What one text frame from Soniox says.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Update(SonioxUpdate),
    Finished,
    Error(SonioxError),
    Nothing,
}

/// Reads one response. A frame may carry tokens and `finished` together: tokens come first.
pub fn parse_response(text: &str) -> Vec<Parsed> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return vec![Parsed::Nothing];
    };
    if root.get("type").and_then(Value::as_str) == Some("pong") {
        return vec![Parsed::Nothing];
    }
    if let Some(code) = root.get("error_code").and_then(Value::as_i64) {
        return vec![Parsed::Error(SonioxError {
            kind: root.get("error_type").and_then(Value::as_str).unwrap_or("").to_string(),
            code,
            message: root.get("error_message").and_then(Value::as_str).unwrap_or("").to_string(),
        })];
    }
    let mut out = Vec::new();
    if let Some(tokens) = root.get("tokens").and_then(Value::as_array) {
        if !tokens.is_empty() {
            let mut update = SonioxUpdate::default();
            for t in tokens {
                let token = SonioxToken {
                    text: t.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
                    is_final: t.get("is_final").and_then(Value::as_bool).unwrap_or(false),
                    status: t
                        .get("translation_status")
                        .and_then(Value::as_str)
                        .unwrap_or("none")
                        .to_string(),
                    language: t.get("language").and_then(Value::as_str).map(str::to_string),
                    start_ms: t.get("start_ms").and_then(Value::as_i64),
                    end_ms: t.get("end_ms").and_then(Value::as_i64),
                    speaker: t.get("speaker").and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string()))),
                };
                if token.is_final {
                    update.final_tokens.push(token);
                } else {
                    update.pending.push(token);
                }
            }
            out.push(Parsed::Update(update));
        }
    }
    if root.get("finished").and_then(Value::as_bool) == Some(true) {
        out.push(Parsed::Finished);
    }
    if out.is_empty() {
        out.push(Parsed::Nothing);
    }
    out
}

/// Streams `audio` (16 kHz mono samples) to Soniox until the channel closes, calling
/// `on_update` for every response with tokens. Returns when Soniox says `finished` after the
/// audio ends, or with the error that broke the stream.
pub async fn run(
    config: SonioxConfig,
    mut audio: mpsc::Receiver<Vec<i16>>,
    mut on_update: impl FnMut(SonioxUpdate) + Send,
) -> Result<()> {
    let mut request = URL.into_client_request().context("endereço do Soniox")?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", config.key.trim())).context("chave do Soniox")?,
    );
    // On a bad network a connection can hang half-open for minutes: give up and say so.
    let (ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
        .await
        .map_err(|_| timed_out("connect"))?
        .map_err(|e| connect_error(&e))?;
    let (mut tx, mut rx) = ws.split();
    send(&mut tx, Message::Text(config_message(&config).to_string().into())).await?;
    debug!("soniox: connected");

    let mut last_send = Instant::now();
    let mut ping_id = 0u64;
    let mut audio_open = true;
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    // Once the audio has ended, how long to wait for `finished`.
    let mut finish_deadline: Option<tokio::time::Instant> = None;

    loop {
        tokio::select! {
            chunk = audio.recv(), if audio_open => {
                match chunk {
                    Some(samples) => {
                        let mut bytes = Vec::with_capacity(samples.len() * 2);
                        for s in samples {
                            bytes.extend_from_slice(&s.to_le_bytes());
                        }
                        send(&mut tx, Message::Binary(bytes.into())).await?;
                        last_send = Instant::now();
                    }
                    None => {
                        audio_open = false;
                        // An empty text frame: no more audio.
                        let _ = tx.send(Message::Text(String::new().into())).await;
                        finish_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                    }
                }
            }
            msg = rx.next() => {
                let Some(msg) = msg else { return Err(closed(audio_open)) };
                let msg = msg.map_err(|e| network(&e))?;
                match msg {
                    Message::Text(text) => {
                        for parsed in parse_response(text.as_str()) {
                            match parsed {
                                Parsed::Update(u) => on_update(u),
                                Parsed::Finished => return Ok(()),
                                Parsed::Error(e) => return Err(e.into()),
                                Parsed::Nothing => {}
                            }
                        }
                    }
                    Message::Close(_) => return Err(closed(audio_open)),
                    _ => {}
                }
            }
            _ = ticker.tick() => {
                if let Some(deadline) = finish_deadline {
                    if tokio::time::Instant::now() >= deadline {
                        return Ok(());
                    }
                }
                // Soniox drops a stream that hears nothing for 20 s; a ping every 5 s of quiet keeps it.
                if audio_open && last_send.elapsed() >= Duration::from_secs(5) {
                    ping_id += 1;
                    let ping = json!({ "type": "ping", "id": ping_id }).to_string();
                    send(&mut tx, Message::Text(ping.into())).await?;
                    last_send = Instant::now();
                }
            }
        }
    }
}

/// How long to wait for the connection to open, and for one message to leave.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Sends one message, giving up when the connection stopped taking data.
async fn send<S>(tx: &mut S, msg: Message) -> Result<()>
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    match tokio::time::timeout(SEND_TIMEOUT, tx.send(msg)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(network(&e)),
        Err(_) => Err(timed_out("send")),
    }
}

/// The connection broke. The technical reason goes to the log; the user gets plain words.
fn network(cause: &dyn std::fmt::Display) -> anyhow::Error {
    warn!(error = %cause, "soniox: connection failed");
    SonioxError { kind: "network".into(), code: 0, message: cause.to_string() }.into()
}

fn timed_out(step: &str) -> anyhow::Error {
    warn!(step, "soniox: timed out");
    SonioxError { kind: "timeout".into(), code: 0, message: String::new() }.into()
}

fn closed(audio_open: bool) -> anyhow::Error {
    if audio_open {
        SonioxError { kind: "closed".into(), code: 0, message: String::new() }.into()
    } else {
        // Closing after we said we were done is the normal end.
        anyhow!("fim")
    }
}

fn connect_error(e: &tokio_tungstenite::tungstenite::Error) -> anyhow::Error {
    use tokio_tungstenite::tungstenite::Error as E;
    if let E::Http(resp) = e {
        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return SonioxError { kind: "unauthenticated".into(), code: resp.status().as_u16() as i64, message: String::new() }.into();
        }
    }
    network(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_has_translation_and_hints() {
        let c = config_message(&SonioxConfig {
            key: "k".into(),
            target: Some("pt".into()),
            hints: vec!["en".into(), "es".into()],
            speakers: false,
        });
        assert_eq!(c["model"], MODEL);
        assert_eq!(c["translation"]["target_language"], "pt");
        assert_eq!(c["language_hints"][1], "es");
        assert!(c.get("api_key").is_none());
    }

    #[test]
    fn parses_tokens_and_finished() {
        let text = r#"{"tokens":[{"text":"Hello","is_final":true,"translation_status":"original","language":"en","start_ms":10,"end_ms":200},
            {"text":"Olá","is_final":true,"translation_status":"translation"},
            {"text":" wor","is_final":false,"translation_status":"original"}],"finished":true}"#;
        let parsed = parse_response(text);
        assert_eq!(parsed.len(), 2);
        let Parsed::Update(u) = &parsed[0] else { panic!() };
        assert_eq!(u.final_tokens.len(), 2);
        assert_eq!(u.pending.len(), 1);
        assert!(u.final_tokens[1].is_translation());
        assert_eq!(u.final_tokens[0].end_ms, Some(200));
        assert_eq!(parsed[1], Parsed::Finished);
    }

    #[test]
    fn parses_errors() {
        let parsed = parse_response(r#"{"error_code":401,"error_type":"unauthenticated","error_message":"bad key"}"#);
        let Parsed::Error(e) = &parsed[0] else { panic!() };
        assert_eq!(e.kind, "unauthenticated");
        assert!(e.to_string().contains("chave"));
    }
}
