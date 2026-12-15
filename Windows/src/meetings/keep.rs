//! What a meeting keeps while its ata is (re)written in the background: the user may edit it
//! meanwhile, and an AI that fails must not take a good ata away.

use crate::app_state::AI_NOTES_FAILED;
use crate::db::{ActionItem, MeetingRecord};

/// The engine name of the plain notes written on the computer, without an AI.
const PLAIN_ENGINE: &str = "Mecanismo local embutido";

/// Whether these notes are the plain ones written because the AI failed or was stopped.
pub fn ai_failed(engine: Option<&str>) -> bool {
    engine.is_some_and(|e| e.starts_with(AI_NOTES_FAILED))
}

/// Whether the meeting's ata is worth more than the plain notes: written by an AI or by hand.
pub fn notes_worth_keeping(rec: &MeetingRecord) -> bool {
    let has_notes = rec.enhanced_notes.as_deref().is_some_and(|n| !n.trim().is_empty());
    let engine = rec.enhanced_notes_engine.as_deref();
    has_notes && !ai_failed(engine) && engine.is_some_and(|e| e != PLAIN_ENGINE)
}

/// A new task list keeps what the user ticked: a task with the same text stays done.
pub fn carry_done(new: &mut [ActionItem], old: &[ActionItem]) {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    for task in new.iter_mut() {
        if old.iter().any(|o| o.done && same(&o.text, &task.text)) {
            task.done = true;
        }
    }
}

/// The meeting as the background work wrote it (`fresh`), with what the user changed in the
/// meantime (`current`, read again just before saving). `title_at_start` is the title the work
/// began with: a title the user typed since then wins over one the AI suggested.
pub fn keep_user_fields(fresh: &mut MeetingRecord, current: &MeetingRecord, title_at_start: &str) {
    if current.title != title_at_start {
        fresh.title = current.title.clone();
    }
    fresh.user_notes = current.user_notes.clone().or(fresh.user_notes.take());
    fresh.post_meeting_notes = current.post_meeting_notes.clone().or(fresh.post_meeting_notes.take());
    fresh.folder_id = current.folder_id.clone().or(fresh.folder_id.take());
    fresh.pinned = current.pinned || fresh.pinned;
    for tag in &current.tags {
        if !fresh.tags.contains(tag) {
            fresh.tags.push(tag.clone());
        }
    }
    for (key, name) in &current.speaker_aliases {
        fresh.speaker_aliases.entry(key.clone()).or_insert_with(|| name.clone());
    }
    for bookmark in &current.bookmarks {
        if !fresh.bookmarks.iter().any(|b| b.seconds == bookmark.seconds && b.label == bookmark.label) {
            fresh.bookmarks.push(bookmark.clone());
        }
    }
    carry_done(&mut fresh.action_items, &current.action_items);
    // Tasks the user added by hand meanwhile are not in the new list: they stay.
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    for task in &current.action_items {
        if !fresh.action_items.iter().any(|t| same(&t.text, &task.text)) {
            fresh.action_items.push(task.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Bookmark;
    use std::collections::HashMap;

    fn meeting(title: &str) -> MeetingRecord {
        MeetingRecord {
            id: "m1".into(),
            title: title.into(),
            started_at: "2026-12-15T10:00:00Z".into(),
            ended_at: None,
            scheduled_start: None,
            scheduled_end: None,
            duration_seconds: 60.0,
            word_count: 0,
            app_name: None,
            conferencing_url: None,
            organizer: None,
            calendar_name: None,
            location: None,
            calendar_account: None,
            is_recurring: false,
            summary: None,
            enhanced_notes: None,
            user_notes: None,
            post_meeting_notes: None,
            action_items: Vec::new(),
            bookmarks: Vec::new(),
            people: Vec::new(),
            transcript_md: None,
            refined_transcript_md: None,
            speaker_aliases: HashMap::new(),
            has_audio: false,
            audio_path: None,
            folder_id: None,
            pinned: false,
            template_id: None,
            active_jsonl_path: None,
            tags: Vec::new(),
            enhanced_notes_engine: None,
        }
    }

    fn task(text: &str, done: bool) -> ActionItem {
        ActionItem { id: None, text: text.into(), owner: None, due: None, done, seconds: None }
    }

    #[test]
    fn worth_keeping_is_an_ai_or_hand_written_ata() {
        let mut m = meeting("Reunião");
        assert!(!notes_worth_keeping(&m));
        m.enhanced_notes = Some("## Pauta".into());
        m.enhanced_notes_engine = Some("IA do Entrelinhas".into());
        assert!(notes_worth_keeping(&m));
        m.enhanced_notes_engine = Some("Editada por você".into());
        assert!(notes_worth_keeping(&m));
        m.enhanced_notes_engine = Some(PLAIN_ENGINE.into());
        assert!(!notes_worth_keeping(&m));
        m.enhanced_notes_engine = Some(format!("{AI_NOTES_FAILED}sem internet"));
        assert!(!notes_worth_keeping(&m));
    }

    #[test]
    fn edits_made_meanwhile_survive() {
        let mut fresh = meeting("Planejamento de janeiro");
        fresh.action_items = vec![task("Enviar o orçamento", false), task("Marcar a visita", false)];
        let mut current = meeting("Reunião");
        current.pinned = true;
        current.folder_id = Some("clientes".into());
        current.tags = vec!["urgente".into()];
        current.user_notes = Some("ligar para a Ana".into());
        current.action_items = vec![task("enviar o orçamento", true), task("Comprar café", false)];
        current.bookmarks = vec![Bookmark { label: "aqui".into(), seconds: 12.0 }];
        keep_user_fields(&mut fresh, &current, "Reunião");
        assert_eq!(fresh.title, "Planejamento de janeiro", "the AI title stands when the user kept the old one");
        assert!(fresh.pinned);
        assert_eq!(fresh.folder_id.as_deref(), Some("clientes"));
        assert_eq!(fresh.tags, vec!["urgente".to_string()]);
        assert_eq!(fresh.user_notes.as_deref(), Some("ligar para a Ana"));
        assert!(fresh.action_items[0].done, "a ticked task stays ticked");
        assert!(!fresh.action_items[1].done);
        assert!(fresh.action_items.iter().any(|t| t.text == "Comprar café"), "a task added by hand stays");
        assert_eq!(fresh.bookmarks.len(), 1);
    }

    #[test]
    fn a_title_typed_meanwhile_wins() {
        let mut fresh = meeting("Título da IA");
        let current = meeting("Conselho, dezembro");
        keep_user_fields(&mut fresh, &current, "Reunião");
        assert_eq!(fresh.title, "Conselho, dezembro");
    }
}
