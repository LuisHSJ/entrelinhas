//! What the old Entrelinhas did better for meeting notes, on top of Resonant's templates:
//! - Long meetings are noted in parts and joined, instead of the transcript being cut where the
//!   model's budget ends (24k characters was only ~20 minutes of talk, and the notes stopped there).
//!   Sections are joined in code: asked to merge, a model keeps the first parts and drops the rest
//!   (measured on the old app).
//! - Every point that cites the transcript ([M:SS]) must cite a moment someone spoke at; a point
//!   whose every citation is made up is dropped.

use std::sync::LazyLock;

use regex::Regex;

use super::synthesizer::{MeetingTranscriptLine, format_citation};

/// One line of transcript as the model sees it.
pub fn entry(line: &MeetingTranscriptLine) -> String {
    format!("[{}] {}: {}\n", format_citation(line.offset_seconds), line.speaker_label, line.text)
}

/// A stretch of the meeting noted on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// The transcript in parts of at most `budget` characters, of about equal size, cut between lines.
pub fn split(lines: &[MeetingTranscriptLine], budget: usize) -> Vec<Part> {
    let entries: Vec<String> = lines.iter().map(entry).collect();
    let total: usize = entries.iter().map(String::len).sum();
    if lines.is_empty() {
        return Vec::new();
    }
    let count = total.div_ceil(budget.max(1)).max(1);
    let target = total.div_ceil(count);
    let mut parts = Vec::new();
    let mut current = Part { start: lines[0].offset_seconds, end: lines[0].offset_seconds, text: String::new() };
    for (line, e) in lines.iter().zip(&entries) {
        let full = current.text.len() + e.len() > budget;
        let enough = current.text.len() >= target && parts.len() + 1 < count;
        if !current.text.is_empty() && (full || enough) {
            parts.push(std::mem::replace(
                &mut current,
                Part { start: line.offset_seconds, end: line.offset_seconds, text: String::new() },
            ));
        }
        current.text.push_str(e);
        current.end = line.offset_seconds;
    }
    parts.push(current);
    parts
}

/// Notes in Markdown: the opening paragraph, then `## Section` blocks.
#[derive(Debug, Default, PartialEq)]
pub struct Sectioned {
    pub summary: String,
    pub sections: Vec<(String, Vec<String>)>,
}

pub fn sections(md: &str) -> Sectioned {
    let mut out = Sectioned::default();
    let mut lead = Vec::new();
    for line in md.lines() {
        if let Some(title) = line.trim_start().strip_prefix("## ") {
            out.sections.push((title.trim().to_string(), Vec::new()));
        } else if let Some((_, body)) = out.sections.last_mut() {
            body.push(line.to_string());
        } else if !line.trim().is_empty() && !line.trim_start().starts_with('#') {
            lead.push(line.trim().to_string());
        }
    }
    out.summary = lead.join(" ");
    for (_, body) in &mut out.sections {
        while body.last().is_some_and(|l| l.trim().is_empty()) {
            body.pop();
        }
        while body.first().is_some_and(|l| l.trim().is_empty()) {
            body.remove(0);
        }
    }
    out
}

const NOTHING: &str = "Nada registrado.";

fn is_nothing(body: &[String]) -> bool {
    body.iter().all(|l| {
        let t = l.trim().trim_start_matches(['-', '*']).trim();
        t.is_empty() || t.trim_end_matches('.').eq_ignore_ascii_case(NOTHING.trim_end_matches('.'))
    })
}

/// A title as written by the model, for comparing: "Próximos passos:" is "Próximos passos".
fn same_title(a: &str, b: &str) -> bool {
    let key = |s: &str| s.trim().trim_end_matches(':').trim().to_lowercase();
    key(a) == key(b)
}

/// The subjects in the notes of the parts written so far (their headings, without the
/// template's own sections and the stretches not noted). The next part is told them, so a subject
/// that goes on is named the same way: the join merges subjects by name.
pub fn subjects_so_far(parts: &[String], order: &[String], topics: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        for (t, body) in sections(p).sections {
            let fixed = order.iter().any(|x| same_title(x, &t) && topics.is_none_or(|tp| !same_title(x, tp)));
            if fixed || is_nothing(&body) || t.trim().starts_with("Trecho não anotado") {
                continue;
            }
            let name = topics.map_or_else(|| t.trim().trim_end_matches(':').trim().to_string(), |tp| topic_name(&t, tp));
            if !name.is_empty() && !out.iter().any(|n| same_title(n, &name)) {
                out.push(name);
            }
        }
    }
    out
}

