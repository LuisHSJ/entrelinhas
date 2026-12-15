//! Experiment: run a saved meeting through the app's own local pipeline, the way a meeting
//! without Soniox is transcribed after it stops: each side in 30 s chunks with Cohere 2, the
//! call's echo dropped from the mic, the call told apart by voice, then labelled.
//!
//!   local_meeting <meeting.wav (stereo 16 kHz: mic, call)> <models dir> [model id] [languages, e.g. pt or en,es]
use std::path::PathBuf;
use std::time::Instant;

use entrelinhas::meetings::live::{drop_echo, label_lines, lines_from_tokens, split_by_voices, Side};
use entrelinhas::models::diarizer::LocalDiarizer;
use entrelinhas::models::stt::{LocalSttEngine, SttTimedToken};
use entrelinhas::models::transcribe_ffi::TranscriptStyle;

const CHUNK: usize = 30 * 16_000;

fn chunked(stt: &LocalSttEngine, model: &str, samples: &[f32], primed: &[String]) -> anyhow::Result<Vec<SttTimedToken>> {
    let silent = |s: &[f32]| s.iter().filter(|v| v.abs() > 0.02).count() < 4_000;
    let mut tokens = Vec::new();
    let mut offset = 0;
    while offset < samples.len() {
        let end = (offset + CHUNK).min(samples.len());
        if !silent(&samples[offset..end]) {
            let out = stt.transcribe_samples_with_options(model, &samples[offset..end], None, primed, TranscriptStyle::Verbatim)?;
            let at = offset as f32 / 16_000.0;
            for mut t in out.tokens {
                t.start += at;
                t.end += at;
                tokens.push(t);
            }
        }
        offset = end;
    }
    Ok(tokens)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let wav = PathBuf::from(&args[1]);
    let models = PathBuf::from(&args[2]);
    let model = args.get(3).cloned().unwrap_or_else(|| "cohere-transcribe-2-q8".into());
    let primed: Vec<String> = args.get(4).map_or("pt", |s| s.as_str()).split(',').map(String::from).collect();

    let mut reader = hound::WavReader::open(&wav)?;
    let spec = reader.spec();
    anyhow::ensure!(spec.channels == 2 && spec.sample_rate == 16_000, "esperava estéreo 16 kHz, veio {spec:?}");
    let (mut mic, mut call) = (Vec::new(), Vec::new());
    for (i, v) in reader.samples::<i16>().enumerate() {
        let v = v? as f32 / 32_768.0;
        if i % 2 == 0 { mic.push(v) } else { call.push(v) }
    }
    let secs = call.len() as f64 / 16_000.0;
    eprintln!("áudio: {secs:.0} s");

    let stt = LocalSttEngine::new(models.clone());
    let t = Instant::now();
    let mine = chunked(&stt, &model, &mic, &primed)?;
    let theirs = chunked(&stt, &model, &call, &primed)?;
    let stt_secs = t.elapsed().as_secs_f64();
    eprintln!("transcrição ({model}): {stt_secs:.1} s = {:.1}x tempo real, motor {:?}", secs / stt_secs, stt.active_backend());

    let mut lines = lines_from_tokens(Side::Mic, &mine);
    lines.extend(lines_from_tokens(Side::Call, &theirs));
    let mut lines = drop_echo(lines);
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));

    let diar = LocalDiarizer::new(models);
    let t = Instant::now();
    let turns: Vec<(usize, f64, f64)> = if diar.is_model_available() {
        let d = diar.diarize_samples(&call, parakeet_rs::sortformer::StreamingProfile::offline())?;
        eprintln!("vozes: {} em {:.1} s", d.speaker_count, t.elapsed().as_secs_f64());
        d.turns.iter().map(|t| (t.speaker_id, t.start_secs, t.end_secs)).collect()
    } else {
        eprintln!("sem modelo de vozes");
        Vec::new()
    };
    let lines = if turns.is_empty() { lines } else { split_by_voices(lines, Side::Call, &turns) };

    for l in label_lines(lines, false) {
        let s = l.offset_seconds as u64;
        println!("**{}** ({}:{:02})\n{}\n", l.speaker_label, s / 60, s % 60, l.text);
    }
    Ok(())
}
