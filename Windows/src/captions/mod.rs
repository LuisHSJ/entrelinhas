//! Live subtitles: what the computer plays, heard and translated by Soniox, shown as running
//! text in the subtitle bar (`assets/captions.html`).
//!
//! Soniox charges for every second a stream is open, sound or not, so after `PAUSE_AFTER` of
//! quiet the stream is closed and the subtitles wait; the next sound opens a new one, with the
//! second of audio before it. A dropped connection is opened again (`RETRIES` in a row) before
//! the bar shows the error.
//!
//! Without Soniox (no key, the 100% local mode, or by choice) they are made on this computer:
//! see `local`.

pub mod control;
pub mod draft;
pub mod flow;
pub mod hearing;
pub mod lang;
pub mod local;
pub mod marian;
pub mod models;
pub mod phrases;
pub mod soniox;
pub mod spm;
pub mod system_audio;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Result;
use tokio::sync::mpsc;
use tracing::{info, warn};

use draft::{DraftTranslator, Drafter};
pub use flow::{CaptionFlow, LiveCaptions, LiveSentence};
use hearing::LocalHearing;
pub use soniox::SonioxConfig;
use system_audio::SystemAudio;

static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

const RATE: u64 = soniox::SAMPLE_RATE as u64;
/// Quiet this long closes the stream (it is opened again when sound comes back).
const PAUSE_AFTER: Duration = Duration::from_secs(30);
/// A sample past this is sound (about −44 dBFS); loopback gives zeros when nothing plays.
const SOUND: i16 = 200;
/// Audio kept from before the sound came back, so its first word is not cut (100 ms chunks).
const PREROLL: usize = 10;
/// Times in a row a dropped connection is opened again before giving up.
const RETRIES: u32 = 3;

/// What a running session reports.
#[derive(Debug, Clone)]
pub enum CaptionEvent {
    /// The subtitles changed.
    Flow(CaptionFlow),
    /// Sentences finished (or amended).
    Sentences(Vec<LiveSentence>),
    /// Waiting for sound with no stream open (true), or listening again (false).
    Paused(bool),
    /// The session is over; with why, when it broke.
    Ended(Option<String>),
}

pub type CaptionSink = Arc<dyn Fn(u64, CaptionEvent) + Send + Sync>;

/// Who hears and translates this session.
pub enum CaptionEngine {
    Soniox(SonioxConfig),
    Local {
        /// The streaming recognizer's model folder.
        hearing: std::path::PathBuf,
        /// The model that hears each phrase again, when one is installed.
        again: Option<(crate::models::stt::LocalSttEngine, String)>,
    },
}

/// How the draft is made this session.
pub struct DraftSetup {
    /// Off: only Soniox's own translation is shown.
    pub enabled: bool,
    pub translator: Arc<DraftTranslator>,
    /// The local recognizer's model folder, when it is installed.
    pub hearing: Option<std::path::PathBuf>,
}

