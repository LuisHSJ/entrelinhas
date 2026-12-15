//! Meetings heard live by Soniox. The mic ("Você") and the call (its speakers told apart) go as
//! two streams while the meeting is recorded, so the questions during the meeting see what was
//! said as it is said, and a finished meeting needs no transcription. Compared on the old app's
//! recordings (8/12/2026), Soniox was the most accurate and the only engine that separates
//! speakers; if a stream breaks for good, the finished meeting falls back to the local model on
//! the recorded audio.
//!
//! Who spoke on the call is settled when the meeting ends: NVIDIA's Nemotron diarizer hears the
//! call alone, and Soniox's lines are cut and named by its voices. On AMI meetings with known
//! speakers (8/12/2026) it erred 26% against Soniox's 40–46%, and Soniox joined different people
//! into one voice on podcasts. The same goes for the local fallback, by `lines_from_tokens`.
//!
//! Soniox charges for every second a stream is open, sound or not: after `PAUSE_AFTER` of quiet
//! on a side its stream is closed, and the next sound opens another, with the second before it.
//! Times stay on the meeting's clock (each connection starts where its audio starts).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::audio::AudioTap;
use crate::captions::soniox::{self, SonioxConfig, SonioxUpdate};
use crate::meetings::synthesizer::MeetingTranscriptLine;

const RATE: u64 = 16_000;
/// Tries to reconnect a stream that broke before giving up on it.
const RECONNECTS: usize = 3;
/// Quiet this long on a side closes its stream (in 16 kHz samples).
const PAUSE_AFTER: u64 = 30 * RATE;
/// A sample past this is sound (about −44 dBFS).
const SOUND: u16 = 200;
/// Audio kept from before the sound came back, so its first word is not cut.
const PREROLL: u64 = RATE;

#[cfg(test)]
static CONNECTIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// The microphone: me, or everyone in a room.
    Mic,
    /// What the computer plays: the other people on the call.
    Call,
}

/// One stretch of speech, on the meeting's clock (seconds from the start of the recording).
#[derive(Debug, Clone, PartialEq)]
pub struct LiveLine {
    pub side: Side,
    pub speaker: Option<String>,
    pub start: f64,
    pub end: f64,
    pub text: String,
    /// The words or pieces of words it was made of, with their times; a piece that begins a
    /// word begins with a space. Lets a line be cut where the voice changes.
    pub pieces: Vec<Piece>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Gathers Soniox's final words into lines. A line ends where Soniox marks the end of a
/// stretch of speech or when someone else starts talking.
#[derive(Debug)]
pub struct LineBuilder {
    side: Side,
    text: String,
    pieces: Vec<Piece>,
    speaker: Option<String>,
    start_ms: Option<i64>,
    end_ms: i64,
}

impl LineBuilder {
    pub fn new(side: Side) -> Self {
        Self { side, text: String::new(), pieces: Vec::new(), speaker: None, start_ms: None, end_ms: 0 }
    }

    /// Takes one response; `base_ms` is where this connection's audio starts on the meeting's clock.
    pub fn push(&mut self, update: &SonioxUpdate, base_ms: i64) -> Vec<LiveLine> {
        let mut out = Vec::new();
        for t in &update.final_tokens {
            if t.is_translation() {
                continue;
            }
            if t.is_mark() {
                out.extend(self.close());
                continue;
            }
            if self.start_ms.is_some() && t.speaker.is_some() && t.speaker != self.speaker {
                out.extend(self.close());
            }
            if self.start_ms.is_none() {
                if t.text.trim().is_empty() {
                    continue;
                }
                self.start_ms = Some(t.start_ms.unwrap_or(self.end_ms - base_ms) + base_ms);
                self.speaker = t.speaker.clone();
            }
            self.text.push_str(&t.text);
            let piece_start = t.start_ms.map(|v| v + base_ms).unwrap_or(self.end_ms);
            if let Some(end) = t.end_ms {
                self.end_ms = end + base_ms;
            }
            self.pieces.push(Piece {
                start: piece_start as f64 / 1000.0,
                end: self.end_ms.max(piece_start) as f64 / 1000.0,
                text: t.text.clone(),
            });
        }
        out
    }

