//! The words for the draft, heard on this computer: NVIDIA's Nemotron 3.5 streaming model
//! (English, Spanish, Portuguese and more, the language found by itself) on sherpa-onnx, in its
//! 160 ms int8 export. Soniox gives a word about a second after it is said; this gives it in
//! 0.2–0.4 s (measured on recorded talks with the old Entrelinhas: English median 0.36 s,
//! Spanish 0.22 s), and what it has written it never rewrites. It makes more mistakes than
//! Soniox (some 7% of English words differed), which is why it only feeds the draft: Soniox's
//! words and translation still replace it. About half a processor core and 800 MB of memory
//! while listening. Ported from the old Entrelinhas' `LocalHearing.cs`.
//!
//! One thread hears; `feed` only queues. The model is loaded when listening starts and let go
//! when it stops.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};

use tracing::{info, warn};

const RATE: f64 = 16_000.0;
/// A word may still be growing while its last piece is this fresh (seconds): it waits.
const FRESH: f64 = 0.25;
/// Behind by this much audio (seconds), this computer can't keep up: no local hearing this time.
const TOO_FAR_BEHIND: usize = 30; // chunks of 100 ms

/// What has been heard since the last restart: the pieces of words (a new word's first piece
/// starts with a space), when each came (seconds into the session), and how much audio is in.
#[derive(Default, Clone)]
struct Snapshot {
    tokens: Vec<String>,
    at: Vec<f64>,
    through: f64,
}

pub struct LocalHearing {
    tx: Mutex<Option<SyncSender<Vec<i16>>>>,
    heard: Arc<Mutex<Snapshot>>,
    settled_ms: Arc<AtomicI64>,
    failed: Arc<AtomicBool>,
}

impl LocalHearing {
    /// Starts hearing (the model loads on its own thread); `on_heard` is called there whenever
    /// there are new words. None when the model files aren't there.
    pub fn start(folder: &Path, on_heard: Box<dyn Fn() + Send>) -> Option<Self> {
        let files = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
        if !files.iter().all(|f| folder.join(f).is_file()) {
            return None;
        }
        let (tx, rx) = sync_channel::<Vec<i16>>(TOO_FAR_BEHIND);
        let me = Self {
            tx: Mutex::new(Some(tx)),
            heard: Arc::new(Mutex::new(Snapshot::default())),
            settled_ms: Arc::new(AtomicI64::new(0)),
            failed: Arc::new(AtomicBool::new(false)),
        };
        let (heard, settled, failed) = (Arc::clone(&me.heard), Arc::clone(&me.settled_ms), Arc::clone(&me.failed));
        let folder = folder.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("captions-hearing".into())
            .spawn(move || {
                if let Err(e) = run(&folder, rx, &heard, &settled, on_heard.as_ref()) {
                    warn!(error = %e, "captions: local hearing failed");
                    failed.store(true, Ordering::SeqCst);
                    *heard.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot::default();
                }
            });
        spawned.ok().map(|_| me)
    }

