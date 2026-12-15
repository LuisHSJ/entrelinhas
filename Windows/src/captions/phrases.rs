//! Where a phrase ends, for the subtitles made on this computer. A phrase is heard again and
//! translated whole, so it should end where the speaker stops: at a pause, the sooner when the
//! words so far end a sentence, and the less of one needed the longer the phrase has run. Speech
//! with no pause at all is cut at its quietest moment. Under music or noise the level shows no
//! pause: there the words say it, when they stop coming.

use std::collections::VecDeque;

const RATE: usize = 16_000;
/// Levels are measured over this much (20 ms).
const FRAME: usize = RATE / 50;
const FRAMES_A_SECOND: f64 = 50.0;
/// Levels remembered to tell speech from what is always there.
const MEMORY: usize = 15 * 50;
/// Kept from before the first sound, so its first word isn't cut.
const LEAD: usize = RATE / 2;
/// Longer than this (seconds), a phrase is cut where it is quietest.
const LONGEST: f64 = 14.0;
/// No new word for this long (seconds) is a pause, whatever the level says: less when the last
/// one ended a sentence. A word is heard some 0.3 s late and lasts past its last piece.
const WORDLESS: f64 = 1.4;
const WORDLESS_AFTER_SENTENCE: f64 = 1.0;
/// What is left of that to the phrase, for the last word's sound.
const WORD_TAIL: f64 = 0.6;

/// A finished phrase: where it was (samples since listening began) and its audio.
#[derive(Debug, Clone)]
pub struct Phrase {
    pub from: u64,
    pub to: u64,
    pub audio: Vec<i16>,
    /// It ended in a pause (not cut while still being said).
    pub paused: bool,
}

/// What the words heard so far in the phrase in progress tell.
#[derive(Debug, Clone, Copy, Default)]
pub struct Words {
    /// They end a sentence.
    pub sentence_ends: bool,
    /// Seconds since the last of them; None when there are none.
    pub since: Option<f64>,
}

#[derive(Default)]
pub struct Phraser {
    audio: Vec<i16>,
    /// Where `audio` begins (samples since listening began).
    from: u64,
    /// The level (dB) of each frame of `audio`.
    levels: Vec<f32>,
    memory: VecDeque<f32>,
}

impl Phraser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the phrase in progress began (samples since listening began).
    pub fn from(&self) -> u64 {
        self.from
    }

    /// Above this is speech: between what is always there and the loudest of late.
    fn floor(&self) -> f32 {
        if self.memory.is_empty() {
            return -50.0;
        }
        let mut sorted: Vec<f32> = self.memory.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let at = |p: f64| sorted[((sorted.len() - 1) as f64 * p) as usize];
        let (low, high) = (at(0.1).max(-75.0), at(0.95));
        (low + 0.35 * (high - low)).clamp(-58.0, -28.0)
    }

    /// Takes more audio.
    pub fn push(&mut self, chunk: &[i16], words: Words) -> Option<Phrase> {
        let sentence_ends = words.sentence_ends;
        self.audio.extend_from_slice(chunk);
        while (self.levels.len() + 1) * FRAME <= self.audio.len() {
            let at = self.levels.len() * FRAME;
            let level = decibels(&self.audio[at..at + FRAME]);
            self.levels.push(level);
            self.memory.push_back(level);
            if self.memory.len() > MEMORY {
                self.memory.pop_front();
            }
        }
        let floor = self.floor();
        let Some(first) = self.levels.iter().position(|&l| l > floor) else {
            self.forget_before(self.audio.len().saturating_sub(LEAD));
            return None;
        };
        let spoken = self.levels.iter().filter(|&&l| l > floor).count() as f64 / FRAMES_A_SECOND;
        let quiet = self.levels.iter().rev().take_while(|&&l| l <= floor).count();
        let length = (self.levels.len() - first) as f64 / FRAMES_A_SECOND;
        let pause = quiet as f64 / FRAMES_A_SECOND;
        if spoken < 0.25 {
            // A click, not speech.
            if pause > 1.0 {
                self.forget_before(self.audio.len().saturating_sub(LEAD));
            }
            return None;
        }
        let enough = match length - pause {
            l if l < 1.5 => 0.8,
            l if l < 6.0 => if sentence_ends { 0.4 } else { 0.7 },
            l if l < 10.0 => if sentence_ends { 0.3 } else { 0.45 },
            _ => 0.2,
        };
        if pause >= enough {
            let cut = (self.levels.len() - quiet + (quiet / 2).min(15)) * FRAME;
            return Some(self.cut(cut, true));
        }
        let wordless = if sentence_ends { WORDLESS_AFTER_SENTENCE } else { WORDLESS };
        if let Some(since) = words.since.filter(|&s| s >= wordless) {
            let after = ((since - WORD_TAIL) * RATE as f64) as usize / FRAME * FRAME;
            if let Some(cut) = (self.levels.len() * FRAME).checked_sub(after).filter(|&c| c > 0) {
                return Some(self.cut(cut, true));
            }
        }
        if length >= LONGEST {
            // The quietest 160 ms of its last 6 s (not the very end: the next word may be on it).
            let last = self.levels.len() - 10;
            let start = last.saturating_sub(6 * 50);
            let quietest = (start..last)
                .min_by(|&a, &b| level_around(&self.levels, a).total_cmp(&level_around(&self.levels, b)))
                .unwrap_or(last);
            return Some(self.cut(quietest * FRAME, false));
        }
        None
    }

    /// What is being said when listening stops, if anything.
    pub fn finish(&mut self) -> Option<Phrase> {
        let floor = self.floor();
        let spoken = self.levels.iter().filter(|&&l| l > floor).count() as f64 / FRAMES_A_SECOND;
        (spoken >= 0.25).then(|| self.cut(self.audio.len(), true))
    }

    /// Nothing is being said: no phrase is open.
    pub fn idle(&self) -> bool {
        self.audio.len() <= LEAD
    }

    fn cut(&mut self, at: usize, paused: bool) -> Phrase {
        let audio = self.audio[..at].to_vec();
        let from = self.from;
        self.forget_before(at);
        Phrase { from, to: from + at as u64, audio, paused }
    }

    fn forget_before(&mut self, at: usize) {
        let at = at / FRAME * FRAME;
        self.audio.drain(..at);
        self.levels.drain(..(at / FRAME).min(self.levels.len()));
        self.from += at as u64;
    }
}

