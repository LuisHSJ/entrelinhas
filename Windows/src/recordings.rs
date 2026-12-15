//! Erasing recordings: the audio of an item goes away with the item.
//!
//! The app writes its recordings in the audio folder as `dict_<id>.wav` (dictations and memos)
//! and `meeting_<id>.wav`. Only those are ever erased. An item can also point to a file of the
//! user's (an imported recording, the command line): that one is never touched.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::archive::ArchiveWriter;
use crate::db::{DataStore, PruneReport, PrunedKind};
use crate::meetings::scratch;

/// `meeting_<id>.<ext>` → the meeting's id.
fn meeting_id<'a>(name: &'a str, ext: &str) -> Option<&'a str> {
    name.strip_prefix("meeting_")?.strip_suffix(ext).filter(|id| !id.is_empty())
}

fn is_recording_name(name: &str) -> bool {
    name.ends_with(".wav") && (name.starts_with("dict_") || name.starts_with("meeting_"))
}

/// The path, when it is a recording the app made: one of our names, directly in the audio folder.
fn own_recording(audio_dir: &Path, path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    let name = path.file_name()?.to_str()?;
    if !path.is_absolute() || !is_recording_name(name) {
        return None;
    }
    let folder = path.parent()?.canonicalize().ok()?;
    (folder == audio_dir.canonicalize().ok()?).then_some(path)
}

fn remove_file(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(err) => {
            tracing::warn!(error = %err, file = ?path.file_name(), "could not erase a recording");
            false
        }
    }
}

/// Erases the recording of an item that was just deleted from the store. Nothing happens to a
/// file that is not ours, that another item still uses, or whose meeting has yet to be saved (its
/// recovery note is there). False only when a recording that should go could not be erased.
pub fn erase(store: &DataStore, audio_dir: &Path, audio_path: Option<&str>) -> bool {
    let Some(raw) = audio_path else { return true };
    let Some(path) = own_recording(audio_dir, raw) else { return true };
    // When the store can't say, keep the file.
    if store.recording_in_use(raw).unwrap_or(true) {
        return true;
    }
    let unsaved = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| meeting_id(n, ".wav"))
        .is_some_and(|id| scratch::note_path(audio_dir, id).exists());
    unsaved || remove_file(&path)
}

/// `erase`, for a meeting: one that failed to be saved does not say where its recording is, so
/// the file named after it is looked for too.
pub fn erase_meeting(store: &DataStore, audio_dir: &Path, id: &str, audio_path: Option<&str>) -> bool {
    let named = scratch::wav_path(audio_dir, id);
    let told = erase(store, audio_dir, audio_path);
    erase(store, audio_dir, named.to_str()) && told
}

/// The file a dictation, memo or voice command is recorded to.
pub fn dictation_path(audio_dir: &Path, session_id: &str) -> PathBuf {
    audio_dir.join(format!("dict_{session_id}.wav"))
}

/// Recordings no item points to: what a dictation that was cancelled, failed or came out empty
/// and voice commands used to leave, and items deleted before their recordings went with them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LooseRecordings {
    pub dictations: usize,
    pub meetings: usize,
    pub bytes: u64,
    #[serde(skip)]
    files: Vec<PathBuf>,
}

/// A file written this recently may belong to a dictation still being transcribed.
const SETTLED_AFTER: Duration = Duration::from_secs(10 * 60);

/// Finds the loose recordings. In doubt a file is not one: it is recent, its meeting is in the
/// store, being saved (`busy`) or has yet to be recovered (its note is there).
pub fn loose(store: &DataStore, audio_dir: &Path, busy: &HashSet<String>) -> anyhow::Result<LooseRecordings> {
    loose_older_than(store, audio_dir, busy, SETTLED_AFTER)
}

fn loose_older_than(
    store: &DataStore,
    audio_dir: &Path,
    busy: &HashSet<String>,
    age: Duration,
) -> anyhow::Result<LooseRecordings> {
    let mut found = LooseRecordings::default();
    let Ok(entries) = std::fs::read_dir(audio_dir) else { return Ok(found) };
    // By file name, not by path: the data folder may have been moved since they were saved.
    let used: HashSet<String> = store
        .recording_paths()?
        .iter()
        .filter_map(|p| Path::new(p).file_name()?.to_str().map(str::to_lowercase))
        .collect();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_recording_name(name) || used.contains(&name.to_lowercase()) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let settled = meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e >= age);
        if !meta.is_file() || !settled {
            continue;
        }
        if let Some(id) = meeting_id(name, ".wav") {
            if busy.contains(id) || scratch::note_path(audio_dir, id).exists() || store.get_meeting(id)?.is_some() {
                continue;
            }
            found.meetings += 1;
        } else {
            found.dictations += 1;
        }
        found.bytes += meta.len();
        found.files.push(entry.path());
    }
    Ok(found)
}