    /// The line in progress, if it has words.
    pub fn close(&mut self) -> Option<LiveLine> {
        let start = self.start_ms.take()?;
        let text = std::mem::take(&mut self.text).trim().to_string();
        let pieces = std::mem::take(&mut self.pieces);
        let speaker = self.speaker.take();
        if text.is_empty() {
            return None;
        }
        Some(LiveLine {
            side: self.side,
            speaker,
            start: start as f64 / 1000.0,
            end: self.end_ms.max(start) as f64 / 1000.0,
            text,
            pieces,
        })
    }
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// On speakers the mic also hears the call: a mic line that says what a call line said at the
/// same time is that echo, not me.
pub fn drop_echo(lines: Vec<LiveLine>) -> Vec<LiveLine> {
    let calls: Vec<(f64, f64, Vec<String>)> =
        lines.iter().filter(|l| l.side == Side::Call).map(|l| (l.start, l.end, words(&l.text))).collect();
    lines
        .into_iter()
        .filter(|l| {
            if l.side != Side::Mic {
                return true;
            }
            let mine = words(&l.text);
            if mine.is_empty() {
                return false;
            }
            let echoed = calls.iter().any(|(start, end, theirs)| {
                if l.end < start - 2.0 || l.start > end + 2.0 {
                    return false;
                }
                let same = mine.iter().filter(|w| theirs.contains(w)).count();
                same * 2 >= mine.len()
            });
            !echoed
        })
        .collect()
}

/// Lines from a local transcription of one side (words with their times, in seconds): a line
/// ends at a pause of more than a second, or at the end of a sentence once it is long.
pub fn lines_from_tokens(side: Side, tokens: &[crate::models::SttTimedToken]) -> Vec<LiveLine> {
    let mut lines: Vec<LiveLine> = Vec::new();
    let mut cur: Option<LiveLine> = None;
    for t in tokens {
        let word = t.text.trim();
        if word.is_empty() {
            continue;
        }
        let (start, end) = (t.start as f64, (t.end as f64).max(t.start as f64));
        if let Some(line) = cur.as_ref() {
            let pause = start - line.end;
            let long_sentence = line.end - line.start > 20.0 && line.text.ends_with(['.', '?', '!']);
            if pause > 1.0 || long_sentence {
                lines.extend(cur.take());
            }
        }
        let line = cur.get_or_insert_with(|| LiveLine { side, speaker: None, start, end, text: String::new(), pieces: Vec::new() });
        if !line.text.is_empty() {
            line.text.push(' ');
        }
        line.text.push_str(word);
        line.end = end;
        line.pieces.push(Piece { start, end, text: format!(" {word}") });
    }
    lines.extend(cur);
    lines
}

/// Cuts and names the lines of `side` by the voices a diarizer heard there (`(voice, start, end)`
/// in seconds): each word goes to the voice speaking at its middle (or the nearest within 1.5 s),
/// a line is cut where the voice changes, and a word alone between the same voice stays with it.
/// A line no voice was heard near keeps the speaker Soniox gave it.
pub fn split_by_voices(lines: Vec<LiveLine>, side: Side, turns: &[(usize, f64, f64)]) -> Vec<LiveLine> {
    let voice_at = |mid: f64| -> Option<usize> {
        if let Some(t) = turns.iter().find(|t| mid >= t.1 && mid <= t.2) {
            return Some(t.0);
        }
        turns
            .iter()
            .map(|t| (t.0, (mid - t.1).abs().min((mid - t.2).abs())))
            .filter(|(_, d)| *d <= 1.5)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(v, _)| v)
    };
    let mut out = Vec::new();
    for line in lines {
        if line.side != side {
            out.push(line);
            continue;
        }
        // Words: a piece that begins with a space, or the first, starts one.
        let mut words: Vec<Vec<Piece>> = Vec::new();
        for p in &line.pieces {
            if words.is_empty() || p.text.starts_with(char::is_whitespace) {
                words.push(Vec::new());
            }
            words.last_mut().expect("word").push(p.clone());
        }
        if words.is_empty() {
            words.push(vec![Piece { start: line.start, end: line.end, text: line.text.clone() }]);
        }
        let mut voices: Vec<Option<usize>> =
            words.iter().map(|w| voice_at((w[0].start + w[w.len() - 1].end) / 2.0)).collect();
        if voices.iter().all(Option::is_none) {
            out.push(LiveLine { speaker: line.speaker.map(|s| format!("soniox {s}")), ..line });
            continue;
        }
        // A word no voice covers goes with the one before (or after, at the start).
        for i in 1..voices.len() {
            if voices[i].is_none() {
                voices[i] = voices[i - 1];
            }
        }
        for i in (0..voices.len().saturating_sub(1)).rev() {
            if voices[i].is_none() {
                voices[i] = voices[i + 1];
            }
        }
        // One word between the same voice is a slip of the diarizer.
        let mut i = 0;
        while i < voices.len() {
            let mut j = i;
            while j < voices.len() && voices[j] == voices[i] {
                j += 1;
            }
            if i > 0 && j < voices.len() && j - i == 1 && voices[i - 1] == voices[j] {
                let v = voices[j];
                voices[i..j].iter_mut().for_each(|x| *x = v);
            }
            i = j;
        }
        let mut k = 0;
        while k < words.len() {
            let mut m = k;
            while m < words.len() && voices[m] == voices[k] {
                m += 1;
            }
            let pieces: Vec<Piece> = words[k..m].iter().flatten().cloned().collect();
            let text: String = pieces.iter().map(|p| p.text.as_str()).collect::<String>().trim().to_string();
            if !text.is_empty() {
                out.push(LiveLine {
                    side,
                    speaker: voices[k].map(|v| format!("voz {v}")),
                    start: pieces[0].start,
                    end: pieces[pieces.len() - 1].end,
                    text,
                    pieces,
                });
            }
            k = m;
        }
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

/// The transcript: the mic is "Você" (outside a room) and each voice is "Participante N" in the
/// order they first spoke.
pub fn label_lines(lines: Vec<LiveLine>, room: bool) -> Vec<MeetingTranscriptLine> {
    let mut names = Shared::default();
    lines
        .into_iter()
        .map(|l| MeetingTranscriptLine { speaker_label: names.label(&l, room), text: l.text, offset_seconds: l.start })
        .collect()
}

#[derive(Default)]
struct Shared {
    lines: Vec<LiveLine>,
    /// Call speakers as Soniox numbers them → "Participante N" in the order they first spoke.
    names: HashMap<(Side, String), String>,
}

impl Shared {
    fn label(&mut self, line: &LiveLine, room: bool) -> String {
        if line.side == Side::Mic && !room {
            return "Você".to_string();
        }
        let key = (line.side, line.speaker.clone().unwrap_or_default());
        let next = self.names.len() + 1;
        self.names.entry(key).or_insert_with(|| format!("Participante {next}")).clone()
    }
}

/// What a line looks like to the rest of the app.
pub type OnLine = Arc<dyn Fn(MeetingTranscriptLine) + Send + Sync>;

pub struct LiveTranscriber {
    shared: Arc<Mutex<Shared>>,
    broken: Arc<AtomicBool>,
    done: std::sync::mpsc::Receiver<()>,
    streams: usize,
    room: bool,
}

impl LiveTranscriber {
    /// Starts the streams (only the mic in a room, where it also tells the speakers apart) and
    /// returns the tap to give the meeting's capture.
    pub fn start(rt: &tokio::runtime::Handle, key: String, hints: Vec<String>, room: bool, on_line: OnLine) -> (Self, AudioTap) {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let broken = Arc::new(AtomicBool::new(false));
        let (done_tx, done) = std::sync::mpsc::channel();
        let mut senders: Vec<(Side, mpsc::UnboundedSender<(u64, Vec<i16>)>)> = Vec::new();
        let sides: &[Side] = if room { &[Side::Mic] } else { &[Side::Mic, Side::Call] };
        for &side in sides {
            let (tx, rx) = mpsc::unbounded_channel();
            senders.push((side, tx));
            let config = SonioxConfig { key: key.clone(), target: None, hints: hints.clone(), speakers: side == Side::Call || room };
            let shared = Arc::clone(&shared);
            let broken = Arc::clone(&broken);
            let on_line = Arc::clone(&on_line);
            let done_tx = done_tx.clone();
            rt.spawn(async move {
                let ok = stream(side, config, rx, |line| {
                    let label = {
                        let mut s = shared.lock().expect("live lines");
                        let label = s.label(&line, room);
                        s.lines.push(line.clone());
                        label
                    };
                    on_line(MeetingTranscriptLine { speaker_label: label, text: line.text, offset_seconds: line.start });
                })
                .await;
                if !ok {
                    broken.store(true, Ordering::SeqCst);
                }
                let _ = done_tx.send(());
            });
        }
        let streams = senders.len();
        let tap: AudioTap = Box::new(move |at, mic, call| {
            for (side, tx) in &senders {
                let samples = if *side == Side::Mic { mic } else { call };
                if samples.is_empty() {
                    continue;
                }
                let pcm: Vec<i16> = samples.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect();
                let _ = tx.send((at, pcm));
            }
        });
        info!(streams, room, "meeting: heard live by Soniox");
        (Self { shared, broken, done, streams, room }, tap)
    }

    /// Waits (up to `wait`) for the streams to end, which they do once the capture that holds
    /// the tap stops, and returns the lines heard (the mic's echo of the call dropped, in order),
    /// or None when a stream broke for good (the recorded audio is transcribed locally then).
    pub fn finish(self, wait: Duration) -> Option<Vec<LiveLine>> {
        let until = std::time::Instant::now() + wait;
        for _ in 0..self.streams {
            let left = until.saturating_duration_since(std::time::Instant::now());
            if self.done.recv_timeout(left).is_err() {
                warn!("meeting: Soniox did not finish in time");
                return None;
            }
        }
        if self.broken.load(Ordering::SeqCst) {
            return None;
        }
        let mut shared = self.shared.lock().ok()?;
        let mut lines = drop_echo(std::mem::take(&mut shared.lines));
        lines.sort_by(|a, b| a.start.total_cmp(&b.start));
        Some(lines)
    }

    pub fn room(&self) -> bool {
        self.room
    }

    /// True once a stream broke for good: the meeting will be transcribed here after it ends.
    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::SeqCst)
    }
}

/// One side's stream until its audio ends; reconnects a few times when Soniox drops it. False
/// when it broke for good.
async fn stream(
    side: Side,
    config: SonioxConfig,
    mut audio: mpsc::UnboundedReceiver<(u64, Vec<i16>)>,
    mut on_line: impl FnMut(LiveLine) + Send,
) -> bool {
    let builder = Arc::new(Mutex::new(LineBuilder::new(side)));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let mut tries = 0;
    let mut first: Option<(u64, Vec<i16>)> = None;
    let mut wait_for_sound = false;
    loop {
        if wait_for_sound {
            info!(?side, "meeting: Soniox stream paused (no sound)");
            first = match until_sound(&mut audio).await {
                Some(h) => Some(h),
                None => return true,
            };
            info!(?side, "meeting: sound again, Soniox stream opened");
            wait_for_sound = false;
        }
        // The audio for this connection: it starts where the next stretch starts.
        let head = match first.take() {
            Some(h) => h,
            None => match audio.recv().await {
                Some(h) => h,
                None => return true,
            },
        };
        #[cfg(test)]
        CONNECTIONS.fetch_add(1, Ordering::SeqCst);
        let base_ms = (head.0 * 1000 / RATE) as i64;
        let mut quiet: u64 = if loud(&head.1) { 0 } else { head.1.len() as u64 };
        let (tx, rx) = mpsc::channel::<Vec<i16>>(256);
        let _ = tx.send(head.1).await;
        let run = {
            let lines = Arc::clone(&lines);
            let builder = Arc::clone(&builder);
            soniox::run(config.clone(), rx, move |u| {
                let got = builder.lock().expect("builder").push(&u, base_ms);
                lines.lock().expect("lines").extend(got);
            })
        };
        tokio::pin!(run);
        let mut tx = Some(tx);
        let mut meeting_over = false;
        let mut paused = false;
        let result = loop {
            tokio::select! {
                r = &mut run => break r,
                chunk = audio.recv(), if tx.is_some() => match chunk {
                    Some((_, pcm)) => {
                        quiet = if loud(&pcm) { 0 } else { quiet + pcm.len() as u64 };
                        if tx.as_ref().expect("open").send(pcm).await.is_err() {
                            tx = None;
                        } else if quiet >= PAUSE_AFTER {
                            // Closing: Soniox finishes, and the wait for sound begins.
                            paused = true;
                            tx = None;
                        }
                    }
                    // The meeting stopped: let Soniox finish what it heard.
                    None => {
                        meeting_over = true;
                        tx = None;
                    }
                },
                _ = tokio::time::sleep(Duration::from_millis(200)) => {}
            }
            for line in lines.lock().expect("lines").drain(..) {
                on_line(line);
            }
        };
        for line in lines.lock().expect("lines").drain(..) {
            on_line(line);
        }
        if let Some(line) = builder.lock().expect("builder").close() {
            on_line(line);
        }
        let normal_end = matches!(&result, Ok(())) || result.as_ref().is_err_and(|e| e.to_string() == "fim");
        if meeting_over && normal_end {
            return true;
        }
        if paused {
            // Closed on our side: whatever it said on the way out, what was heard stands.
            tries = 0;
            wait_for_sound = true;
            continue;
        }
        tries += 1;
        let why = result.err().map(|e| e.to_string()).unwrap_or_else(|| "fim inesperado".into());
        if tries > RECONNECTS {
            warn!(?side, error = %why, "meeting: Soniox stream gave up");
            // Keep reading so the capture never waits on us.
            while audio.recv().await.is_some() {}
            return false;
        }
        warn!(?side, error = %why, tries, "meeting: Soniox stream broke, reconnecting");
        if meeting_over {
            // It broke as the meeting ended: what was heard stands.
            return true;
        }
        tokio::time::sleep(Duration::from_millis(500 * tries as u64)).await;
        first = audio.recv().await;
        if first.is_none() {
            return true;
        }
    }
}

fn loud(pcm: &[i16]) -> bool {
    pcm.iter().any(|s| s.unsigned_abs() > SOUND)
}

/// Reads a quiet side until it sounds again; returns the audio from a second before (on the
/// meeting's clock), or None when the meeting ended first.
async fn until_sound(audio: &mut mpsc::UnboundedReceiver<(u64, Vec<i16>)>) -> Option<(u64, Vec<i16>)> {
    let mut held: VecDeque<(u64, Vec<i16>)> = VecDeque::new();
    loop {
        let (at, pcm) = audio.recv().await?;
        // Only what follows on without a gap joins the second before.
        if held.back().is_some_and(|(a, p)| a + p.len() as u64 != at) {
            held.clear();
        }
        let sounds = loud(&pcm);
        held.push_back((at, pcm));
        if sounds {
            let start = held.front().map(|(a, _)| *a).unwrap_or(at);
            return Some((start, held.into_iter().flat_map(|(_, p)| p).collect()));
        }
        while held.len() > 1 && held.iter().map(|(_, p)| p.len() as u64).sum::<u64>() > PREROLL {
            held.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::soniox::SonioxToken;

    fn tok(text: &str, speaker: &str, start: i64, end: i64) -> SonioxToken {
        SonioxToken {
            text: text.into(),
            is_final: true,
            status: "none".into(),
            language: Some("pt".into()),
            start_ms: Some(start),
            end_ms: Some(end),
            speaker: Some(speaker.into()),
        }
    }

    fn end() -> SonioxToken {
        SonioxToken { text: "<end>".into(), is_final: true, status: "none".into(), language: None, start_ms: None, end_ms: None, speaker: None }
    }

    #[test]
    fn lines_end_at_pauses_and_when_someone_else_talks() {
        let mut b = LineBuilder::new(Side::Call);
        let u = SonioxUpdate {
            final_tokens: vec![tok("Bom", "1", 0, 200), tok(" dia.", "1", 200, 500), tok(" Oi,", "2", 900, 1100), tok(" tudo bem?", "2", 1100, 1600), end()],
            pending: vec![],
        };
        let lines = b.push(&u, 60_000);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Bom dia.");
        assert_eq!(lines[0].start, 60.0);
        assert_eq!(lines[1].text, "Oi, tudo bem?");
        assert_eq!(lines[1].speaker.as_deref(), Some("2"));
        assert_eq!(lines[1].end, 61.6);
        assert!(b.close().is_none());
    }

    #[test]
    fn the_mic_hearing_the_speakers_is_not_me() {
        let line = |side, start: f64, text: &str| LiveLine { side, speaker: None, start, end: start + 3.0, text: text.into(), pieces: vec![] };
        let lines = vec![
            line(Side::Call, 10.0, "Vamos fechar o orçamento até sexta"),
            line(Side::Mic, 10.4, "vamos fechar o orçamento até sexta"),
            line(Side::Mic, 15.0, "Combinado, eu mando amanhã"),
            line(Side::Mic, 40.0, "Vamos fechar o orçamento"),
        ];
        let kept = drop_echo(lines);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[1].text, "Combinado, eu mando amanhã");
        // Said again much later, it is me repeating it.
        assert_eq!(kept[2].start, 40.0);
    }

    #[test]
    fn call_speakers_are_numbered_as_they_first_speak_and_the_mic_is_me() {
        let mut s = Shared::default();
        let l = |side, sp: &str| LiveLine { side, speaker: Some(sp.into()), start: 0.0, end: 1.0, text: "x".into(), pieces: vec![] };
        assert_eq!(s.label(&l(Side::Call, "2"), false), "Participante 1");
        assert_eq!(s.label(&l(Side::Mic, "1"), false), "Você");
        assert_eq!(s.label(&l(Side::Call, "1"), false), "Participante 2");
        assert_eq!(s.label(&l(Side::Call, "2"), false), "Participante 1");
        // In a room the mic hears everyone.
        let mut r = Shared::default();
        assert_eq!(r.label(&l(Side::Mic, "1"), true), "Participante 1");
    }

    fn piece_line(side: Side, speaker: &str, words: &[(&str, f64)]) -> LiveLine {
        let pieces: Vec<Piece> = words.iter().map(|(w, at)| Piece { start: *at, end: at + 0.3, text: format!(" {w}") }).collect();
        LiveLine {
            side,
            speaker: Some(speaker.into()),
            start: pieces[0].start,
            end: pieces[pieces.len() - 1].end,
            text: words.iter().map(|w| w.0).collect::<Vec<_>>().join(" "),
            pieces,
        }
    }

    #[test]
    fn a_line_soniox_gave_one_voice_is_cut_where_the_diarizer_hears_another() {
        // Soniox heard one speaker; the diarizer heard voice 3 until 2 s, then voice 5.
        let line = piece_line(Side::Call, "1", &[("Fechamos", 0.0), ("sexta.", 0.5), ("Mas", 2.2), ("e", 2.6), ("o", 2.9), ("orçamento?", 3.2)]);
        let me = piece_line(Side::Mic, "1", &[("Combinado", 5.0)]);
        let turns = [(3, 0.0, 2.0), (5, 2.0, 3.0), (3, 3.0, 3.1), (5, 3.1, 4.0)];
        let lines = split_by_voices(vec![line, me], Side::Call, &turns);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Fechamos sexta.");
        assert_eq!(lines[1].text, "Mas e o orçamento?");
        let named = label_lines(lines, false);
        assert_eq!(named[0].speaker_label, "Participante 1");
        assert_eq!(named[1].speaker_label, "Participante 2");
        assert_eq!(named[1].offset_seconds, 2.2);
        assert_eq!(named[2].speaker_label, "Você");
    }

    #[test]
    fn a_line_no_voice_was_heard_near_keeps_sonioxs_speaker() {
        let far = piece_line(Side::Call, "2", &[("Alô", 50.0)]);
        let lines = split_by_voices(vec![far], Side::Call, &[(0, 0.0, 10.0)]);
        assert_eq!(lines[0].speaker.as_deref(), Some("soniox 2"));
    }

    #[test]
    fn local_words_become_lines_at_pauses() {
        let tok = |text: &str, start: f32| crate::models::SttTimedToken { text: text.into(), start, end: start + 0.3 };
        let lines = lines_from_tokens(Side::Mic, &[tok("Bom", 1.0), tok("dia", 1.4), tok("Tudo", 4.0), tok("bem?", 4.3)]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Bom dia");
        assert_eq!(lines[1].start, 4.0);
        assert_eq!(lines[1].pieces.len(), 2);
    }

    #[test]
    fn after_quiet_the_stream_starts_a_second_before_the_sound() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        // 3 s of quiet in 0.1 s chunks, then a sound in the 31st.
        for i in 0..30u64 {
            tx.send((100_000 + i * 1_600, vec![50i16; 1_600])).unwrap();
        }
        let mut sound = vec![0i16; 1_600];
        sound[800] = 4_000;
        tx.send((100_000 + 30 * 1_600, sound)).unwrap();
        let (at, pcm) = rt.block_on(until_sound(&mut rx)).unwrap();
        assert_eq!(at, 100_000 + 20 * 1_600);
        assert_eq!(pcm.len(), 11 * 1_600);
        assert_eq!(pcm[10 * 1_600 + 800], 4_000);
        // A gap (the recording paused) drops what came before it.
        tx.send((500_000, vec![0; 1_600])).unwrap();
        tx.send((900_000, vec![9_000; 1_600])).unwrap();
        assert_eq!(rt.block_on(until_sound(&mut rx)).unwrap().0, 900_000);
        drop(tx);
        assert!(rt.block_on(until_sound(&mut rx)).is_none());
    }

    /// Dev: the call side through Soniox for real (the saved key, about a minute): speech,
    /// 35 s of nothing, speech. The stream closes in the quiet and opens again with the sound, and
    /// the lines keep the meeting's clock. ENTRELINHAS_PAUSE_WAV=<16 kHz mono wav, speech from 5 min>
    #[test]
    #[ignore]
    fn a_quiet_side_closes_its_stream_and_opens_it_with_the_sound() {
        let Some(wav) = std::env::var_os("ENTRELINHAS_PAUSE_WAV") else { return };
        let samples = crate::audio::read_wav_as_mono_16k(std::path::Path::new(&wav)).unwrap();
        let rate = RATE as usize;
        let mut call: Vec<f32> = samples[300 * rate..315 * rate].to_vec();
        call.resize(50 * rate, 0.0);
        call.extend_from_slice(&samples[600 * rate..615 * rate]);
        let key = crate::captions::control::saved_key(crate::settings::SECRET_SONIOX_API_KEY).expect("a saved Soniox key");
        let config = SonioxConfig { key, target: None, hints: vec!["en".into()], speakers: true };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&lines);
        let task = rt.spawn(stream(Side::Call, config, rx, move |l| heard.lock().unwrap().push(l)));
        let started = std::time::Instant::now();
        let mut open_at_40 = 0;
        for (i, chunk) in call.chunks(rate / 10).enumerate() {
            let pcm = chunk.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).collect();
            tx.send(((i * rate / 10) as u64, pcm)).unwrap();
            let due = Duration::from_millis((i as u64 + 1) * 100);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
            if i == 400 {
                open_at_40 = CONNECTIONS.load(Ordering::SeqCst);
            }
        }
        drop(tx);
        assert!(rt.block_on(task).unwrap(), "the stream broke");
        let lines = lines.lock().unwrap();
        for l in lines.iter() {
            eprintln!("[{:.1}–{:.1}] {:?}: {}", l.start, l.end, l.speaker, l.text);
        }
        assert_eq!(CONNECTIONS.load(Ordering::SeqCst), 2, "one connection before the quiet, one after");
        assert_eq!(open_at_40, 1);
        assert!(lines.iter().any(|l| l.end < 16.0));
        assert!(lines.iter().any(|l| l.start >= 49.0 && l.end <= 66.0));
        assert!(lines.iter().all(|l| l.end < 16.0 || l.start >= 49.0));
    }