/// A topic's own name: "Discussão: Orçamento" under a "Discussão" section is "Orçamento".
fn topic_name(title: &str, topics: &str) -> String {
    let t = title.trim().trim_end_matches(':').trim();
    match t.split_once(':') {
        Some((head, rest)) if same_title(head, topics) && !rest.trim().is_empty() => rest.trim().to_string(),
        _ => t.to_string(),
    }
}

/// Slips of the models that only show once the notes are read: "## Discussão: Orçamento" or
/// "## Decisões:" as headings and, when the decisions have a section of their own, points labelled
/// "**Decisão:**" (there it says nothing; elsewhere it is often an opinion).
pub fn tidy(md: &str, topics: Option<&str>, has_decisions: bool) -> String {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*[-*]\s+)\*\*Decisão:?\*\*:?\s*").unwrap());
    md.lines()
        .map(|line| match line.strip_prefix("## ") {
            Some(title) => {
                let title = topics.map_or_else(|| title.trim().trim_end_matches(':').trim().to_string(), |tp| topic_name(title, tp));
                format!("## {title}")
            }
            None if has_decisions => LABEL.replace(line, "$1").into_owned(),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The parts' notes as one: `summary` first, then the template's sections in its order, each
/// with every part's points in time order. When the template asks for one heading per subject
/// (`topics` names that section), the subjects stand in its place, merged by name and in the
/// order they came up (their first citation); other sections the model added go after.
/// `starts` is where each part begins, for subjects without a citation.
pub fn join(parts: &[String], starts: &[f64], order: &[String], topics: Option<&str>, summary: &str) -> String {
    let parsed: Vec<Sectioned> = parts.iter().map(|p| sections(p)).collect();
    let in_order = |t: &str| order.iter().any(|x| same_title(x, t) && topics.is_none_or(|tp| !same_title(x, tp)));

    // Subjects (or the model's extra sections), merged by name, keyed by when they came up.
    let mut extra: Vec<(String, f64, Vec<String>)> = Vec::new();
    for (i, p) in parsed.iter().enumerate() {
        let mut last = starts.get(i).copied().unwrap_or(i as f64);
        for (t, body) in &p.sections {
            if in_order(t) || is_nothing(body) {
                continue;
            }
            let name = topics.map_or_else(|| t.trim().trim_end_matches(':').trim().to_string(), |tp| topic_name(t, tp));
            let at = body.iter().flat_map(|l| citations(l)).fold(f64::INFINITY, f64::min);
            let at = if at.is_finite() { at } else { last };
            last = at;
            match extra.iter_mut().find(|(n, _, _)| same_title(n, &name)) {
                Some((_, first, b)) => {
                    *first = first.min(at);
                    b.extend(body.iter().cloned());
                }
                None => extra.push((name, at, body.clone())),
            }
        }
    }
    if topics.is_some() {
        extra.sort_by(|a, b| a.1.total_cmp(&b.1));
    }

    let mut out = vec![summary.trim().to_string()];
    let push_extra = |out: &mut Vec<String>, extra: &[(String, f64, Vec<String>)]| {
        for (name, _, body) in extra {
            out.push(format!("## {name}\n{}", body.join("\n")));
        }
    };
    let mut extra_done = false;
    for title in order {
        if topics.is_some_and(|tp| same_title(title, tp)) {
            if extra.is_empty() {
                out.push(format!("## {title}\n- {NOTHING}"));
            } else {
                push_extra(&mut out, &extra);
            }
            extra_done = true;
            continue;
        }
        let bodies: Vec<&Vec<String>> = parsed
            .iter()
            .filter_map(|p| p.sections.iter().find(|(t, _)| same_title(t, title)).map(|(_, b)| b))
            .filter(|b| !is_nothing(b))
            .collect();
        let body = if bodies.is_empty() {
            format!("- {NOTHING}")
        } else {
            bodies.iter().map(|b| b.join("\n")).collect::<Vec<_>>().join("\n")
        };
        out.push(format!("## {title}\n{body}"));
    }
    if !extra_done {
        push_extra(&mut out, &extra);
    }
    out.retain(|s| !s.is_empty());
    out.join("\n\n")
}

static COPIED_M: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bM:(\d{1,3}:\d{2})").unwrap());

/// "[M:16:00]" as "[16:00]": the small models sometimes copy the M of the "[M:SS]" they are
/// shown, for a whole stretch at a time, and such a moment is no citation to the rest of the app.
static PREAMBLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(aqui (esta|vai|segue)|segue|claro|certo|com certeza|perfeito|pronto|here is|here's|sure)\b").unwrap()
});
static TASK_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*)[-*+]\s+\[([ xX])\]\s*(.*)$").unwrap());
static MOMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\d{1,3}:\d{2}(?::\d{2})?[^\]]*\]").unwrap());

