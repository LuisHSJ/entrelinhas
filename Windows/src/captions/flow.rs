//! Turns Soniox's token stream into subtitles and sentences. Ported from the old Entrelinhas
//! (C#) `LiveCaptions.cs`.
//!
//! Spoken words arrive one by one (provisional, then final); their translation arrives in final
//! pieces a clause at a time, just after the clause's words turn final; `<end>` comes after the
//! translation, when Soniox hears the speaker stop. A sentence ends at `<end>`, or earlier at a
//! full stop once its translation has caught up, so a long talk without pauses still comes out a
//! sentence at a time. Not thread-safe: fed from the stream's receive loop only.

use serde::Serialize;

use super::soniox::{SonioxToken, SonioxUpdate};

/// A finished sentence: what was said, its translation (None when it was already in the target
/// language), the spoken language, and where it was in the audio (seconds).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSentence {
    pub original: String,
    pub translation: Option<String>,
    pub lang: Option<String>,
    pub start: f64,
    pub end: f64,
}

/// The subtitles as one running text: `text` is its newest stretch, which starts `start` UTF-16
/// units into everything shown since listening began and only ever grows at the end; `tail` is
/// what follows it for now and may still change (words heard but not confirmed yet).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionFlow {
    pub start: u64,
    pub text: String,
    pub tail: String,
}

const FLOW_KEPT: usize = 4000;
const FLOW_SHOWN: usize = 800;

#[derive(Debug, Default)]
pub struct LiveCaptions {
    original: String,
    translation: String,
    pending_original: String,
    pending_translation: String,
    lang: Option<String>,
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    translates: bool,
    last_done: Option<LiveSentence>,
    last_translates: bool,
    // The running text: every settled piece in the order it came, sentences a space apart.
    flow: String,
    flow_chars: usize,
    flow_start: u64,
    flow_break: bool,
    flow_tail: String,
    // Words confirmed since the last piece of translation came.
    awaiting: String,
    awaiting_pending: String,
    /// The language of the newest word waiting.
    awaiting_lang: Option<String>,
    awaiting_end: i64,
    confirmed_end: i64,
    confirmed_tail: String,
    /// Sentences finished (or amended) since the last `take_sentences`.
    done: Vec<LiveSentence>,

    /// The last few words said that are settled, as the stream heard them.
    pub settled_tail: String,
    /// How far into the audio (ms) the subtitles are settled.
    pub settled_through_ms: i64,
    /// Whether the speech right now is being translated (its newest word was).
    pub translating: bool,
}