    /// A call heard live through Soniox, as a meeting would be: `ENTRELINHAS_LIVE_CALL` is what
    /// the computer plays, `ENTRELINHAS_LIVE_MIC` (optional) is me, said after the call, and the
    /// mic also hears the call quietly (speakers, no headset). Fed `ENTRELINHAS_LIVE_SPEED` times
    /// faster than real time (default 1). Uses the saved Soniox key.
    #[test]
    #[ignore]
    fn hears_a_recorded_call_live() {
        let read = |var: &str| std::env::var(var).ok().map(|p| crate::audio::read_wav_as_mono_16k(std::path::Path::new(&p)).unwrap());
        let call = read("ENTRELINHAS_LIVE_CALL").expect("ENTRELINHAS_LIVE_CALL");
        let me = read("ENTRELINHAS_LIVE_MIC").unwrap_or_default();
        let speed: f64 = std::env::var("ENTRELINHAS_LIVE_SPEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let gap = 3 * 16_000;
        let total = call.len() + gap + me.len();
        let mut call_track = call.clone();
        call_track.resize(total, 0.0);
        let mut mic_track: Vec<f32> = call.iter().map(|s| s * 0.2).collect();
        mic_track.resize(call.len() + gap, 0.0);
        mic_track.extend_from_slice(&me);
        let key = crate::captions::control::saved_key(crate::settings::SECRET_SONIOX_API_KEY).expect("a saved Soniox key");
        let rt = tokio::runtime::Runtime::new().unwrap();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let on_line: OnLine = {
            let heard = Arc::clone(&heard);
            Arc::new(move |l: MeetingTranscriptLine| heard.lock().unwrap().push(l))
        };
        let (live, mut tap) = LiveTranscriber::start(rt.handle(), key, vec!["pt".into(), "en".into(), "es".into()], false, on_line);
        let step = 1_600;
        let started = std::time::Instant::now();
        let mut at = 0;
        while at < total {
            let end = (at + step).min(total);
            tap(at as u64, &mic_track[at..end], &call_track[at..end]);
            at = end;
            let due = Duration::from_secs_f64(at as f64 / 16_000.0 / speed);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
        let live_count = heard.lock().unwrap().len();
        drop(tap);
        let lines = live.finish(Duration::from_secs(30)).expect("Soniox finished");
        // Who spoke on the call, by voice, when the diarizer's model is there.
        let paths = crate::paths::AppPaths::resolve().unwrap();
        let diarizer = crate::models::LocalDiarizer::new(paths.models_dir.clone());
        let lines = if diarizer.is_model_available() {
            let d = diarizer.diarize_samples(&call_track, parakeet_rs::sortformer::StreamingProfile::offline()).unwrap();
            eprintln!("diarizer: {} voices", d.speaker_count);
            let turns: Vec<_> = d.turns.iter().map(|t| (t.speaker_id, t.start_secs, t.end_secs)).collect();
            split_by_voices(lines, Side::Call, &turns)
        } else {
            lines
        };
        let lines = label_lines(lines, false);
        eprintln!("{live_count} lines while it played, {} in the transcript:", lines.len());
        for l in &lines {
            eprintln!("[{:>3.0}s] {}: {}", l.offset_seconds, l.speaker_label, l.text);
        }
        assert!(lines.iter().any(|l| l.speaker_label.starts_with("Participante")));
        if !me.is_empty() {
            assert!(lines.iter().any(|l| l.speaker_label == "Você" && l.offset_seconds > call.len() as f64 / 16_000.0));
        }
    }
}
