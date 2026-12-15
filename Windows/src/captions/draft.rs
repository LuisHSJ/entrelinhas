//! Draft translation. Soniox hands over its translation some eight words at a time, 1 s after
//! the last of them and 2–5 s after the first (measured on a live talk): the subtitles stood
//! still, then jumped half a sentence. Meanwhile the words themselves are known 1 s after they
//! are said (0.2–0.4 s when this computer hears them too, see `hearing`). So the words not
//! translated yet are translated here, as they grow, and what comes back is the subtitles' tail:
//! dimmer, free to change, and gone the moment Soniox's own translation of those words arrives
//! and takes its place for good. Ported from the old Entrelinhas' `ListenEngine.cs`.
//!
//! The draft is made on this computer (OPUS-MT, some 30 ms a clause) when its models are
//! installed, else by Google (160 ms and more, a few times a second at most).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;
use tracing::{debug, info, warn};

use super::flow::{CaptionFlow, LiveCaptions};
use super::hearing::LocalHearing;
use super::marian::Marian;

/// Google is asked at most this often, and its answer waited for this long.
const GOOGLE_EVERY: Duration = Duration::from_millis(300);
const GOOGLE_PATIENCE: Duration = Duration::from_millis(800);
/// The language both local models are told to write.
const BRAZILIAN: &str = ">>pob<<";

/// Which local model reads a language: English its own; Spanish and its Romance sisters the
/// other (only Spanish was tried). None: no model here, Google is asked.
fn model_for(from: &str) -> Option<&'static str> {
    match from.split('-').next().unwrap_or("") {
        "en" => Some("en"),
        "es" | "fr" | "it" | "ca" | "gl" | "ro" => Some("roa"),
        _ => None,
    }
}

/// Makes drafts: on this computer when the models are there, else through Google. Shared by
/// every session (a loaded model takes 0.4–0.5 GB and a moment to load).
pub struct DraftTranslator {
    /// `captions-draft` in the models folder.
    folder: PathBuf,
    loaded: Mutex<HashMap<&'static str, Marian>>,
    failed: AtomicBool,
    http: reqwest::Client,
    google_rest_until: Mutex<Option<Instant>>,
}

impl DraftTranslator {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            loaded: Mutex::new(HashMap::new()),
            failed: AtomicBool::new(false),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default(),
            google_rest_until: Mutex::new(None),
        }
    }

    /// Whether a draft from `from` into Portuguese is made on this computer.
    pub fn local(&self, from: &str, to: &str) -> bool {
        !self.failed.load(Ordering::SeqCst)
            && to.starts_with("pt")
            && model_for(from).is_some_and(|m| self.folder.join(m).join("config.json").is_file())
    }

    /// Lets the loaded models go (when the subtitles stop).
    pub fn unload(&self) {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// On this computer (blocks some 30 ms; the first time a model loads, a second or two).
    pub fn translate_here(&self, text: &str, from: &str) -> Option<String> {
        let which = model_for(from)?;
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if self.failed.load(Ordering::SeqCst) {
            return None;
        }
        if !loaded.contains_key(which) {
            let started = Instant::now();
            // Two threads: 30 ms a clause; one took 50, four gained little.
            match Marian::load(&self.folder.join(which), 2) {
                Ok(m) => {
                    info!(model = which, ms = started.elapsed().as_millis() as u64, "captions: draft model ready");
                    loaded.insert(which, m);
                }
                Err(e) => {
                    warn!(error = %e, "captions: draft model failed; drafts go to Google");
                    self.failed.store(true, Ordering::SeqCst);
                    return None;
                }
            }
        }
        let model = loaded.get_mut(which)?;
        let tag = if model.knows(BRAZILIAN) { BRAZILIAN } else { "" };
        // A sentence at a time, as the models learned: given two, they tend to drop one.
        let said: Result<Vec<String>, _> = sentences(text).into_iter().map(|s| model.translate(s, tag)).collect();
        match said {
            Ok(t) => Some(t.join(" ")),
            Err(e) => {
                warn!(error = %e, "captions: draft model failed; drafts go to Google");
                self.failed.store(true, Ordering::SeqCst);
                loaded.clear();
                None
            }
        }
    }

    /// Through Google's free endpoint (as the Mac Resonant and the old Entrelinhas did). None
    /// when it fails or asks us to slow down (then it rests 10 s).
    pub async fn translate_google(&self, text: &str, from: &str, to: &str) -> Option<String> {
        if let Some(until) = *self.google_rest_until.lock().unwrap_or_else(|e| e.into_inner()) {
            if Instant::now() < until {
                return None;
            }
        }
        let url = reqwest::Url::parse_with_params(
            "https://translate.googleapis.com/translate_a/single",
            &[("client", "gtx"), ("sl", from), ("tl", to), ("dt", "t"), ("q", text)],
        )
        .ok()?;
        let res = self.http.get(url).send().await.ok()?;
        if !res.status().is_success() {
            debug!(status = res.status().as_u16(), "captions: google draft failed");
            if res.status().as_u16() == 429 {
                *self.google_rest_until.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(Instant::now() + Duration::from_secs(10));
            }
            return None;
        }
        let doc: Value = res.json().await.ok()?;
        let out: String = doc
            .get(0)?
            .as_array()?
            .iter()
            .filter_map(|seg| seg.get(0).and_then(Value::as_str))
            .collect();
        (!out.is_empty()).then_some(out)
    }
}