impl LiveCaptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn lang(&self) -> Option<&str> {
        self.lang.as_deref()
    }

    /// The subtitles as running text: translations as they come final, and speech already in
    /// the target language word by word, its unconfirmed words as the tail.
    pub fn flow(&self) -> CaptionFlow {
        let skip = self.flow_chars.saturating_sub(FLOW_SHOWN);
        let (head, text) = split_chars(&self.flow, skip);
        CaptionFlow {
            start: self.flow_start + utf16_len(head),
            text: text.to_string(),
            tail: self.flow_tail.clone(),
        }
    }

    /// The words said and not translated yet, up to the last whole word, with where the last
    /// of them ended (ms) and their language: what a draft translation is made of.
    pub fn awaiting(&self) -> (String, Option<String>, i64) {
        let mut text = format!("{}{}", self.awaiting, self.awaiting_pending);
        if !self.awaiting_pending.is_empty() {
            if let Some(last) = text.chars().last() {
                if !(last.is_ascii_punctuation() || last.is_whitespace()) {
                    text = match text.rfind(' ') {
                        Some(i) if i > 0 => text[..i].to_string(),
                        _ => String::new(),
                    };
                }
            }
        }
        (text.trim().to_string(), self.awaiting_lang.clone().or_else(|| self.lang.clone()), self.awaiting_end)
    }

    /// The sentences finished since the last call (an amended one comes again, whole).
    pub fn take_sentences(&mut self) -> Vec<LiveSentence> {
        std::mem::take(&mut self.done)
    }

    fn settle_mark(&mut self) {
        if self.confirmed_end <= self.settled_through_ms {
            return;
        }
        self.settled_through_ms = self.confirmed_end;
        self.settled_tail = self.confirmed_tail.clone();
    }

    fn settle_text(&mut self, text: &str) {
        let mut text = text;
        if self.flow.is_empty() || self.flow_break {
            text = text.trim_start();
            if text.is_empty() {
                return;
            }
            if !self.flow.is_empty() && !self.flow.ends_with(char::is_whitespace) {
                self.push_flow(" ");
            }
            self.flow_break = false;
        }
        self.push_flow(text);
    }

    fn push_flow(&mut self, text: &str) {
        self.flow.push_str(text);
        self.flow_chars += text.chars().count();
        if self.flow_chars > FLOW_KEPT {
            let cut = self.flow_chars - FLOW_KEPT / 2;
            let (head, rest) = split_chars(&self.flow, cut);
            self.flow_start += utf16_len(head);
            self.flow = rest.to_string();
            self.flow_chars -= cut;
        }
    }

    pub fn add(&mut self, u: &SonioxUpdate) {
        for t in &u.final_tokens {
            if t.is_end() {
                self.close();
                continue;
            }
            if t.is_mark() {
                continue;
            }
            // What the subtitles show: translations, and words that need none. (A translation
            // late for its sentence carries on where that sentence stopped.)
            if t.is_translation() && self.original.is_empty() && self.last_done.is_some() && !self.flow.is_empty() {
                self.push_flow(&t.text);
            } else if t.is_translation() || t.status == "none" {
                self.settle_text(&t.text);
            }
            if !t.is_translation() {
                self.confirmed_end = t.end_ms.unwrap_or(self.confirmed_end);
                self.confirmed_tail.push_str(&t.text);
                let n = self.confirmed_tail.chars().count();
                if n > 120 {
                    self.confirmed_tail = split_chars(&self.confirmed_tail, n - 80).1.to_string();
                }
            }
            if t.is_translation() {
                self.awaiting.clear();
                self.settle_mark();
            } else if t.status == "original" {
                self.awaiting.push_str(&t.text);
                self.awaiting_end = t.end_ms.unwrap_or(self.awaiting_end);
                self.translating = true;
            } else {
                self.settle_mark();
                self.translating = false;
            }
            if t.is_translation() {
                // A sentence closed before its translation was all in: the rest is the last one's.
                if self.original.is_empty() {
                    if let Some(prev) = self.last_done.as_mut() {
                        let mut tr = prev.translation.clone().unwrap_or_default();
                        tr.push_str(&t.text);
                        prev.translation = Some(tr);
                        self.done.push(prev.clone());
                        continue;
                    }
                }
                self.translation.push_str(&t.text);
                continue;
            }
            if self.original.is_empty() {
                self.start_ms = t.start_ms;
            }
            self.original.push_str(&t.text);
            self.end_ms = t.end_ms.or(self.end_ms);
            if t.language.is_some() {
                self.lang = t.language.clone();
            }
            if t.status == "original" {
                self.translates = true;
            }
        }

        let visible = |t: &&SonioxToken| !t.is_mark();
        self.pending_original = u
            .pending
            .iter()
            .filter(visible)
            .filter(|t| !t.is_translation())
            .map(|t| t.text.as_str())
            .collect();
        let waiting: Vec<&SonioxToken> = u.pending.iter().filter(visible).filter(|t| t.status == "original").collect();
        self.awaiting_pending = waiting.iter().map(|t| t.text.as_str()).collect();
        self.awaiting_lang = waiting.iter().rev().find_map(|t| t.language.clone());
        if let Some(max) = waiting.iter().filter_map(|t| t.end_ms).max() {
            self.awaiting_end = max;
        }
        if let Some(newest) = u.pending.iter().filter(visible).filter(|t| !t.is_translation()).last() {
            self.translating = newest.status == "original";
        }
        self.flow_tail = u
            .pending
            .iter()
            .filter(visible)
            .filter(|t| t.status == "none")
            .map(|t| t.text.as_str())
            .collect();
        // After a sentence the next starts a space on, as it will once it settles.
        if self.flow.is_empty() {
            self.flow_tail = self.flow_tail.trim_start().to_string();
        } else if self.flow_break {
            let next = self.flow_tail.trim_start();
            if !next.is_empty() {
                self.flow_tail = format!(" {next}");
            }
        }
        if u.pending.iter().any(|t| t.status == "original") {
            self.translates = true;
        }
        self.pending_translation = u.pending.iter().filter(|t| t.is_translation()).map(|t| t.text.as_str()).collect();
        // Words already heard past the full stop belong to the next sentence: they stay pending.
        if self.sentence_ends() {
            self.close();
        }
    }

    /// A full stop on the spoken words, and their translation in up to its own full stop.
    fn sentence_ends(&self) -> bool {
        let said = self.original.trim_end();
        if said.is_empty() || !ends(said) {
            return false;
        }
        if !self.translates {
            return true;
        }
        let done = self.translation.trim_end();
        !done.is_empty() && ends(done)
    }

    /// Ends the sentence in progress (also when listening stops).
    pub fn close(&mut self) {
        let said = self.original.trim().to_string();
        if !said.is_empty() {
            let done = self.translation.trim().to_string();
            let start = self.start_ms.unwrap_or(0) as f64 / 1000.0;
            let end = self.end_ms.or(self.start_ms).unwrap_or(0) as f64 / 1000.0;
            let sentence = LiveSentence {
                original: said,
                translation: if self.translates && !done.is_empty() { Some(done) } else { None },
                lang: self.lang.clone(),
                start,
                end,
            };
            self.last_translates = self.translates;
            self.done.push(sentence.clone());
            self.last_done = Some(sentence);
        }
        self.original.clear();
        self.translation.clear();
        self.start_ms = None;
        self.end_ms = None;
        self.translates = false;
        self.flow_break = true;
        self.awaiting.clear();
        self.settle_mark();
    }
}

