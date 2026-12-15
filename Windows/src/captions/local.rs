//! The subtitles made wholly on this computer, for whoever has no Soniox key or wants nothing
//! in the cloud. Two recognizers hear the same audio. The streaming one (`hearing`) gives words
//! a moment after they are said, but gets one in six wrong: its words are the subtitles' tail.
//! When a phrase ends (`phrases`) the dictation model hears it again whole, with half the
//! mistakes, and that text, translated here too, is what stays.
//!
//! Both sides speak the stream's language (`SonioxUpdate`), so the running text, the meeting's
//! transcript and the bar are the same whoever is listening.
//!
//! On a computer that can't keep up, less is done: first the second hearing goes, or, when it is
//! the streaming recognizer that falls behind, the subtitles come a phrase at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use sherpa_onnx::{OnlineRecognizer, OnlineStream};
use tracing::{info, warn};

use super::draft::DraftTranslator;
use super::flow::LiveCaptions;
use super::phrases::{Phrase, Phraser, Words};
use super::soniox::{SonioxToken, SonioxUpdate};
use super::{CaptionEvent, PAUSE_AFTER, PREROLL, hearing, is_sound, lang};
use crate::models::stt::LocalSttEngine;
use crate::models::transcribe_ffi::TranscriptStyle;

const RATE: f64 = 16_000.0;
/// The language the subtitles are in.
const TARGET: &str = "pt";
/// A word may still be growing while its last piece is this fresh (seconds): it waits.
const FRESH: f64 = 0.25;
/// With no sound for this long the streaming recognizer rests (it takes half a core).
const REST_AFTER: f64 = 3.0;
/// The streaming recognizer this far behind (chunks of 100 ms) can't keep up.
const TOO_FAR_BEHIND: usize = 80;
/// This many phrases waiting: they are taken as first heard until the queue is back to none.
const TOO_MANY_WAITING: usize = 3;
/// Hearing a phrase again should take well under the time it took to say. This many in a row
/// over `TOO_SLOW` of it: the second hearing goes, and the streaming recognizer gets its share.
const TOO_SLOW: f64 = 0.6;
const SLOW_IN_A_ROW: u32 = 3;
const TOO_SLOW_HERE: &str = "Este computador não acompanha a fala em tempo real. Feche outros programas pesados e tente de novo.";
/// The recognizer carries its whole text along: past this many pieces it starts over at a pause.
const LONG_TEXT: usize = 300;

/// What it takes to make the subtitles here.
pub struct LocalSetup {
    /// The streaming recognizer's folder.
    pub hearing: PathBuf,
    pub translator: Arc<DraftTranslator>,
    /// The model that hears each phrase again, when it is installed.
    pub again: Option<(LocalSttEngine, String)>,
}

/// Who hears about it.
pub struct LocalOut {
    /// The subtitles moved on (true: a phrase was settled).
    pub moved: Box<dyn Fn(&LiveCaptions, bool) + Send + Sync>,
    pub event: Box<dyn Fn(CaptionEvent) + Send + Sync>,
}

/// A word the streaming recognizer heard: when its first piece came and its last (seconds).
#[derive(Debug, Clone, PartialEq)]
struct Word {
    text: String,
    start: f64,
    end: f64,
}

/// The audio's way in: chunks of 100 ms, never waiting.
pub struct LocalFeed {
    tx: Sender<Vec<i16>>,
    queued: Arc<AtomicUsize>,
    /// Set: what is still to be heard or translated no longer matters.
    pub stop: Arc<AtomicBool>,
}

impl LocalFeed {
    /// False when nobody listens anymore.
    pub fn feed(&self, chunk: Vec<i16>) -> bool {
        self.queued.fetch_add(1, Ordering::SeqCst);
        self.tx.send(chunk).is_ok()
    }

    #[cfg(test)]
    fn queued(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }
}