/// The AI's answer as an ata: without a preamble ("Aqui está a ata:") that would pass for the
/// summary, without the fences of a code block around it, every task as "- [ ] " (the Gemma
/// writes "*   [ ]", which the task list did not read), and each task once.
pub fn clean_answer(md: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut tasks: Vec<String> = Vec::new();
    let mut started = false;
    for raw in md.lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            continue;
        }
        if !started {
            if line.trim().is_empty() {
                continue;
            }
            started = true;
            let first = crate::db::fold_text(line.trim());
            if !first.starts_with('#') && line.chars().count() <= 120 && PREAMBLE.is_match(&first) {
                continue;
            }
        }
        if let Some(c) = TASK_MARK.captures(line) {
            let what = c[3].trim();
            let key = crate::db::fold_text(MOMENT.replace_all(what, "").trim().trim_end_matches(['.', ';']).trim());
            if key.is_empty() || tasks.contains(&key) {
                continue;
            }
            tasks.push(key);
            let mark = if c[2].trim().is_empty() { " " } else { "x" };
            out.push(format!("{}- [{mark}] {what}", &c[1]));
            continue;
        }
        out.push(line.to_string());
    }
    out.join("\n").trim().to_string()
}

/// Every fact of the parts' lists with the moment it cites first (its part's start when it cites
/// none), in order.
pub fn timed_facts(parts: &[Part]) -> Vec<(f64, String)> {
    parts
        .iter()
        .flat_map(|p| {
            p.text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(move |l| (citations(l).into_iter().next().unwrap_or(p.start), l.to_string()))
        })
        .collect()
}

/// The facts given out to `parts` by time: each goes to the last part starting at or before its
/// moment (the first part takes what comes before any). One list per part, maybe empty.
pub fn regroup_facts(facts: &[(f64, String)], parts: &[Part]) -> Vec<String> {
    let mut by_part: Vec<Vec<&str>> = vec![Vec::new(); parts.len()];
    for (at, fact) in facts {
        let k = parts.iter().rposition(|p| p.start <= *at).unwrap_or(0);
        if let Some(list) = by_part.get_mut(k) {
            list.push(fact);
        }
    }
    by_part.into_iter().map(|l| l.join("\n")).collect()
}

/// What stands for a part of a long meeting the AI could not write: its own heading, placed by
/// time among the others, so the reader knows that stretch has no notes and why.
pub fn part_not_noted(start: f64, end: f64, reason: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    format!(
        "## Trecho não anotado ({} a {})\n\n- A IA não escreveu a ata deste trecho ({reason}). A transcrição dele está completa; dá para tentar de novo com Refazer.",
        crate::meetings::format_citation(start),
        crate::meetings::format_citation(end),
    )
}

pub fn fix_moments(text: &str) -> String {
    COPIED_M.replace_all(text, "$1").into_owned()
}

/// The [M:SS] / [M:SS–M:SS] / [M:SS, M:SS] citations in a line, as seconds (a range's start).
pub fn citations(line: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else { break };
        for piece in after[..close].split([',', ';']) {
            let start = piece.split(['–', '—']).next().unwrap_or("").trim();
            let start = start.split(" - ").next().unwrap_or("").trim();
            if let Some(s) = seconds(start) {
                out.push(s);
            }
        }
        rest = &after[close + 1..];
    }
    out
}

fn seconds(ts: &str) -> Option<f64> {
    let parts: Vec<&str> = ts.split(':').collect();
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    if parts.last()?.len() != 2 {
        return None;
    }
    Some(parts.iter().fold(0.0, |acc, p| acc * 60.0 + p.parse::<f64>().unwrap_or(0.0)))
}

