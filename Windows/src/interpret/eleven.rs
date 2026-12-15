//! ElevenLabs' voices for what the room hears: the account's own list (theirs, the library's, a
//! clone), in any language. One request a sentence; the audio streams back as raw 24 kHz 16-bit
//! mono PCM. Measured from Brazil: first sound about 0.3 s after the text is sent
//! (eleven_v4_turbo). The text of each sentence goes to ElevenLabs, which keeps it in the
//! account's history. Ported from the old Entrelinhas `Eleven.cs`.

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};

pub const PREFIX: &str = "eleven:";
pub const MODEL: &str = "eleven_v4_turbo";
pub const RATE: u32 = 24_000;
const BASE: &str = "https://api.elevenlabs.io";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    /// With the prefix: "eleven:<voice_id>".
    pub id: String,
    pub name: String,
    pub tags: String,
    /// The language it was made for ("en" when the account doesn't say).
    pub language: String,
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap_or_default()
}

/// No answer at all. The technical reason goes to the log.
fn unreachable_service(e: &reqwest::Error) -> anyhow::Error {
    tracing::warn!(error = %e, "eleven: request failed");
    if e.is_timeout() {
        anyhow!("A ElevenLabs não respondeu a tempo. Confira a internet e tente de novo.")
    } else {
        anyhow!("Sem conexão com a ElevenLabs. Confira a internet e tente de novo.")
    }
}

/// Why ElevenLabs said no, with what to do about it. `body` is its JSON reply: the reason is
/// in `detail.status` ("quota_exceeded", "invalid_api_key", "voice_not_found"…).
pub fn refusal(code: u16, body: &str) -> String {
    let reason = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|j| j.get("detail").and_then(|d| d.get("status")).and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default();
    tracing::warn!(code, reason = %reason, "eleven: refused");
    match (code, reason.as_str()) {
        (_, "quota_exceeded") | (402, _) => {
            "A conta da ElevenLabs está sem créditos. Confira o plano no site da ElevenLabs.".into()
        }
        (_, "voice_not_found") | (404, _) => {
            "A ElevenLabs não achou a voz escolhida. Escolha outra voz em Configurações › Ao vivo.".into()
        }
        (_, "invalid_api_key") | (401 | 403, _) => {
            "A ElevenLabs recusou a chave. Confira a chave em Configurações › Ao vivo.".into()
        }
        (429, _) => "A ElevenLabs recebeu pedidos demais desta conta. Espere um pouco e tente de novo.".into(),
        (500..=599, _) => "A ElevenLabs está fora do ar no momento. Tente de novo em alguns minutos.".into(),
        _ => format!("A ElevenLabs recusou o pedido (erro {code})."),
    }
}