    /// The same samples Soniox gets, from the first one, so both clocks agree.
    pub fn feed(&self, samples: &[i16]) {
        let mut tx = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sender) = tx.as_ref() else { return };
        match sender.try_send(samples.to_vec()) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                info!("captions: this computer can't keep up, the draft goes back to Soniox's words");
                *tx = None;
                self.failed.store(true, Ordering::SeqCst);
                *self.heard.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot::default();
            }
            Err(TrySendError::Disconnected(_)) => *tx = None,
        }
    }

    /// How far into the session the subtitles are settled for good (ms): older words can go.
    pub fn set_settled(&self, ms: i64) {
        self.settled_ms.store(ms, Ordering::SeqCst);
    }

    /// The whole words that follow what is settled (up to `ms` into the session, ending in the
    /// words `settled`), and when the last one came (ms).
    pub fn since(&self, ms: i64, settled: &str) -> (String, i64) {
        if self.failed.load(Ordering::SeqCst) {
            return (String::new(), 0);
        }
        let h = self.heard.lock().unwrap_or_else(|e| e.into_inner()).clone();
        heard_since(&h.tokens, &h.at, h.through, ms as f64 / 1000.0, FRESH, settled)
    }

    pub fn stop(&self) {
        // The thread ends once the queue is empty and closed.
        *self.tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Drop for LocalHearing {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Opens the recognizer whose files are in `folder`.
pub(super) fn open(folder: &Path) -> anyhow::Result<sherpa_onnx::OnlineRecognizer> {
    use sherpa_onnx::{OnlineModelConfig, OnlineRecognizer, OnlineRecognizerConfig, OnlineTransducerModelConfig};
    let path = |name: &str| Some(folder.join(name).to_string_lossy().into_owned());
    let mut config = OnlineRecognizerConfig::default();
    config.feat_config.sample_rate = RATE as i32;
    config.feat_config.feature_dim = 80;
    config.model_config = OnlineModelConfig {
        transducer: OnlineTransducerModelConfig {
            encoder: path("encoder.int8.onnx"),
            decoder: path("decoder.int8.onnx"),
            joiner: path("joiner.int8.onnx"),
        },
        tokens: path("tokens.txt"),
        provider: Some("cpu".into()),
        // One thread kept up with half a core; two spent three cores to be a little quicker.
        num_threads: 1,
        ..Default::default()
    };
    config.decoding_method = Some("greedy_search".into());
    config.enable_endpoint = false;
    OnlineRecognizer::create(&config).ok_or_else(|| anyhow::anyhow!("o modelo não abriu"))
}

fn run(
    folder: &Path,
    rx: Receiver<Vec<i16>>,
    heard: &Mutex<Snapshot>,
    settled_ms: &AtomicI64,
    on_heard: &(dyn Fn() + Send),
) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    let recognizer = open(folder)?;
    // While it loaded the audio kept coming: what is queued is skipped, and the clock starts
    // that much later.
    let mut fed: usize = 0;
    while let Ok(chunk) = rx.try_recv() {
        fed += chunk.len();
    }
    info!(ms = started.elapsed().as_millis() as u64, skipped_ms = (fed as f64 / RATE * 1000.0) as u64, "captions: local hearing ready");
    let stream = recognizer.create_stream();
    stream.set_option("language", "auto");
    let mut offset = fed as f64 / RATE; // where the stream's clock began (seconds into the session)
    let mut count = 0usize;
    for chunk in rx {
        let f: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32768.0).collect();
        stream.accept_waveform(RATE as i32, &f);
        while recognizer.is_ready(&stream) {
            recognizer.decode(&stream);
        }
        fed += chunk.len();
        let through = fed as f64 / RATE;
        let Some(r) = recognizer.get_result(&stream) else { continue };
        let mut h = heard.lock().unwrap_or_else(|e| e.into_inner());
        if r.tokens.len() != count {
            count = r.tokens.len();
            let at = r.timestamps.unwrap_or_default();
            h.at = (0..count).map(|i| offset + at.get(i).copied().unwrap_or(0.0) as f64).collect();
            h.tokens = r.tokens;
            h.through = through;
            drop(h);
            on_heard();
        } else {
            h.through = through;
            // Everything heard so far is in the subtitles for good: start over, so a long
            // session doesn't carry its whole text along (the stream's clock restarts with it).
            let last = h.at.last().copied().unwrap_or(0.0);
            if count > 200 && last * 1000.0 < settled_ms.load(Ordering::SeqCst) as f64 && through - last > 0.6 {
                drop(h);
                recognizer.reset(&stream);
                stream.set_option("language", "auto");
                offset = through;
                count = 0;
                *heard.lock().unwrap_or_else(|e| e.into_inner()) = Snapshot { through, ..Default::default() };
            }
        }
    }
    Ok(())
}

