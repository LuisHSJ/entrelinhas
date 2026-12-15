//! Windows' own voice (OneCore), for when ElevenLabs can't speak: always there, no key needed.
//! Never reads a sentence in another language's voice: no voice for the language, no sound.

use anyhow::{Result, anyhow};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Storage::Streams::DataReader;
use windows::core::HSTRING;

fn voice_for(language: &str) -> Option<windows::Media::SpeechSynthesis::VoiceInformation> {
    let head = super::press::key(language).to_lowercase();
    let wanted = language.to_lowercase();
    let voices = SpeechSynthesizer::AllVoices().ok()?;
    let mut best = None;
    for v in voices {
        let Ok(lang) = v.Language() else { continue };
        let lang = lang.to_string_lossy().to_lowercase();
        if lang == wanted {
            return Some(v);
        }
        if best.is_none() && lang.starts_with(&head) {
            best = Some(v);
        }
    }
    best
}

/// Whether this PC has a voice for the language.
pub fn has(language: &str) -> bool {
    voice_for(language).is_some()
}

/// `text` in `language`: 16-bit mono PCM and its rate. Blocks.
pub fn speak(text: &str, language: &str) -> Result<(Vec<i16>, u32)> {
    let _com = crate::audio::ComGuard::init_mta();
    let voice = voice_for(language).ok_or_else(|| anyhow!("O Windows não tem voz para {language}"))?;
    let synth = SpeechSynthesizer::new()?;
    synth.SetVoice(&voice)?;
    let stream = synth.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut wav = vec![0u8; size as usize];
    reader.ReadBytes(&mut wav)?;
    pcm(&wav).ok_or_else(|| anyhow!("Áudio do Windows ilegível"))
}

/// The PCM inside a 16-bit WAV, mixed to mono, at its own rate.
pub fn pcm(wav: &[u8]) -> Option<(Vec<i16>, u32)> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" {
        return None;
    }
    let (mut channels, mut rate) = (1usize, 16_000u32);
    let mut i = 12;
    while i + 8 <= wav.len() {
        let id = &wav[i..i + 4];
        let size = u32::from_le_bytes(wav[i + 4..i + 8].try_into().ok()?) as usize;
        if id == b"fmt " && i + 16 <= wav.len() {
            channels = u16::from_le_bytes([wav[i + 10], wav[i + 11]]).max(1) as usize;
            rate = u32::from_le_bytes(wav[i + 12..i + 16].try_into().ok()?);
        } else if id == b"data" {
            let data = &wav[i + 8..(i + 8 + size).min(wav.len())];
            let samples: Vec<i16> = data
                .chunks_exact(2 * channels)
                .map(|frame| {
                    let sum: i32 = frame.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as i32).sum();
                    (sum / channels as i32) as i16
                })
                .collect();
            return Some((samples, rate));
        }
        i += 8 + size + (size & 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_samples_of_a_stereo_wav_as_mono() {
        let mut wav = Vec::new();
        wav.extend(b"RIFF");
        wav.extend(0u32.to_le_bytes());
        wav.extend(b"WAVE");
        wav.extend(b"fmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes()); // PCM
        wav.extend(2u16.to_le_bytes()); // stereo
        wav.extend(22_050u32.to_le_bytes());
        wav.extend((22_050u32 * 4).to_le_bytes());
        wav.extend(4u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(8u32.to_le_bytes());
        for s in [100i16, 300, -50, -150] {
            wav.extend(s.to_le_bytes());
        }
        let (samples, rate) = pcm(&wav).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(samples, vec![200, -100]);
    }
}
