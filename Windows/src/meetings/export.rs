//! A meeting as a document to hand to someone else: PDF, Word (.docx) or Markdown.
//!
//! The archive's own Markdown (`archive::render_meeting_markdown`) is made for the app and for
//! search tools: it opens with a YAML header. These are made to be read. All three come from one
//! [`Document`], so they always say the same thing.

pub mod docx;
pub mod html;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Local, Timelike};
use regex::{NoExpand, Regex};

use crate::captions::control::MEETING_SPEAKER as CAPTIONS_SPEAKER;
use crate::db::{ActionItem, MeetingRecord};

/// What goes in besides the ata, and who is writing.
#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    pub transcript: bool,
    /// The user's own notes and bookmarks.
    pub notes: bool,
    /// The user's name. The app calls them "Você", which to anyone else means the reader.
    pub user_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub title: String,
    /// "segunda-feira, 14 de dezembro de 2026, 13:58"
    pub when: String,
    pub duration: Option<String>,
    pub place: Option<String>,
    pub people: Vec<String>,
    pub parts: Vec<Part>,
    pub transcript: Vec<Turn>,
}

/// A titled section.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(String),
    Text(String),
    List(Vec<ListItem>),
    Tasks(Vec<Task>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    /// 0 is the outermost.
    pub level: usize,
    pub marker: Marker,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u32),
    Check(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub done: bool,
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub speaker: String,
    pub seconds: Option<f64>,
    pub text: String,
    pub translation: Option<String>,
}

/// A run of text with one look.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// A moment of the meeting, "12:05" (the text has no brackets).
    pub at: Option<f64>,
}

static CITATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s*\[\d{1,3}:\d{2}(?::\d{2})?(?:\s*[–—-]\s*\d{1,3}:\d{2}(?::\d{2})?)?\]").expect("citation regex")
});
static TURN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\*\*(.+?)\*\*\s*(?:\((\d+:\d{2}(?::\d{2})?)\))?\s*(?:<!--\s*(?:speaker:([^\s>]+))?.*?-->)?\s*$")
        .expect("turn regex")
});
static YOU: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bVocê\b").expect("you regex"));

impl Document {
    pub fn new(m: &MeetingRecord, options: &ExportOptions) -> Self {
        let me = options.user_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let transcript_md =
            m.refined_transcript_md.as_deref().filter(|t| !t.trim().is_empty()).or(m.transcript_md.as_deref());
        let turns = transcript_md.map(|t| turns(t, m, me)).unwrap_or_default();

        let ata = m.enhanced_notes.as_deref().filter(|n| !n.trim().is_empty()).or(m.summary.as_deref()).unwrap_or("");
        let mut ata = match me {
            Some(name) => YOU.replace_all(ata, NoExpand(name)).into_owned(),
            None => ata.to_string(),
        };
        // The moments point into the transcript: without it they lead nowhere.
        if !options.transcript {
            ata = CITATION.replace_all(&ata, "").into_owned();
        }
        let mut parts = parts(&ata, &m.title);

        let known: Vec<&str> = turns
            .iter()
            .map(|t| t.speaker.as_str())
            .chain(m.people.iter().filter_map(|p| p.name.as_deref()))
            .collect();
        let tasks: Vec<Task> = m.action_items.iter().map(|a| task(a, me, &known)).collect();
        place_tasks(&mut parts, &m.action_items, tasks, me);

        if options.notes {
            for (title, body) in [
                ("Anotações", m.user_notes.as_deref()),
                ("Anotações depois da reunião", m.post_meeting_notes.as_deref()),
            ] {
                let blocks = blocks(body.unwrap_or(""));
                if !blocks.is_empty() {
                    parts.push(Part { title: title.into(), blocks });
                }
            }
            if !m.bookmarks.is_empty() {
                let items = m
                    .bookmarks
                    .iter()
                    .map(|b| ListItem {
                        level: 0,
                        marker: Marker::Bullet,
                        text: format!("{} [{}]", b.label.trim(), clock(b.seconds)).trim().to_string(),
                    })
                    .collect();
                parts.push(Part { title: "Marcadores".into(), blocks: vec![Block::List(items)] });
            }
        }

        Self {
            title: Some(m.title.trim()).filter(|t| !t.is_empty()).unwrap_or("Reunião").to_string(),
            when: DateTime::parse_from_rfc3339(&m.started_at)
                .map(|d| long_date(&d.with_timezone(&Local)))
                .unwrap_or_else(|_| m.started_at.clone()),
            duration: duration(m.duration_seconds),
            place: m.app_name.clone().filter(|a| !a.trim().is_empty()),
            people: m
                .people
                .iter()
                .filter_map(|p| p.name.clone().filter(|n| !n.trim().is_empty()).or_else(|| p.email.clone()))
                .collect(),
            parts,
            transcript: if options.transcript { turns } else { Vec::new() },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.transcript.is_empty()
    }

    /// The header's lines: what each is, and what it says.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let mut out = vec![("Data", self.when.clone())];
        out.extend(self.duration.clone().map(|d| ("Duração", d)));
        out.extend(self.place.clone().map(|p| ("Onde", p)));
        if !self.people.is_empty() {
            out.push(("Participantes", self.people.join(", ")));
        }
        out
    }

