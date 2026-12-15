//! The document as the page the PDF is printed from (`ui::pdf`), also used to print on paper.
//! One file with everything in it: nothing is fetched, and no script runs.

use super::{Block, Document, ListItem, Marker, Task, clock, escape, spans};

/// The mark, small, in the footer: grey lines and the brand's red bars.
const LOGO: &str = concat!(
    "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='10.7' viewBox='0 0 72 77'%3E",
    "%3Cg fill='%235C5C5C'%3E%3Crect width='72' height='8' rx='4'/%3E%3Crect y='69' width='48' height='8' rx='4'/%3E%3C/g%3E",
    "%3Cg fill='%23E5484D'%3E%3Crect y='30.5' width='12' height='16' rx='6'/%3E%3Crect x='20' y='18.5' width='12' height='40' rx='6'/%3E",
    "%3Crect x='40' y='25.5' width='12' height='26' rx='6'/%3E%3Crect x='60' y='31.5' width='12' height='14' rx='6'/%3E%3C/g%3E%3C/svg%3E",
);

const CSS: &str = r#"
* { box-sizing: border-box; }
html { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
body { margin: 0; color: #1E1E1E; font: 10.5pt/1.55 "Segoe UI", system-ui, sans-serif; }
a { color: inherit; text-decoration: none; }
h1 { margin: 0 0 5mm; font-size: 21pt; line-height: 1.2; font-weight: 650; letter-spacing: -.01em; text-wrap: balance; }
.facts { display: grid; grid-template-columns: max-content 1fr; gap: 1mm 6mm; margin: 0 0 9mm; padding-bottom: 6mm; border-bottom: .3mm solid #DADADA; }
.facts dt { color: #5C5C5C; }
.facts dd { margin: 0; }
h2 { margin: 8mm 0 2.5mm; font-size: 13.5pt; line-height: 1.3; font-weight: 650; break-after: avoid; }
h3 { margin: 4.5mm 0 1.5mm; font-size: 11pt; line-height: 1.35; font-weight: 650; break-after: avoid; }
section:first-of-type h2, .said h2 { margin-top: 0; }
p { margin: 0 0 2.5mm; orphans: 3; widows: 3; }
ul, ol { margin: 0 0 3mm; padding-left: 5.5mm; }
li { margin: 0 0 1.2mm; padding-left: .8mm; break-inside: avoid; }
li::marker { color: #5C5C5C; }
li > ul, li > ol { margin: 1.2mm 0 0; }
li.check { list-style: none; margin-left: -5.5mm; padding-left: 5.5mm; position: relative; }
code { font: .92em Consolas, monospace; }
.at { color: #5C5C5C; font-size: .82em; font-variant-numeric: tabular-nums; white-space: nowrap; }
.box { display: inline-block; width: 3.4mm; height: 3.4mm; border: .3mm solid #8A8A8A; border-radius: .7mm; vertical-align: -.5mm; }
.box svg { display: block; width: 100%; height: 100%; }
.box.done { border-color: #1E1E1E; background: #1E1E1E; }
li.check > .box { position: absolute; left: 0; top: 1.1mm; }
table { width: 100%; margin: 0 0 3mm; border-collapse: collapse; }
thead { display: table-header-group; }
th { padding: 0 4mm 1.6mm 0; border-bottom: .3mm solid #1E1E1E; text-align: left; font-size: 9pt; font-weight: 600; }
td { padding: 2mm 4mm 2mm 0; border-bottom: .2mm solid #DADADA; vertical-align: top; }
th:last-child, td:last-child { padding-right: 0; }
tr { break-inside: avoid; }
.c-box { width: 7mm; }
.c-who, .c-due { white-space: nowrap; }
.said { break-before: page; }
.turn { display: grid; grid-template-columns: 15mm 1fr; margin: 0 0 3.5mm; }
.turn > .at { padding-top: .45mm; font-size: 8.5pt; }
.turn b { display: block; font-weight: 650; break-after: avoid; }
.turn p { margin: 0; }
.turn .pt { margin-top: 1mm; color: #5C5C5C; font-style: italic; }
"#;

/// A CSS string: nothing in it can end the string, the rule or the style element.
fn css_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        if c.is_alphanumeric() || matches!(c, ' ' | '.' | ',' | '-' | '(' | ')') {
            out.push(c);
        } else if !c.is_control() {
            out.push_str(&format!("\\{:x} ", c as u32));
        }
    }
    out.push('"');
    out
}

pub fn render(doc: &Document) -> String {
    let mut body = format!("<h1>{}</h1><dl class=\"facts\">", escape(&doc.title));
    for (what, value) in doc.facts() {
        body.push_str(&format!("<dt>{what}</dt><dd>{}</dd>", escape(&value)));
    }
    body.push_str("</dl>");
    for part in &doc.parts {
        body.push_str(&format!("<section><h2>{}</h2>", inline(doc, &part.title)));
        for block in &part.blocks {
            match block {
                Block::Heading(t) => body.push_str(&format!("<h3>{}</h3>", inline(doc, t))),
                Block::Text(t) => body.push_str(&format!("<p>{}</p>", inline(doc, t))),
                Block::List(items) => list(doc, items, &mut body),
                Block::Tasks(tasks) => table(tasks, &mut body),
            }
        }
        body.push_str("</section>");
    }
    if !doc.transcript.is_empty() {
        // With no ata before it, the transcript starts on the first page.
        let class = if doc.parts.is_empty() { "" } else { " class=\"said\"" };
        body.push_str(&format!("<section{class}><h2>Transcrição</h2>"));
        for (i, t) in doc.transcript.iter().enumerate() {
            let at = t.seconds.map(clock).unwrap_or_default();
            let speaker = if t.speaker.is_empty() { String::new() } else { format!("<b>{}</b>", escape(&t.speaker)) };
            let translation =
                t.translation.as_ref().map(|t| format!("<p class=\"pt\">{}</p>", escape(t))).unwrap_or_default();
            body.push_str(&format!(
                "<div class=\"turn\" id=\"t{i}\"><span class=\"at\">{at}</span><div>{speaker}<p>{}</p>{translation}</div></div>",
                escape(&t.text)
            ));
        }
        body.push_str("</section>");
    }

    let mut footer: String = doc.title.chars().take(70).collect();
    if footer.len() < doc.title.len() {
        footer.push_str("...");
    }
    let small = "color: #5C5C5C; font: 8pt \"Segoe UI\", sans-serif; vertical-align: top; padding-top: 5mm; white-space: pre;";
    let page = format!(
        "@page {{ size: A4; margin: 18mm 20mm 20mm; @bottom-left {{ content: url(\"{LOGO}\") {}; {small} }} \
         @bottom-right {{ content: counter(page) \" de \" counter(pages); {small} }} }}",
        css_string(&format!("   {footer}"))
    );
    format!(
        "<!doctype html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\
         <title>{}</title><style>{page}{CSS}</style></head><body>{body}</body></html>",
        escape(&doc.title)
    )
}

fn inline(doc: &Document, text: &str) -> String {
    spans(text)
        .into_iter()
        .map(|s| {
            let t = escape(&s.text);
            match (s.at.map(|at| doc.turn_at(at)), s.bold, s.italic, s.code) {
                (Some(Some(turn)), ..) => format!("<a class=\"at\" href=\"#t{turn}\">{t}</a>"),
                (Some(None), ..) => format!("<span class=\"at\">{t}</span>"),
                (_, true, ..) => format!("<b>{t}</b>"),
                (_, _, true, _) => format!("<i>{t}</i>"),
                (_, _, _, true) => format!("<code>{t}</code>"),
                _ => t,
            }
        })
        .collect()
}

fn check_box(done: bool) -> &'static str {
    if done {
        concat!(
            r##"<span class="box done" role="img" aria-label="Feito"><svg viewBox="0 0 12 12" fill="none" stroke="#fff" "##,
            r##"stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m3 6.2 2 2 4-4.4"/></svg></span>"##,
        )
    } else {
        r#"<span class="box" role="img" aria-label="A fazer"></span>"#
    }
}

/// Nested lists: each deeper level sits inside the item before it.
fn list(doc: &Document, items: &[ListItem], out: &mut String) {
    let tag = |m: Marker| if matches!(m, Marker::Number(_)) { "ol" } else { "ul" };
    let mut open: Vec<&'static str> = Vec::new();
    for item in items {
        while open.len() > item.level + 1 {
            out.push_str(&format!("</li></{}>", open.pop().unwrap_or("ul")));
        }
        if open.len() == item.level + 1 {
            out.push_str("</li>");
            // A change of kind at the same level starts another list.
            if open.last().is_some_and(|t| *t != tag(item.marker)) {
                out.push_str(&format!("</{}>", open.pop().unwrap_or("ul")));
            }
        }
        while open.len() < item.level + 1 {
            let tag = tag(item.marker);
            let start = match item.marker {
                Marker::Number(n) if n != 1 => format!(" start=\"{n}\""),
                _ => String::new(),
            };
            out.push_str(&format!("<{tag}{start}>"));
            open.push(tag);
        }
        match item.marker {
            Marker::Check(done) => out.push_str(&format!("<li class=\"check\">{}", check_box(done))),
            _ => out.push_str("<li>"),
        }
        out.push_str(&inline(doc, &item.text));
    }
    while let Some(tag) = open.pop() {
        out.push_str(&format!("</li></{tag}>"));
    }
}

/// Who and when only show when some task has them.
fn table(tasks: &[Task], out: &mut String) {
    let who = tasks.iter().any(|t| t.owner.is_some());
    let due = tasks.iter().any(|t| t.due.is_some());
    out.push_str("<table><thead><tr><th class=\"c-box\"></th><th>Tarefa</th>");
    if who {
        out.push_str("<th class=\"c-who\">Responsável</th>");
    }
    if due {
        out.push_str("<th class=\"c-due\">Prazo</th>");
    }
    out.push_str("</tr></thead><tbody>");
    for t in tasks {
        out.push_str(&format!("<tr><td class=\"c-box\">{}</td><td>{}</td>", check_box(t.done), escape(&t.text)));
        for (shown, class, value) in [(who, "c-who", &t.owner), (due, "c-due", &t.due)] {
            if shown {
                out.push_str(&format!("<td class=\"{class}\">{}</td>", escape(value.as_deref().unwrap_or(""))));
            }
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table>");
}