/// One listening session. Dropping it (or `stop`) stops the audio; the stream then finishes
/// what it heard and reports `Ended`.
pub struct CaptionSession {
    pub id: u64,
    pub device: String,
    /// When listening began: sentence times count from here.
    pub began: std::time::Instant,
    /// Made on this computer, nothing sent anywhere.
    pub local: bool,
    audio: SystemAudio,
    drafter: Arc<Drafter>,
    /// Tells the local engine to leave what it has.
    stop_local: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl CaptionSession {
    pub fn start(rt: &tokio::runtime::Handle, engine: CaptionEngine, draft: DraftSetup, sink: CaptionSink) -> Result<Self> {
        let id = NEXT_SESSION.fetch_add(1, Ordering::SeqCst);
        // Dev: ENTRELINHAS_CAPTIONS_TRACE=<file> writes every token Soniox sends and every change
        // of the subtitles, one line each, with the ms since listening began.
        let trace: Arc<std::sync::Mutex<Option<std::fs::File>>> = Arc::new(std::sync::Mutex::new(
            std::env::var_os("ENTRELINHAS_CAPTIONS_TRACE")
                .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()),
        ));
        let began = std::time::Instant::now();
        let flow_sink = Arc::clone(&sink);
        let flow_trace = Arc::clone(&trace);
        let target = match &engine {
            CaptionEngine::Soniox(config) => config.target.clone(),
            CaptionEngine::Local { .. } => None,
        };
        let target = target.unwrap_or_else(|| "pt".into());
        let local = matches!(engine, CaptionEngine::Local { .. });
        let translator = Arc::clone(&draft.translator);
        let drafter = Drafter::new(
            draft.translator,
            &target,
            draft.enabled,
            local,
            rt.clone(),
            Box::new(move |flow: CaptionFlow| {
                if let Some(f) = flow_trace.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    use std::io::Write;
                    let end: String = flow.text.chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect();
                    let _ = writeln!(f, "{}	SHOW	{:?}	{:?}", began.elapsed().as_millis(), end, flow.tail);
                }
                flow_sink(id, CaptionEvent::Flow(flow))
            }),
        );
        let config = match engine {
            CaptionEngine::Soniox(config) => config,
            CaptionEngine::Local { hearing, again } => {
                let (moved, ended) = (Arc::clone(&drafter), Arc::clone(&drafter));
                let feed = local::start(
                    local::LocalSetup { hearing, translator, again },
                    local::LocalOut {
                        moved: Box::new(move |captions, landed| moved.stream_moved(captions, landed)),
                        event: Box::new(move |event| {
                            if matches!(event, CaptionEvent::Ended(_)) {
                                ended.stop();
                            }
                            sink(id, event);
                        }),
                    },
                )?;
                let stop = Arc::clone(&feed.stop);
                let (audio, device) = SystemAudio::start(move |chunk| feed.feed(chunk))?;
                info!(session = id, device = %device, "captions: listening, on this computer");
                return Ok(Self { id, device, began, local, audio, drafter, stop_local: Some(stop) });
            }
        };
        let hearing = match (draft.enabled, draft.hearing) {
            (true, Some(folder)) => {
                let weak = Arc::downgrade(&drafter);
                LocalHearing::start(
                    &folder,
                    Box::new(move || {
                        if let Some(d) = weak.upgrade() {
                            d.heard();
                        }
                    }),
                )
                .map(Arc::new)
            }
            _ => None,
        };
        drafter.set_hearing(hearing.clone());

        // Up to 30 s of audio may wait while the connection opens (more is dropped).
        let (tx, rx) = mpsc::channel::<Vec<i16>>(300);
        let (audio, device) = SystemAudio::start(move |chunk| {
            if let Some(h) = hearing.as_ref() {
                h.feed(&chunk);
            }
            match tx.try_send(chunk) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => true,
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        })?;
        info!(session = id, device = %device, "captions: listening");

        let task_sink = Arc::clone(&sink);
        let task_drafter = Arc::clone(&drafter);
        rt.spawn(async move {
            let on_tokens = |update: &soniox::SonioxUpdate| {
                if let Some(f) = trace.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    use std::io::Write;
                    let ms = began.elapsed().as_millis();
                    for t in update.final_tokens.iter().map(|t| ("F", t)).chain(update.pending.iter().map(|t| ("P", t))) {
                        let _ = writeln!(f, "{ms}\t{}\t{}\t{:?}\t{:?}", t.0, t.1.status, t.1.end_ms, t.1.text);
                    }
                }
            };
            let moved = |captions: &LiveCaptions, landed: bool| task_drafter.stream_moved(captions, landed);
            let error = listen(id, config, rx, &task_sink, moved, on_tokens).await;
            task_drafter.stop();
            task_sink(id, CaptionEvent::Ended(error));
        });
        Ok(Self { id, device, began, local, audio, drafter, stop_local: None })
    }

    pub fn stop(&mut self) {
        self.drafter.stop();
        if let Some(stop) = &self.stop_local {
            stop.store(true, Ordering::SeqCst);
        }
        self.audio.stop();
    }
}

