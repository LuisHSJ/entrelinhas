//! The document as a Word file: real styles, lists, a table and links, so it can be edited as if it
//! had been written in Word.

use std::io::Write;

use super::{Block, Document, ListItem, Marker, Task, clock, escape, spans};

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
/// The text's width on an A4 page with these margins, in twentieths of a point.
const TEXT_WIDTH: u32 = 9638;

const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#;
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;
const DOC_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/><Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/></Relationships>"#;
/// Today's Word, not the compatibility mode it opens files without this in.
const SETTINGS: &str = r#"<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat>"#;

/// Word's own style ids, so its navigation pane, table of contents and themes work.
fn styles() -> String {
    let style = |id: &str, name: &str, ppr: &str, rpr: &str| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"{id}\"><w:name w:val=\"{name}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:next w:val=\"Normal\"/><w:qFormat/><w:pPr>{ppr}</w:pPr><w:rPr>{rpr}</w:rPr></w:style>"
        )
    };
    let mut out = format!(
        "{XML}<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\" \
         w:eastAsia=\"Calibri\" w:cs=\"Calibri\"/><w:color w:val=\"1E1E1E\"/><w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/>\
         <w:lang w:val=\"pt-BR\"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after=\"120\" w:line=\"271\" \
         w:lineRule=\"auto\"/></w:pPr></w:pPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <w:style w:type=\"table\" w:default=\"1\" w:styleId=\"TableNormal\"><w:name w:val=\"Normal Table\"/><w:tblPr>\
         <w:tblInd w:w=\"0\" w:type=\"dxa\"/><w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" \
         w:type=\"dxa\"/></w:tblCellMar></w:tblPr></w:style>"
    );
    for (id, name, ppr, rpr) in [
        ("Title", "Title", "<w:keepNext/><w:spacing w:after=\"160\" w:line=\"240\" w:lineRule=\"auto\"/>", "<w:b/><w:sz w:val=\"44\"/>"),
        (
            "Heading1",
            "heading 1",
            "<w:keepNext/><w:spacing w:before=\"360\" w:after=\"100\"/><w:outlineLvl w:val=\"0\"/>",
            "<w:b/><w:sz w:val=\"28\"/>",
        ),
        (
            "Heading2",
            "heading 2",
            "<w:keepNext/><w:spacing w:before=\"200\" w:after=\"60\"/><w:outlineLvl w:val=\"1\"/>",
            "<w:b/><w:sz w:val=\"23\"/>",
        ),
        ("ListParagraph", "List Paragraph", "<w:spacing w:after=\"60\"/>", ""),
        ("Dados", "Dados da reunião", "<w:tabs><w:tab w:val=\"left\" w:pos=\"1560\"/></w:tabs><w:spacing w:after=\"30\"/><w:ind w:left=\"1560\" w:hanging=\"1560\"/>", ""),
        ("Fala", "Fala", "<w:keepNext/><w:spacing w:before=\"140\" w:after=\"0\"/>", "<w:b/>"),
        ("Celula", "Célula", "<w:spacing w:before=\"60\" w:after=\"60\" w:line=\"252\" w:lineRule=\"auto\"/>", ""),
        ("Footer", "footer", "<w:tabs><w:tab w:val=\"right\" w:pos=\"9638\"/></w:tabs><w:spacing w:after=\"0\"/>", "<w:color w:val=\"5C5C5C\"/><w:sz w:val=\"17\"/>"),
    ] {
        out.push_str(&style(id, name, ppr, rpr));
    }
    out.push_str("</w:styles>");
    out
}

/// Bullets (1) and one numbered list per list in the text, each counting from its own start.
fn numbering(starts: &[u32]) -> String {
    let level = |i: usize, format: &str, text: &str| {
        let left = 340 * (i + 1);
        format!(
            "<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/>\
             <w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"340\"/></w:pPr>\
             <w:rPr><w:color w:val=\"5C5C5C\"/></w:rPr></w:lvl>"
        )
    };
    let bullets: String = ["•", "–", "•", "–"].iter().enumerate().map(|(i, t)| level(i, "bullet", t)).collect();
    let numbers: String = (0..4).map(|i| level(i, "decimal", &format!("%{}.", i + 1))).collect();
    let mut out = format!(
        "{XML}<w:numbering {W}><w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{bullets}\
         </w:abstractNum><w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{numbers}\
         </w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>"
    );
    for (i, start) in starts.iter().enumerate() {
        let overrides: String = (0..4)
            .map(|l| {
                let start = if l == 0 { *start } else { 1 };
                format!("<w:lvlOverride w:ilvl=\"{l}\"><w:startOverride w:val=\"{start}\"/></w:lvlOverride>")
            })
            .collect();
        out.push_str(&format!("<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"1\"/>{overrides}</w:num>", i + 2));
    }
    out.push_str("</w:numbering>");
    out
}