/// The words among `tokens` (pieces of words, a word's first piece starting with a space;
/// `at`: when each came, seconds) that follow what the subtitles have settled: the words up to
/// `after` seconds, the last of which are `settled` (the stream's own spelling of them).
/// Where the settled words end is found by those words themselves, looked for around `after`:
/// the times alone can't tell (a word's first piece comes anywhere from half a second before
/// its end to a quarter after, so cutting by time repeated or dropped a word at the seam one
/// time in four). Only when the two recognizers heard those words differently does time decide.
/// The last word waits while its last piece is fresher than `fresh` against `through` (how much
/// audio is in): it may still be growing. With when the last word came (ms).
pub fn heard_since(tokens: &[String], at: &[f64], through: f64, after: f64, fresh: f64, settled: &str) -> (String, i64) {
    let starts: Vec<usize> = (0..tokens.len()).filter(|&i| i == 0 || tokens[i].starts_with(' ')).collect();
    let word = |w: usize| -> String {
        let end = starts.get(w + 1).copied().unwrap_or(tokens.len());
        plain(&tokens[starts[w]..end].concat())
    };
    let tail: Vec<String> = {
        let all: Vec<String> = settled.split_whitespace().map(plain).filter(|w| !w.is_empty()).collect();
        all[all.len().saturating_sub(3)..].to_vec()
    };
    let mut first: Option<usize> = None;
    if after <= 0.0 {
        first = Some(0);
    } else if let Some(last) = tail.last() {
        // The latest place around `after` where the settled words' last two (or the one there is) stand.
        for w in (0..starts.len()).rev() {
            let t = at.get(starts[w]).copied().unwrap_or(0.0);
            if t > after + 0.6 {
                continue;
            }
            if t < after - 2.0 {
                break;
            }
            if word(w) != *last {
                continue;
            }
            if tail.len() > 1 && !(w > 0 && word(w - 1) == tail[tail.len() - 2]) {
                continue;
            }
            first = Some(w + 1);
            break;
        }
    }
    let first = first.unwrap_or_else(|| {
        let mut f = 0;
        while f < starts.len() && at.get(starts[f]).copied().unwrap_or(0.0) <= after + 0.08 {
            f += 1;
        }
        f
    });
    let from = starts.get(first).copied().unwrap_or(tokens.len());
    let mut to = tokens.len();
    if to > from && through - at.get(to - 1).copied().unwrap_or(0.0) < fresh {
        to -= 1;
        while to > from && !tokens[to].starts_with(' ') {
            to -= 1;
        }
    }
    if to <= from {
        return (String::new(), 0);
    }
    (tokens[from..to].concat().trim().to_string(), (at.get(to - 1).copied().unwrap_or(0.0) * 1000.0) as i64)
}

/// A word as it is compared: its letters and digits, lower case.
fn plain(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn follows_the_settled_words_by_their_text() {
        let t = toks(&[" Good", " after", "noon", " every", "one", " today", " we"]);
        let at = [0.1, 0.5, 0.7, 1.0, 1.2, 1.6, 1.9];
        // Settled through "afternoon" (Soniox put its end at 0.9 s, after "every" began).
        let (text, end) = heard_since(&t, &at, 2.5, 0.9, FRESH, "Good afternoon,");
        assert_eq!(text, "everyone today we");
        assert_eq!(end, 1900);
    }

    #[test]
    fn the_last_word_waits_while_fresh() {
        let t = toks(&[" hello", " wor"]);
        let at = [0.2, 0.9];
        assert_eq!(heard_since(&t, &at, 1.0, 0.0, FRESH, "").0, "hello");
        assert_eq!(heard_since(&t, &at, 1.5, 0.0, FRESH, "").0, "hello wor");
    }

    #[test]
    fn time_decides_when_the_words_differ() {
        let t = toks(&[" one", " two", " three"]);
        let at = [0.1, 0.5, 1.0];
        assert_eq!(heard_since(&t, &at, 2.0, 0.6, FRESH, "uno dos").0, "three");
    }
}