/// Listens until `audio` ends or the stream breaks for good; returns why, when it broke. Streams
/// are opened and closed on the way (see the module's doc), one clock for all of them.
async fn listen(
    id: u64,
    config: SonioxConfig,
    mut audio: mpsc::Receiver<Vec<i16>>,
    sink: &CaptionSink,
    mut moved: impl FnMut(&LiveCaptions, bool) + Send,
    mut on_tokens: impl FnMut(&soniox::SonioxUpdate) + Send,
) -> Option<String> {
    let mut captions = LiveCaptions::new();
    // Audio waiting for the next stream, with where each chunk began (samples since listening began).
    let mut held: VecDeque<(u64, Vec<i16>)> = VecDeque::new();
    let mut clock: u64 = 0;
    let mut failures = 0u32;
    let mut wait_for_sound = false;
    'session: loop {
        if wait_for_sound && !held.iter().any(|(_, c)| is_sound(c)) {
            info!(session = id, "captions: paused (no sound)");
            sink(id, CaptionEvent::Paused(true));
            loop {
                let Some(chunk) = audio.recv().await else { break 'session None };
                let loud = is_sound(&chunk);
                let n = chunk.len() as u64;
                held.push_back((clock, chunk));
                clock += n;
                if loud {
                    break;
                }
                while held.len() > PREROLL {
                    held.pop_front();
                }
            }
            info!(session = id, "captions: sound again, listening");
            sink(id, CaptionEvent::Paused(false));
        }
        wait_for_sound = false;

        // One stream. Its clock starts at its first sample: shifted to the session's.
        let offset_ms = (held.front().map(|(at, _)| *at).unwrap_or(clock) * 1000 / RATE) as i64;
        let (tx, stream_rx) = mpsc::channel::<Vec<i16>>(600);
        for (_, chunk) in held.drain(..) {
            let _ = tx.try_send(chunk);
        }
        let mut tx = Some(tx);
        let mut quiet: u64 = 0;
        let mut ended = false;
        let mut got = false;
        let result = {
            let update_sink = Arc::clone(sink);
            let run = soniox::run(config.clone(), stream_rx, |mut update| {
                got = true;
                for t in update.final_tokens.iter_mut().chain(update.pending.iter_mut()) {
                    t.start_ms = t.start_ms.map(|v| v + offset_ms);
                    t.end_ms = t.end_ms.map(|v| v + offset_ms);
                }
                on_tokens(&update);
                captions.add(&update);
                let landed = update.final_tokens.iter().any(|t| t.is_translation() || t.is_end());
                moved(&captions, landed);
                let done = captions.take_sentences();
                if !done.is_empty() {
                    update_sink(id, CaptionEvent::Sentences(done));
                }
            });
            tokio::pin!(run);
            loop {
                tokio::select! {
                    r = &mut run => break r,
                    chunk = audio.recv(), if !ended => {
                        let Some(chunk) = chunk else {
                            // Listening stopped: the stream finishes what it heard.
                            ended = true;
                            tx = None;
                            continue;
                        };
                        let loud = is_sound(&chunk);
                        let n = chunk.len() as u64;
                        match tx.as_ref() {
                            Some(stream) => {
                                quiet = if loud { 0 } else { quiet + n };
                                let _ = stream.try_send(chunk);
                                if quiet >= PAUSE_AFTER.as_secs() * RATE {
                                    // Closing: Soniox finishes, and the wait begins.
                                    tx = None;
                                }
                            }
                            None => {
                                // The stream is finishing: what comes meanwhile waits for the next.
                                held.push_back((clock, chunk));
                                if !held.iter().any(|(_, c)| is_sound(c)) {
                                    while held.len() > PREROLL {
                                        held.pop_front();
                                    }
                                }
                            }
                        }
                        clock += n;
                    }
                }
            }
        };
        // Closed on our side (quiet, or listening stopped): a drop now loses nothing.
        let closing = tx.is_none();
        drop(tx);
        if got {
            failures = 0;
        }
        match result {
            Ok(()) => {}
            Err(e) if e.to_string() == "fim" => {}
            Err(e) => {
                let dropped = e
                    .downcast_ref::<soniox::SonioxError>()
                    .is_some_and(|s| s.kind == "network" || s.kind == "closed" || s.kind == "timeout");
                if dropped && closing {
                    info!(session = id, error = %e, "captions: stream dropped while closing");
                } else if !dropped || failures >= RETRIES {
                    warn!(session = id, error = %e, "captions: stream ended");
                    break 'session Some(e.to_string());
                } else {
                    failures += 1;
                    warn!(session = id, error = %e, attempt = failures, "captions: stream dropped, opening again");
                    tokio::time::sleep(Duration::from_secs(1 << (failures - 1))).await;
                    continue;
                }
            }
        }
        // The sentence in progress ends with its stream.
        captions.close();
        moved(&captions, true);
        let done = captions.take_sentences();
        if !done.is_empty() {
            sink(id, CaptionEvent::Sentences(done));
        }
        if ended {
            break 'session None;
        }
        wait_for_sound = true;
    }
}

