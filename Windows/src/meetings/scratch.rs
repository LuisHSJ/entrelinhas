//! What a meeting leaves on disk while it is being recorded, so that a crash, a forced close
//! (the installer does one) or quitting mid-meeting does not lose it.
//!
//! Two files in the audio folder, both named after the meeting's id:
//! - `meeting_<id>.wav`: the stereo recording (mic left, call right), written as the meeting
//!   goes and made readable every few seconds (see `audio::loopback`);
//! - `meeting_<id>.json`: this module's note with the title, when it began and the notes typed
//!   so far.
//!
//! The note is removed when the meeting has been saved. One still there at launch means the
//! meeting was cut short: the app then rebuilds it from the recording (`interrupted`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Recovery is tried this many times; after that the files are left alone (and logged), so a
/// recording that cannot be processed does not restart its own recovery at every launch.
pub const MAX_RECOVERY_ATTEMPTS: u32 = 2;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MeetingNote {
    pub id: String,
    pub title: String,
    pub app_name: Option<String>,
    /// RFC 3339.
    pub started_at: String,
    pub user_notes: String,
    pub room_mode: bool,
    pub recovery_attempts: u32,
    /// The marks made so far ("Marcar momento"), kept with the notes.
    pub bookmarks: Vec<crate::meetings::MeetingBookmark>,
    /// The calendar event and the call's link, when the meeting came from one.
    pub event_id: Option<String>,
    pub detect_url: Option<String>,
}

pub fn note_path(audio_dir: &Path, id: &str) -> PathBuf {
    audio_dir.join(format!("meeting_{id}.json"))
}

pub fn wav_path(audio_dir: &Path, id: &str) -> PathBuf {
    audio_dir.join(format!("meeting_{id}.wav"))
}

pub fn write(audio_dir: &Path, note: &MeetingNote) {
    let Ok(bytes) = serde_json::to_vec_pretty(note) else { return };
    if let Err(err) = std::fs::create_dir_all(audio_dir)
        .and_then(|()| crate::paths::atomic_write(&note_path(audio_dir, &note.id), &bytes))
    {
        tracing::warn!(error = %err, id = %note.id, "could not write the meeting's recovery note");
    }
}

pub fn read(audio_dir: &Path, id: &str) -> Option<MeetingNote> {
    let raw = std::fs::read(note_path(audio_dir, id)).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// The meeting is saved (or thrown away): nothing left to recover.
pub fn remove(audio_dir: &Path, id: &str) {
    let _ = std::fs::remove_file(note_path(audio_dir, id));
}

/// The recording has at least a second of sound that can be read back.
pub fn wav_has_audio(path: &Path) -> bool {
    hound::WavReader::open(path)
        .map(|r| r.duration() >= r.spec().sample_rate.max(1))
        .unwrap_or(false)
}

/// Meetings cut short: a note is still there. Oldest first. A note whose recording is missing or
/// empty is removed on the way (there is nothing to rebuild from), with what is left of the file.
pub fn interrupted(audio_dir: &Path) -> Vec<MeetingNote> {
    let Ok(entries) = std::fs::read_dir(audio_dir) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(id) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix("meeting_"))
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        let Some(note) = read(audio_dir, id).filter(|n| n.id == id) else {
            let _ = std::fs::remove_file(&path);
            continue;
        };
        let wav = wav_path(audio_dir, id);
        if !wav_has_audio(&wav) {
            tracing::info!(id, "interrupted meeting has no usable recording; dropping its note");
            let _ = std::fs::remove_file(&wav);
            remove(audio_dir, id);
            continue;
        }
        out.push(note);
    }
    out.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &Path, seconds: u32) {
        let spec = hound::WavSpec { channels: 2, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for _ in 0..(16_000 * seconds * 2) {
            w.write_sample(100i16).unwrap();
        }
        w.finalize().unwrap();
    }

    fn note(id: &str, started_at: &str) -> MeetingNote {
        MeetingNote { id: id.into(), title: "Reunião".into(), started_at: started_at.into(), ..Default::default() }
    }

    #[test]
    fn a_note_with_its_recording_is_an_interrupted_meeting() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &note("b", "2026-12-10T10:00:00Z"));
        write_wav(&wav_path(dir.path(), "b"), 2);
        write(dir.path(), &note("a", "2026-12-09T10:00:00Z"));
        write_wav(&wav_path(dir.path(), "a"), 2);
        let found = interrupted(dir.path());
        assert_eq!(found.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_note_without_sound_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &note("empty", "2026-12-10T10:00:00Z"));
        write_wav(&wav_path(dir.path(), "empty"), 0);
        write(dir.path(), &note("gone", "2026-12-10T11:00:00Z"));
        assert!(interrupted(dir.path()).is_empty());
        assert!(!note_path(dir.path(), "empty").exists());
        assert!(!wav_path(dir.path(), "empty").exists());
        assert!(!note_path(dir.path(), "gone").exists());
    }

    #[test]
    fn a_saved_meeting_leaves_no_note() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &note("x", "2026-12-10T10:00:00Z"));
        write_wav(&wav_path(dir.path(), "x"), 2);
        remove(dir.path(), "x");
        assert!(interrupted(dir.path()).is_empty());
        assert!(wav_path(dir.path(), "x").exists(), "the recording itself is not the note's to delete");
    }

    #[test]
    fn a_recording_is_readable_up_to_its_last_sync_even_if_never_finalized() {
        let dir = tempfile::tempdir().unwrap();
        let path = wav_path(dir.path(), "live");
        let spec = hound::WavSpec { channels: 2, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..(16_000 * 2 * 3) {
            w.write_sample(7i16).unwrap();
        }
        w.flush().unwrap(); // what the recorder does every few seconds
        for _ in 0..(16_000 * 2) {
            w.write_sample(7i16).unwrap();
        }
        std::mem::forget(w); // the app dies here: no finalize
        assert!(wav_has_audio(&path));
        let secs = hound::WavReader::open(&path).unwrap().duration() / 16_000;
        assert_eq!(secs, 3);
    }
}
