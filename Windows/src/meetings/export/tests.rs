use std::io::Read;

use super::*;

fn doc(transcript: bool, notes: bool) -> Document {
    Document::new(&sample(), &ExportOptions { transcript, notes, user_name: Some("Rafael".into()) })
}

fn titles(d: &Document) -> Vec<&str> {
    d.parts.iter().map(|p| p.title.as_str()).collect()
}

#[test]
fn the_ata_alone_leaves_out_what_is_private_and_lists_tasks_once() {
    let d = doc(false, false);
    assert_eq!(titles(&d), ["Visão geral", "Decisões", "Riscos", "Próximos passos"]);
    let md = render_markdown(&d);
    assert!(!md.contains("gargalo") && !md.contains("Transcrição") && !md.contains("Marcadores"), "{md}");
    assert!(!md.contains("[0:30]") && md.contains("para a produção.\n"), "{md}");
    assert_eq!(md.matches("plano de testes revisado").count(), 1, "{md}");
    assert!(md.contains("- [ ] **Rafael:** Mandar o plano de testes revisado para a Lena _(prazo: sexta)_\n"), "{md}");
    assert!(md.contains("- [x] **Nik:** Liberar o acesso"), "{md}");
    assert!(md.contains("até janeiro\n  - Só depois"), "{md}");
    assert!(md.contains("- **Duração:** 41 min\n- **Onde:** Google Meet\n- **Participantes:** Lena Ortiz, "), "{md}");
}

#[test]
fn the_transcript_uses_real_names_and_folds_translations() {
    let d = doc(true, true);
    let first = &d.transcript[0];
    assert_eq!((first.speaker.as_str(), first.seconds), ("Lena", Some(0.0)));
    assert_eq!(first.translation.as_deref(), Some("Certo, vamos começar por onde o piloto está parado."));
    assert_eq!(d.transcript[1].speaker, "Rafael");
    assert_eq!(d.transcript.len(), 5);
    assert_eq!((d.turn_at(100.0), d.turn_at(0.0)), (Some(3), Some(0)));
    let md = render_markdown(&d);
    assert!(!md.contains("<!--") && !md.contains("Participante 1"), "{md}");
    assert!(md.contains("[0:30]") && md.contains("gargalo") && md.contains("- Prazo do sandbox [2:20]"), "{md}");
    assert!(md.contains("**Lena** · 0:00\n\nOkay, let's"), "{md}");
}

#[test]
fn the_users_name_comes_from_the_guest_list_or_stays_as_the_app_says_it() {
    let m = sample();
    assert_eq!(name_among_guests(&m, &["RAFAEL@vela.com.br".into()]).as_deref(), Some("Rafael Moura"));
    assert_eq!(name_among_guests(&m, &["outro@vela.com.br".into()]), None);
    let d = Document::new(&m, &ExportOptions { transcript: true, ..Default::default() });
    assert_eq!(d.transcript[1].speaker, "Você");
}

#[test]
fn tasks_the_ata_does_not_list_get_a_section_and_other_boxes_stay() {
    let mut m = sample();
    m.enhanced_notes = Some("Só um texto corrido.\n\n- [ ] caixinha que não é tarefa".into());
    m.action_items.truncate(1);
    let d = Document::new(&m, &ExportOptions::default());
    assert_eq!(titles(&d), ["Ata", "Tarefas"]);
    assert!(render_markdown(&d).contains("- [ ] caixinha que não é tarefa"));
}

#[test]
fn a_meeting_with_only_a_transcript_is_empty_unless_it_is_included() {
    let mut m = sample();
    m.enhanced_notes = None;
    m.action_items.clear();
    assert!(Document::new(&m, &ExportOptions::default()).is_empty());
    assert!(!Document::new(&m, &ExportOptions { transcript: true, ..Default::default() }).is_empty());
}

#[test]
fn inline_marks_and_moments() {
    let s = spans("a **b** *c* `d` [1:02:30] 2 * 3 * 4");
    assert!(s[1].bold && s[3].italic && s[5].code);
    assert_eq!((s[7].text.as_str(), s[7].at), ("1:02:30", Some(3750.0)));
    assert_eq!(s[8].text, " 2 * 3 * 4");
    assert_eq!(spans("[1:05–1:20]")[0].text, "1:05–1:20");
}

#[test]
fn a_title_repeated_by_the_ata_and_empty_headings_are_dropped() {
    let p = parts("# Reunião X\n\n### Temas\n- a\n\n### Vazio\n", "Reunião X");
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].title, "Temas");
}

#[test]
fn sections_with_nothing_recorded_are_left_out() {
    let p = parts("Resumo.\n\n## Decisões\n- Nada registrado.\n\n## Próximos passos\nNada registrado.\n\n## Temas\n- a", "X");
    assert_eq!(p.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Ata", "Temas"]);
}

#[test]
fn a_line_right_under_a_point_stays_in_it() {
    let p = parts("## Perguntas\n- **Ana:** Quando?\n**Nik:** Em março.\n- b\n\nFim.", "X");
    let Block::List(items) = &p[0].blocks[0] else { panic!("{p:?}") };
    assert_eq!(items[0].text, "**Ana:** Quando? **Nik:** Em março.");
    assert_eq!((items.len(), &p[0].blocks[1]), (2, &Block::Text("Fim.".into())));
}

#[test]
fn imported_text_with_no_names_is_one_turn_per_paragraph() {
    let t = turns("## Transcrição\n\nPrimeiro\nainda o primeiro\n\nSegundo", &sample(), None);
    assert_eq!(t.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Primeiro ainda o primeiro", "Segundo"]);
}

#[test]
fn the_page_escapes_text_and_links_moments_only_with_a_transcript() {
    let page = html::render(&doc(true, false));
    assert!(page.contains("<title>Piloto de rastreamento &amp; integração</title>"));
    assert!(page.contains("&lt;de ponta a ponta&gt;") && !page.contains("<de ponta"));
    assert!(page.contains("<a class=\"at\" href=\"#t2\">0:30</a>"), "{page}");
    assert!(page.contains("id=\"t2\""));
    assert!(page.contains("40 veículos até janeiro"));
    assert!(!html::render(&doc(false, false)).contains("class=\"at\" href"));
}

#[test]
fn nothing_in_the_title_gets_out_of_the_page_footer() {
    let mut m = sample();
    m.title = "Fim\"; } </style><script>alert(1)</script>\\".into();
    let page = html::render(&Document::new(&m, &ExportOptions::default()));
    assert!(!page.contains("<script") && page.matches("</style>").count() == 1, "{page}");
}

#[test]
fn the_word_file_has_its_parts_and_every_link_has_a_target() {
    let bytes = docx::render(&doc(true, true)).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut read = |name: &str| {
        let mut s = String::new();
        zip.by_name(name).unwrap_or_else(|_| panic!("{name}")).read_to_string(&mut s).unwrap();
        s
    };
    for name in [
        "[Content_Types].xml", "_rels/.rels", "word/_rels/document.xml.rels", "word/styles.xml", "word/numbering.xml",
        "word/settings.xml", "word/footer1.xml", "docProps/core.xml",
    ] {
        assert!(!read(name).is_empty(), "{name}");
    }
    let body = read("word/document.xml");
    assert!(body.contains("&lt;de ponta a ponta&gt;"));
    let mut links = 0;
    for link in body.split("w:anchor=\"").skip(1) {
        let target = link.split('"').next().unwrap();
        assert!(body.contains(&format!("w:name=\"{target}\"")), "{target}");
        links += 1;
    }
    assert!(links >= 4, "{links}");
}
