//! Where a recorded meeting is cut for the local speech model, which hears up to 30 s at a time.
//! Each piece ends at the quietest moment of its last few seconds (a pause between words), so a
//! word is not split in two across pieces; pieces without speech are left out, since a model
//! given silence may make up words.

use crate::models::transcribe_ffi::split_audio_ranges;

const RATE: usize = 16_000;
/// The longest piece the model is given.
pub const PIECE: usize = 30 * RATE;
/// A piece is speech when at least this many samples (a quarter of a second) are above the
/// side's quiet level.
const LOUD_SAMPLES: usize = 4_000;
/// The quiet level of a side at an ordinary volume.
const QUIET: f32 = 0.02;
/// The lowest quiet level, for a very quiet side: under it is the noise of the line.
const QUIETEST: f32 = 0.005;

/// The pieces of `samples` (16 kHz) to transcribe, in order, as sample ranges.
pub fn speech_pieces(samples: &[f32]) -> Vec<(usize, usize)> {
    let quiet = quiet_level(samples);
    split_audio_ranges(samples, PIECE, RATE)
        .into_iter()
        .filter(|&(a, b)| samples[a..b].iter().filter(|v| v.abs() > quiet).count() >= LOUD_SAMPLES)
        .collect()
}

/// Under this a sample is quiet. At an ordinary volume, `QUIET`; a side recorded very low (a call
/// with the computer's volume down) is measured by its own loudness, or all of it would pass for
/// silence.
fn quiet_level(samples: &[f32]) -> f32 {
    let mut heard: Vec<f32> = samples.iter().step_by(32).map(|v| v.abs()).collect();
    if heard.is_empty() {
        return QUIET;
    }
    // The loudness of its loud moments: the 99th percentile, so a click does not count.
    let at = (heard.len() * 99 / 100).min(heard.len() - 1);
    let (_, loud, _) = heard.select_nth_unstable_by(at, f32::total_cmp);
    let loud = *loud;
    if loud >= 0.1 { QUIET } else { (loud * 0.2).clamp(QUIETEST, QUIET) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `secs` of a 200 Hz tone at `level`, with a pause of `pause` s every `every` s.
    fn speech(secs: usize, level: f32, every: f32, pause: f32) -> Vec<f32> {
        (0..secs * RATE)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                if t % every < pause { 0.0 } else { level * (t * 200.0 * std::f32::consts::TAU).sin() }
            })
            .collect()
    }

    #[test]
    fn pieces_end_in_a_pause_and_are_not_longer_than_30_s() {
        // Speech with a pause of 0.4 s every 7 s: no cut at 30 s sharp, which falls in a word.
        let audio = speech(100, 0.3, 7.0, 0.4);
        let pieces = speech_pieces(&audio);
        assert!(pieces.len() >= 4, "{pieces:?}");
        assert_eq!(pieces.first().map(|p| p.0), Some(0));
        assert_eq!(pieces.last().map(|p| p.1), Some(audio.len()));
        for w in pieces.windows(2) {
            assert_eq!(w[0].1, w[1].0, "no gap and no overlap");
        }
        for &(a, b) in &pieces {
            assert!(b - a <= PIECE, "{a}..{b}");
            if b < audio.len() {
                let t = b as f32 / RATE as f32;
                assert!(t % 7.0 < 0.4, "cut at {t} s, not in a pause");
            }
        }
    }

    #[test]
    fn silence_is_left_out_and_a_quiet_call_is_not() {
        let mut audio = speech(30, 0.3, 7.0, 0.4);
        audio.extend(std::iter::repeat_n(0.001, 60 * RATE));
        let pieces = speech_pieces(&audio);
        assert!(pieces.iter().all(|&(a, _)| a < 31 * RATE), "{pieces:?}");
        // The same speech forty times lower (-32 dB): under the ordinary quiet level, still speech.
        let quiet: Vec<f32> = speech(60, 0.3, 7.0, 0.4).iter().map(|v| v / 40.0).collect();
        assert!(quiet.iter().all(|v| v.abs() < QUIET));
        let kept: usize = speech_pieces(&quiet).iter().map(|(a, b)| b - a).sum();
        assert_eq!(kept, quiet.len(), "all of it is speech");
        // Only the line's noise.
        assert!(speech_pieces(&vec![0.002; 60 * RATE]).is_empty());
        assert!(speech_pieces(&[]).is_empty());
    }
}