/// `text` cut after each full stop, question or exclamation mark that another sentence follows.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut from = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !matches!(c, '.' | '?' | '!' | '…') {
            continue;
        }
        let after = i + c.len_utf8();
        let mut rest = text[after..].chars();
        if rest.next().is_some_and(char::is_whitespace)
            && rest.next().is_some_and(|n| n.is_uppercase() || n.is_numeric() || matches!(n, '¿' | '¡' | '"' | '“'))
            // Not an abbreviation ("Dr. Silva", "J. Edgar").
            && text[from..i].split_whitespace().last().is_some_and(|w| w.chars().count() > 2 || c != '.')
        {
            out.push(text[from..after].trim());
            from = after;
        }
    }
    let last = text[from..].trim();
    if !last.is_empty() {
        out.push(last);
    }
    out
}

#[derive(Default)]
struct DraftState {
    /// What Soniox has settled, and its own tail.
    settled: CaptionFlow,
    /// What the stream last said of itself: its words still waiting for a translation.
    stream_waiting: (String, Option<String>),
    settled_through: i64,
    settled_tail: String,
    translating: bool,
    spoken_lang: Option<String>,
    /// The words the draft is (to be) made of, and their language.
    waiting_text: String,
    waiting_lang: Option<String>,
    draft_tail: String,
    draft_for: String,
    draft_asked: String,
    epoch: u64,
    busy: bool,
    last_google: Option<Instant>,
    shown: CaptionFlow,
    stopped: bool,
}

/// One session's drafts. Fed by the stream (`stream_moved`) and by the local recognizer
/// (`heard`); says what the subtitles are now through `emit`.
pub struct Drafter {
    state: Mutex<DraftState>,
    translator: Arc<DraftTranslator>,
    hearing: Mutex<Option<Arc<LocalHearing>>>,
    target: String,
    /// Off: the subtitles are only what Soniox gives.
    enabled: bool,
    /// Google is never asked: the subtitles are being made on this computer alone.
    offline: bool,
    rt: tokio::runtime::Handle,
    emit: Box<dyn Fn(CaptionFlow) + Send + Sync>,
}