/// Starts listening; it ends (with `Ended`) when the feed is dropped and everything heard is out.
pub fn start(setup: LocalSetup, out: LocalOut) -> anyhow::Result<LocalFeed> {
    let (tx, rx) = channel();
    let queued = Arc::new(AtomicUsize::new(0));
    let waiting = Arc::clone(&queued);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("captions-local".into())
        .spawn(move || {
            let out = Arc::new(out);
            let error = listen(setup, &rx, &waiting, &out, &stopped).err().map(|e| {
                warn!(error = %e, "captions: local subtitles ended");
                e.to_string()
            });
            (out.event)(CaptionEvent::Ended(error));
        })?;
    Ok(LocalFeed { tx, queued, stop })
}

/// What both threads keep: the subtitles so far and the words not settled yet.
#[derive(Default)]
struct Shared {
    captions: LiveCaptions,
    words: Vec<Word>,
    /// Settled up to here (seconds into the session).
    settled: f64,
    lang: Option<&'static str>,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The streaming recognizer with its clock set to the session's.
struct Ear {
    recognizer: OnlineRecognizer,
    stream: OnlineStream,
    offset: f64,
    words: Vec<Word>,
    pieces: usize,
}

impl Ear {
    fn open(folder: &std::path::Path) -> anyhow::Result<Self> {
        let recognizer = hearing::open(folder)?;
        let stream = recognizer.create_stream();
        stream.set_option("language", "auto");
        Ok(Self { recognizer, stream, offset: 0.0, words: vec![], pieces: 0 })
    }

    /// Starts over, its next audio being `at` seconds into the session.
    fn restart(&mut self, at: f64) {
        self.recognizer.reset(&self.stream);
        self.stream.set_option("language", "auto");
        self.offset = at;
        self.words.clear();
        self.pieces = 0;
    }

    /// True when there are new words (or more of the last).
    fn hear(&mut self, chunk: &[i16]) -> bool {
        let samples: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32768.0).collect();
        self.stream.accept_waveform(RATE as i32, &samples);
        let mut decoded = false;
        while self.recognizer.is_ready(&self.stream) {
            self.recognizer.decode(&self.stream);
            decoded = true;
        }
        if !decoded {
            return false;
        }
        let Some(r) = self.recognizer.get_result(&self.stream) else { return false };
        if r.tokens.len() == self.pieces {
            return false;
        }
        self.pieces = r.tokens.len();
        self.words = words_of(&r.tokens, &r.timestamps.unwrap_or_default(), self.offset);
        true
    }
}

/// Pieces of words (a word's first one starts with a space) put together.
fn words_of(pieces: &[String], at: &[f32], offset: f64) -> Vec<Word> {
    let mut out: Vec<Word> = vec![];
    for (i, piece) in pieces.iter().enumerate() {
        let t = offset + at.get(i).copied().unwrap_or(0.0) as f64;
        match out.last_mut() {
            Some(w) if !piece.starts_with(' ') => {
                w.text.push_str(piece.trim());
                w.end = t;
            }
            _ => out.push(Word { text: piece.trim().to_string(), start: t, end: t }),
        }
    }
    out.retain(|w| !w.text.is_empty());
    out
}

