//! One press of the talk key: whether anyone spoke in it, and what Soniox confirmed it said and
//! its translation. Ported from the old Entrelinhas (`PressSpeech`, `PressWords`), same numbers.
//!
//! Adapted from Cicada (https://github.com/wquguru/cicada, Apache-2.0): rewritten from C# to Rust
//! and changed. See NOTICE and Vendor/LICENSE-cicada.

use std::collections::HashMap;

use crate::captions::soniox::SonioxUpdate;

/// What the speech check saw: seconds over the line, the press's quiet and the line (RMS, 0–1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    pub voiced: f64,
    pub floor: f64,
    pub line: f64,
}

impl Measure {
    pub fn spoken(&self) -> bool {
        self.voiced >= NEEDED
    }

    pub fn summary(&self) -> String {
        let db = |v: f64| if v > 0.0 { format!("{:.0}", 20.0 * v.log10()) } else { "-inf".into() };
        format!("voiced {:.2} s, quiet {} dBFS, line {} dBFS", self.voiced, db(self.floor), db(self.line))
    }
}

const FRAME: usize = 480;
const NEEDED: f64 = 0.3;

/// Whether anyone spoke during the press: 0.3 s of 30 ms frames over three times the press's own
/// quiet (its quietest tenth), the line between -44 and -36 dBFS. `samples`: 16 kHz mono.
pub fn measure(samples: &[i16]) -> Measure {
    if samples.len() < FRAME {
        return Measure { voiced: 0.0, floor: 0.0, line: 0.0 };
    }
    let mut levels: Vec<f64> = samples
        .chunks_exact(FRAME)
        .map(|frame| {
            let sum: f64 = frame.iter().map(|&s| {
                let v = s as f64 / 32768.0;
                v * v
            }).sum();
            (sum / FRAME as f64).sqrt()
        })
        .collect();
    let mut sorted = levels.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let floor = sorted[sorted.len() / 10];
    let line = (floor * 3.0).clamp(0.0063, 0.016);
    levels.retain(|&l| l >= line);
    Measure { voiced: levels.len() as f64 * FRAME as f64 / 16_000.0, floor, line }
}

const FILLERS: [&str; 21] = [
    "嗯", "啊", "呃", "哦", "唔", "额", "噢", "哎", "um", "uh", "hmm", "hm", "mm", "mhm", "ah", "oh",
    "er", "えー", "あの", "음", "어",
];
/// Portuguese and Spanish ones, for the languages heard here.
const MORE_FILLERS: [&str; 6] = ["é", "ãh", "hã", "eh", "ahn", "hum"];

fn is_filler(word: &str) -> bool {
    if FILLERS.contains(&word) || MORE_FILLERS.contains(&word) {
        return true;
    }
    // "hmmmm", "ahhh", "嗯嗯": a filler drawn out.
    let squeeze = |w: &str| {
        let mut chars: Vec<char> = w.chars().collect();
        chars.dedup();
        chars.into_iter().collect::<String>()
    };
    let squeezed = squeeze(word);
    FILLERS.iter().chain(MORE_FILLERS.iter()).any(|f| squeeze(f) == squeezed)
}

/// Nothing but fillers (um, hmm, é…), whatever the punctuation; or a heading with nothing after it.
pub fn filler(text: &str) -> bool {
    let trimmed = text.trim();
    let n = trimmed.chars().count();
    if (1..=12).contains(&n) && (trimmed.ends_with(':') || trimmed.ends_with('：')) {
        return true;
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    words.is_empty() || words.iter().all(|w| is_filler(w))
}

/// What the press said, in which language, and its translation (None: not translated).
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub lang: String,
    pub original: String,
    pub translation: Option<String>,
}

/// What Soniox confirmed during a press: only final words.
#[derive(Debug, Default)]
pub struct PressWords {
    said: String,
    translated: String,
    languages: HashMap<String, usize>,
    /// The latest provisional words, for the live preview.
    pending_said: String,
    pending_translated: String,
}

impl PressWords {
    pub fn add(&mut self, update: &SonioxUpdate) {
        for t in &update.final_tokens {
            if t.is_mark() {
                continue;
            }
            if t.is_translation() {
                self.translated.push_str(&t.text);
                continue;
            }
            self.said.push_str(&t.text);
            if let Some(lang) = t.language.as_deref().filter(|l| !l.is_empty()) {
                *self.languages.entry(lang.to_string()).or_default() += t.text.chars().count();
            }
        }
        self.pending_said.clear();
        self.pending_translated.clear();
        for t in &update.pending {
            if t.is_mark() {
                continue;
            }
            if t.is_translation() {
                self.pending_translated.push_str(&t.text);
            } else {
                self.pending_said.push_str(&t.text);
            }
        }
    }