    /// The turn being said at a moment, for the links from the ata to the transcript.
    pub fn turn_at(&self, seconds: f64) -> Option<usize> {
        let mut found = None;
        for (i, t) in self.transcript.iter().enumerate() {
            match t.seconds {
                Some(s) if s <= seconds + 0.5 => found = Some(i),
                Some(_) => break,
                None => {}
            }
        }
        found
    }
}

/// The user's name as the meeting's guest list has it, found by their e-mail.
pub fn name_among_guests(m: &MeetingRecord, own_emails: &[String]) -> Option<String> {
    m.people
        .iter()
        .find(|p| p.email.as_deref().is_some_and(|e| own_emails.iter().any(|o| o.trim().eq_ignore_ascii_case(e.trim()))))
        .and_then(|p| p.name.clone())
        .filter(|n| !n.trim().is_empty())
}

fn long_date(d: &DateTime<Local>) -> String {
    const DAYS: [&str; 7] =
        ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];
    const MONTHS: [&str; 12] = [
        "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro",
        "novembro", "dezembro",
    ];
    format!(
        "{}, {} de {} de {}, {:02}:{:02}",
        DAYS[d.weekday().num_days_from_monday() as usize],
        d.day(),
        MONTHS[d.month0() as usize],
        d.year(),
        d.hour(),
        d.minute()
    )
}

fn duration(seconds: f64) -> Option<String> {
    let minutes = (seconds / 60.0).round() as i64;
    match (minutes / 60, minutes % 60) {
        (0, 0) => None,
        (0, m) => Some(format!("{m} min")),
        (h, 0) => Some(format!("{h} h")),
        (h, m) => Some(format!("{h} h {m} min")),
    }
}

/// "0:40", "1:02:30".
pub fn clock(seconds: f64) -> String {
    let t = seconds.max(0.0) as u64;
    match t / 3600 {
        0 => format!("{}:{:02}", t / 60, t % 60),
        h => format!("{h}:{:02}:{:02}", t % 3600 / 60, t % 60),
    }
}

fn clock_seconds(text: &str) -> Option<f64> {
    let parts: Vec<u64> = text.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [m, s] if *s < 60 => Some((m * 60 + s) as f64),
        [h, m, s] if *m < 60 && *s < 60 => Some((h * 3600 + m * 60 + s) as f64),
        _ => None,
    }
}

/// "## Título" -> (2, "Título").
fn heading(line: &str) -> Option<(usize, String)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let text = line[hashes..].strip_prefix(' ')?.trim().trim_matches('*').trim();
    Some((hashes, text.to_string()))
}

