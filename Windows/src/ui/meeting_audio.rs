//! The meeting's recording for the player in the meeting screen:
//! `https://entrelinhas.localhost/meeting-audio/<meeting id>`, served in byte ranges so the
//! `<audio>` element can seek (±10 s, a click on a time) without loading an hour of WAV.

use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use wry::http::{Response, StatusCode};

use crate::app_state::AppState;

pub const PREFIX: &str = "meeting-audio/";
/// Most bytes sent for an open range ("bytes=N-"): the player asks for more as it plays.
const CHUNK: u64 = 1 << 20;
/// A request with no range gets the whole file only when it is small.
const WHOLE: u64 = 8 << 20;

/// The inclusive byte range to send for a `Range` header, over a file of `len` bytes. None when
/// it can't be satisfied (416).
pub fn range(header: Option<&str>, len: u64) -> Option<(u64, u64)> {
    if len == 0 {
        return None;
    }
    let Some(spec) = header.and_then(|h| h.trim().strip_prefix("bytes=")) else {
        return Some((0, if len <= WHOLE { len - 1 } else { CHUNK.min(len) - 1 }));
    };
    // Only the first range of a list.
    let spec = spec.split(',').next()?.trim();
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", "") => return None,
        ("", suffix) => {
            let n: u64 = suffix.parse().ok()?;
            if n == 0 {
                return None;
            }
            (len.saturating_sub(n), len - 1)
        }
        (s, "") => {
            let s: u64 = s.parse().ok()?;
            (s, (s + CHUNK - 1).min(len - 1))
        }
        (s, e) => {
            let (s, e): (u64, u64) = (s.parse().ok()?, e.parse().ok()?);
            if e < s {
                return None;
            }
            (s, e.min(len - 1))
        }
    };
    (start < len).then_some((start, end))
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mp3") => "audio/mpeg",
        Some("m4a" | "mp4" | "aac") => "audio/mp4",
        Some("ogg" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("webm") => "audio/webm",
        _ => "audio/wav",
    }
}

fn status(code: StatusCode) -> Response<Cow<'static, [u8]>> {
    Response::builder().status(code).body(Cow::Borrowed(b"" as &[u8])).unwrap_or_else(|_| Response::new(Cow::Borrowed(b"")))
}

