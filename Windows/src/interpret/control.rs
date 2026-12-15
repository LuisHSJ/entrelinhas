//! The interpreter in the app: the talk key's presses, the indicator pill while speaking, and what
//! Configurações › Ao vivo › Interpretação simultânea shows and changes.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use tracing::{info, warn};

use super::{
    ActivePress, InterpretRuntime, LastLine, cable, echo, eleven, language_name, pocket, press, sample,
    talk_key, voice_out, windows_voice,
};
use crate::app_state::{AppState, IndicatorVisualState};
use crate::audio::{AudioCaptureSession, CaptureConfig};
use crate::captions::draft::DraftTranslator;
use crate::captions::soniox::{self, SonioxConfig};
use crate::settings::{SECRET_ELEVENLABS_API_KEY, key_hint};
use crate::win32::hotkeys::HotkeyTrigger;

/// How long after the key is released Soniox may take to confirm the last words.
const PATIENCE: Duration = Duration::from_secs(3);
/// Sent to Soniox together: the mic gives about 10 ms at a time.
const BATCH: usize = 800;
/// One sentence speaks at a time; the next press's waits for it.
static SPEAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The languages the room may hear, and I may speak.
pub const LANGUAGES: [&str; 9] = ["en", "es", "fr", "de", "it", "pt", "ja", "zh", "ko"];

fn lock(m: &Mutex<InterpretRuntime>) -> MutexGuard<'_, InterpretRuntime> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect()
}

/// Whether the dictation shortcut is the same key as the talk key.
fn clashes(dictation: &str, talk: &str) -> bool {
    HotkeyTrigger::from_wire(dictation).single_vk() == Some(talk_key::named(talk).vk)
}

impl AppState {
    /// The ElevenLabs key, while the cloud may be used (None in the 100% local mode).
    fn eleven_key(&self) -> Option<String> {
        if self.settings.snapshot().cloud_blocked() {
            return None;
        }
        self.saved_eleven_key()
    }

    fn saved_eleven_key(&self) -> Option<String> {
        self.settings
            .get_secret(SECRET_ELEVENLABS_API_KEY)
            .ok()
            .flatten()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
    }

    /// Starts the talk key's hook (once, at startup) and reads the ElevenLabs voices.
    pub fn start_interpret_monitor(self: &Arc<Self>) {
        let events = talk_key::start();
        self.apply_talk_key();
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("entrelinhas-interpret".into()).spawn(move || {
            while let Ok(event) = events.recv() {
                let Some(state) = weak.upgrade() else { break };
                tracing::debug!(?event, "interpret: talk key");
                match event {
                    talk_key::TalkEvent::Pressed => state.interpret_pressed(),
                    talk_key::TalkEvent::Released => state.interpret_released(),
                    talk_key::TalkEvent::Interrupted => state.cancel_interpret(),
                }
            }
        });
        if self.eleven_key().is_some() {
            self.refresh_eleven_voices();
        }
        // The speaker to give the sound back to, should the cable take it.
        let _ = std::thread::Builder::new()
            .name("entrelinhas-speaker".into())
            .spawn(|| super::endpoints::remember_speaker(&super::endpoints::defaults()));
    }

    /// In the 100% local mode the key goes back to being an ordinary one.
    fn apply_talk_key(&self) {
        let s = self.settings.snapshot();
        talk_key::configure(&talk_key::named(&s.interpret_talk_key), s.interpret_enabled && !s.cloud_blocked());
    }

    /// The 100% local mode was turned on or off.
    pub(crate) fn interpret_cloud_changed(self: &Arc<Self>) {
        self.cancel_interpret();
        self.apply_talk_key();
        self.refresh_eleven_voices();
        self.interpret_changed();
    }

    /// The language the room hears now.
    pub fn interpret_target(&self) -> String {
        let s = self.settings.snapshot();
        let room = self.captions.lock().ok().and_then(|rt| rt.room_lang.clone());
        press::target_for(&s.interpret_to, room.as_deref(), &s.interpret_from)
    }

