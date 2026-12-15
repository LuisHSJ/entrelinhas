//! Simultaneous interpretation: hold the talk key and speak; Soniox hears and translates into the
//! room's language as I speak; on release a voice (ElevenLabs, else the local Pocket TTS, else
//! Windows') says the translation into the virtual mic (VB-Cable), which the meeting app takes as
//! my microphone.
//! Never sends anything untranslated: no translation, no sound. Ported from the old Entrelinhas
//! (`SpeakEngine`, `LivePress`).

pub mod cable;
pub mod control;
pub mod echo;
pub mod eleven;
pub mod endpoints;
pub mod pocket;
pub mod press;
pub mod talk_key;
pub mod voice_out;
pub mod windows_voice;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::sync::mpsc;

use crate::audio::AudioCaptureSession;
use press::PressWords;

/// The press of the talk key being held.
pub struct ActivePress {
    pub id: u64,
    pub capture: Option<AudioCaptureSession>,
    /// To Soniox; taken and dropped on release so it confirms the last words.
    pub audio: Arc<Mutex<Option<mpsc::Sender<Vec<i16>>>>>,
    /// Everything the mic gave (16 kHz), for the speech check.
    pub samples: Arc<Mutex<Vec<i16>>>,
    /// Samples not yet sent to Soniox (sent some 50 ms at a time).
    pub batch: Arc<Mutex<Vec<i16>>>,
    pub words: Arc<Mutex<PressWords>>,
    pub hearing: Option<tokio::task::JoinHandle<anyhow::Result<()>>>,
    pub from: String,
    pub to: String,
    pub started: Instant,
    /// The computer's sound while the key is held (the echo check); taken on release.
    pub echo: Option<echo::Watch>,
    /// What it played, once released.
    pub played: Option<echo::Played>,
}

/// The last sentence, as Configurações › Interpretação shows it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastLine {
    pub said: String,
    pub heard: String,
    pub to: String,
    pub voice: String,
}

#[derive(Default)]
pub struct InterpretRuntime {
    pub press: Option<ActivePress>,
    pub next_id: u64,
    /// The ElevenLabs account's voices, once read.
    pub voices: Vec<eleven::Voice>,
    pub voices_loaded: bool,
    pub voices_error: Option<String>,
    pub last: Option<LastLine>,
    pub problem: Option<String>,
    pub cable_installing: Option<String>,
    pub cable_error: Option<String>,
}

/// The room's language in a sentence: "inglês", "espanhol"…
pub fn language_name(code: &str) -> String {
    match press::key(code) {
        "en" => "inglês",
        "es" => "espanhol",
        "pt" => "português",
        "fr" => "francês",
        "de" => "alemão",
        "it" => "italiano",
        "ja" => "japonês",
        "zh" => "chinês",
        "ko" => "coreano",
        "ru" => "russo",
        "nl" => "holandês",
        other => return other.to_string(),
    }
    .to_string()
}

/// A short line to try a voice with, in the language it will speak.
pub fn sample(language: &str) -> &'static str {
    match press::key(language) {
        "es" => "Gracias a todos. Revisemos el calendario de lanzamiento.",
        "fr" => "Merci à tous. Regardons ensemble le calendrier de lancement.",
        "de" => "Danke an alle. Schauen wir uns den Zeitplan für den Start an.",
        "it" => "Grazie a tutti. Vediamo insieme il calendario del lancio.",
        "pt" => "Obrigado a todos. Vamos ver o cronograma de lançamento.",
        "ja" => "皆さん、ありがとうございます。発売スケジュールを確認しましょう。",
        "zh" => "谢谢大家。我们来看一下上线时间表。",
        "ko" => "감사합니다. 출시 일정을 함께 확인해 보겠습니다.",
        _ => "Thanks everyone. Let's look at the launch timeline and decide who owns the microphone tests.",
    }
}