/// The `/v2/voices` reply as choices: "George - Warm, Captivating Storyteller" is George, and
/// what the account says of it (accent, a clone) are its tags.
pub fn parse_voices(json: &Value) -> Vec<Voice> {
    let Some(all) = json.get("voices").and_then(Value::as_array) else { return vec![] };
    all.iter()
        .filter_map(|v| {
            let id = v.get("voice_id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
            let name = v.get("name").and_then(Value::as_str).unwrap_or(id);
            let name = name.split(" - ").next().unwrap_or(name).trim().to_string();
            let labels = v.get("labels");
            let label = |k: &str| labels.and_then(|l| l.get(k)).and_then(Value::as_str).filter(|s| !s.is_empty());
            let mut tags = vec!["ElevenLabs".to_string()];
            if let Some(accent) = label("accent") {
                tags.push(accent.to_string());
            }
            if v.get("category").and_then(Value::as_str) == Some("cloned") {
                tags.push("clone".into());
            }
            let language = super::press::key(label("language").unwrap_or("en")).to_string();
            Some(Voice { id: format!("{PREFIX}{id}"), name, tags: tags.join(" · "), language })
        })
        .collect()
}

/// The account's voices. Fails when the key is refused or the network fails.
pub async fn voices(key: &str) -> Result<Vec<Voice>> {
    let res = client()
        .get(format!("{BASE}/v2/voices?page_size=100"))
        .header("xi-api-key", key.trim())
        .send()
        .await
        .map_err(|e| unreachable_service(&e))?;
    if !res.status().is_success() {
        let code = res.status().as_u16();
        bail!(refusal(code, &res.text().await.unwrap_or_default()));
    }
    let json: Value = res.json().await.map_err(|e| anyhow!("Resposta da ElevenLabs ilegível ({e})"))?;
    Ok(parse_voices(&json))
}

pub fn body(text: &str, language: &str) -> Value {
    json!({ "text": text, "model_id": MODEL, "language_code": super::press::key(language) })
}

/// `text` spoken by voice `id` (with or without the prefix) in `language`: 24 kHz PCM as it
/// arrives, whole samples each time. Returns how many samples were given.
pub async fn speak(
    key: &str,
    id: &str,
    text: &str,
    language: &str,
    mut on_pcm: impl FnMut(Vec<i16>),
) -> Result<usize> {
    let id = id.strip_prefix(PREFIX).unwrap_or(id);
    let mut url = url::Url::parse(BASE)?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("url"))?
        .extend(["v1", "text-to-speech", id, "stream"]);
    url.set_query(Some("output_format=pcm_24000"));
    let started = std::time::Instant::now();
    let res = client()
        .post(url)
        .header("xi-api-key", key.trim())
        .json(&body(text, language))
        .send()
        .await
        .map_err(|e| unreachable_service(&e))?;
    if !res.status().is_success() {
        let code = res.status().as_u16();
        bail!(refusal(code, &res.text().await.unwrap_or_default()));
    }
    let mut stream = res.bytes_stream();
    let mut odd: Option<u8> = None;
    let mut total = 0usize;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if total == 0 && !chunk.is_empty() {
            tracing::debug!(ms = started.elapsed().as_millis() as u64, "eleven: first sound");
        }
        let mut bytes: Vec<u8> = Vec::with_capacity(chunk.len() + 1);
        if let Some(b) = odd.take() {
            bytes.push(b);
        }
        bytes.extend_from_slice(&chunk);
        // Half a sample waits for its other half.
        if bytes.len() % 2 == 1 {
            odd = bytes.pop();
        }
        let samples: Vec<i16> = bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        if !samples.is_empty() {
            total += samples.len();
            on_pcm(samples);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_are_read_from_the_account_list() {
        let json = json!({ "voices": [
            { "voice_id": "abc", "name": "George - Warm, Captivating Storyteller", "category": "premade",
              "labels": { "accent": "british", "language": "en" } },
            { "voice_id": "me1", "name": "Minha voz", "category": "cloned", "labels": { "language": "pt-BR" } },
            { "name": "no id" },
        ]});
        let v = parse_voices(&json);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].id, "eleven:abc");
        assert_eq!(v[0].name, "George");
        assert_eq!(v[0].tags, "ElevenLabs · british");
        assert_eq!(v[1].language, "pt");
        assert_eq!(v[1].tags, "ElevenLabs · clone");
    }

    #[test]
    fn the_request_names_the_model_and_language() {
        let b = body("Hello", "en-US");
        assert_eq!(b["model_id"], MODEL);
        assert_eq!(b["language_code"], "en");
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::refusal;

    #[test]
    fn the_reason_in_the_reply_wins_over_the_status() {
        // ElevenLabs answers 401 for an empty balance too.
        assert!(refusal(401, r#"{"detail":{"status":"quota_exceeded","message":"x"}}"#).contains("sem créditos"));
        assert!(refusal(401, "").contains("recusou a chave"));
        assert!(refusal(400, r#"{"detail":{"status":"voice_not_found"}}"#).contains("não achou a voz"));
        assert!(refusal(503, "<html>").contains("fora do ar"));
        assert!(refusal(418, "").contains("erro 418"));
    }
}