fn run(text: &str, props: &str) -> String {
    format!("<w:r><w:rPr>{props}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", escape(text))
}

const QUIET: &str = "<w:color w:val=\"5C5C5C\"/><w:sz w:val=\"18\"/>";

fn runs(doc: &Document, text: &str) -> String {
    spans(text)
        .into_iter()
        .map(|s| match s.at.map(|at| doc.turn_at(at)) {
            Some(Some(turn)) => {
                format!("<w:hyperlink w:anchor=\"t{turn}\" w:history=\"1\">{}</w:hyperlink>", run(&s.text, QUIET))
            }
            Some(None) => run(&s.text, QUIET),
            None => {
                let font = if s.code { "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/>" } else { "" };
                let bold = if s.bold { "<w:b/>" } else { "" };
                let italic = if s.italic { "<w:i/>" } else { "" };
                run(&s.text, &format!("{font}{bold}{italic}"))
            }
        })
        .collect()
}

fn paragraph(style: &str, props: &str, content: &str) -> String {
    format!("<w:p><w:pPr><w:pStyle w:val=\"{style}\"/>{props}</w:pPr>{content}</w:p>")
}

fn list(doc: &Document, items: &[ListItem], starts: &mut Vec<u32>) -> String {
    let mut out = String::new();
    let mut numbered: Option<usize> = None;
    for i in items {
        let (props, text) = match i.marker {
            Marker::Check(done) => {
                let left = 340 * (i.level + 1);
                (
                    format!("<w:ind w:left=\"{left}\" w:hanging=\"340\"/>"),
                    format!("{}<w:r><w:tab/></w:r>{}", tick(done), runs(doc, &i.text)),
                )
            }
            Marker::Bullet => (format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"1\"/></w:numPr>", i.level), runs(doc, &i.text)),
            Marker::Number(n) => {
                let id = *numbered.get_or_insert_with(|| {
                    starts.push(n);
                    starts.len() + 1
                });
                (format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{id}\"/></w:numPr>", i.level), runs(doc, &i.text))
            }
        };
        out.push_str(&paragraph("ListParagraph", &props, &text));
    }
    out
}

/// Segoe UI Symbol has both boxes; Calibri has neither.
fn tick(done: bool) -> String {
    run(if done { "☑" } else { "☐" }, "<w:rFonts w:ascii=\"Segoe UI Symbol\" w:hAnsi=\"Segoe UI Symbol\" w:eastAsia=\"Segoe UI Symbol\"/>")
}

/// Who and when only show when some task has them.
fn table(tasks: &[Task]) -> String {
    let who = tasks.iter().any(|t| t.owner.is_some());
    let due = tasks.iter().any(|t| t.due.is_some());
    let (box_w, who_w, due_w) = (420, if who { 2300 } else { 0 }, if due { 1700 } else { 0 });
    let mut columns = vec![(box_w, ""), (TEXT_WIDTH - box_w - who_w - due_w, "Tarefa")];
    if who {
        columns.push((who_w, "Responsável"));
    }
    if due {
        columns.push((due_w, "Prazo"));
    }
    let cell = |width: u32, line: &str, content: String| {
        format!(
            "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/><w:tcBorders><w:bottom w:val=\"single\" {line}/></w:tcBorders>\
             <w:tcMar><w:right w:w=\"160\" w:type=\"dxa\"/></w:tcMar></w:tcPr>{}</w:tc>",
            paragraph("Celula", "", &content)
        )
    };
    let grid: String = columns.iter().map(|(w, _)| format!("<w:gridCol w:w=\"{w}\"/>")).collect();
    let mut out = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{TEXT_WIDTH}\" w:type=\"dxa\"/><w:tblInd w:w=\"0\" w:type=\"dxa\"/>\
         <w:tblLayout w:type=\"fixed\"/><w:tblCellMar><w:left w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/>\
         </w:tblCellMar></w:tblPr>\
         <w:tblGrid>{grid}</w:tblGrid><w:tr><w:trPr><w:cantSplit/><w:tblHeader/></w:trPr>"
    );
    for (w, title) in &columns {
        out.push_str(&cell(*w, "w:sz=\"8\" w:color=\"1E1E1E\"", run(title, "<w:b/><w:sz w:val=\"19\"/>")));
    }
    out.push_str("</w:tr>");
    for t in tasks {
        let mut values = vec![tick(t.done), run(&t.text, "")];
        if who {
            values.push(run(t.owner.as_deref().unwrap_or(""), ""));
        }
        if due {
            values.push(run(t.due.as_deref().unwrap_or(""), ""));
        }
        out.push_str("<w:tr><w:trPr><w:cantSplit/></w:trPr>");
        for ((w, _), value) in columns.iter().zip(values) {
            out.push_str(&cell(*w, "w:sz=\"4\" w:color=\"DADADA\"", value));
        }
        out.push_str("</w:tr>");
    }
    // Word needs a paragraph after a table; a small one is the space under it.
    out.push_str("</w:tbl><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"120\" w:lineRule=\"exact\"/></w:pPr></w:p>");
    out
}