impl Drafter {
    pub fn new(
        translator: Arc<DraftTranslator>,
        target: &str,
        enabled: bool,
        offline: bool,
        rt: tokio::runtime::Handle,
        emit: Box<dyn Fn(CaptionFlow) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(DraftState::default()),
            translator,
            hearing: Mutex::new(None),
            target: target.to_string(),
            enabled,
            offline,
            rt,
            emit,
        })
    }

    fn lock(&self) -> MutexGuard<'_, DraftState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_hearing(&self, hearing: Option<Arc<LocalHearing>>) {
        *self.hearing.lock().unwrap_or_else(|e| e.into_inner()) = hearing;
    }

    pub fn stop(&self) {
        self.lock().stopped = true;
        if let Some(h) = self.hearing.lock().unwrap_or_else(|e| e.into_inner()).take() {
            h.stop();
        }
    }

    /// The stream moved on: `landed` when a piece of Soniox's translation (or the sentence's
    /// end) came, which the draft so far was standing in for.
    pub fn stream_moved(self: &Arc<Self>, c: &LiveCaptions, landed: bool) {
        let mut st = self.lock();
        st.settled = c.flow();
        let (text, lang, _) = if self.enabled { c.awaiting() } else { Default::default() };
        st.stream_waiting = (text, lang);
        st.settled_through = c.settled_through_ms;
        st.settled_tail = c.settled_tail.clone();
        st.translating = c.translating;
        st.spoken_lang = c.lang().map(str::to_string);
        self.waiting(&mut st);
        if st.waiting_text.is_empty() {
            st.draft_tail.clear();
            st.draft_for.clear();
            st.draft_asked.clear();
            st.epoch += 1;
        } else if landed {
            // The words still waiting keep their share of the draft until their own comes
            // (a moment later): clearing it made the subtitles' end blink at every piece.
            st.draft_tail = carry_draft(&st.draft_tail, &st.draft_for, &st.waiting_text);
            st.draft_for = if st.draft_tail.is_empty() { String::new() } else { st.waiting_text.clone() };
            st.epoch += 1;
        }
        self.publish(&mut st);
        self.ask(&mut st);
    }

    /// The local recognizer heard more: the draft follows, without waiting for the stream.
    pub fn heard(self: &Arc<Self>) {
        let mut st = self.lock();
        if self.waiting(&mut st) {
            self.ask(&mut st);
        }
    }

    /// Sets what waits for a draft: from the local recognizer while the speech is being
    /// translated and it has words past what is settled; else the stream's own words. False
    /// when nothing changed.
    fn waiting(&self, st: &mut DraftState) -> bool {
        let (mut text, mut lang) = st.stream_waiting.clone();
        if st.translating && self.enabled {
            if let Some(h) = self.hearing.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                h.set_settled(st.settled_through);
                let (heard, _) = h.since(st.settled_through, &st.settled_tail);
                if !heard.is_empty() {
                    text = heard;
                    lang = st.spoken_lang.clone().or(lang);
                }
            }
        }
        if text == st.waiting_text {
            return false;
        }
        st.waiting_text = text;
        st.waiting_lang = lang;
        true
    }

    /// The subtitles are what is settled, then Soniox's own tail or the draft.
    fn publish(&self, st: &mut DraftState) {
        let flow = if !st.settled.tail.is_empty() || st.draft_tail.is_empty() {
            st.settled.clone()
        } else {
            CaptionFlow { tail: st.draft_tail.clone(), ..st.settled.clone() }
        };
        if flow != st.shown {
            st.shown = flow.clone();
            (self.emit)(flow);
        }
    }

    /// One request at a time, only for new words; Google not more often than GOOGLE_EVERY.
    fn ask(self: &Arc<Self>, st: &mut DraftState) {
        if st.busy || st.stopped || st.waiting_text.is_empty() || st.waiting_text == st.draft_asked {
            return;
        }
        let Some(lang) = st.waiting_lang.clone() else { return };
        let lang = lang.split('-').next().unwrap_or("en").to_lowercase();
        if self.target.starts_with(&lang) {
            return;
        }
        let text = st.waiting_text.clone();
        let epoch = st.epoch;
        let local = self.translator.local(&lang, &self.target);
        if self.offline && !local {
            return;
        }
        let wait = if local {
            Duration::ZERO
        } else {
            st.last_google.map(|t| GOOGLE_EVERY.saturating_sub(t.elapsed())).unwrap_or(Duration::ZERO)
        };
        if !local {
            st.last_google = Some(Instant::now() + wait);
        }
        st.busy = true;
        st.draft_asked = text.clone();
        let me = Arc::clone(self);
        let target = self.target.clone();
        self.rt.spawn(async move {
            let got = if local {
                let tr = Arc::clone(&me.translator);
                let (t, l) = (text.clone(), lang.clone());
                tokio::task::spawn_blocking(move || tr.translate_here(&t, &l)).await.ok().flatten()
            } else {
                tokio::time::sleep(wait).await;
                // A slow answer is dropped rather than waited for: the words have moved on by then.
                tokio::time::timeout(GOOGLE_PATIENCE, me.translator.translate_google(&text, &lang, &target))
                    .await
                    .ok()
                    .flatten()
            };
            me.answered(epoch, &text, got);
        });
    }

    fn answered(self: &Arc<Self>, epoch: u64, source: &str, got: Option<String>) {
        let mut st = self.lock();
        st.busy = false;
        // Words Soniox has translated since are on screen already: this draft is late for them.
        if let Some(got) = got.filter(|g| !g.is_empty()) {
            if epoch == st.epoch && !st.stopped {
                st.draft_tail = draft_tail(&st.settled.text, source, &got);
                st.draft_for = source.to_string();
                self.publish(&mut st);
            }
        }
        self.ask(&mut st);
    }
}