fn is_sound(chunk: &[i16]) -> bool {
    chunk.iter().any(|s| s.unsigned_abs() > SOUND as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_is_what_rises_above_the_floor() {
        assert!(!is_sound(&[0; 1600]));
        assert!(!is_sound(&[150, -180, 90]));
        assert!(is_sound(&[0, -900, 0]));
        assert!(is_sound(&[i16::MIN]));
    }

    /// Dev: speech, 35 s of nothing, speech again, through Soniox for real (the saved key;
    /// about a minute of it), paced as the computer would play it.
    /// ENTRELINHAS_PAUSE_WAV=<16 kHz mono wav with speech from 5 min on>
    #[test]
    #[ignore]
    fn pauses_in_silence_and_listens_again() {
        let Some(wav) = std::env::var_os("ENTRELINHAS_PAUSE_WAV") else { return };
        let key = control::saved_key(crate::settings::SECRET_SONIOX_API_KEY).expect("a saved Soniox key");
        let samples: Vec<i16> = hound::WavReader::open(wav).unwrap().into_samples().map(|s| s.unwrap()).collect();
        let rate = RATE as usize;
        let speech = |from: usize| samples[from * rate..(from + 15) * rate].to_vec();
        let mut audio = speech(300);
        audio.extend(std::iter::repeat_n(0i16, 35 * rate));
        audio.extend(speech(600));

        let events: Arc<std::sync::Mutex<Vec<(std::time::Instant, CaptionEvent)>>> = Default::default();
        let seen = Arc::clone(&events);
        let sink: CaptionSink = Arc::new(move |_, e| seen.lock().unwrap().push((std::time::Instant::now(), e)));
        let config = SonioxConfig { key, target: Some("pt".into()), hints: vec!["en".into(), "pt".into()], speakers: false };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let began = std::time::Instant::now();
        let error = rt.block_on(async {
            let (tx, rx) = mpsc::channel::<Vec<i16>>(300);
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(100));
                for chunk in audio.chunks(rate / 10) {
                    tick.tick().await;
                    if tx.send(chunk.to_vec()).await.is_err() {
                        break;
                    }
                }
            });
            listen(1, config, rx, &sink, |_, _| {}, |_| {}).await
        });
        assert_eq!(error, None);
        let events = events.lock().unwrap();
        let mut sentences = vec![];
        for (at, e) in events.iter() {
            let t = at.duration_since(began).as_secs_f64();
            match e {
                CaptionEvent::Paused(p) => println!("{t:6.1}s paused {p}"),
                CaptionEvent::Sentences(s) => {
                    for s in s {
                        println!("{t:6.1}s [{:.1}–{:.1}] {} → {:?}", s.start, s.end, s.original, s.translation);
                        sentences.push(s.clone());
                    }
                }
                other => println!("{t:6.1}s {other:?}"),
            }
        }
        let paused: Vec<_> = events
            .iter()
            .filter_map(|(at, e)| match e {
                CaptionEvent::Paused(p) => Some((at.duration_since(began).as_secs_f64(), *p)),
                _ => None,
            })
            .collect();
        assert_eq!(paused.iter().map(|p| p.1).collect::<Vec<_>>(), [true, false], "{paused:?}");
        // Quiet from 15 s: closed at 45 s, back with the sound at 50 s.
        assert!((44.0..49.0).contains(&paused[0].0), "{paused:?}");
        assert!((49.0..52.0).contains(&paused[1].0), "{paused:?}");
        // The second stream's times continue the first's.
        assert!(sentences.iter().any(|s| s.end < 16.0));
        assert!(sentences.iter().any(|s| s.start >= 49.0 && s.end <= 66.0), "{sentences:?}");
        assert!(sentences.iter().all(|s| s.end < 16.0 || s.start >= 49.0), "{sentences:?}");
    }
}