    /// The voice a language uses: the one chosen, while it is still offered; else the account's
    /// first ElevenLabs voice (one made for the language first); else "system": the local voice
    /// (Pocket TTS), or Windows' in a language it does not speak.
    fn chosen_voice(&self, lang: &str) -> String {
        let s = self.settings.snapshot();
        let key = press::key(lang);
        let has_key = self.eleven_key().is_some();
        let rt = lock(&self.interpret);
        if let Some(saved) = s.interpret_voices.get(key) {
            if saved == "system" {
                return saved.clone();
            }
            // Chosen before the list was read (the app just started): keep it.
            if has_key && saved.starts_with(eleven::PREFIX) && (!rt.voices_loaded || rt.voices.iter().any(|v| &v.id == saved)) {
                return saved.clone();
            }
        }
        if has_key {
            if let Some(v) = rt.voices.iter().find(|v| v.language == key).or_else(|| rt.voices.first()) {
                return v.id.clone();
            }
        }
        "system".into()
    }

    fn interpret_indicator(&self, state: &str, level: f64, text: Option<String>, stage: Option<String>, to: &str) -> u64 {
        let vis = self.interpret_visual(state, level, text, stage, to);
        self.emit_indicator(vis, true)
    }

    fn interpret_visual(&self, state: &str, level: f64, text: Option<String>, stage: Option<String>, to: &str) -> IndicatorVisualState {
        let s = self.settings.snapshot();
        let key = talk_key::named(&s.interpret_talk_key);
        IndicatorVisualState {
            kind: "interpret".into(),
            style: "bottomPill".into(),
            state: state.into(),
            level: level.clamp(0.0, 1.0),
            hue: s.dictation_orb_hue,
            bottom_pill_layout: "classic".into(),
            preview_text: text.clone(),
            processing_stage: stage,
            done_text: (state == "done").then(|| text.clone()).flatten(),
            error_message: (state == "error").then_some(text).flatten(),
            // The pill's chip ("→ EN · na reunião"): the language the meeting hears. The full name
            // goes in its tip.
            mode: Some(super::press::key(to).to_uppercase()),
            title: Some(language_name(to)),
            hotkey_label: Some(key.label.to_string()),
            ..Default::default()
        }
    }