fn level_around(levels: &[f32], i: usize) -> f32 {
    let around = &levels[i.saturating_sub(4)..(i + 4).min(levels.len())];
    around.iter().sum::<f32>() / around.len().max(1) as f32
}

fn decibels(samples: &[i16]) -> f32 {
    let power: f64 = samples.iter().map(|&s| (s as f64 / 32768.0).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    (10.0 * power.max(1e-10).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something as loud as speech, or nothing, for so many seconds.
    fn sound(seconds: f64, loud: i16) -> Vec<i16> {
        (0..(seconds * RATE as f64) as usize).map(|i| if i % 40 < 20 { loud } else { -loud }).collect()
    }

    fn run(audio: &[i16], ends: bool) -> Vec<Phrase> {
        let mut p = Phraser::new();
        let mut out: Vec<Phrase> = audio.chunks(RATE / 10).filter_map(|c| p.push(c, Words { sentence_ends: ends, since: None })).collect();
        out.extend(p.finish());
        out
    }

    #[test]
    fn a_pause_ends_a_phrase() {
        let audio = [sound(1.0, 0), sound(3.0, 5000), sound(1.0, 0), sound(2.0, 5000)].concat();
        let got = run(&audio, false);
        assert_eq!(got.len(), 2, "{:?}", got.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>());
        assert!(got[0].paused);
        // Only silence is lost between them, and each keeps a lead before its first sound.
        assert!(got[0].to <= got[1].from && got[1].from < 5 * RATE as u64);
        assert!(got[0].from < RATE as u64 && got[0].from >= RATE as u64 / 4);
    }

    #[test]
    fn a_short_pause_ends_only_a_finished_sentence() {
        let audio = [sound(3.0, 5000), sound(0.5, 0), sound(3.0, 5000)].concat();
        assert_eq!(run(&audio, false).len(), 1);
        assert_eq!(run(&audio, true).len(), 2);
    }

    #[test]
    fn speech_without_a_pause_is_cut_where_it_is_quietest() {
        let audio = [sound(10.0, 5000), sound(0.16, 900), sound(8.0, 5000)].concat();
        let got = run(&audio, false);
        assert!(!got[0].paused);
        let at = got[0].to as f64 / RATE as f64;
        assert!((9.9..10.3).contains(&at), "{at}");
    }

    #[test]
    fn under_music_the_words_show_the_pause() {
        let mut p = Phraser::new();
        let music = sound(10.0, 5000);
        // Words until 2 s, then only the music.
        let got = music.chunks(RATE / 10).enumerate().find_map(|(i, c)| {
            let now = (i + 1) as f64 / 10.0;
            p.push(c, Words { sentence_ends: false, since: Some((now - 2.0).max(0.0)) }).map(|p| (now, p))
        });
        let (now, phrase) = got.expect("a phrase");
        assert!(now < 3.6 && phrase.paused, "{now}");
        assert!((2.5..2.8).contains(&(phrase.to as f64 / RATE as f64)), "{}", phrase.to);
    }

    #[test]
    fn silence_and_clicks_are_no_phrase() {
        let audio = [sound(5.0, 0), sound(0.1, 9000), sound(5.0, 0)].concat();
        assert!(run(&audio, false).is_empty());
    }
}