/// How far a citation may be from the start of a line someone spoke (a range, rounding).
pub(super) const NEAR: f64 = 20.0;

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn is_point(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("- ") || t.starts_with("* ") || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The notes without the points whose every citation is a moment nobody spoke at (with the
/// points nested under them). Returns how many were dropped.
pub fn drop_unsupported(md: &str, spoken: &[f64]) -> (String, usize) {
    let supported = |t: f64| spoken.iter().any(|s| (s - t).abs() <= NEAR);
    let mut out = Vec::new();
    let mut dropped = 0;
    let mut skipping: Option<usize> = None;
    for line in md.lines() {
        if let Some(depth) = skipping {
            if line.trim().is_empty() || indent(line) <= depth {
                skipping = None;
            } else {
                continue;
            }
        }
        if is_point(line) {
            let cited = citations(line);
            if !cited.is_empty() && !cited.iter().any(|t| supported(*t)) {
                dropped += 1;
                skipping = Some(indent(line));
                continue;
            }
        }
        out.push(line);
    }
    (out.join("\n"), dropped)
}

/// The meeting's short summary, made from the first line of its notes: whole when it fits, else
/// cut where a sentence ends (or between words) with "…", never in the middle of a word.
pub fn short_summary(line: &str) -> String {
    const MAX: usize = 280;
    let line = line.trim();
    if line.chars().count() <= MAX {
        return line.to_string();
    }
    let head: String = line.chars().take(MAX).collect();
    let sentence_end = head
        .char_indices()
        .filter(|&(i, c)| matches!(c, '.' | '!' | '?') && head[i + c.len_utf8()..].starts_with(' '))
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .filter(|&end| head[..end].chars().count() >= MAX / 3);
    if let Some(end) = sentence_end {
        return head[..end].to_string();
    }
    let cut = head.rfind(' ').unwrap_or(head.len());
    format!("{}…", head[..cut].trim_end_matches([',', ';', ':', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: f64, text: &str) -> MeetingTranscriptLine {
        MeetingTranscriptLine { speaker_label: "Você".into(), text: text.into(), offset_seconds: at }
    }

    #[test]
    fn the_answer_is_cleaned_before_it_is_read() {
        let md = "Aqui está a ata da reunião:\n\n```markdown\nResumo da conversa.\n\n## Próximos passos\n*   [ ] Ana: enviar o orçamento [1:00]\n- [ ] Ana: enviar o orçamento [1:05].\n  + [X] Bruno: ligar\n```";
        assert_eq!(
            clean_answer(md),
            "Resumo da conversa.\n\n## Próximos passos\n- [ ] Ana: enviar o orçamento [1:00]\n  - [x] Bruno: ligar"
        );
        // A summary that only starts like a preamble is kept, and so is a long first line.
        assert_eq!(clean_answer("Certos pontos ficaram abertos."), "Certos pontos ficaram abertos.");
        assert!(clean_answer("Claro que a reunião tratou do orçamento, que ficou em 200 mil, e também do prazo da entrega, que passou para março do ano que vem.").starts_with("Claro"));
    }

    #[test]
    fn facts_are_regrouped_by_their_moments() {
        let big = vec![
            Part { start: 0.0, end: 590.0, text: "- Abertura [0:10]\n- Orçamento [5:00]\n- Sem momento".into() },
            Part { start: 600.0, end: 1200.0, text: "- Prazo [10:30]\n\n- Fornecedor [19:00]".into() },
        ];
        let listed = timed_facts(&big);
        assert_eq!(listed.len(), 5);
        assert_eq!(listed[2].0, 0.0, "no moment: its part's start");
        let small = vec![
            Part { start: 0.0, end: 290.0, text: String::new() },
            Part { start: 300.0, end: 890.0, text: String::new() },
            Part { start: 900.0, end: 1200.0, text: String::new() },
        ];
        let by_part = regroup_facts(&listed, &small);
        assert_eq!(by_part[0], "- Abertura [0:10]\n- Sem momento");
        assert_eq!(by_part[1], "- Orçamento [5:00]\n- Prazo [10:30]");
        assert_eq!(by_part[2], "- Fornecedor [19:00]");
    }

    #[test]
    fn the_next_part_hears_the_subjects_so_far() {
        let order = vec!["Assuntos".to_string(), "Decisões".to_string(), "Próximos passos".to_string()];
        let parts = vec![
            "Abertura.\n\n## Orçamento da obra\n- Ficou em 200 mil [1:00]\n\n## Decisões\n- Nada registrado.\n\n## Assuntos: Fornecedores\n- Dois orçamentos [3:00]".to_string(),
            part_not_noted(600.0, 1200.0, "o servidor não respondeu."),
            "Mais.\n\n## orçamento da obra:\n- Revisto [21:00]\n\n## Vazio\n- Nada registrado.".to_string(),
        ];
        let got = subjects_so_far(&parts, &order, Some("Assuntos"));
        assert_eq!(got, vec!["Orçamento da obra".to_string(), "Fornecedores".to_string()]);
        assert!(subjects_so_far(&[], &order, Some("Assuntos")).is_empty());
    }

    #[test]
    fn a_part_not_noted_keeps_its_place_in_the_join() {
        let parts = vec![
            "Abertura.\n\n## Pauta\n- Orçamento [1:00]".to_string(),
            part_not_noted(600.0, 1200.0, "o servidor não respondeu."),
            "Fim.\n\n## Pauta\n- Encerramento [21:00]".to_string(),
        ];
        let joined = join(&parts, &[0.0, 600.0, 1200.0], &["Pauta".to_string()], None, "Resumo.");
        assert!(joined.contains("## Trecho não anotado (10:00 a 20:00)"), "{joined}");
        assert!(joined.contains("o servidor não respondeu)"), "{joined}");
        assert!(joined.contains("Orçamento [1:00]") && joined.contains("Encerramento [21:00]"), "{joined}");
    }

    #[test]
    fn headings_and_decision_labels_are_tidied() {
        let md = "## Discussão: Orçamento:\n*   **Decisão:** Ana defende o corte [1:00]\n- **Prazo:** março\n\n## Decisões:\n- **Decisão:** Adiar [2:00]";
        assert_eq!(
            tidy(md, Some("Discussão"), true),
            "## Orçamento\n*   Ana defende o corte [1:00]\n- **Prazo:** março\n\n## Decisões\n- Adiar [2:00]"
        );
        assert!(tidy(md, None, false).starts_with("## Discussão: Orçamento\n*   **Decisão:** Ana"));
    }

    #[test]
    fn a_long_transcript_is_split_in_even_parts_between_lines() {
        let lines: Vec<_> = (0..100).map(|i| line(i as f64 * 30.0, &"palavra ".repeat(10))).collect();
        let one = entry(&lines[0]).len();
        let parts = split(&lines, one * 40);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.text.len() <= one * 40));
        let sizes: Vec<usize> = parts.iter().map(|p| p.text.lines().count()).collect();
        assert_eq!(sizes.iter().sum::<usize>(), 100);
        assert!(sizes.iter().max().unwrap() - sizes.iter().min().unwrap() <= 2, "{sizes:?}");
        assert_eq!((parts[0].start, parts[2].end), (0.0, 99.0 * 30.0));
        assert_eq!(split(&lines[..3], 100_000).len(), 1);
    }

    #[test]
    fn parts_are_joined_section_by_section_in_time_order() {
        let a = "Começo da reunião.\n\n## Decisões\n- Usar o plano A [1:00]\n\n## Próximos passos\n- Nada registrado.\n";
        let b = "Fim da reunião.\n\n## Decisões\n- Adiar o lançamento [70:00]\n\n## Próximos passos\n- [ ] Ana: enviar a ata [71:10]\n\n## Extra\n- algo [72:00]";
        let order = vec!["Visão geral".to_string(), "Decisões".to_string(), "Próximos passos".to_string()];
        let md = join(&[a.into(), b.into()], &[0.0, 3600.0], &order, None, "A reunião inteira.");
        assert_eq!(
            md,
            "A reunião inteira.\n\n## Visão geral\n- Nada registrado.\n\n## Decisões\n- Usar o plano A [1:00]\n- Adiar o lançamento [70:00]\n\n## Próximos passos\n- [ ] Ana: enviar a ata [71:10]\n\n## Extra\n- algo [72:00]"
        );
    }

    /// As the 115ª CPPU came out of Gemma: one heading per subject (some "Discussão: …"), the
    /// tasks under "Próximos passos:", and a subject of the second part written out of order.
    #[test]
    fn subjects_take_the_place_of_the_topics_section_in_time_order() {
        let a = "Parte 1.\n\n## Discussão: Comunicações\n- posse [1:20]\n\n## Art for Pets\n- aprovado [40:11]\n\n## Próximos passos:\n- [ ] Mariana: enviar o relatório [38:02]";
        let b = "Parte 2.\n\n## Discussão\n- Nada registrado.\n\n## Publicidade em transportes\n- paisagem indoor [87:25]\n\n## Subcomissão\n- ponto morto [81:05]\n\n## Comunicações\n- calendário [96:33]\n\n## Próximos passos\n- [ ] Thaline: passar o calendário [77:19]";
        let order = vec!["Discussão".to_string(), "Próximos passos".to_string()];
        let md = join(&[a.into(), b.into()], &[0.0, 2700.0], &order, Some("Discussão"), "A reunião.");
        assert_eq!(
            md,
            "A reunião.\n\n\
             ## Comunicações\n- posse [1:20]\n- calendário [96:33]\n\n\
             ## Art for Pets\n- aprovado [40:11]\n\n\
             ## Subcomissão\n- ponto morto [81:05]\n\n\
             ## Publicidade em transportes\n- paisagem indoor [87:25]\n\n\
             ## Próximos passos\n- [ ] Mariana: enviar o relatório [38:02]\n- [ ] Thaline: passar o calendário [77:19]"
        );
        // Nothing said in any part: the section says so once.
        let empty = join(&["X.\n\n## Discussão\n- Nada registrado.".into()], &[0.0], &order, Some("Discussão"), "X.");
        assert_eq!(empty, "X.\n\n## Discussão\n- Nada registrado.\n\n## Próximos passos\n- Nada registrado.");
    }

    #[test]
    fn a_copied_m_is_taken_out_of_the_moments() {
        assert_eq!(fix_moments("- x [M:16:00] e [M:1:02:03, M:4:05]"), "- x [16:00] e [1:02:03, 4:05]");
        assert_eq!(fix_moments("- BM:10:20 e [16:00]"), "- BM:10:20 e [16:00]");
    }

    #[test]
    fn citations_are_read_in_every_form() {
        assert_eq!(citations("- x [1:05] e [2:00–2:30]"), vec![65.0, 120.0]);
        assert_eq!(citations("- x [1:02:03, 4:05]"), vec![3723.0, 245.0]);
        assert_eq!(citations("- [ ] tarefa sem momento"), Vec::<f64>::new());
        assert_eq!(citations("- item [a] [1:5]"), Vec::<f64>::new());
    }

    #[test]
    fn points_citing_moments_nobody_spoke_at_are_dropped() {
        let spoken = [10.0, 65.0, 300.0];
        let md = "Resumo [99:00] fica (não é um ponto).\n\n## Pontos\n- real [1:05]\n- inventado [45:00]\n  - detalhe do inventado [45:10]\n  - outro detalhe\n- meio certo [45:00, 5:00]\n- sem citação\n\n## Tarefas\n- [ ] Ana: inventada [80:00]";
        let (out, dropped) = drop_unsupported(md, &spoken);
        assert_eq!(dropped, 2);
        assert_eq!(out, "Resumo [99:00] fica (não é um ponto).\n\n## Pontos\n- real [1:05]\n- meio certo [45:00, 5:00]\n- sem citação\n\n## Tarefas");
    }

    #[test]
    fn short_summary_never_cuts_a_word() {
        let short = "Reunião curta sobre o orçamento.";
        assert_eq!(short_summary(short), short);

        let long = format!("{} Segunda frase que passa do limite e continua por bastante tempo {}", "a".repeat(150) + ".", "palavra ".repeat(30));
        assert_eq!(short_summary(&long), "a".repeat(150) + ".");

        let one = format!("Debate sobre eventos online e presenciais {}", "com muitos participantes ".repeat(20));
        let got = short_summary(&one);
        assert!(got.ends_with('…'));
        assert!(got.chars().count() <= 281);
        assert!(one.starts_with(got.trim_end_matches('…')));
        assert!(one[got.trim_end_matches('…').len()..].starts_with(' '));
    }
}
