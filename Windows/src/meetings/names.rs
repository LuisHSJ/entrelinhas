//! Names of the people in a meeting. Renaming a voice ("Participante 2" is Ana) changes the
//! name everywhere the meeting shows it: the transcript, and also the ata and its tasks, which
//! were written with the old name.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::db::MeetingRecord;

/// "**Ana** (0:12) <!-- speaker:remote-1 -->", the head of a turn in the transcript.
static TURN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\*\*(.+?)\*\*\s*(?:\((\d+:\d{2}(?::\d{2})?)\))?\s*(?:<!--\s*(?:speaker:([^\s>]+))?.*?-->)?\s*$")
        .expect("turn regex")
});

/// "Você" is the person recording, but in an ata it is also a word ("você pediu…"): free text
/// is left alone for it, and only a task's owner, which is a name, changes.
const YOU: &str = "Você";

/// The name the user gave a voice: kept by its key in the transcript ("remote-2"), or, in a
/// transcript without keys, by the name it shows ("named:participante 2", or the name itself).
pub fn alias_for<'a>(aliases: &'a HashMap<String, String>, key: Option<&str>, label: &str) -> Option<&'a str> {
    key.and_then(|k| aliases.get(k))
        .or_else(|| aliases.get(&format!("named:{}", label.trim().to_lowercase())))
        .or_else(|| aliases.get(label.trim()))
        .map(|a| a.trim())
        .filter(|a| !a.is_empty())
}

/// The name the transcript gives this voice, before any name the user gave it.
fn transcript_label(rec: &MeetingRecord, key: &str) -> Option<String> {
    let md = rec.refined_transcript_md.as_deref().or(rec.transcript_md.as_deref())?;
    md.lines().find_map(|line| {
        let head = TURN.captures(line.trim())?;
        let label = head[1].trim();
        let matches = head.get(3).is_some_and(|k| k.as_str() == key)
            || label == key
            || key.strip_prefix("named:").is_some_and(|n| n == label.to_lowercase());
        matches.then(|| label.to_string())
    })
}

/// The name this voice shows with now: the one the user gave it, else the transcript's.
pub fn shown_name(rec: &MeetingRecord, key: &str) -> Option<String> {
    rec.speaker_aliases
        .get(key)
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .or_else(|| transcript_label(rec, key))
}

/// The transcript as the screen shows it: each turn with the name the user gave its voice. The
/// keys stay ("<!-- speaker:remote-2 -->"), so the screen can rename it again.
pub fn transcript_with_names(md: &str, aliases: &HashMap<String, String>) -> String {
    if aliases.is_empty() {
        return md.to_string();
    }
    let mut out = String::with_capacity(md.len());
    for (i, line) in md.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let named = TURN.captures(line.trim()).and_then(|head| {
            let label = head[1].trim();
            let alias = alias_for(aliases, head.get(3).map(|k| k.as_str()), label).filter(|a| *a != label)?;
            let indent = &line[..line.len() - line.trim_start().len()];
            let rest = line.trim_start().strip_prefix("**")?.split_once("**")?.1;
            Some(format!("{indent}**{alias}**{rest}"))
        });
        out.push_str(named.as_deref().unwrap_or(line));
    }
    out
}

/// `old` as a whole name replaced by `new`: "Participante 2" is not inside "Participante 20".
pub fn replace_name(text: &str, old: &str, new: &str) -> String {
    if old.is_empty() || old == new {
        return text.to_string();
    }
    let part_of_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut before: Option<char> = None;
    while let Some(at) = rest.find(old) {
        let (head, tail) = rest.split_at(at);
        let prev = head.chars().next_back().or(before);
        let next = tail[old.len()..].chars().next();
        out.push_str(head);
        if part_of_word(prev) || part_of_word(next) {
            out.push_str(old);
        } else {
            out.push_str(new);
        }
        before = old.chars().next_back();
        rest = &tail[old.len()..];
    }
    out.push_str(rest);
    out
}