    /// What the bar shows while the key is held: what I'm saying, as heard so far.
    pub fn live_said(&self) -> String {
        format!("{}{}", self.said, self.pending_said).trim().to_string()
    }

    /// The press as heard; None when nothing was. Said in the room's own language already, it
    /// goes out as it was said (Soniox translates nothing then).
    pub fn result(&self, from: &str, to: &str) -> Option<Heard> {
        let original = self.said.trim();
        if original.is_empty() {
            return None;
        }
        let lang = self
            .languages
            .iter()
            .max_by_key(|(_, n)| **n)
            .map(|(l, _)| l.clone())
            .unwrap_or_else(|| key(from).to_string());
        let translation = self.translated.trim();
        let translation = if translation.is_empty() {
            (lang == key(to)).then(|| original.to_string())
        } else {
            Some(translation.to_string())
        };
        Some(Heard { lang, original: original.to_string(), translation })
    }
}

/// "pt-BR" → "pt".
pub fn key(code: &str) -> &str {
    let head = code.split('-').next().unwrap_or("");
    if head.is_empty() { "en" } else { head }
}

/// The room's language: the chosen one, else the language heard most in the subtitles, else
/// English; never my own (then English, or Spanish when I speak English).
pub fn target_for(speak_to: &str, room: Option<&str>, mine: &str) -> String {
    if speak_to != "room" && !speak_to.is_empty() {
        return speak_to.to_string();
    }
    let room = room.unwrap_or("en");
    if key(room) == key(mine) {
        if key(mine) == "en" { "es".into() } else { "en".into() }
    } else {
        room.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::soniox::SonioxToken;

    fn tok(text: &str, status: &str, lang: Option<&str>, is_final: bool) -> SonioxToken {
        SonioxToken {
            text: text.into(),
            is_final,
            status: status.into(),
            language: lang.map(str::to_string),
            start_ms: None,
            end_ms: None,
            speaker: None,
        }
    }

    #[test]
    fn silence_is_not_speech_and_a_voice_is() {
        let quiet = vec![30i16; 16_000];
        assert!(!measure(&quiet).spoken());
        let mut voice = vec![30i16; 16_000];
        for (i, s) in voice.iter_mut().enumerate().skip(4_000).take(8_000) {
            *s = ((i as f64 * 0.07).sin() * 3_000.0) as i16;
        }
        let m = measure(&voice);
        assert!(m.spoken(), "{}", m.summary());
    }

    #[test]
    fn fillers() {
        assert!(filler("Hmm."));
        assert!(filler("um, uh"));
        assert!(filler("Hmmmm"));
        assert!(filler("Ahhh, mmm"));
        assert!(filler("é..."));
        assert!(filler("Tradução:"));
        assert!(!filler("Hum, acho que sim."));
        assert!(!filler("Obrigado a todos."));
    }

    #[test]
    fn press_words_keep_finals_and_translation() {
        let mut w = PressWords::default();
        w.add(&SonioxUpdate {
            final_tokens: vec![
                tok("Bom", "original", Some("pt"), true),
                tok(" dia", "original", Some("pt"), true),
                tok("Good", "translation", Some("en"), true),
            ],
            pending: vec![tok(" morning", "translation", Some("en"), false), tok(" a todos", "original", Some("pt"), false)],
        });
        assert_eq!(w.live_said(), "Bom dia a todos");
        w.add(&SonioxUpdate {
            final_tokens: vec![tok(" morning", "translation", Some("en"), true), tok("<end>", "none", None, true)],
            pending: vec![],
        });
        let heard = w.result("pt", "en").unwrap();
        assert_eq!(heard.lang, "pt");
        assert_eq!(heard.original, "Bom dia");
        assert_eq!(heard.translation.as_deref(), Some("Good morning"));
    }

    #[test]
    fn said_in_the_room_language_goes_as_said() {
        let mut w = PressWords::default();
        w.add(&SonioxUpdate { final_tokens: vec![tok("Thanks", "original", Some("en"), true)], pending: vec![] });
        assert_eq!(w.result("pt", "en").unwrap().translation.as_deref(), Some("Thanks"));
        assert_eq!(w.result("pt", "es").unwrap().translation, None);
        assert!(PressWords::default().result("pt", "en").is_none());
    }

    #[test]
    fn targets() {
        assert_eq!(target_for("room", Some("es"), "pt"), "es");
        assert_eq!(target_for("room", None, "pt"), "en");
        assert_eq!(target_for("room", Some("pt"), "pt"), "en");
        assert_eq!(target_for("room", Some("en"), "en"), "es");
        assert_eq!(target_for("fr", Some("es"), "pt"), "fr");
    }
}