/// The ata split at its main headings. What comes before the first one is "Ata".
fn parts(markdown: &str, meeting_title: &str) -> Vec<Part> {
    // A "# Título" that only repeats the meeting's own title is not a section.
    let repeats = |t: &str| t.to_lowercase() == meeting_title.trim().to_lowercase();
    let main = markdown.lines().filter_map(|l| heading(l.trim())).filter(|(_, t)| !repeats(t)).map(|(n, _)| n).min();

    let mut sections: Vec<(String, String)> = vec![("Ata".to_string(), String::new())];
    for line in markdown.lines() {
        match heading(line.trim()) {
            Some((_, t)) if repeats(&t) => {}
            Some((n, t)) if Some(n) == main => sections.push((t, String::new())),
            _ => {
                if let Some((_, body)) = sections.last_mut() {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    sections
        .into_iter()
        .map(|(title, body)| Part { title, blocks: blocks(&body) })
        .filter(|p| !p.blocks.is_empty())
        .collect()
}

/// Markdown lines as blocks: headings, lists (nested by indent) and text.
fn blocks(markdown: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut items: Vec<ListItem> = Vec::new();
    let mut indents: Vec<usize> = Vec::new();
    let mut blank = false;
    for raw in markdown.lines() {
        let line = raw.trim();
        // What the ata says of an empty section; without it, the section goes too.
        let nothing = line.trim_start_matches(['-', '*']).trim().trim_end_matches('.').eq_ignore_ascii_case("nada registrado");
        if line.is_empty() || nothing {
            blank = true;
            continue;
        }
        let after_blank = std::mem::take(&mut blank);
        if let Some((marker, text)) = list_item(line) {
            let indent: usize =
                raw.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 2 } else { 1 }).sum();
            // Another kind of list after a blank line is a list of its own.
            let other_kind =
                items.first().is_some_and(|i| std::mem::discriminant(&i.marker) != std::mem::discriminant(&marker));
            if after_blank && indent < 2 && other_kind {
                out.push(Block::List(std::mem::take(&mut items)));
                indents.clear();
            }
            while indents.len() > 1 && indents.last().is_some_and(|top| *top > indent) {
                indents.pop();
            }
            if indents.last().is_none_or(|top| indent >= top + 2) {
                indents.push(indent);
            }
            items.push(ListItem { level: (indents.len() - 1).min(3), marker, text: text.to_string() });
            continue;
        }
        // A line right under a point still belongs to it.
        if let Some(item) = items.last_mut().filter(|_| !after_blank && heading(line).is_none()) {
            item.text.push(' ');
            item.text.push_str(line);
            continue;
        }
        if !items.is_empty() {
            out.push(Block::List(std::mem::take(&mut items)));
            indents.clear();
        }
        if line.len() >= 3 && line.chars().all(|c| matches!(c, '-' | '*' | '_')) {
            continue;
        }
        out.push(match heading(line) {
            Some((_, t)) => Block::Heading(t),
            None => Block::Text(line.trim_start_matches("> ").to_string()),
        });
    }
    if !items.is_empty() {
        out.push(Block::List(items));
    }
    // A heading with nothing under it says nothing.
    let mut kept: Vec<Block> = Vec::with_capacity(out.len());
    for b in out.into_iter().rev() {
        let alone = matches!(b, Block::Heading(_)) && matches!(kept.last(), None | Some(Block::Heading(_)));
        if !alone {
            kept.push(b);
        }
    }
    kept.reverse();
    kept
}

fn list_item(line: &str) -> Option<(Marker, &str)> {
    if let Some(rest) = ["- ", "* ", "+ ", "• "].iter().find_map(|p| line.strip_prefix(p)) {
        let rest = rest.trim_start();
        for (mark, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if let Some(text) = rest.strip_prefix(mark) {
                return Some((Marker::Check(done), text.trim()));
            }
        }
        return Some((Marker::Bullet, rest));
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if (1..=3).contains(&digits) {
        let rest = line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") "))?;
        return Some((Marker::Number(line[..digits].parse().ok()?), rest.trim()));
    }
    None
}

fn task(a: &ActionItem, me: Option<&str>, known: &[&str]) -> Task {
    let mut text = CITATION.replace_all(a.text.trim(), "").trim().to_string();
    let mut owner = a.owner.clone().map(|o| o.trim().to_string()).filter(|o| !o.is_empty());
    // "Ana: enviar a proposta", when Ana is someone in the meeting.
    if owner.is_none() {
        if let Some((who, rest)) = text.clone().split_once(": ") {
            let who = who.trim_matches('*').trim();
            if who == "Você" || who.starts_with("Participante ") || known.iter().any(|k| k.eq_ignore_ascii_case(who)) {
                owner = Some(who.to_string());
                text = rest.trim().to_string();
            }
        }
    }
    let mut letters = text.chars();
    if let Some(first) = letters.next() {
        text = first.to_uppercase().chain(letters).collect();
    }
    Task {
        done: a.done,
        text,
        owner: owner.filter(|o| o.to_lowercase() != "não especificado").map(|o| match me {
            Some(name) if o == "Você" => name.to_string(),
            _ => o,
        }),
        due: a.due.clone().map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
    }
}

/// The ata usually lists the tasks too ("Próximos passos"). They show once, as a table, where the
/// ata had them; with no such list, in a section of their own.
fn place_tasks(parts: &mut Vec<Part>, items: &[ActionItem], tasks: Vec<Task>, me: Option<&str>) {
    if tasks.is_empty() {
        return;
    }
    let plain = |s: &str| {
        let s = CITATION.replace_all(s, "");
        let s = match me {
            Some(name) => YOU.replace_all(&s, NoExpand(name)).into_owned(),
            None => s.into_owned(),
        };
        s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>()
    };
    let known: Vec<(String, String)> = items
        .iter()
        .map(|a| (plain(&a.text), plain(&format!("{} {}", a.owner.as_deref().unwrap_or(""), a.text))))
        .collect();
    let is_task = |text: &str| {
        let line = plain(text);
        known
            .iter()
            .any(|(text, full)| line == *text || line == *full || (text.len() >= 12 && line.ends_with(text.as_str())))
    };
    let mut place = None;
    for (p, part) in parts.iter_mut().enumerate() {
        for (b, block) in part.blocks.iter_mut().enumerate() {
            if let Block::List(list) = block {
                let before = list.len();
                list.retain(|i| !(matches!(i.marker, Marker::Check(_)) && is_task(&i.text)));
                if list.len() != before && place.is_none() {
                    place = Some((p, b));
                }
            }
        }
    }
    match place {
        Some((p, b)) => parts[p].blocks.insert(b, Block::Tasks(tasks)),
        None => parts.push(Part { title: "Tarefas".into(), blocks: vec![Block::Tasks(tasks)] }),
    }
    for part in parts.iter_mut() {
        part.blocks.retain(|b| !matches!(b, Block::List(l) if l.is_empty()));
    }
    parts.retain(|p| !p.blocks.is_empty());
}

/// "**Ana** (0:12) <!-- speaker:remote-1 -->" blocks, with the names the user gave the voices and
/// each subtitle translation under the line it translates.
fn turns(markdown: &str, m: &MeetingRecord, me: Option<&str>) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    let mut open = false;
    for raw in markdown.lines() {
        let line = raw.trim();
        if line.is_empty() {
            // Imported text with no names: one turn per paragraph.
            open = open && out.last().is_some_and(|t| !t.speaker.is_empty());
            continue;
        }
        if let Some(head) = TURN.captures(line) {
            let label = head[1].trim();
            let alias = head
                .get(3)
                .and_then(|k| m.speaker_aliases.get(k.as_str()))
                .or_else(|| m.speaker_aliases.get(label));
            let speaker = match (alias, me) {
                (Some(alias), _) => alias.trim(),
                (None, Some(name)) if label == "Você" => name,
                _ => label,
            };
            out.push(Turn {
                speaker: speaker.to_string(),
                seconds: head.get(2).and_then(|t| clock_seconds(t.as_str())),
                text: String::new(),
                translation: None,
            });
            open = true;
            continue;
        }
        if out.is_empty() && heading(line).is_some() {
            continue;
        }
        if !open {
            out.push(Turn { speaker: String::new(), seconds: None, text: String::new(), translation: None });
            open = true;
        }
        if let Some(t) = out.last_mut() {
            if !t.text.is_empty() {
                t.text.push(' ');
            }
            t.text.push_str(line);
        }
    }
    out.retain(|t| !t.text.is_empty());
    if out.iter().all(|t| t.speaker == CAPTIONS_SPEAKER) {
        return out;
    }
    let add = |to: &mut Option<String>, text: String| match to {
        Some(t) => {
            t.push(' ');
            t.push_str(&text);
        }
        None => *to = Some(text),
    };
    let mut folded: Vec<Turn> = Vec::with_capacity(out.len());
    let mut early: Option<String> = None;
    for mut t in out {
        if t.speaker != CAPTIONS_SPEAKER {
            t.translation = early.take();
            folded.push(t);
        } else if let Some(said) = folded.last_mut() {
            add(&mut said.translation, t.text);
        } else {
            add(&mut early, t.text);
        }
    }
    folded
}