impl LooseRecordings {
    /// Erases them. Returns how many could not be.
    pub fn erase(&self) -> usize {
        self.files.iter().filter(|p| !remove_file(p)).count()
    }
}

/// What the history's time limit took out of the store leaves the archive and the audio folder.
pub fn erase_pruned(store: &DataStore, archive: &ArchiveWriter, audio_dir: &Path, report: &PruneReport) {
    for item in &report.items {
        let archived = match item.kind {
            PrunedKind::Dictation => archive.delete_dictation(&item.id),
            PrunedKind::Memo => archive.delete_memo(&item.id),
            PrunedKind::Meeting => archive.delete_meeting(&item.id),
        };
        if let Err(err) = archived {
            tracing::warn!(error = %err, id = %item.id, "could not remove an expired item from the archive");
        }
        match item.kind {
            PrunedKind::Meeting => erase_meeting(store, audio_dir, &item.id, item.audio_path.as_deref()),
            _ => erase(store, audio_dir, item.audio_path.as_deref()),
        };
    }
}

/// "Apagar dados locais": erases every recording of ours, with or without an item, and the notes
/// of meetings cut short (they would bring the meetings back at the next launch). Meetings in
/// `busy` (being recorded or saved) stay. Returns how many files could not be erased.
pub fn erase_all(audio_dir: &Path, busy: &HashSet<String>) -> usize {
    let Ok(entries) = std::fs::read_dir(audio_dir) else { return 0 };
    let mut left = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let meeting = meeting_id(name, ".wav").or_else(|| meeting_id(name, ".json"));
        let ours = is_recording_name(name) || meeting.is_some();
        if ours && !meeting.is_some_and(|id| busy.contains(id)) && !remove_file(&entry.path()) {
            left += 1;
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::MemoRecord;
    use crate::paths::AppPaths;
    use chrono::Utc;

    struct Bench {
        _tmp: tempfile::TempDir,
        paths: AppPaths,
        store: DataStore,
        archive: ArchiveWriter,
    }

    impl Bench {
        fn new() -> Self {
            let tmp = tempfile::TempDir::new().unwrap();
            let paths = AppPaths::from_root(tmp.path());
            std::fs::create_dir_all(&paths.audio_dir).unwrap();
            let store = DataStore::open(&paths.db_path).unwrap();
            Self { _tmp: tmp, archive: ArchiveWriter::new(paths.clone()), paths, store }
        }

        fn file(&self, name: &str) -> PathBuf {
            let p = self.paths.audio_dir.join(name);
            std::fs::write(&p, b"audio").unwrap();
            p
        }

        fn memo(&self, id: &str, days_old: i64, audio: &Path) -> MemoRecord {
            let m = MemoRecord {
                id: id.into(),
                title: id.into(),
                text: "texto".into(),
                created_at: (Utc::now() - chrono::Duration::days(days_old)).to_rfc3339(),
                duration_seconds: 1.0,
                word_count: 1,
                audio_path: Some(audio.to_string_lossy().into_owned()),
                tags: vec![],
            };
            self.store.insert_memo(&m).unwrap();
            self.archive.write_memo(&m).unwrap();
            m
        }

        fn erase(&self, path: &Path) -> bool {
            erase(&self.store, &self.paths.audio_dir, path.to_str())
        }
    }

    #[test]
    fn a_deleted_items_recording_goes_with_it() {
        let b = Bench::new();
        let wav = b.file("dict_a.wav");
        let m = b.memo("a", 0, &wav);
        assert_eq!(b.store.recording_of("a").unwrap().as_deref(), m.audio_path.as_deref());
        // Still in the store: the file is in use.
        assert!(b.erase(&wav) && wav.exists());
        b.store.delete_memo("a").unwrap();
        assert!(b.erase(&wav) && !wav.exists());
        // Already gone, or never recorded: nothing to complain about.
        assert!(b.erase(&wav));
        assert!(erase(&b.store, &b.paths.audio_dir, None));
    }

    #[test]
    fn files_that_are_not_ours_are_never_erased() {
        let b = Bench::new();
        let outside = b.paths.audio_dir.parent().unwrap().join("meeting_x.wav");
        std::fs::write(&outside, b"audio").unwrap();
        let sub = b.paths.audio_dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let nested = sub.join("dict_x.wav");
        std::fs::write(&nested, b"audio").unwrap();
        let imported = b.file("entrevista.wav");
        let sneaky = b.paths.audio_dir.join("..").join("meeting_x.wav");
        for p in [&outside, &nested, &imported, &sneaky] {
            assert!(b.erase(p) && p.exists(), "{}", p.display());
        }
        assert!(erase(&b.store, &b.paths.audio_dir, Some("audio/dict_x.wav")));
        assert_eq!(erase_all(&b.paths.audio_dir, &HashSet::new()), 0);
        for p in [&outside, &nested, &imported] {
            assert!(p.exists(), "{}", p.display());
        }
    }

    #[test]
    fn a_recording_two_items_share_stays_until_the_last() {
        let b = Bench::new();
        let wav = b.file("meeting_s.wav");
        b.memo("one", 0, &wav);
        b.memo("two", 0, &wav);
        b.store.delete_memo("one").unwrap();
        assert!(b.erase(&wav) && wav.exists());
        b.store.delete_memo("two").unwrap();
        assert!(b.erase(&wav) && !wav.exists());
    }

    #[test]
    fn a_meeting_not_saved_yet_keeps_its_recording() {
        let b = Bench::new();
        let wav = b.file("meeting_m.wav");
        let note = scratch::MeetingNote { id: "m".into(), ..Default::default() };
        scratch::write(&b.paths.audio_dir, &note);
        assert!(b.erase(&wav) && wav.exists());
        scratch::remove(&b.paths.audio_dir, "m");
        assert!(b.erase(&wav) && !wav.exists());
    }

    #[test]
    fn the_time_limit_takes_recordings_and_archive_of_what_expired_only() {
        let b = Bench::new();
        let (old, new, orphan) = (b.file("dict_old.wav"), b.file("dict_new.wav"), b.file("dict_orphan.wav"));
        b.memo("old", 120, &old);
        b.memo("new", 2, &new);
        let md = |id: &str| b.paths.memo_archive_file(id).unwrap();
        assert!(md("old").exists());
        let report = b.store.prune_by_retention(90).unwrap();
        erase_pruned(&b.store, &b.archive, &b.paths.audio_dir, &report);
        assert!(!old.exists() && !md("old").exists());
        assert!(new.exists() && md("new").exists());
        // A recording no item points to is not the time limit's business.
        assert!(orphan.exists());
        // "Para sempre" takes nothing.
        assert!(b.store.prune_by_retention(0).unwrap().items.is_empty());
    }

    #[test]
    fn a_meeting_that_failed_to_be_saved_takes_the_recording_named_after_it() {
        let b = Bench::new();
        let wav = b.file("meeting_f.wav");
        assert!(erase_meeting(&b.store, &b.paths.audio_dir, "f", None) && !wav.exists());
    }

    #[test]
    fn loose_recordings_are_the_ones_nothing_claims() {
        let b = Bench::new();
        let nobody = HashSet::new();
        let dir = &b.paths.audio_dir;
        let loose_files = [b.file("dict_cancelled.wav"), b.file("meeting_deleted.wav")];
        let kept = [b.file("dict_used.wav"), b.file("meeting_note.wav"), b.file("meeting_busy.wav"), b.file("minha.wav")];
        // Saved when the data folder was elsewhere: the same file.
        b.memo("used", 0, Path::new("D:\\antes\\audio\\DICT_used.wav"));
        scratch::write(dir, &scratch::MeetingNote { id: "note".into(), ..Default::default() });

        // Just written: maybe still being transcribed.
        assert_eq!(loose(&b.store, dir, &nobody).unwrap(), LooseRecordings::default());

        let busy = HashSet::from(["busy".to_string()]);
        let found = loose_older_than(&b.store, dir, &busy, Duration::ZERO).unwrap();
        assert_eq!((found.dictations, found.meetings, found.bytes), (1, 1, 10));
        assert_eq!(found.erase(), 0);
        assert!(loose_files.iter().all(|p| !p.exists()));
        assert!(kept.iter().all(|p| p.exists()));
    }

    #[test]
    fn erasing_everything_spares_the_meeting_being_recorded() {
        let b = Bench::new();
        let gone = [b.file("dict_a.wav"), b.file("meeting_b.wav"), b.file("meeting_b.json")];
        let kept = [b.file("meeting_live.wav"), b.file("meeting_live.json"), b.file("minha.mp3")];
        assert_eq!(erase_all(&b.paths.audio_dir, &HashSet::from(["live".to_string()])), 0);
        assert!(gone.iter().all(|p| !p.exists()));
        assert!(kept.iter().all(|p| p.exists()));
        assert_eq!(erase_all(&b.paths.audio_dir.join("nao-existe"), &HashSet::new()), 0);
    }
}
