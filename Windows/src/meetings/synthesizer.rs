use crate::meetings::templates::{MeetingTemplate, SectionKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeetingSummaryStyle {
    DetailedNotes,
    BriefBullets,
    ExecutiveSummary,
}

impl MeetingSummaryStyle {
    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "briefBullets" => Self::BriefBullets,
            "executiveSummary" => Self::ExecutiveSummary,
            _ => Self::DetailedNotes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptLine {
    pub speaker_label: String,
    pub text: String,
    pub offset_seconds: f64,
}

impl PartialOrd for MeetingTranscriptLine {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.offset_seconds.partial_cmp(&other.offset_seconds)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedActionItem {
    pub id: String,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
    pub done: bool,
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct SynthesizedNotes {
    pub summary: String,
    pub enhanced_notes: String,
    pub action_items: Vec<ExtractedActionItem>,
    pub engine_name: Option<String>,
    /// A name for a meeting still called just "Reunião", written by the AI from its notes.
    pub suggested_title: Option<String>,
}

/// Whether a meeting's title says nothing about it ("Reunião", "Meeting", empty), so the AI may
/// name it. Calendar titles and names the user typed are kept.
pub fn is_placeholder_title(title: &str) -> bool {
    let t = title.trim().to_lowercase();
    matches!(t.as_str(), "" | "reunião" | "reuniao" | "meeting" | "nova reunião" | "reunião sem título")
}

pub fn format_citation(offset_seconds: f64) -> String {
    let total = offset_seconds.max(0.0).round() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins}:{secs:02}")
}

/// Parses markdown transcript blocks `"**Speaker** (m:ss)\nUtterance"` (matching Swift format).
pub fn parse_transcript_markdown(
    markdown: &str,
    aliases: &HashMap<String, String>,
) -> Vec<MeetingTranscriptLine> {
    let mut results = Vec::new();
    let mut current_speaker: (Option<String>, String) = (None, String::from("Speaker"));
    let mut current_offset = 0.0;
    let mut has_header = false;
    let mut body_lines: Vec<String> = Vec::new();

    let flush = |has_hdr: bool,
                 spk: &(Option<String>, String),
                 off: f64,
                 body: &mut Vec<String>,
                 out: &mut Vec<MeetingTranscriptLine>| {
        let joined = body.join(" ").trim().to_string();
        if has_hdr && !joined.is_empty() {
            let (key, label) = spk;
            let resolved = crate::meetings::names::alias_for(aliases, key.as_deref(), label)
                .map_or_else(|| label.to_string(), str::to_string);
            out.push(MeetingTranscriptLine {
                speaker_label: resolved,
                text: joined,
                offset_seconds: off,
            });
        }
        body.clear();
    };

    for raw in markdown.lines() {
        let line = raw.trim();
        if line.is_empty() {
            if has_header && !body_lines.is_empty() {
                flush(
                    has_header,
                    &current_speaker,
                    current_offset,
                    &mut body_lines,
                    &mut results,
                );
                has_header = false;
            }
            continue;
        }
        if let Some((spk, off)) = parse_header(line) {
            flush(
                has_header,
                &current_speaker,
                current_offset,
                &mut body_lines,
                &mut results,
            );
            current_speaker = spk;
            current_offset = off;
            has_header = true;
        } else if has_header {
            body_lines.push(line.to_string());
        } else if let Some((spk, text)) = line.split_once(": ") {
            if !spk.trim().is_empty() && !text.trim().is_empty() {
                let resolved = aliases
                    .get(spk.trim())
                    .cloned()
                    .unwrap_or_else(|| spk.trim().to_string());
                results.push(MeetingTranscriptLine {
                    speaker_label: resolved,
                    text: text.trim().to_string(),
                    offset_seconds: 0.0,
                });
            }
        }
    }
    flush(
        has_header,
        &current_speaker,
        current_offset,
        &mut body_lines,
        &mut results,
    );
    results
}

/// "**Ana** (0:12) <!-- speaker:remote-1 -->": who (its key, if the line has one, and the name
/// shown) and when.
fn parse_header(line: &str) -> Option<((Option<String>, String), f64)> {
    let rest = line.strip_prefix("**")?;
    let end_bold = rest.find("**")?;
    let speaker = rest[..end_bold].trim();
    let after = &rest[end_bold + 2..];
    let open = after.find('(')?;
    let close = after[open + 1..].find(')')?;
    let ts = after[open + 1..open + 1 + close].trim();
    let secs = parse_timestamp_secs(ts)?;
    if speaker.is_empty() {
        return None;
    }
    // The same as the screen reads it (parseTranscript in MeetingDetail.tsx).
    let key = after
        .split_once("speaker:")
        .map(|(_, k)| k.chars().take_while(|c| !c.is_whitespace() && *c != '>').collect::<String>())
        .filter(|k| !k.is_empty());
    Some(((key, speaker.to_string()), secs))
}

fn parse_timestamp_secs(ts: &str) -> Option<f64> {
    let parts: Vec<u64> = ts.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [m, s] => Some((m * 60 + s) as f64),
        [h, m, s] => Some((h * 3600 + m * 60 + s) as f64),
        _ => None,
    }
}

pub enum LocalMeetingNoteSynthesizer {}

impl LocalMeetingNoteSynthesizer {
    pub fn synthesize(
        title: &str,
        lines: &[MeetingTranscriptLine],
        user_notes: &str,
        template: &MeetingTemplate,
        style: MeetingSummaryStyle,
    ) -> SynthesizedNotes {
        let mut decisions = Vec::new();
        let mut blockers = Vec::new();
        let mut questions = Vec::new();
        let mut key_points = Vec::new();
        let mut action_items = Vec::new();

        for l in lines {
            let lower = l.text.to_lowercase();
            let cited = format!("[{}] **{}**: {}", format_citation(l.offset_seconds), l.speaker_label, l.text);

            if has_any(&lower, &["decid", "agreed", "approved", "let's go with", "combinado", "fechado", "aprovad", "ficou definido", "vamos de", "vamos com"]) {
                decisions.push(cited.clone());
            }
            if has_any(&lower, &["blocker", "blocked", "risk", "issue", "bloque", "travad", "risco", "problema", "impediment"]) {
                blockers.push(cited.clone());
            }
            if l.text.trim_end().ends_with('?') || lower.starts_with("open question") || lower.starts_with("dúvida") {
                questions.push(cited.clone());
            }
            if has_any(&lower, &["i will ", "i'll ", "need to ", "action item", "follow up", "todo", "eu vou ", "vou fazer", "vou mandar", "vou enviar", "preciso ", "precisamos ", "tenho que ", "temos que ", "fica comigo", "fica com você", "próximo passo", "pendência"]) {
                action_items.push(ExtractedActionItem {
                    id: uuid::Uuid::new_v4().to_string(),
                    text: l.text.clone(),
                    owner: Some(l.speaker_label.clone()),
                    due: extract_due_hint(&lower),
                    done: false,
                    seconds: Some(l.offset_seconds),
                });
            }
            if key_points.len() < 8 {
                key_points.push(cited);
            }
        }

        let summary = if !user_notes.trim().is_empty() {
            format!(
                "{} ({} falas transcritas). {}",
                title,
                lines.len(),
                user_notes.lines().next().unwrap_or("")
            )
        } else if let Some(first) = lines.first() {
            format!("{}: {}", title, first.text)
        } else {
            format!("{title}: nenhuma fala captada.")
        };

        let max_items = match style {
            MeetingSummaryStyle::BriefBullets => 3,
            MeetingSummaryStyle::ExecutiveSummary => 4,
            MeetingSummaryStyle::DetailedNotes => 8,
        };

        let mut sections_md = Vec::new();
        for spec in &template.sections {
            let mut body = Vec::new();
            match spec.kind {
                SectionKind::Overview => {
                    body.push(format!("- {summary}"));
                    if !user_notes.trim().is_empty() {
                        body.push(format!("- **Suas anotações**: {}", user_notes.trim().replace('\n', " ")));
                    }
                }
                SectionKind::Topics | SectionKind::KeyPoints | SectionKind::Custom => {
                    for p in key_points.iter().take(max_items) {
                        body.push(format!("- {p}"));
                    }
                }
                SectionKind::Decisions => {
                    for d in decisions.iter().take(max_items) {
                        body.push(format!("- {d}"));
                    }
                }
                SectionKind::Blockers => {
                    for b in blockers.iter().take(max_items) {
                        body.push(format!("- {b}"));
                    }
                }
                SectionKind::Questions => {
                    for q in questions.iter().take(max_items) {
                        body.push(format!("- {q}"));
                    }
                }
                SectionKind::ActionItems => {
                    for a in action_items.iter().take(max_items) {
                        let owner = a.owner.as_deref().unwrap_or("Equipe");
                        body.push(format!("- [ ] **{}**: {}", owner, a.text));
                    }
                }
            }
            if body.is_empty() {
                body.push("- Nada registrado.".to_string());
            }
            sections_md.push(format!("## {}\n{}", spec.title, body.join("\n")));
        }

        SynthesizedNotes {
            summary,
            enhanced_notes: sections_md.join("\n\n"),
            action_items,
            engine_name: Some("Mecanismo local embutido".to_string()),
            suggested_title: None,
        }
    }
}

fn has_any(lower: &str, words: &[&str]) -> bool {
    words.iter().any(|w| lower.contains(w))
}

fn extract_due_hint(lower: &str) -> Option<String> {
    for day in [
        "today", "tomorrow", "monday", "tuesday", "wednesday", "thursday", "friday", "next week",
        "hoje", "amanhã", "segunda", "terça", "quarta", "quinta", "sexta", "semana que vem", "próxima semana",
    ] {
        if lower.contains(day) {
            return Some(day.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_transcript_markdown_with_speaker_aliases() {
        let md = "**Speaker 1** (1:05)\nWe decided to launch next Friday.\n\n**Speaker 2** (2:10)\nI will verify the MSIX package tomorrow.";
        let mut aliases = HashMap::new();
        aliases.insert("Speaker 1".into(), "Dana".into());
        let lines = parse_transcript_markdown(md, &aliases);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].speaker_label, "Dana");
        assert_eq!(lines[0].offset_seconds, 65.0);

        let tpl = MeetingTemplate::built_in_templates().remove(1);
        let synth = LocalMeetingNoteSynthesizer::synthesize(
            "Launch Sync",
            &lines,
            "",
            &tpl,
            MeetingSummaryStyle::DetailedNotes,
        );
        assert!(synth.enhanced_notes.contains("## Decisões"));
        assert_eq!(synth.action_items.len(), 1);
        assert_eq!(synth.action_items[0].due.as_deref(), Some("tomorrow"));
    }

    #[test]
    fn a_renamed_voice_is_read_by_its_key() {
        let md = "**Participante 2** (0:10) <!-- speaker:remote-2 -->\nBom dia.\n\n**Participante 3** (0:20) <!-- speaker:remote-3 -->\nOi.";
        let mut aliases = HashMap::new();
        aliases.insert("remote-2".into(), "Ana".into());
        let lines = parse_transcript_markdown(md, &aliases);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].speaker_label, "Ana");
        assert_eq!(lines[1].speaker_label, "Participante 3");
        assert_eq!(lines[1].offset_seconds, 20.0);
    }

    #[test]
    fn the_local_notes_understand_portuguese() {
        let line = |at: f64, text: &str| MeetingTranscriptLine { speaker_label: "Ana".into(), text: text.into(), offset_seconds: at };
        let lines = [
            line(5.0, "Ficou combinado que lançamos em março."),
            line(20.0, "O risco é o fornecedor atrasar."),
            line(40.0, "Eu vou mandar a proposta amanhã."),
        ];
        let tpl = MeetingTemplate::built_in_templates().remove(1);
        let synth = LocalMeetingNoteSynthesizer::synthesize("Lançamento", &lines, "", &tpl, MeetingSummaryStyle::DetailedNotes);
        assert!(synth.enhanced_notes.contains("## Decisões\n- [0:05] **Ana**: Ficou combinado"), "{}", synth.enhanced_notes);
        assert_eq!(synth.action_items.len(), 1);
        assert_eq!(synth.action_items[0].due.as_deref(), Some("amanhã"));
    }
}