#[cfg(test)]
mod live_tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::audio::{AudioCaptureSession, CaptureConfig, enumerate_capture_devices};
    use crate::captions::control::saved_key;
    use crate::settings::{SECRET_ELEVENLABS_API_KEY, SECRET_SONIOX_API_KEY};
    use crate::captions::soniox::{self, SonioxConfig};

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    }

    /// Plays `pcm` into CABLE Input while recording CABLE Output; returns the recording's RMS.
    fn through_the_cable(pcm: Vec<i16>, rate: u32) -> f32 {
        let output = enumerate_capture_devices()
            .into_iter()
            .find(|d| d.name.to_lowercase().contains("cable output"))
            .expect("CABLE Output");
        let input = voice_out::cable_input().expect("CABLE Input");
        let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
        let sink = Arc::clone(&heard);
        let capture = AudioCaptureSession::start(
            CaptureConfig { device_uid: Some(output.id), save_wav_path: None, level_push_hz: 15, max_duration_secs: Some(60.0) },
            None,
            Some(Arc::new(move |chunk: &[f32]| sink.lock().unwrap().extend_from_slice(chunk))),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(pcm).unwrap();
        drop(tx);
        voice_out::play(Some(&input.id), rate, rx).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let _ = capture.stop();
        let all = heard.lock().unwrap().clone();
        rms(&all)
    }

    /// The whole press with real speech: Soniox hears Portuguese and translates to English, then
    /// both voices are played into the virtual mic and heard coming out of it. Keys come from the
    /// app's saved ones. `ENTRELINHAS_INTERPRET_WAV`: 16 kHz mono speech.
    #[test]
    #[ignore]
    fn interpret_a_press_through_the_cable() {
        let wav = std::env::var("ENTRELINHAS_INTERPRET_WAV").expect("ENTRELINHAS_INTERPRET_WAV");
        let samples = crate::audio::read_wav_as_mono_16k(std::path::Path::new(&wav)).unwrap();
        let pcm: Vec<i16> = samples.iter().map(|s| (s * 32767.0) as i16).collect();
        let m = press::measure(&pcm);
        eprintln!("speech check: {}", m.summary());
        assert!(m.spoken());

        let rt = tokio::runtime::Runtime::new().unwrap();
        let key = saved_key(SECRET_SONIOX_API_KEY).expect("a saved Soniox key");
        let words = Arc::new(Mutex::new(press::PressWords::default()));
        let w = Arc::clone(&words);
        let started = std::time::Instant::now();
        rt.block_on(async {
            let (tx, rx) = tokio::sync::mpsc::channel(400);
            let config = SonioxConfig { key, target: Some("en".into()), hints: vec!["pt".into()], speakers: false };
            let hearing = tokio::spawn(soniox::run(config, rx, move |u| w.lock().unwrap().add(&u)));
            for chunk in pcm.chunks(800) {
                tx.send(chunk.to_vec()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            drop(tx);
            let released = std::time::Instant::now();
            let r = tokio::time::timeout(Duration::from_secs(3), hearing).await;
            eprintln!("confirmed {} ms after the release: {:?}", released.elapsed().as_millis(), r.as_ref().map(|j| j.as_ref().map(|x| x.as_ref().map_err(|e| e.to_string()))));
        });
        let heard = words.lock().unwrap().result("pt", "en").expect("heard");
        eprintln!("heard [{}] {:?}\n  → {:?}  ({} ms)", heard.lang, heard.original, heard.translation, started.elapsed().as_millis());
        let text = heard.translation.clone().expect("translated");
        assert!(!press::filler(&heard.original));

        if let Some(eleven_key) = saved_key(SECRET_ELEVENLABS_API_KEY) {
            let voices = rt.block_on(eleven::voices(&eleven_key)).unwrap();
            eprintln!("elevenlabs: {} voices", voices.len());
            let voice = voices.iter().find(|v| v.language == "en").or(voices.first()).expect("a voice").clone();
            let mut pcm = Vec::new();
            let t = std::time::Instant::now();
            let n = rt.block_on(eleven::speak(&eleven_key, &voice.id, &text, "en", |c| pcm.extend(c))).unwrap();
            eprintln!("elevenlabs {} ({}): {:.1} s of audio in {} ms", voice.name, voice.tags, n as f64 / 24_000.0, t.elapsed().as_millis());
            let level = through_the_cable(pcm, eleven::RATE);
            eprintln!("CABLE Output heard elevenlabs at rms {level:.4}");
            assert!(level > 0.005);
        }

        // Windows reads only languages it has a voice for: here maybe only Portuguese ones.
        let (said, lang) = if windows_voice::has("en") { (text.as_str(), "en") } else { (heard.original.as_str(), "pt") };
        assert!(windows_voice::speak(&text, "xx").is_err());
        let (pcm, rate) = windows_voice::speak(said, lang).unwrap();
        eprintln!("windows voice ({lang}): {:.1} s at {rate} Hz", pcm.len() as f64 / rate as f64);
        let level = through_the_cable(pcm, rate);
        eprintln!("CABLE Output heard windows at rms {level:.4}");
        assert!(level > 0.005);
    }

    /// Prepares a separate data folder (`ENTRELINHAS_DATA_DIR`) for trying the interpreter in the
    /// app: the keys saved in the real one, the interpreter on, and CABLE Output as the mic
    /// (so a recording played into CABLE Input is what "I" say).
    #[test]
    #[ignore]
    fn seed_a_test_data_dir() {
        assert!(std::env::var_os("ENTRELINHAS_DATA_DIR").is_some());
        let paths = crate::paths::AppPaths::resolve().unwrap();
        let settings = crate::settings::SettingsManager::load(paths).unwrap();
        settings
            .set_secret(crate::settings::SECRET_SONIOX_API_KEY, &saved_key(SECRET_SONIOX_API_KEY).unwrap())
            .unwrap();
        settings
            .set_secret(crate::settings::SECRET_ELEVENLABS_API_KEY, &saved_key(SECRET_ELEVENLABS_API_KEY).unwrap())
            .unwrap();
        let mic = enumerate_capture_devices().into_iter().find(|d| d.name.to_lowercase().contains("cable output")).unwrap();
        settings
            .update(|s| {
                s.interpret_enabled = true;
                s.interpret_talk_key = "f24".into();
                s.onboarding_completed = true;
                s.input_device_uid = Some(mic.id.clone());
                s.follow_system_microphone = false;
                s.microphone_selection = mic.id.clone();
            })
            .unwrap();
    }

    /// Plays `ENTRELINHAS_PLAY_WAV` (16 kHz mono) into CABLE Input: "me" speaking, for a press in
    /// the app whose mic is CABLE Output.
    #[test]
    #[ignore]
    fn play_into_the_cable() {
        let wav = std::env::var("ENTRELINHAS_PLAY_WAV").expect("ENTRELINHAS_PLAY_WAV");
        let samples = crate::audio::read_wav_as_mono_16k(std::path::Path::new(&wav)).unwrap();
        let pcm: Vec<i16> = samples.iter().map(|s| (s * 32767.0) as i16).collect();
        let input = voice_out::cable_input().expect("CABLE Input");
        // `ENTRELINHAS_HOLD_VK`: a key held down while it plays (the talk key).
        let hold: Option<u8> = std::env::var("ENTRELINHAS_HOLD_VK").ok().and_then(|v| v.parse().ok());
        use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, keybd_event};
        if let Some(vk) = hold {
            unsafe { keybd_event(vk, 0, KEYBD_EVENT_FLAGS(0), 0) };
            std::thread::sleep(Duration::from_millis(300));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(pcm).unwrap();
        drop(tx);
        voice_out::play(Some(&input.id), 16_000, rx).unwrap();
        if let Some(vk) = hold {
            std::thread::sleep(Duration::from_millis(300));
            unsafe { keybd_event(vk, 0, KEYBD_EVENT_FLAGS(2), 0) };
        }
    }
}