fn ends(s: &str) -> bool {
    matches!(s.chars().last(), Some('.' | '?' | '!' | '。' | '？' | '！' | '…'))
}

/// Splits after the first `n` chars.
fn split_chars(s: &str, n: usize) -> (&str, &str) {
    match s.char_indices().nth(n) {
        Some((i, _)) => s.split_at(i),
        None => (s, ""),
    }
}

fn utf16_len(s: &str) -> u64 {
    s.encode_utf16().count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(text: &str, is_final: bool, status: &str, end: Option<i64>) -> SonioxToken {
        SonioxToken {
            text: text.into(),
            is_final,
            status: status.into(),
            language: Some("en".into()),
            start_ms: end.map(|e| e - 100),
            end_ms: end,
            speaker: None,
        }
    }

    fn update(final_tokens: Vec<SonioxToken>, pending: Vec<SonioxToken>) -> SonioxUpdate {
        SonioxUpdate { final_tokens, pending }
    }

    #[test]
    fn translated_speech_shows_only_the_translation() {
        let mut c = LiveCaptions::new();
        c.add(&update(vec![tok("Hello", true, "original", Some(300)), tok(" world.", true, "original", Some(600))], vec![]));
        assert_eq!(c.flow().text, "");
        assert!(c.translating);
        assert_eq!(c.awaiting().0, "Hello world.");
        c.add(&update(vec![tok("Olá", true, "translation", None), tok(" mundo.", true, "translation", None)], vec![]));
        assert_eq!(c.flow().text, "Olá mundo.");
        assert_eq!(c.settled_through_ms, 600);
        let s = c.take_sentences();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].translation.as_deref(), Some("Olá mundo."));
    }

    #[test]
    fn speech_in_the_target_language_flows_word_by_word() {
        let mut c = LiveCaptions::new();
        c.add(&update(vec![tok("Bom", true, "none", Some(200))], vec![tok(" dia", false, "none", Some(400))]));
        let f = c.flow();
        assert_eq!(f.text, "Bom");
        assert_eq!(f.tail, " dia");
        c.add(&update(vec![tok(" dia.", true, "none", Some(400))], vec![]));
        c.add(&update(vec![tok("Tudo", true, "none", Some(900))], vec![]));
        assert_eq!(c.flow().text, "Bom dia. Tudo");
    }

    #[test]
    fn a_late_translation_amends_the_last_sentence() {
        let mut c = LiveCaptions::new();
        c.add(&update(vec![tok("Hi", true, "original", Some(200)), tok("<end>", true, "none", None)], vec![]));
        assert!(c.take_sentences()[0].translation.is_none());
        c.add(&update(vec![tok("Oi", true, "translation", None)], vec![]));
        let s = c.take_sentences();
        assert_eq!(s[0].translation.as_deref(), Some("Oi"));
    }

    #[test]
    fn flow_start_counts_what_was_dropped() {
        let mut c = LiveCaptions::new();
        let word = "palavra ".repeat(100);
        for _ in 0..10 {
            c.add(&update(vec![tok(&word, true, "none", Some(1))], vec![]));
        }
        let f = c.flow();
        assert_eq!(f.text.chars().count(), FLOW_SHOWN);
        assert_eq!(f.start as usize + f.text.len(), word.len() * 10);
    }
}