fn document(doc: &Document, starts: &mut Vec<u32>) -> String {
    let mut body = paragraph("Title", "", &run(&doc.title, ""));
    let facts = doc.facts();
    for (i, (what, value)) in facts.iter().enumerate() {
        // The line under the header.
        let line = if i + 1 == facts.len() {
            "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"10\" w:color=\"DADADA\"/></w:pBdr>"
        } else {
            ""
        };
        let content = format!("{}<w:r><w:tab/></w:r>{}", run(what, "<w:color w:val=\"5C5C5C\"/>"), run(value, ""));
        body.push_str(&paragraph("Dados", line, &content));
    }
    for part in &doc.parts {
        body.push_str(&paragraph("Heading1", "", &runs(doc, &part.title)));
        for block in &part.blocks {
            body.push_str(&match block {
                Block::Heading(t) => paragraph("Heading2", "", &runs(doc, t)),
                Block::Text(t) => paragraph("Normal", "", &runs(doc, t)),
                Block::List(items) => list(doc, items, starts),
                Block::Tasks(tasks) => table(tasks),
            });
        }
    }
    if !doc.transcript.is_empty() {
        let new_page = if doc.parts.is_empty() { "" } else { "<w:pageBreakBefore/>" };
        body.push_str(&paragraph("Heading1", new_page, &run("Transcrição", "")));
        for (i, t) in doc.transcript.iter().enumerate() {
            let mark = format!("<w:bookmarkStart w:id=\"{i}\" w:name=\"t{i}\"/><w:bookmarkEnd w:id=\"{i}\"/>");
            let at = t.seconds.map(clock).unwrap_or_default();
            let mut text = run(&t.text, "");
            if t.speaker.is_empty() && at.is_empty() {
                text = format!("{mark}{text}");
            } else {
                let gap = if t.speaker.is_empty() { "" } else { "   " };
                let when = run(&format!("{gap}{at}"), &format!("<w:b w:val=\"0\"/>{QUIET}"));
                body.push_str(&paragraph("Fala", "", &format!("{mark}{}{when}", run(&t.speaker, ""))));
            }
            body.push_str(&paragraph("Normal", "<w:spacing w:after=\"60\"/>", &text));
            if let Some(translation) = &t.translation {
                body.push_str(&paragraph("Normal", "<w:spacing w:after=\"60\"/>", &run(translation, "<w:i/><w:color w:val=\"5C5C5C\"/>")));
            }
        }
    }
    format!(
        "{XML}<w:document {W} xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body>{body}\
         <w:sectPr><w:footerReference w:type=\"default\" r:id=\"rId3\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"624\" w:footer=\"567\" \
         w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    )
}

fn footer(doc: &Document) -> String {
    let field = |name: &str| format!("<w:fldSimple w:instr=\" {name} \"><w:r><w:t>1</w:t></w:r></w:fldSimple>");
    let title: String = doc.title.chars().take(70).collect();
    let dots = if title.len() < doc.title.len() { "…" } else { "" };
    let content = format!(
        "{}<w:r><w:tab/></w:r>{}{}{}",
        run(&format!("{title}{dots}"), ""),
        field("PAGE"),
        run(" de ", ""),
        field("NUMPAGES")
    );
    format!("{XML}<w:ftr {W}>{}</w:ftr>", paragraph("Footer", "", &content))
}

pub fn render(doc: &Document) -> anyhow::Result<Vec<u8>> {
    let mut starts = Vec::new();
    let body = document(doc, &mut starts);
    let core = format!(
        "{XML}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:language>pt-BR</dc:language></cp:coreProperties>",
        escape(&doc.title)
    );
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, content) in [
        ("[Content_Types].xml", format!("{XML}{CONTENT_TYPES}")),
        ("_rels/.rels", format!("{XML}{RELS}")),
        ("word/_rels/document.xml.rels", format!("{XML}{DOC_RELS}")),
        ("word/styles.xml", styles()),
        ("word/numbering.xml", numbering(&starts)),
        ("word/settings.xml", format!("{XML}<w:settings {W}>{SETTINGS}</w:settings>")),
        ("word/footer1.xml", footer(doc)),
        ("docProps/core.xml", core),
        ("word/document.xml", body),
    ] {
        zip.start_file(name, opts)?;
        zip.write_all(content.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}