/// **bold**, *italic*, `code` and [12:05], the way the app draws them.
pub fn spans(text: &str) -> Vec<Span> {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\*\*([^*]+)\*\*|\*([^*\s](?:[^*]*[^*\s])?)\*|`([^`]+)`",
            r"|\[(\d{1,3}:\d{2}(?::\d{2})?)((?:\s*[–—-]\s*\d{1,3}:\d{2}(?::\d{2})?)?)\]",
        ))
        .expect("inline regex")
    });
    let plain = |s: &str| Span { text: s.to_string(), ..Default::default() };
    let mut out = Vec::new();
    let mut from = 0;
    for c in TOKEN.captures_iter(text) {
        let Some(whole) = c.get(0) else { continue };
        if whole.start() > from {
            out.push(plain(&text[from..whole.start()]));
        }
        from = whole.end();
        out.push(if let Some(t) = c.get(1) {
            Span { bold: true, ..plain(t.as_str()) }
        } else if let Some(t) = c.get(2) {
            Span { italic: true, ..plain(t.as_str()) }
        } else if let Some(t) = c.get(3) {
            Span { code: true, ..plain(t.as_str()) }
        } else {
            Span { at: clock_seconds(&c[4]), ..plain(&format!("{}{}", &c[4], &c[5])) }
        });
    }
    if from < text.len() {
        out.push(plain(&text[from..]));
    }
    out
}

/// For XML and HTML, without the control characters neither accepts.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && !matches!(c, '\t' | '\n') => {}
            c => out.push(c),
        }
    }
    out
}

/// The document as Markdown that reads well both raw and drawn (GitHub, Obsidian, Notion).
pub fn render_markdown(doc: &Document) -> String {
    let mut out = format!("# {}\n\n", doc.title);
    for (what, value) in doc.facts() {
        out.push_str(&format!("- **{what}:** {value}\n"));
    }
    for part in &doc.parts {
        out.push_str(&format!("\n## {}\n", part.title));
        for block in &part.blocks {
            out.push('\n');
            match block {
                Block::Heading(t) => out.push_str(&format!("### {t}\n")),
                Block::Text(t) => out.push_str(&format!("{t}\n")),
                Block::List(items) => {
                    // A nested item starts where its parent's text does.
                    let mut columns = [0usize; 5];
                    for i in items {
                        let (mark, width) = match i.marker {
                            Marker::Bullet => ("-".to_string(), 2),
                            Marker::Number(n) => (format!("{n}."), format!("{n}. ").len()),
                            Marker::Check(done) => (format!("- [{}]", if done { "x" } else { " " }), 2),
                        };
                        let column = columns[i.level];
                        columns[i.level + 1] = column + width;
                        out.push_str(&format!("{}{mark} {}\n", " ".repeat(column), i.text));
                    }
                }
                Block::Tasks(tasks) => {
                    for t in tasks {
                        let owner = t.owner.as_ref().map(|o| format!("**{o}:** ")).unwrap_or_default();
                        let due = t.due.as_ref().map(|d| format!(" _(prazo: {d})_")).unwrap_or_default();
                        out.push_str(&format!("- [{}] {owner}{}{due}\n", if t.done { "x" } else { " " }, t.text));
                    }
                }
            }
        }
    }
    if !doc.transcript.is_empty() {
        out.push_str("\n## Transcrição\n");
        for t in &doc.transcript {
            let head = match (t.speaker.is_empty(), t.seconds.map(clock)) {
                (true, None) => String::new(),
                (true, Some(at)) => format!("{at}\n\n"),
                (false, None) => format!("**{}**\n\n", t.speaker),
                (false, Some(at)) => format!("**{}** · {at}\n\n", t.speaker),
            };
            out.push_str(&format!("\n{head}{}\n", t.text));
            if let Some(translation) = &t.translation {
                out.push_str(&format!("\n> {translation}\n"));
            }
        }
    }
    out
}

/// A file name for the meeting: its title without the characters Windows refuses.
pub fn file_stem(m: &MeetingRecord) -> String {
    let clean: String = m
        .title
        .chars()
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { ' ' } else { c })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.chars().take(80).collect();
    let day = m.started_at.get(..10).unwrap_or_default();
    match (clean.trim().is_empty(), day.is_empty()) {
        (true, _) => format!("Reunião {day}").trim().to_string(),
        (false, true) => clean.trim().to_string(),
        (false, false) => format!("{} ({day})", clean.trim()),
    }
}

/// A made-up meeting with everything in it, for the tests and `examples/exportar_ata.rs`.
#[doc(hidden)]
pub fn sample() -> MeetingRecord {
    let tasks = [
        ("mandar o plano de testes revisado para a Lena", "Você", Some("sexta"), false),
        ("liberar o acesso ao sandbox do TMS", "Nik", None, true),
        ("confirmar quem aprova a entrada em produção", "Lena", None, false),
    ];
    serde_json::from_value(serde_json::json!({
        "id": "exemplo",
        "title": "Piloto de rastreamento & integração",
        "startedAt": "2026-12-14T16:58:00Z",
        "durationSeconds": 2460.0,
        "wordCount": 0,
        "appName": "Google Meet",
        "isRecurring": false,
        "enhancedNotes": concat!(
            "## Visão geral\n",
            "O piloto com **40 veículos** continua, mas a integração com o TMS precisa de um ambiente de testes ",
            "antes de ir para a produção [0:30].\n\n",
            "## Decisões\n",
            "- Testar a integração no *sandbox* antes de ligar os caminhões de verdade [0:30]\n",
            "- Manter o piloto com 40 veículos até janeiro [1:35]\n",
            "  - Só depois disso decidir a ampliação\n",
            "  - O custo por veículo não muda\n\n",
            "## Riscos\n### Produção\n",
            "1. Entrar no ar antes do teste da integração [2:20]\n",
            "2. Falta definir quem aprova\n\n",
            "## Próximos passos\n",
            "- [ ] **Você**: mandar o plano de testes revisado para a Lena [1:35]\n",
            "- [x] Nik: liberar o acesso ao sandbox do TMS [0:30]\n",
            "- [ ] Lena: confirmar quem aprova a entrada em produção [2:20]",
        ),
        "userNotes": "TMS = gargalo\nperguntar à Lena sobre a produção",
        "actionItems": tasks.map(|(text, owner, due, done)| serde_json::json!({
            "text": text, "owner": owner, "due": due, "done": done, "seconds": null,
        })),
        "bookmarks": [{ "label": "Prazo do sandbox", "seconds": 140.0 }],
        "people": [
            { "name": "Lena Ortiz", "email": "lena@nordfrete.de" },
            { "name": "Nik Weber", "email": "nik@nordfrete.de" },
            { "name": "Rafael Moura", "email": "rafael@vela.com.br" },
        ],
        "transcriptMd": concat!(
            "**Participante 1** (0:00) <!-- speaker:remote-1 -->\nOkay, let's start with where the pilot is stuck.\n\n",
            "**Legenda (português)** (0:02)\nCerto, vamos começar por onde o piloto está parado.\n\n",
            "**Você** (0:12) <!-- speaker:me -->\nA maior parte do atraso é a integração com o TMS de vocês.\n\n",
            "**Nik** (0:30) <!-- speaker:remote-2 -->\n",
            "Consigo abrir o sandbox até quinta, para testar sem os caminhões de verdade.\n\n",
            "**Você** (1:35) <!-- speaker:me -->\nÓtimo. Mando o plano de testes revisado para a Lena até sexta.\n\n",
            "**Participante 1** (2:20) <!-- speaker:remote-1 -->\n",
            "O risco é entrar no ar antes de a integração estar testada <de ponta a ponta>.",
        ),
        "speakerAliases": { "remote-1": "Lena" },
        "hasAudio": false,
        "pinned": false,
    }))
    .expect("the sample meeting")
}
