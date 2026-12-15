use crate::db::fold_text;
use crate::meetings::synthesizer::{format_citation, MeetingTranscriptLine};
use crate::meetings::MeetingBookmark;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingAskRecipe {
    WhatDidIMiss,
    SummarizeKeyDecisions,
    ExtractActionItems,
    ObjectionsAndRisks,
}

impl MeetingAskRecipe {
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "what_did_i_miss" | "whatDidIMiss" => Some(Self::WhatDidIMiss),
            "summarize_key_decisions" | "summarizeKeyDecisions" => Some(Self::SummarizeKeyDecisions),
            "extract_action_items" | "extractActionItems" => Some(Self::ExtractActionItems),
            "objections_and_risks" | "objectionsAndRisks" => Some(Self::ObjectionsAndRisks),
            _ => None,
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::WhatDidIMiss,
            Self::SummarizeKeyDecisions,
            Self::ExtractActionItems,
            Self::ObjectionsAndRisks,
        ]
    }

    pub fn raw_value(self) -> &'static str {
        match self {
            Self::WhatDidIMiss => "what_did_i_miss",
            Self::SummarizeKeyDecisions => "summarize_key_decisions",
            Self::ExtractActionItems => "extract_action_items",
            Self::ObjectionsAndRisks => "objections_and_risks",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::WhatDidIMiss => "O que eu perdi?",
            Self::SummarizeKeyDecisions => "Resumir as decisões",
            Self::ExtractActionItems => "Listar as tarefas",
            Self::ObjectionsAndRisks => "Objeções e riscos",
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Self::WhatDidIMiss => "Resuma em poucas linhas o que acabou de ser tratado no trecho mais recente desta reunião, destacando fatos concretos e os horários. Responda em português do Brasil.",
            Self::SummarizeKeyDecisions => "Liste as decisões, aprovações e acordos fechados nesta reunião, com os horários que os comprovam. Responda em português do Brasil.",
            Self::ExtractActionItems => "Liste cada tarefa concreta, compromisso, responsável e prazo combinados. Responda em português do Brasil.",
            Self::ObjectionsAndRisks => "Destaque as objeções, preocupações, impedimentos, perguntas em aberto e riscos levantados na reunião. Responda em português do Brasil.",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AskCitation {
    pub seconds: f64,
    pub speaker: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AskResult {
    pub question: String,
    pub answer: String,
    pub citations: Vec<AskCitation>,
    pub engine: String,
}

#[derive(Debug, Clone)]
pub struct MeetingQAContext {
    pub title: String,
    pub duration_seconds: f64,
    pub attendees: Vec<String>,
    pub human_notes: String,
    pub enhanced_notes: Option<String>,
    pub transcript_lines: Vec<MeetingTranscriptLine>,
    pub bookmarks: Vec<MeetingBookmark>,
}

pub enum LocalMeetingQAEngine {}

impl LocalMeetingQAEngine {
    pub fn answer(
        question: &str,
        recipe: Option<MeetingAskRecipe>,
        ctx: &MeetingQAContext,
    ) -> AskResult {
        if ctx.transcript_lines.is_empty() && ctx.human_notes.trim().is_empty() {
            return AskResult {
                question: recipe.map(|r| r.title().to_string()).unwrap_or_else(|| question.to_string()),
                answer: "Ainda não há transcrição nem anotações suficientes para responder.".to_string(),
                citations: vec![],
                engine: "Neste computador".to_string(),
            };
        }

        let ranked_indices = rank(question, recipe, &ctx.transcript_lines);

        let mut picked: Vec<&MeetingTranscriptLine> = ranked_indices
            .into_iter()
            .filter_map(|idx| ctx.transcript_lines.get(idx))
            .take(4)
            .collect();
        if picked.is_empty() && !ctx.transcript_lines.is_empty() {
            picked = ctx.transcript_lines.iter().rev().take(3).collect();
        }

        let citations: Vec<AskCitation> = picked
            .iter()
            .map(|l| AskCitation {
                seconds: l.offset_seconds,
                speaker: l.speaker_label.clone(),
                excerpt: truncate_clean(&l.text, 180),
            })
            .collect();

        let answer = if picked.is_empty() {
            format!(
                "Das suas anotações em {}: {}",
                ctx.title,
                truncate_clean(ctx.human_notes.trim(), 280)
            )
        } else {
            let bullets = picked
                .iter()
                .map(|l| {
                    format!(
                        "- **{}** [{}]: {}",
                        l.speaker_label,
                        format_citation(l.offset_seconds),
                        truncate_clean(&l.text, 220)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            bullets
        };

        AskResult {
            question: recipe.map(|r| r.title().to_string()).unwrap_or_else(|| question.to_string()),
            answer,
            citations,
            engine: "Neste computador".to_string(),
        }
    }
}

/// The lines that match, best first: by the recipe's words, or by the question's own.
pub(super) fn rank(question: &str, recipe: Option<MeetingAskRecipe>, lines: &[MeetingTranscriptLine]) -> Vec<usize> {
    match recipe {
        Some(MeetingAskRecipe::WhatDidIMiss) => {
            (0..lines.len()).rev().collect()
        }
        Some(MeetingAskRecipe::SummarizeKeyDecisions) => rank_by_keywords(
            lines,
            &["decid", "agreed", "approve", "ship", "launch", "go with", "final", "choose", "acord", "combinad", "aprov", "fechad", "lanç", "escolh", "vamos com"],
        ),
        Some(MeetingAskRecipe::ExtractActionItems) => rank_by_keywords(
            lines,
            &["will ", "need to", "action", "follow up", "send ", "create ", "update ", "fix ", "by friday", "tomorrow", "vou ", "vai ", "precis", "tarefa", "enviar", "mandar", "criar", "atualizar", "corrigir", "até ", "amanhã", "semana que vem", "próxima semana"],
        ),
        Some(MeetingAskRecipe::ObjectionsAndRisks) => rank_by_keywords(
            lines,
            &["risk", "blocker", "concern", "worry", "problem", "issue", "fail", "cannot", "can't", "delay", "however", "but ", "risco", "bloque", "impedi", "preocup", "problema", "falh", "não dá", "não consigo", "atras", "porém", "mas "],
        ),
        None => rank_by_query(lines, question),
    }
}

fn rank_by_keywords(lines: &[MeetingTranscriptLine], keywords: &[&str]) -> Vec<usize> {
    let mut scored: Vec<(usize, usize)> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let lower = l.text.to_ascii_lowercase();
            let hits = keywords.iter().filter(|k| lower.contains(*k)).count();
            (i, hits)
        })
        .filter(|(_, s)| *s > 0)
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

/// Words that say nothing about what a question is after.
const COMMON_WORDS: &[&str] = &[
    "que", "qual", "quais", "quem", "quando", "quanto", "quantos", "quanta", "quantas", "onde", "como", "porque", "por", "para", "pra", "pro",
    "com", "sem", "uma", "uns", "umas", "dos", "das", "nos", "nas", "aos", "pelo", "pela", "pelos", "pelas", "num", "numa", "ele", "ela",
    "eles", "elas", "isso", "isto", "esse", "essa", "esses", "essas", "este", "esta", "estes", "estas", "aquele", "aquela", "foi", "foram",
    "ser", "sao", "era", "esta", "estao", "tem", "teve", "ter", "houve", "sobre", "mais", "muito", "nao", "sim", "seu", "sua", "seus",
    "suas", "reuniao", "falou", "falaram", "disse", "disseram", "algum", "alguma", "alguem", "the", "and", "what", "who", "when", "was",
    "were", "did", "does", "about", "meeting",
    // Where in the meeting, not what about (see ask::position).
    "ultimo", "ultima", "ultimos", "ultimas", "inicio", "comeco", "fim", "final", "primeiro", "primeira", "assunto", "assuntos", "tema",
    "temas", "topico", "topicos", "last", "first", "beginning", "end",
];

/// The start of a word, enough to meet its other forms (decidir, decidiu, decidido).
fn stem(word: &str) -> String {
    let n = word.chars().count();
    let keep = if word.chars().any(|c| c.is_ascii_digit()) || n <= 4 { n } else { (n - n / 4).min(6) };
    word.chars().take(keep).collect()
}

/// Lines with the question's words, whatever their accents and endings, the rarer ones in this
/// meeting counting more. Who speaks counts too ("o que a Ana disse...").
fn rank_by_query(lines: &[MeetingTranscriptLine], question: &str) -> Vec<usize> {
    let words = |text: &str| -> Vec<String> {
        fold_text(text).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let stems: HashSet<String> = words(question)
        .iter()
        .filter(|w| (w.chars().count() >= 3 || w.chars().all(|c| c.is_ascii_digit())) && !COMMON_WORDS.contains(&w.as_str()))
        .map(|w| stem(w))
        .collect();
    let said: Vec<Vec<String>> = lines.iter().map(|l| words(&format!("{} {}", l.speaker_label, l.text))).collect();
    // Up to 3 letters, or a number, is only itself: "ana" is not "analisar".
    let matches = |word: &str, stem: &str| {
        if stem.len() <= 3 || stem.chars().any(|c| c.is_ascii_digit()) { word == stem } else { word.starts_with(stem) }
    };
    let mut scores = vec![0.0f64; lines.len()];
    for stem in &stems {
        let hits: Vec<usize> = (0..said.len()).filter(|i| said[*i].iter().any(|w| matches(w, stem))).collect();
        let weight = (1.0 + lines.len() as f64 / hits.len().max(1) as f64).ln();
        hits.iter().for_each(|i| scores[*i] += weight);
    }
    let mut ranked: Vec<usize> = (0..lines.len()).filter(|i| scores[*i] > 0.0).collect();
    ranked.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(b.cmp(a)));
    ranked
}

pub(super) fn truncate_clean(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let truncated: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{truncated}...")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAskTemplate {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub is_built_in: bool,
}

impl MeetingAskTemplate {
    pub fn built_in_templates() -> Vec<Self> {
        [
            (
                "whatDidIMiss",
                "Resumo rápido",
                MeetingAskRecipe::WhatDidIMiss.prompt(),
            ),
            (
                "summarizeKeyDecisions",
                "Decisões",
                MeetingAskRecipe::SummarizeKeyDecisions.prompt(),
            ),
            (
                "extractActionItems",
                "Tarefas",
                MeetingAskRecipe::ExtractActionItems.prompt(),
            ),
            (
                "objectionsAndRisks",
                "Riscos e impedimentos",
                MeetingAskRecipe::ObjectionsAndRisks.prompt(),
            ),
        ]
        .into_iter()
        .map(|(id, title, prompt)| Self {
            id: id.to_string(),
            title: title.to_string(),
            prompt: prompt.to_string(),
            is_built_in: true,
        })
        .collect()
    }
}

#[derive(Debug, Clone)]
pub struct MeetingAskTemplateStore {
    storage_path: std::path::PathBuf,
    custom_templates: Vec<MeetingAskTemplate>,
}

impl MeetingAskTemplateStore {
    pub fn load_from(path: std::path::PathBuf) -> Self {
        let custom_templates = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<MeetingAskTemplate>>(&s).ok())
            .map(|list| list.into_iter().filter(|t| !t.is_built_in).collect())
            .unwrap_or_default();
        Self {
            storage_path: path,
            custom_templates,
        }
    }

    pub fn all_templates(&self) -> Vec<MeetingAskTemplate> {
        let mut out = MeetingAskTemplate::built_in_templates();
        out.extend(self.custom_templates.iter().cloned());
        out
    }

    pub fn template_for(&self, id: &str) -> Option<MeetingAskTemplate> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.all_templates().into_iter().find(|t| t.id == trimmed)
    }

    pub fn save_custom_template(
        &mut self,
        id: Option<String>,
        title: String,
        prompt: String,
    ) -> anyhow::Result<MeetingAskTemplate> {
        let clean_title = title.trim().to_string();
        let clean_prompt = prompt.trim().to_string();
        anyhow::ensure!(!clean_title.is_empty(), "Template title cannot be empty.");
        anyhow::ensure!(!clean_prompt.is_empty(), "Template prompt cannot be empty.");

        let existing_custom_id = id
            .as_deref()
            .map(str::trim)
            .filter(|raw| !raw.is_empty())
            .and_then(|raw| self.custom_templates.iter().position(|t| t.id == raw));

        let saved = if let Some(pos) = existing_custom_id {
            let mut updated = self.custom_templates[pos].clone();
            updated.title = clean_title;
            updated.prompt = clean_prompt;
            self.custom_templates[pos] = updated.clone();
            updated
        } else {
            let created = MeetingAskTemplate {
                id: format!("ask_{}", uuid::Uuid::new_v4().simple()),
                title: clean_title,
                prompt: clean_prompt,
                is_built_in: false,
            };
            self.custom_templates.push(created.clone());
            created
        };
        self.persist()?;
        Ok(saved)
    }

    pub fn delete_custom_template(&mut self, id: &str) -> anyhow::Result<bool> {
        let before = self.custom_templates.len();
        self.custom_templates.retain(|t| t.id != id && !t.is_built_in);
        if self.custom_templates.len() != before {
            self.persist()?;
            return Ok(true);
        }
        Ok(false)
    }

    fn persist(&self) -> anyhow::Result<()> {
        if let Some(parent) = self.storage_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(&self.custom_templates)?;
        std::fs::write(&self.storage_path, json)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_with_grounded_citations() {
        let ctx = MeetingQAContext {
            title: "Q4 Planning".into(),
            duration_seconds: 300.0,
            attendees: vec!["Alex".into(), "Priya".into()],
            human_notes: String::new(),
            enhanced_notes: None,
            transcript_lines: vec![
                MeetingTranscriptLine { speaker_label: "Alex".into(), text: "We decided to ship the Windows build on Friday.".into(), offset_seconds: 42.0 },
                MeetingTranscriptLine { speaker_label: "Priya".into(), text: "I will update the installer script before noon.".into(), offset_seconds: 95.0 },
            ],
            bookmarks: vec![],
        };
        let res = LocalMeetingQAEngine::answer("", Some(MeetingAskRecipe::SummarizeKeyDecisions), &ctx);
        assert_eq!(res.citations.len(), 1);
        assert!(res.answer.contains("[0:42]"));
    }

    #[test]
    fn the_question_finds_other_forms_of_its_words() {
        let said = |text: &str| MeetingTranscriptLine { speaker_label: "Ana".into(), text: text.into(), offset_seconds: 0.0 };
        let lines = [said("Bom dia a todos."), said("A gente DECIDIU adiar."), said("Vamos analisar o preço."), said("São 15 dias.")];
        assert_eq!(rank_by_query(&lines, "O que foi decidido?"), vec![1]);
        assert_eq!(rank_by_query(&lines, "Quais os preços?"), vec![2]);
        assert_eq!(rank_by_query(&lines, "São 15 ou 150?"), vec![3]);
        assert_eq!(rank_by_query(&lines, "Qual foi a reunião?"), Vec::<usize>::new());
    }

    #[test]
    fn ask_templates_built_in_protection_and_custom_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ask_templates.json");
        let mut store = MeetingAskTemplateStore::load_from(path.clone());
        assert_eq!(store.all_templates().len(), 4);
        assert_eq!(
            store
                .all_templates()
                .into_iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            vec![
                "whatDidIMiss",
                "summarizeKeyDecisions",
                "extractActionItems",
                "objectionsAndRisks",
            ]
        );

        let saved = store
            .save_custom_template(
                None,
                "Executive Brief".into(),
                "Summarize key outcomes in 3 bullets.".into(),
            )
            .unwrap();
        assert!(!saved.is_built_in);
        assert_eq!(store.all_templates().len(), 5);

        let reloaded = MeetingAskTemplateStore::load_from(path);
        assert_eq!(reloaded.all_templates().len(), 5);
        assert_eq!(
            reloaded.template_for(&saved.id).unwrap().title,
            "Executive Brief"
        );

        let mut mutable = reloaded;
        assert!(!mutable.delete_custom_template("whatDidIMiss").unwrap());
        assert_eq!(mutable.all_templates().len(), 5);
        assert!(mutable.delete_custom_template(&saved.id).unwrap());
        assert_eq!(mutable.all_templates().len(), 4);
    }
}