/// After a voice was renamed from `old` to `new`, the ata and its tasks say `new` too.
pub fn rename_in_notes(rec: &mut MeetingRecord, old: &str, new: &str) {
    let (old, new) = (old.trim(), new.trim());
    if old.is_empty() || new.is_empty() || old == new {
        return;
    }
    for task in &mut rec.action_items {
        if task.owner.as_deref().is_some_and(|o| o.trim() == old) {
            task.owner = Some(new.to_string());
        }
    }
    if old == YOU {
        return;
    }
    for text in [&mut rec.summary, &mut rec.enhanced_notes, &mut rec.post_meeting_notes].into_iter().flatten() {
        *text = replace_name(text, old, new);
    }
    for task in &mut rec.action_items {
        task.text = replace_name(&task.text, old, new);
        if let Some(owner) = task.owner.as_mut() {
            *owner = replace_name(owner, old, new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ActionItem;

    fn meeting() -> MeetingRecord {
        MeetingRecord {
            id: "m1".into(),
            title: "Planejamento".into(),
            started_at: "2026-12-15T10:00:00Z".into(),
            ended_at: None,
            scheduled_start: None,
            scheduled_end: None,
            duration_seconds: 600.0,
            word_count: 0,
            app_name: None,
            conferencing_url: None,
            organizer: None,
            calendar_name: None,
            location: None,
            calendar_account: None,
            is_recurring: false,
            summary: Some("Participante 2 apresentou o cronograma; Participante 20 não opinou.".into()),
            enhanced_notes: Some("## Decisões\n- Participante 2 revisa o texto.\n- Você pediu o prazo.".into()),
            user_notes: None,
            post_meeting_notes: None,
            action_items: vec![
                ActionItem { id: None, text: "Enviar a planilha a Participante 2".into(), owner: Some("Participante 2".into()), due: None, done: false, seconds: None },
                ActionItem { id: None, text: "Ligar para o cliente".into(), owner: Some("Você".into()), due: None, done: false, seconds: None },
            ],
            bookmarks: Vec::new(),
            people: Vec::new(),
            transcript_md: Some("**Participante 2** (0:10) <!-- speaker:remote-2 -->\nBom dia.\n\n**Você** (0:20) <!-- speaker:me -->\nOi.\n".into()),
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

    #[test]
    fn the_shown_name_is_the_given_one_else_the_transcripts() {
        let mut m = meeting();
        assert_eq!(shown_name(&m, "remote-2").as_deref(), Some("Participante 2"));
        assert_eq!(shown_name(&m, "named:participante 2").as_deref(), Some("Participante 2"));
        m.speaker_aliases.insert("remote-2".into(), "Ana".into());
        assert_eq!(shown_name(&m, "remote-2").as_deref(), Some("Ana"));
        assert_eq!(shown_name(&m, "nobody"), None);
    }

    #[test]
    fn a_given_name_is_found_by_key_or_by_name() {
        let mut aliases = HashMap::new();
        aliases.insert("remote-2".to_string(), "Ana".to_string());
        aliases.insert("named:participante 3".to_string(), "Bia".to_string());
        aliases.insert("Participante 4".to_string(), " Caio ".to_string());
        assert_eq!(alias_for(&aliases, Some("remote-2"), "Participante 2"), Some("Ana"));
        assert_eq!(alias_for(&aliases, None, "Participante 3"), Some("Bia"));
        assert_eq!(alias_for(&aliases, None, "Participante 4"), Some("Caio"));
        assert_eq!(alias_for(&aliases, Some("remote-9"), "Participante 9"), None);
    }

    #[test]
    fn the_screen_gets_the_given_names_and_keeps_the_keys() {
        let mut aliases = HashMap::new();
        aliases.insert("remote-2".to_string(), "Ana".to_string());
        aliases.insert("named:participante 3".to_string(), "Bia".to_string());
        let md = "**Participante 2** (0:10) <!-- speaker:remote-2 -->\r\nBom dia.\r\n\r\n**Participante 3** (0:20)\nOi, **Participante 2**.\n\n**Você** (0:30)\nTchau.";
        let shown = transcript_with_names(md, &aliases);
        assert_eq!(
            shown,
            "**Ana** (0:10) <!-- speaker:remote-2 -->\r\nBom dia.\r\n\r\n**Bia** (0:20)\nOi, **Participante 2**.\n\n**Você** (0:30)\nTchau."
        );
        assert_eq!(transcript_with_names(md, &HashMap::new()), md);
    }

    #[test]
    fn only_whole_names_are_replaced() {
        assert_eq!(replace_name("Participante 2 e Participante 20", "Participante 2", "Ana"), "Ana e Participante 20");
        assert_eq!(replace_name("(Participante 2), Participante 2.", "Participante 2", "Ana"), "(Ana), Ana.");
        assert_eq!(replace_name("Anabela e Ana", "Ana", "Bia"), "Anabela e Bia");
        assert_eq!(replace_name("ÉAna", "Ana", "Bia"), "ÉAna");
    }

    #[test]
    fn a_renamed_voice_is_renamed_in_the_ata_and_its_tasks() {
        let mut m = meeting();
        rename_in_notes(&mut m, "Participante 2", "Ana");
        assert_eq!(m.summary.as_deref(), Some("Ana apresentou o cronograma; Participante 20 não opinou."));
        assert!(m.enhanced_notes.as_deref().unwrap().contains("- Ana revisa o texto."));
        assert_eq!(m.action_items[0].owner.as_deref(), Some("Ana"));
        assert_eq!(m.action_items[0].text, "Enviar a planilha a Ana");
    }

    #[test]
    fn you_changes_only_as_a_tasks_owner() {
        let mut m = meeting();
        rename_in_notes(&mut m, "Você", "Luís");
        assert_eq!(m.action_items[1].owner.as_deref(), Some("Luís"));
        assert!(m.enhanced_notes.as_deref().unwrap().contains("- Você pediu o prazo."), "the word stays");
    }
}