fn text_of(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn ends_sentence(text: &str) -> bool {
    matches!(text.trim_end().chars().last(), Some('.' | '?' | '!' | '…'))
}

/// The speaker stopped in the middle: the last word asks for another. A model given the phrase
/// alone puts a full stop after it all the same.
fn left_hanging(text: &str) -> bool {
    const ASK_FOR_MORE: &[&str] = &[
        "the", "a", "an", "of", "to", "and", "or", "but", "with", "for", "from", "my", "your", "our", "their", "is", "are", "because",
        "el", "la", "los", "las", "un", "una", "de", "del", "y", "o", "que", "con", "para", "por", "en", "su", "señor", "señora",
        "os", "as", "um", "uma", "do", "da", "dos", "das", "e", "ou", "com", "em", "na", "porque",
    ];
    let last = text.split_whitespace().last().unwrap_or_default();
    if last.ends_with(['?', '!', '…']) || last.ends_with("..") {
        return false;
    }
    let last = last.trim_end_matches(['.', ',']).to_lowercase();
    ASK_FOR_MORE.contains(&last.as_str())
}

struct Job {
    phrase: Phrase,
    /// What the streaming recognizer heard in it; None when it isn't listening.
    quick: Option<String>,
    /// When the last of those words began.
    last: Option<f64>,
}

/// What the two threads know of each other's pace.
struct Pace {
    /// Phrases waiting to be settled.
    waiting: AtomicUsize,
    /// There is a second hearing and it keeps up.
    again: AtomicBool,
    stop: Arc<AtomicBool>,
}

fn listen(
    setup: LocalSetup,
    rx: &Receiver<Vec<i16>>,
    queued: &AtomicUsize,
    out: &Arc<LocalOut>,
    stop: &Arc<AtomicBool>,
) -> anyhow::Result<()> {
    let started = Instant::now();
    let mut ear = Some(Ear::open(&setup.hearing).map_err(|e| anyhow::anyhow!("Os modelos das legendas não abriram: {e}"))?);
    let shared = Arc::new(Mutex::new(Shared::default()));
    let (jobs, work) = channel::<Job>();
    let pace = Arc::new(Pace {
        waiting: AtomicUsize::new(0),
        again: AtomicBool::new(setup.again.is_some()),
        stop: Arc::clone(stop),
    });
    let settler = {
        let (shared, out, pace) = (Arc::clone(&shared), Arc::clone(out), Arc::clone(&pace));
        let (translator, again) = (Arc::clone(&setup.translator), setup.again);
        std::thread::Builder::new()
            .name("captions-settle".into())
            .spawn(move || settle_all(&work, &shared, &out, &pace, &translator, again))?
    };
    info!(ms = started.elapsed().as_millis() as u64, again = pace.again.load(Ordering::SeqCst), "captions: hearing on this computer");

    let mut phraser = Phraser::new();
    // Words from before the recognizer last started over, still of use.
    let mut earlier: Vec<Word> = vec![];
    let mut clock: u64 = 0;
    let mut quiet: u64 = 0;
    let mut resting = false;
    let mut paused = false;
    // The last word given to a phrase began here: each goes in one phrase, and only one.
    let mut used = f64::NEG_INFINITY;
    let mut held: std::collections::VecDeque<Vec<i16>> = Default::default();
    // What came while the recognizer was loading is no sign of a slow computer.
    let mut limit = queued.load(Ordering::SeqCst) + TOO_FAR_BEHIND;
    for chunk in rx {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let behind = queued.fetch_sub(1, Ordering::SeqCst);
        if behind <= 5 {
            limit = TOO_FAR_BEHIND;
        }
        if behind > limit && ear.is_some() {
            let again = pace.again.load(Ordering::SeqCst);
            if again && pace.waiting.load(Ordering::SeqCst) > 1 {
                // Both are late: the second hearing goes first.
                info!(behind, "captions: no second hearing, to keep up");
                pace.again.store(false, Ordering::SeqCst);
                limit = behind + TOO_FAR_BEHIND;
            } else if !again {
                anyhow::bail!(TOO_SLOW_HERE);
            }
        }
        if behind > limit && ear.is_some() {
            info!(behind, "captions: this computer can't keep up, the subtitles come a phrase at a time");
            ear = None;
            earlier.clear();
            lock(&shared).words.clear();
        }
        let loud = is_sound(&chunk);
        quiet = if loud { 0 } else { quiet + chunk.len() as u64 };
        if loud && paused {
            paused = false;
            (out.event)(CaptionEvent::Paused(false));
        } else if !paused && quiet as f64 >= PAUSE_AFTER.as_secs_f64() * RATE {
            paused = true;
            (out.event)(CaptionEvent::Paused(true));
        }

        let mut heard = false;
        if let Some(ear) = ear.as_mut() {
            if !loud && (resting || (quiet as f64 >= REST_AFTER * RATE && phraser.idle())) {
                resting = true;
                held.push_back(chunk.clone());
                while held.len() > PREROLL {
                    held.pop_front();
                }
            } else {
                if resting {
                    resting = false;
                    let before: usize = held.iter().map(Vec::len).sum();
                    earlier.clear();
                    ear.restart((clock as f64 - before as f64) / RATE);
                    for c in held.drain(..) {
                        ear.hear(&c);
                    }
                }
                heard = ear.hear(&chunk);
            }
        }
        clock += chunk.len() as u64;
        let now = clock as f64 / RATE;

        let words: Vec<Word> = match ear.as_ref() {
            Some(ear) => earlier.iter().chain(ear.words.iter()).cloned().collect(),
            None => vec![],
        };
        let open = words.iter().position(|w| w.start > used).unwrap_or(words.len());
        let sentence_ends = words[open..].last().is_some_and(|w| ends_sentence(&w.text) && now - w.end >= FRESH);
        let since = words[open..].last().map(|w| now - w.end);
        if let Some(phrase) = phraser.push(&chunk, Words { sentence_ends, since }) {
            let end = phrase.to as f64 / RATE;
            let split = words.iter().position(|w| w.start >= end).unwrap_or(words.len()).max(open);
            let quick = ear.as_ref().map(|_| text_of(&words[open..split]));
            let last = words[open..split].last().map(|w| w.start);
            used = last.unwrap_or(used);
            if let Some(ear) = ear.as_mut() {
                let long = ear.pieces > LONG_TEXT && phrase.paused && split == words.len();
                if long || ear.pieces > LONG_TEXT * 6 {
                    earlier = words;
                    ear.restart(now);
                }
                earlier.retain(|w| w.start >= end - 30.0);
            }
            pace.waiting.fetch_add(1, Ordering::SeqCst);
            let _ = jobs.send(Job { phrase, quick, last });
        }
        // The last word may still be growing: what is shown also moves a moment after it came.
        if heard || ear.is_some() && !resting {
            let mut s = lock(&shared);
            let all = match ear.as_ref() {
                Some(ear) => earlier.iter().chain(ear.words.iter()),
                None => earlier.iter().chain([].iter()),
            };
            let settled = s.settled;
            let mut open: Vec<Word> = all.filter(|w| w.start >= settled).cloned().collect();
            if open.last().is_some_and(|w| now - w.end < FRESH) {
                open.pop();
            }
            if open != s.words {
                s.words = open;
                show_words(&mut s);
                (out.moved)(&s.captions, false);
            }
        }
    }
    // Listening stopped: what was being said is still settled.
    if let Some(phrase) = phraser.finish().filter(|_| !stop.load(Ordering::SeqCst)) {
        let quick: Option<Vec<Word>> = ear
            .as_ref()
            .map(|e| earlier.iter().chain(e.words.iter()).filter(|w| w.start > used).cloned().collect());
        let last = quick.as_ref().and_then(|q| q.last()).map(|w| w.start);
        pace.waiting.fetch_add(1, Ordering::SeqCst);
        let _ = jobs.send(Job { phrase, quick: quick.map(|q| text_of(&q)), last });
    }
    drop(jobs);
    let _ = settler.join();
    let mut s = lock(&shared);
    s.captions.close();
    let done = s.captions.take_sentences();
    if !done.is_empty() {
        (out.event)(CaptionEvent::Sentences(done));
    }
    Ok(())
}

/// Puts the words not settled yet in the subtitles, as words still to be confirmed.
fn show_words(s: &mut Shared) {
    let pending = provisional(&s.words, s.lang);
    s.captions.add(&SonioxUpdate { final_tokens: vec![], pending });
}

/// The words as the stream would send them: in Portuguese they are shown as they are, in
/// another language they wait for a translation. Too few to tell the language: they wait.
fn provisional(words: &[Word], before: Option<&'static str>) -> Vec<SonioxToken> {
    if words.is_empty() {
        return vec![];
    }
    // The newest words say which language is being spoken now.
    let recent = &words[words.len().saturating_sub(12)..];
    let lang = lang::of(&text_of(recent), before);
    words
        .iter()
        .map(|w| SonioxToken {
            text: format!(" {}", w.text),
            is_final: false,
            status: if lang == Some(TARGET) { "none" } else { "original" }.into(),
            language: lang.map(str::to_string),
            start_ms: Some((w.start * 1000.0) as i64),
            end_ms: Some((w.end * 1000.0) as i64),
            speaker: None,
        })
        // A last space: the last word is whole.
        .chain(std::iter::once(SonioxToken {
            text: " ".into(),
            is_final: false,
            status: if lang == Some(TARGET) { "none" } else { "original" }.into(),
            language: lang.map(str::to_string),
            start_ms: None,
            end_ms: None,
            speaker: None,
        }))
        .collect()
}

fn settle_all(
    work: &Receiver<Job>,
    shared: &Mutex<Shared>,
    out: &LocalOut,
    pace: &Pace,
    translator: &DraftTranslator,
    mut again: Option<(LocalSttEngine, String)>,
) {
    if let Some((engine, model)) = again.as_ref() {
        let started = Instant::now();
        match engine.preload(model) {
            Ok(backend) => info!(%backend, ms = started.elapsed().as_millis() as u64, "captions: second hearing ready"),
            Err(e) => {
                warn!(error = %e, "captions: no second hearing");
                pace.again.store(false, Ordering::SeqCst);
                again = None;
            }
        }
    }
    let mut unfinished = false;
    let mut hurry = false;
    let mut slow = 0;
    for job in work {
        if pace.stop.load(Ordering::SeqCst) {
            break;
        }
        let behind = pace.waiting.load(Ordering::SeqCst);
        hurry = behind > TOO_MANY_WAITING || (hurry && behind > 1);
        let started = Instant::now();
        // Nothing heard at first: music or noise, which a model made to transcribe would put
        // words to. Late and not even that: the phrase is let go, the subtitles stay live.
        let skip = hurry || job.quick.as_deref() == Some("") || !pace.again.load(Ordering::SeqCst);
        let better = again.as_ref().filter(|_| !skip).and_then(|(engine, model)| hear_again(engine, model, &job));
        if !skip {
            let spoken = job.phrase.audio.len() as f64 / RATE;
            slow = if started.elapsed().as_secs_f64() > spoken * TOO_SLOW { slow + 1 } else { 0 };
            if slow >= SLOW_IN_A_ROW && job.quick.is_some() && pace.again.swap(false, Ordering::SeqCst) {
                info!("captions: no second hearing, it is too slow here");
            }
        }
        let as_first_heard = better.is_none();
        let quick = job.quick.unwrap_or_default();
        let mut text = better.unwrap_or_else(|| quick.clone());
        let before = lock(shared).lang;
        let spoken = lang::of(&text, before);
        let carries_on = (!job.phrase.paused && !ends_sentence(&quick)) || left_hanging(&text);
        text = join_up(&text, &quick, unfinished, carries_on);
        let from = spoken.unwrap_or_default();
        let translation = if text.is_empty() || from == TARGET || !translator.local(from, TARGET) {
            None
        } else {
            translator.translate_here(&text, from).map(|t| join_up(&t, &quick, unfinished, carries_on))
        };
        if pace.stop.load(Ordering::SeqCst) {
            // Stopping let the translators go: this one may have loaded its own again.
            translator.unload();
            break;
        }
        unfinished = carries_on && !text.is_empty();
        tracing::debug!(ms = started.elapsed().as_millis() as u64, skip, "captions: phrase settled");

        let ms = |samples: u64| (samples as f64 / RATE * 1000.0) as i64;
        let token = |text: String, status: &str| SonioxToken {
            text,
            is_final: true,
            status: status.into(),
            language: spoken.map(str::to_string),
            start_ms: Some(ms(job.phrase.from)),
            end_ms: Some(ms(job.phrase.to)),
            speaker: None,
        };
        let mut final_tokens = vec![];
        if !text.is_empty() {
            let translated = translation.filter(|t| !t.is_empty());
            let status = if translated.is_some() { "original" } else { "none" };
            final_tokens.push(token(format!(" {text}"), status));
            final_tokens.extend(translated.map(|t| token(format!(" {t}"), "translation")));
        }
        if job.phrase.paused && !unfinished {
            final_tokens.push(token("<end>".into(), "none"));
        }
        let mut s = lock(shared);
        // Words that came late for a phrase: heard again, they are in it; else they go in the next.
        s.settled = match job.last {
            Some(last) if as_first_heard => last + 0.001,
            _ if as_first_heard && s.settled > 0.0 => s.settled,
            _ => job.phrase.to as f64 / RATE,
        };
        let settled = s.settled;
        s.words.retain(|w| w.start >= settled);
        if spoken.is_some() {
            s.lang = spoken;
        }
        let pending = provisional(&s.words, s.lang);
        s.captions.add(&SonioxUpdate { final_tokens, pending });
        (out.moved)(&s.captions, true);
        let done = s.captions.take_sentences();
        drop(s);
        if !done.is_empty() {
            (out.event)(CaptionEvent::Sentences(done));
        }
        pace.waiting.fetch_sub(1, Ordering::SeqCst);
    }
    if let Some((engine, _)) = again {
        engine.unload();
    }
}

/// The phrase as the dictation model hears it. None when it fails, or when what it says has
/// nothing to do with what was first heard (a model given music makes things up).
fn hear_again(engine: &LocalSttEngine, model: &str, job: &Job) -> Option<String> {
    let samples: Vec<f32> = job.phrase.audio.iter().map(|&s| s as f32 / 32768.0).collect();
    let text = match engine.transcribe_samples_with_options(model, &samples, None, &[], TranscriptStyle::Clean) {
        Ok(out) => out.text.split_whitespace().collect::<Vec<_>>().join(" "),
        Err(e) => {
            warn!(error = %e, "captions: second hearing failed");
            return None;
        }
    };
    let words = text.split_whitespace().count();
    let seconds = samples.len() as f64 / RATE;
    // Nobody says seven words a second for long.
    (words > 0 && words as f64 <= 4.0 + seconds * 7.0).then_some(text)
}

/// A phrase cut while still being said is no sentence: it loses the full stop both the
/// recognizer and the translator give whatever they get, and the next one the capital.
fn join_up(text: &str, quick: &str, after_unfinished: bool, carries_on: bool) -> String {
    let mut text = text.trim().to_string();
    if carries_on && text.ends_with('.') && !text.ends_with("..") {
        text.pop();
    }
    if after_unfinished && quick.chars().next().is_some_and(char::is_lowercase) {
        let mut chars = text.chars();
        let (first, second) = (chars.next(), chars.next());
        if first.is_some_and(char::is_uppercase) && !second.is_none_or(|c| c.is_uppercase() || c == '\'' || c == ' ') {
            let first = first.unwrap_or_default();
            text = first.to_lowercase().chain(text.chars().skip(1)).collect();
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64) -> Word {
        Word { text: text.into(), start, end: start + 0.2 }
    }

    #[test]
    fn pieces_become_words_on_the_sessions_clock() {
        let pieces: Vec<String> = [" Good", " after", "noon", "."].iter().map(|s| s.to_string()).collect();
        let w = words_of(&pieces, &[0.1, 0.5, 0.7, 1.0], 10.0);
        assert_eq!(text_of(&w), "Good afternoon.");
        assert!((w[1].start - 10.5).abs() < 1e-6 && (w[1].end - 11.0).abs() < 1e-6);
    }

    #[test]
    fn portuguese_is_shown_and_the_rest_waits() {
        let pt = [word("a", 0.0), word("gente", 0.3), word("vai", 0.6), word("olhar", 0.9)];
        assert!(provisional(&pt, None).iter().all(|t| t.status == "none"));
        let en = [word("and", 0.0), word("we", 0.3), word("would", 0.6), word("go", 0.9)];
        let t = provisional(&en, Some("pt"));
        assert!(t.iter().all(|t| t.status == "original" && t.language.as_deref() == Some("en")));
    }

    #[test]
    fn a_hesitation_is_no_end_of_sentence() {
        assert!(left_hanging("The second announcement is we are about to."));
        assert!(left_hanging("del Grupo Bildu, la señora."));
        assert!(!left_hanging("Is that what it is for?"));
        assert!(!left_hanging("We are live."));
        assert!(!left_hanging(""));
    }

    #[test]
    fn a_cut_phrase_runs_into_the_next() {
        assert_eq!(join_up("And then we.", "and then we", false, true), "And then we");
        assert_eq!(join_up("Went to the store.", "went to the store", true, false), "went to the store.");
        assert_eq!(join_up("I went.", "i went", true, false), "I went.");
        assert_eq!(join_up("Olá.", "Hello.", false, false), "Olá.");
    }
}

/// With the real models (the app's own models folder) over recordings:
/// ENTRELINHAS_LOCAL_WAVS=<wav;wav> [ENTRELINHAS_LOCAL_SECONDS=120] cargo test --release
/// local_subtitles_over_recordings -- --ignored --nocapture
#[cfg(test)]
mod real_models {
    use super::*;

    #[test]
    #[ignore]
    fn local_subtitles_over_recordings() {
        let Ok(wavs) = std::env::var("ENTRELINHAS_LOCAL_WAVS") else { return };
        let seconds: usize = std::env::var("ENTRELINHAS_LOCAL_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
        let real_time = std::env::var_os("ENTRELINHAS_LOCAL_REAL_TIME").is_some();
        let _ = tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).with_writer(std::io::stderr).try_init();
        let models_dir = crate::paths::AppPaths::resolve().unwrap().models_dir;
        let root = super::super::models::root(&models_dir);
        let translator = Arc::new(DraftTranslator::new(root.clone()));
        for wav in wavs.split(';') {
            println!("== {wav}");
            let samples = crate::audio::read_wav_as_mono_16k(std::path::Path::new(wav)).unwrap();
            let samples: Vec<i16> = samples.iter().take(seconds * 16_000).map(|s| (s * 32767.0) as i16).collect();
            let (done_tx, done) = channel();
            let setup = LocalSetup {
                hearing: root.join("hearing"),
                translator: Arc::clone(&translator),
                again: std::env::var_os("ENTRELINHAS_LOCAL_QUICK")
                    .is_none()
                    .then(|| (LocalSttEngine::new(models_dir.clone()), crate::models::catalog::DEFAULT_DICTATION_MODEL_ID.to_string())),
            };
            let began = Instant::now();
            let out = LocalOut {
                moved: Box::new(move |c, landed| {
                    if real_time && landed {
                        println!("  {:6.1}s settled through {:.1}s", began.elapsed().as_secs_f64(), c.settled_through_ms as f64 / 1000.0);
                    }
                }),
                event: Box::new(move |e| match e {
                    CaptionEvent::Sentences(s) => {
                        for s in s {
                            println!("[{:6.1}-{:6.1}] {:?}\t{}\n\t\t=> {}", s.start, s.end, s.lang, s.original, s.translation.unwrap_or_default());
                        }
                    }
                    CaptionEvent::Ended(e) => done_tx.send(e).unwrap(),
                    other => println!("{other:?}"),
                }),
            };
            let feed = start(setup, out).unwrap();
            for (i, chunk) in samples.chunks(1600).enumerate() {
                if real_time {
                    let due = std::time::Duration::from_millis(100 * i as u64);
                    std::thread::sleep(due.saturating_sub(began.elapsed()));
                } else if std::env::var_os("ENTRELINHAS_LOCAL_LATE").is_some() {
                    // Three times as fast as it is said: no computer keeps up with this.
                    std::thread::sleep(std::time::Duration::from_millis(33));
                } else {
                    while feed.queued() > 20 {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                if !feed.feed(chunk.to_vec()) {
                    break;
                }
            }
            drop(feed);
            let error = done.recv().unwrap();
            assert!(error.is_none() || std::env::var_os("ENTRELINHAS_LOCAL_LATE").is_some(), "{error:?}");
            println!("-- {:.0} s of audio in {:.1} s", samples.len() as f64 / RATE, began.elapsed().as_secs_f64());
        }
    }
}