/// Serves `<id>`'s recording (the path after the prefix), or 404.
pub fn serve(state: &AppState, id: &str, range_header: Option<&str>) -> Response<Cow<'static, [u8]>> {
    let id = id.trim_matches('/');
    let Some(path) = state
        .store
        .get_meeting(id)
        .ok()
        .flatten()
        .and_then(|m| m.audio_path)
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
    else {
        return status(StatusCode::NOT_FOUND);
    };
    let Ok(mut file) = File::open(&path) else { return status(StatusCode::NOT_FOUND) };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let Some((start, end)) = range(range_header, len) else {
        return Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header("Content-Range", format!("bytes */{len}"))
            .body(Cow::Borrowed(b"" as &[u8]))
            .unwrap_or_else(|_| status(StatusCode::RANGE_NOT_SATISFIABLE));
    };
    let mut body = vec![0u8; (end - start + 1) as usize];
    if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut body).is_err() {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let partial = range_header.is_some() || end + 1 < len;
    Response::builder()
        .status(if partial { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header("Content-Type", mime(&path))
        .header("Accept-Ranges", "bytes")
        .header("Content-Length", body.len().to_string())
        .header("Content-Range", format!("bytes {start}-{end}/{len}"))
        .header("Cache-Control", "no-store")
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read_as_the_player_asks() {
        let mb = 1 << 20;
        assert_eq!(range(Some("bytes=0-"), 10 * mb), Some((0, mb - 1)));
        assert_eq!(range(Some("bytes=100-199"), 1000), Some((100, 199)));
        assert_eq!(range(Some("bytes=900-5000"), 1000), Some((900, 999)));
        assert_eq!(range(Some("bytes=-100"), 1000), Some((900, 999)));
        assert_eq!(range(Some("bytes=0-1, 5-6"), 1000), Some((0, 1)));
        assert_eq!(range(Some("bytes=1000-"), 1000), None);
        assert_eq!(range(Some("bytes=5-1"), 1000), None);
        assert_eq!(range(Some("lines=1-2"), 1000), Some((0, 999)));
        assert_eq!(range(None, 1000), Some((0, 999)));
        assert_eq!(range(None, 20 * mb), Some((0, mb - 1)));
        assert_eq!(range(None, 0), None);
    }

    /// Puts a 2-minute meeting with audio, a transcript and a written ata into the data folder
    /// in `ENTRELINHAS_DATA_DIR`, for trying the player and the ata editor in the app.
    #[test]
    #[ignore]
    fn seed_a_meeting_with_audio() {
        use crate::db::{ActionItem, DataStore, MeetingRecord};
        assert!(std::env::var_os("ENTRELINHAS_DATA_DIR").is_some());
        let paths = crate::paths::AppPaths::resolve().unwrap();
        std::fs::create_dir_all(&paths.audio_dir).unwrap();
        let settings = crate::settings::SettingsManager::load(paths.clone()).unwrap();
        settings.update(|s| s.onboarding_completed = true).unwrap();
        let wav = paths.audio_dir.join("meeting_seed-player.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        for i in 0..16_000 * 120 {
            // A different note every 10 s, so a jump is audible.
            let f = 220.0 * (1.0 + (i / 160_000) as f32 * 0.25);
            let t = i as f32 / 16_000.0;
            w.write_sample(((t * f * std::f32::consts::TAU).sin() * 0.05 * 32767.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        let transcript = concat!(
            "**Você** (0:05)\nVamos revisar o lançamento da versão nova.\n\n",
            "**Participante 1** (0:40)\nEu fecho o texto da página até sexta.\n\n",
            "**Você** (1:30)\nCombinado, eu reviso na segunda.\n",
        );
        let rec = MeetingRecord {
            id: "seed-player".into(),
            title: "Revisão do lançamento".into(),
            started_at: "2026-12-08T09:00:00Z".into(),
            ended_at: Some("2026-12-08T09:02:00Z".into()),
            scheduled_start: None,
            scheduled_end: None,
            duration_seconds: 120.0,
            word_count: 24,
            app_name: Some("Teams".into()),
            conferencing_url: None,
            organizer: None,
            calendar_name: None,
            location: None,
            calendar_account: None,
            is_recurring: false,
            summary: Some("Revisão do lançamento da versão nova.".into()),
            enhanced_notes: Some(
                concat!(
                    "## Visão geral\n- Revisão do lançamento da versão nova [0:05]\n\n",
                    "## Próximos passos\n- [x] Participante 1: fechar o texto da página até sexta [0:40]\n",
                    "- [ ] Você: revisar na segunda [1:30]",
                )
                .into(),
            ),
            user_notes: None,
            post_meeting_notes: None,
            action_items: vec![
                ActionItem { id: Some("t1".into()), text: "Participante 1: fechar o texto da página até sexta".into(), owner: None, due: None, done: true, seconds: Some(40.0) },
                ActionItem { id: Some("t2".into()), text: "Você: revisar na segunda".into(), owner: None, due: None, done: false, seconds: Some(90.0) },
            ],
            bookmarks: Vec::new(),
            people: Vec::new(),
            transcript_md: Some(transcript.into()),
            refined_transcript_md: None,
            speaker_aliases: Default::default(),
            has_audio: true,
            audio_path: Some(wav.to_string_lossy().into_owned()),
            folder_id: None,
            pinned: false,
            template_id: Some("topics".into()),
            active_jsonl_path: None,
            tags: Vec::new(),
            enhanced_notes_engine: Some("Teste".into()),
        };
        DataStore::open(&paths.db_path).unwrap().insert_meeting(&rec).unwrap();
    }
}