/// What is left of a draft made for the words `was` once Soniox has translated all of them
/// but `now`, their end: as much of the draft's end as `now` is of `was`, counted in words.
/// Only roughly right (the two languages don't go word for word), and only until the draft
/// for `now` alone arrives. Empty when `now` isn't the end of `was`.
pub fn carry_draft(tail: &str, was: &str, now: &str) -> String {
    if tail.is_empty() || now.is_empty() || now.len() >= was.len() || !was.ends_with(now) {
        return String::new();
    }
    let words: Vec<&str> = tail.split_whitespace().collect();
    let all = was.split_whitespace().count().max(1);
    let left = now.split_whitespace().count();
    let keep = (words.len() as f64 * left as f64 / all as f64).round() as usize;
    if keep == 0 {
        return String::new();
    }
    format!(" {}", words[words.len() - keep.min(words.len())..].join(" "))
}

/// A draft as it follows `before` on screen: a space on, and not capitalized when it carries
/// on a sentence (the translator capitalizes whatever it is given, a clause's middle too).
pub fn draft_tail(before: &str, source: &str, draft: &str) -> String {
    const STOPS: &[char] = &['.', '!', '?', '…'];
    let mut draft = draft.trim().to_string();
    // The translator ends whatever it is given as a sentence; a clause still being said isn't one.
    let said_ends = source.trim_end().chars().last().is_some_and(|c| STOPS.contains(&c));
    if draft.ends_with('.') && !draft.ends_with("..") && !source.trim().is_empty() && !said_ends {
        draft.pop();
        draft = draft.trim_end().to_string();
    }
    if draft.is_empty() {
        return String::new();
    }
    let carries_on = before.trim_end().chars().last().is_some_and(|c| !STOPS.contains(&c));
    let mut chars = draft.chars();
    let (first, second) = (chars.next(), chars.next());
    if carries_on
        && source.chars().next().is_some_and(char::is_lowercase)
        && first.is_some_and(char::is_uppercase)
        && !second.is_some_and(char::is_uppercase)
    {
        let first = first.unwrap_or_default();
        draft = first.to_lowercase().chain(draft.chars().skip(1)).collect();
    }
    if before.is_empty() { draft } else { format!(" {draft}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clause_is_not_a_sentence() {
        assert_eq!(draft_tail("Olá.", "and then we", "E então nós."), " E então nós");
        assert_eq!(draft_tail("Nós vimos", "and then we left.", "E então nós saímos."), " e então nós saímos.");
        assert_eq!(draft_tail("", "OK so", "OK então."), "OK então");
    }

    #[test]
    fn the_words_still_waiting_keep_their_share() {
        assert_eq!(carry_draft(" um dois três quatro", "one two three four", "three four"), " três quatro");
        assert_eq!(carry_draft(" um dois", "one two", "other"), "");
    }

    #[test]
    fn text_is_cut_into_sentences() {
        assert_eq!(sentences("So, you know. We left. And you?"), ["So, you know.", "We left.", "And you?"]);
        assert_eq!(sentences("It was 3.5 percent for Dr. Silva"), ["It was 3.5 percent for Dr. Silva"]);
        assert_eq!(sentences("No puedo. ¿Y tú?"), ["No puedo.", "¿Y tú?"]);
        assert!(sentences("  ").is_empty());
    }

    #[test]
    fn languages_go_to_their_model() {
        assert_eq!(model_for("en"), Some("en"));
        assert_eq!(model_for("es-ES"), Some("roa"));
        assert_eq!(model_for("de"), None);
    }
}

/// With the real models (ENTRELINHAS_DRAFT_MODELS=<folder with en/ and roa/>):
/// `cargo test --release draft_models_translate -- --ignored --nocapture`.
#[cfg(test)]
mod real_models {
    use super::*;

    #[test]
    #[ignore]
    fn draft_models_translate() {
        let Some(dir) = std::env::var_os("ENTRELINHAS_DRAFT_MODELS") else { return };
        let t = DraftTranslator::new(PathBuf::from(dir));
        assert!(t.local("en", "pt"));
        for (text, lang) in [
            ("and then we went to the store to buy some", "en"),
            ("The first idea is simple: write down what you are going to build before you build it.", "en"),
            ("y luego fuimos a la tienda para comprar", "es"),
            ("Hoy vamos a hablar de cómo los equipos pequeños pueden trabajar mejor.", "es"),
        ] {
            let _ = t.translate_here(text, lang); // the first call loads the model
            let started = Instant::now();
            let out = t.translate_here(text, lang);
            println!("{lang} {:>4} ms  {text}  →  {out:?}", started.elapsed().as_millis());
            assert!(out.is_some_and(|o| !o.is_empty()));
        }
    }
}