    /// Hides the pill after a while, unless something newer is showing by then.
    fn interpret_dismiss_after(self: &Arc<Self>, epoch: u64, after: Duration) {
        let st = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            tokio::time::sleep(after).await;
            if st.indicator_epoch.load(Ordering::SeqCst) == epoch {
                st.restore_indicator_after_transient();
            }
        });
    }

    fn interpret_fail(self: &Arc<Self>, why: &str, to: &str) {
        self.interpret_fail_with(why, to, false);
    }

    /// `settings`: the fix is in Configurações (a key, the virtual mic): the pill offers to go there.
    fn interpret_fail_with(self: &Arc<Self>, why: &str, to: &str, settings: bool) {
        warn!(why, "interpret: nothing sent");
        lock(&self.interpret).problem = Some(why.to_string());
        let mut vis = self.interpret_visual("error", 0.0, Some(why.to_string()), None, to);
        if settings {
            vis.error_action_label = Some("Configurações".into());
            vis.error_action_kind = Some("openInterpretSettings".into());
        }
        let epoch = self.emit_indicator(vis, true);
        self.interpret_dismiss_after(epoch, Duration::from_secs(5));
        self.interpret_changed();
    }

    /// Quietly back to how things were: a tap, a press nobody spoke in, a filler.
    fn interpret_quiet(&self) {
        self.restore_indicator_after_transient();
    }

    pub fn interpret_pressed(self: &Arc<Self>) {
        let s = self.settings.snapshot();
        if !s.interpret_enabled || !self.is_dictation_idle() {
            info!(enabled = s.interpret_enabled, "interpret: press ignored (off, or dictating)");
            return;
        }
        if lock(&self.interpret).press.is_some() {
            return;
        }
        let to = self.interpret_target();
        let from = s.interpret_from.clone();
        let Some(key) = self.soniox_key() else {
            self.interpret_fail_with("Falta a chave do Soniox.", &to, true);
            return;
        };
        if voice_out::cable_input().is_none() {
            self.interpret_fail_with("Falta o microfone virtual (VB-Cable).", &to, true);
            return;
        }
        // The local voice takes about 0.7 s to load: done while I speak, not after.
        if self.chosen_voice(&to) == "system" {
            let (models, lang) = (self.paths.models_dir.clone(), to.clone());
            // A plain thread: this runs on the talk key's thread, outside the async runtime.
            let _ = std::thread::Builder::new().name("entrelinhas-voice-warm".into()).spawn(move || pocket::warm(&models, &lang));
        }

        let id = {
            let mut rt = lock(&self.interpret);
            rt.next_id += 1;
            rt.problem = None;
            rt.next_id
        };
        let words = Arc::new(Mutex::new(press::PressWords::default()));
        let samples = Arc::new(Mutex::new(Vec::<i16>::with_capacity(16_000 * 10)));
        let batch = Arc::new(Mutex::new(Vec::<i16>::with_capacity(BATCH * 2)));
        let (tx, rx) = tokio::sync::mpsc::channel::<Vec<i16>>(400);
        let sender = Arc::new(Mutex::new(Some(tx)));

        let config = SonioxConfig { key, target: Some(press::key(&to).to_string()), hints: vec![press::key(&from).to_string()], speakers: false };
        let heard = Arc::clone(&words);
        let hearing = self.tokio_rt.spawn(async move {
            soniox::run(config, rx, move |update| {
                if let Ok(mut w) = heard.lock() {
                    w.add(&update);
                }
            })
            .await
        });

        let (_, routing) = self.resolve_mic_routing();
        let device_uid = routing.resolved_device.as_ref().map(|d| d.id.clone());
        let level_state = Arc::downgrade(self);
        let level_words = Arc::clone(&words);
        let level_to = to.clone();
        let on_level = Arc::new(move |snap: crate::audio::CaptureLevelSnapshot| {
            let Some(st) = level_state.upgrade() else { return };
            if lock(&st.interpret).press.as_ref().map(|p| p.id) != Some(id) {
                return;
            }
            let live = level_words.lock().map(|w| w.live_said()).unwrap_or_default();
            st.interpret_indicator("recording", snap.level, (!live.is_empty()).then_some(live), None, &level_to);
        });
        let chunk_samples = Arc::clone(&samples);
        let chunk_batch = Arc::clone(&batch);
        let chunk_sender = Arc::clone(&sender);
        let on_chunk = Arc::new(move |chunk: &[f32]| {
            let pcm = to_i16(chunk);
            if let Ok(mut all) = chunk_samples.lock() {
                all.extend_from_slice(&pcm);
            }
            let Ok(mut held) = chunk_batch.lock() else { return };
            held.extend_from_slice(&pcm);
            if held.len() >= BATCH {
                let out = std::mem::take(&mut *held);
                if let Ok(tx) = chunk_sender.lock() {
                    if let Some(tx) = tx.as_ref() {
                        let _ = tx.try_send(out);
                    }
                }
            }
        });
        let capture = match AudioCaptureSession::start(
            CaptureConfig { device_uid, save_wav_path: None, level_push_hz: 15, max_duration_secs: Some(120.0) },
            Some(on_level),
            Some(on_chunk),
        ) {
            Ok(c) => c,
            Err(e) => {
                hearing.abort();
                self.interpret_fail(&format!("Não consegui abrir o microfone ({e})."), &to);
                return;
            }
        };
        {
            let mut rt = lock(&self.interpret);
            rt.press = Some(ActivePress {
                id,
                capture: Some(capture),
                audio: sender,
                samples,
                batch,
                words,
                hearing: Some(hearing),
                from,
                to: to.clone(),
                started: Instant::now(),
                echo: Some(echo::watch()),
                played: None,
            });
        }
        info!(to = %to, mic = routing.resolved_device_name.as_deref().unwrap_or("?"), "interpret: listening");
        self.interpret_indicator("recording", 0.0, None, None, &to);
    }

    /// Takes the press out, stops the mic, and tells Soniox there is no more audio.
    fn end_press(&self) -> Option<ActivePress> {
        let mut press = lock(&self.interpret).press.take()?;
        // Outside the lock: the mic's level callback takes it.
        if let Some(capture) = press.capture.take() {
            let _ = capture.stop();
        }
        press.played = press.echo.take().and_then(echo::Watch::finish);
        let rest = press.batch.lock().map(|mut b| std::mem::take(&mut *b)).unwrap_or_default();
        if let Ok(mut tx) = press.audio.lock() {
            if let Some(tx) = tx.take() {
                if !rest.is_empty() {
                    let _ = tx.try_send(rest);
                }
            }
        }
        Some(press)
    }

    pub fn cancel_interpret(self: &Arc<Self>) {
        if let Some(mut press) = self.end_press() {
            if let Some(h) = press.hearing.take() {
                h.abort();
            }
            info!("interpret: press cancelled");
            self.interpret_quiet();
        }
    }

    pub fn interpret_released(self: &Arc<Self>) {
        let Some(press) = self.end_press() else { return };
        let st = Arc::clone(self);
        self.tokio_rt.spawn(async move { st.finish_press(press).await });
    }

    async fn finish_press(self: Arc<Self>, mut press: ActivePress) {
        let released = Instant::now();
        let to = press.to.clone();
        let measure = press::measure(&press.samples.lock().map(|s| s.clone()).unwrap_or_default());
        info!(held_ms = press.started.elapsed().as_millis() as u64, measure = %measure.summary(), "interpret: released");
        if !measure.spoken() {
            if let Some(h) = press.hearing.take() {
                h.abort();
            }
            self.interpret_quiet();
            return;
        }
        // The meeting playing through most of the press, on speakers: what the mic heard is its
        // echo as much as me, and the other side would hear their own words back.
        if let Some(played) = press.played {
            info!(played = %played.summary(), "interpret: the computer's sound during the press");
            if played.is_echo() {
                if let Some(h) = press.hearing.take() {
                    h.abort();
                }
                self.interpret_fail("A reunião falava junto pelos alto-falantes. Nada foi falado; use fones.", &to);
                return;
            }
        }
        self.interpret_indicator("processing", 0.0, None, Some("Traduzindo…".into()), &to);
        let failed = match press.hearing.take() {
            Some(h) => match tokio::time::timeout(PATIENCE, h).await {
                Ok(Ok(Ok(()))) => None,
                Ok(Ok(Err(e))) if e.to_string() == "fim" => None,
                Ok(Ok(Err(e))) => Some(e.to_string()),
                Ok(Err(_)) => Some("parou".into()),
                // Too slow: what was confirmed so far is what goes.
                Err(_) => {
                    warn!("interpret: soniox didn't confirm in time");
                    None
                }
            },
            None => None,
        };
        let heard = press.words.lock().ok().and_then(|w| w.result(&press.from, &to));
        let Some(heard) = heard else {
            let why = match failed {
                Some(e) => format!("O Soniox não ouviu ({e}). Nada foi falado."),
                None => "Não entendi o que foi dito. Nada foi falado.".into(),
            };
            self.interpret_fail(&why, &to);
            return;
        };
        if press::filler(&heard.original) {
            info!("interpret: only a filler, nothing sent");
            self.interpret_quiet();
            return;
        }
        let mut text = heard.translation.clone();
        // Soniox didn't translate it: Google gets one try; failing that, silence.
        if text.is_none() && heard.lang != press::key(&to) && !self.settings.snapshot().cloud_blocked() {
            let translator = DraftTranslator::new(crate::captions::models::root(&self.paths.models_dir));
            text = translator.translate_google(&heard.original, &heard.lang, press::key(&to)).await;
        }
        let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
            self.interpret_fail("Não consegui traduzir. Nada foi falado.", &to);
            return;
        };
        // The virtual mic went away during the press: no voice at all, and never the speakers.
        let Some(cable) = voice_out::cable_input() else {
            self.interpret_fail("O microfone virtual sumiu. Nada foi falado.", &to);
            return;
        };
        let translated_ms = released.elapsed().as_millis() as u64;
        self.interpret_indicator("processing", 0.0, Some(text.clone()), Some(format!("Falando em {}…", language_name(&to))), &to);
        match self.interpret_voice(&text, &to, Some(cable.id)).await {
            Ok(voice) => {
                info!(
                    from = %heard.lang, to = %to, voice, translated_ms,
                    voiced_ms = released.elapsed().as_millis() as u64,
                    "interpret: spoken"
                );
                self.interpret_into_meeting(&text, &to, press.started);
                lock(&self.interpret).last = Some(LastLine {
                    said: heard.original.clone(),
                    heard: text.clone(),
                    to: to.clone(),
                    voice: voice.to_string(),
                });
                let epoch = self.interpret_indicator("done", 0.0, Some(text), None, &to);
                self.interpret_dismiss_after(epoch, Duration::from_millis(2500));
                self.interpret_changed();
            }
            Err(e) => {
                warn!(error = %e, "interpret: no voice");
                let why = if pocket::has(&self.paths.models_dir, &to) || windows_voice::has(&to) {
                    "Não consegui falar a tradução.".to_string()
                } else {
                    format!("Sem voz em {} (ElevenLabs falhou e não há voz local). Nada foi falado.", language_name(&to))
                };
                self.interpret_fail(&why, &to);
            }
        }
    }

    /// The sentence joins the meeting being recorded, timed from when I started speaking, so the
    /// transcript and the notes have what the room heard from me.
    fn interpret_into_meeting(&self, text: &str, to: &str, started: Instant) {
        let Ok(mut m) = self.meeting.lock() else { return };
        if !m.is_recording() {
            return;
        }
        let offset = (m.active_seconds() - started.elapsed().as_secs_f64()).max(0.0);
        m.utterances.push(crate::meetings::recorder::MeetingUtterance {
            speaker: format!("Você (intérprete, {})", language_name(to)),
            text: text.to_string(),
            offset_seconds: offset,
            source: "interpret".into(),
        });
    }

    /// Says `text` in `lang` on `device` (None: the speakers): the chosen ElevenLabs voice; else
    /// (or when it fails) the local voice; else Windows'. Returns which one spoke.
    pub async fn interpret_voice(self: &Arc<Self>, text: &str, lang: &str, device: Option<String>) -> Result<&'static str> {
        let _one = SPEAKING.lock().await;
        let id = self.chosen_voice(lang);
        if let (Some(voice), Some(key)) = (id.strip_prefix(eleven::PREFIX), self.eleven_key()) {
            let (tx, rx) = std::sync::mpsc::channel();
            let dev = device.clone();
            let player = tokio::task::spawn_blocking(move || voice_out::play(dev.as_deref(), eleven::RATE, rx));
            let spoken = eleven::speak(&key, voice, text, lang, |pcm| {
                let _ = tx.send(pcm);
            })
            .await;
            drop(tx);
            let played = player.await.map_err(|e| anyhow!(e.to_string()))?;
            match spoken {
                Ok(n) if n > 0 => {
                    played?;
                    return Ok("ElevenLabs");
                }
                Ok(_) => warn!("interpret: elevenlabs gave no audio"),
                Err(e) => warn!(error = %e, "interpret: elevenlabs voice failed"),
            }
        }
        let models = self.paths.models_dir.clone();
        if pocket::has(&models, lang) {
            let (tx, rx) = std::sync::mpsc::channel();
            let dev = device.clone();
            let player = tokio::task::spawn_blocking(move || voice_out::play(dev.as_deref(), pocket::RATE, rx));
            let (t, l) = (text.to_string(), lang.to_string());
            // The sender goes with the synthesis: when it ends, the player drains and stops.
            let spoken = tokio::task::spawn_blocking(move || {
                pocket::speak(&models, &l, &t, |pcm| {
                    let _ = tx.send(pcm);
                })
            })
            .await
            .map_err(|e| anyhow!(e.to_string()))?;
            let played = player.await.map_err(|e| anyhow!(e.to_string()))?;
            match spoken {
                Ok(n) if n > 0 => {
                    played?;
                    return Ok("local");
                }
                Ok(_) => warn!("interpret: the local voice gave no audio"),
                Err(e) => warn!(error = %e, "interpret: local voice failed"),
            }
        }
        let (t, l) = (text.to_string(), lang.to_string());
        let (pcm, rate) = tokio::task::spawn_blocking(move || windows_voice::speak(&t, &l))
            .await
            .map_err(|e| anyhow!(e.to_string()))??;
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = tx.send(pcm);
        drop(tx);
        tokio::task::spawn_blocking(move || voice_out::play(device.as_deref(), rate, rx))
            .await
            .map_err(|e| anyhow!(e.to_string()))??;
        Ok("Windows")
    }

    // --- Configurações ---

    /// What Configurações › Ao vivo › Interpretação simultânea shows.
    pub fn interpret_status(&self) -> Value {
        let s = self.settings.snapshot();
        let key = talk_key::named(&s.interpret_talk_key);
        let eleven_key = self.saved_eleven_key();
        let target = self.interpret_target();
        let room = self.captions.lock().ok().and_then(|rt| rt.room_lang.clone());
        let mut langs: Vec<String> = vec![press::key(&target).to_string()];
        for l in ["en", "es"] {
            if !langs.iter().any(|x| x == l) && l != press::key(&s.interpret_from) {
                langs.push(l.to_string());
            }
        }
        let voices: Vec<Value> = langs
            .iter()
            .map(|lang| {
                json!({
                    "lang": lang,
                    "name": language_name(lang),
                    "chosen": self.chosen_voice(lang),
                    "windows": windows_voice::has(lang),
                    "local": pocket::has(&self.paths.models_dir, lang),
                })
            })
            .collect();
        let rt = lock(&self.interpret);
        let mut eleven_voices = rt.voices.clone();
        eleven_voices.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let cable = voice_out::cable_input();
        json!({
            "blocked": s.cloud_blocked(),
            "enabled": s.interpret_enabled,
            "talkKey": key.name,
            "talkKeyLabel": key.label,
            "talkKeyNote": talk_key::note(&key),
            "talkKeys": talk_key::all().iter().map(|k| json!({ "name": k.name, "label": k.label })).collect::<Vec<_>>(),
            "clashesWithDictation": std::iter::once(&s.hotkey_trigger)
                .chain(&s.hotkey_alternate_triggers)
                .any(|t| clashes(t, key.name)),
            "from": s.interpret_from,
            "to": s.interpret_to,
            "target": target,
            "targetName": language_name(&target),
            "roomLang": room,
            "languages": LANGUAGES.iter().map(|l| json!({ "code": l, "name": language_name(l) })).collect::<Vec<_>>(),
            "hasSonioxKey": self.soniox_key().is_some(),
            "eleven": {
                "hasKey": eleven_key.is_some(),
                "keyHint": eleven_key.as_deref().and_then(key_hint),
                "voices": eleven_voices,
                "loaded": rt.voices_loaded,
                "error": rt.voices_error,
            },
            "voices": voices,
            "cable": {
                "ready": cable.is_some(),
                "output": voice_out::cable_output_exists(),
                "isDefaultSpeaker": voice_out::cable_is_default_speaker(),
                "installing": rt.cable_installing,
                "error": rt.cable_error,
            },
            "last": rt.last,
            "problem": rt.problem,
        })
    }

    pub fn interpret_changed(&self) {
        self.push("interpret.changed", self.interpret_status());
    }

    /// Changes any of `enabled`, `talkKey`, `from`, `to`.
    pub fn set_interpret(&self, params: &serde_json::Map<String, Value>) -> Result<()> {
        let enabled = params.get("enabled").and_then(Value::as_bool);
        let talk = params.get("talkKey").and_then(Value::as_str).map(|k| talk_key::named(k).name.to_string());
        let lang = |name: &str| -> Result<Option<String>> {
            match params.get(name).and_then(Value::as_str) {
                None => Ok(None),
                Some(v) if v == "room" && name == "to" => Ok(Some(v.to_string())),
                Some(v) if LANGUAGES.contains(&v) => Ok(Some(v.to_string())),
                Some(_) => bail!("Idioma inválido."),
            }
        };
        let (from, to) = (lang("from")?, lang("to")?);
        if enabled == Some(true) && self.settings.snapshot().cloud_blocked() {
            bail!("A interpretação usa a nuvem, e o modo 100% local está ligado. Desligue em Configurações › Privacidade.");
        }
        if enabled == Some(true) && self.soniox_key().is_none() {
            bail!("Adicione antes a chave do Soniox, em Legendas ao vivo.");
        }
        self.settings.update(|s| {
            if let Some(v) = enabled {
                s.interpret_enabled = v;
            }
            if let Some(v) = talk.clone() {
                s.interpret_talk_key = v;
            }
            if let Some(v) = from.clone() {
                s.interpret_from = v;
            }
            if let Some(v) = to.clone() {
                s.interpret_to = v;
            }
        })?;
        self.apply_talk_key();
        self.interpret_changed();
        Ok(())
    }

    pub fn set_interpret_voice(&self, lang: &str, voice: &str) -> Result<()> {
        let lang = press::key(lang).to_string();
        if voice != "system" && !voice.starts_with(eleven::PREFIX) {
            bail!("Voz inválida.");
        }
        let voice = voice.to_string();
        self.settings.update(|s| {
            s.interpret_voices.insert(lang.clone(), voice.clone());
        })?;
        self.interpret_changed();
        Ok(())
    }

    /// Plays a sample sentence in the voice chosen for `lang`, on the speakers.
    pub async fn interpret_preview(self: &Arc<Self>, lang: &str) -> Result<()> {
        self.interpret_voice(sample(lang), lang, None).await.map(|_| ())
    }

    pub fn refresh_eleven_voices(self: &Arc<Self>) {
        let Some(key) = self.eleven_key() else { return };
        let st = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let result = eleven::voices(&key).await;
            {
                let mut rt = lock(&st.interpret);
                match result {
                    Ok(voices) => {
                        info!(count = voices.len(), "interpret: elevenlabs voices");
                        rt.voices = voices;
                        rt.voices_loaded = true;
                        rt.voices_error = None;
                    }
                    Err(e) => rt.voices_error = Some(e.to_string()),
                }
            }
            st.interpret_changed();
        });
    }

    pub fn set_eleven_key(self: &Arc<Self>, key: &str) -> Result<()> {
        let key = key.trim();
        if key.is_empty() {
            bail!("Cole a chave da ElevenLabs.");
        }
        self.settings.set_secret(SECRET_ELEVENLABS_API_KEY, key)?;
        self.refresh_eleven_voices();
        self.interpret_changed();
        Ok(())
    }

    pub fn clear_eleven_key(&self) -> Result<()> {
        self.settings.delete_secret(SECRET_ELEVENLABS_API_KEY)?;
        {
            let mut rt = lock(&self.interpret);
            rt.voices.clear();
            rt.voices_loaded = false;
            rt.voices_error = None;
        }
        self.interpret_changed();
        Ok(())
    }

    pub fn install_cable(self: &Arc<Self>) -> Result<()> {
        {
            let mut rt = lock(&self.interpret);
            if rt.cable_installing.is_some() {
                return Ok(());
            }
            rt.cable_installing = Some("Começando…".into());
            rt.cable_error = None;
        }
        self.interpret_changed();
        let st = Arc::clone(self);
        let rt_handle = self.tokio_rt.clone();
        std::thread::spawn(move || {
            let progress_state = Arc::clone(&st);
            let result = cable::install(&rt_handle, |line| {
                lock(&progress_state.interpret).cable_installing = Some(line.to_string());
                progress_state.interpret_changed();
            });
            {
                let mut rt = lock(&st.interpret);
                rt.cable_installing = None;
                rt.cable_error = result.err().map(|e| e.to_string());
            }
            st.interpret_changed();
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_key_for_dictation_and_talking_is_noticed() {
        assert!(clashes("rightCtrl", "rcontrol"));
        assert!(clashes("f13", "f13"));
        assert!(!clashes("rightAlt", "rcontrol"));
        assert!(!clashes("f13", "f5"));
        assert!(clashes("custom:116", "f5"));
        assert!(clashes("custom:19", "pause"));
        assert!(!clashes("custom:5", "rcontrol"));
    }
}
