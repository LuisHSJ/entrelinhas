//! What the Entrelinhas' own AI (a small model, see `ai::local`) needs on top of the usual notes,
//! as measured on four long recordings:
//! - A first step finds who each "Participante N" is, reading the whole transcript ("com a palavra
//!   o deputado X", "Maria, pode falar"). Written into the transcript before the notes are asked
//!   for, the names reach the notes; left to the notes step, a small model drops them. Given only
//!   excerpts it named people worse, so it reads everything.
//! - A filter keeps a task only when a line near its time says it and someone there takes it on.
//!   Without it the small models turned advice and topics into tasks (up to 13 in one meeting);
//!   with it none was invented, and every real task Claude found in the same meetings stayed.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;

use super::long_notes::{citations, entry, fix_moments};
use super::synthesizer::MeetingTranscriptLine;

pub const WHO_SYSTEM: &str = "Você descobre quem é quem numa transcrição de reunião. A transcrição separa as vozes como \
\"Participante N\" (a separação pela voz pode errar). Para cada Participante, diga o nome e o \
papel SÓ quando a transcrição deixar claro: a pessoa se apresenta, alguém a chama pelo nome \
logo antes de ela falar (\"com a palavra o deputado X\", \"Maria, pode falar\"), ou ela \
responde quando é chamada. Não chute: quem não der para saber fica de fora. O papel é curto \
(\"presidente da comissão\", \"apresentadora\"), na língua da reunião ou em português.\n\
Responda só com JSON, assim: {\"Participante 1\": {\"nome\": \"...\", \"papel\": \"...\"}}";

/// Added to the notes prompt for the small models: what they got wrong without it.
pub const LOCAL_RULES: &str = "\n\nRegras extras, obrigatórias:\n\
- Só entram tarefas que alguém disse claramente que vai fazer. Se ninguém combinou nada, a seção \
fica com \"Nada registrado.\" Nunca transforme o assunto da conversa em tarefa.\n\
- Toda tarefa tem dono: `- [ ] Nome: tarefa [M:SS]`, citando o momento em que a pessoa disse que \
ia fazer. Se não dá para dizer quem vai fazer, não é tarefa: deixe de fora.\n\
- Quando a lista de pessoas der o nome e o papel de alguém, use-os.\n\
- Não acrescente opiniões, sentimentos, intenções ou detalhes que ninguém disse.\n\
- Se um trecho não faz parte da conversa (um anúncio, uma vinheta), diga o que ele é em vez de \
tratá-lo como fala de um participante.\n\
- Escreva em português do Brasil natural: traduza as palavras comuns (\"vila\", não \"village\") \
e confira o gênero das palavras.";

/// Facts first: one request per part lists every fact of the transcript, and the notes are written
/// from that list alone, not from the transcript. Papers on small models (FRAME, Kirstein et al.
/// 2025) measured far fewer omissions this way, and so did we: over 13 recordings the 12B's notes
/// went from 73% to 86% of the points that matter, for about twice the time. Not for the E4B yet:
/// its notes came out too long. `ENTRELINHAS_ATA_FATOS` (1 or 0) overrides it, for evaluations.
pub fn facts_first(model_id: &str) -> bool {
    match crate::paths::dev_env("ENTRELINHAS_ATA_FATOS").as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => model_id == "12b",
    }
}

pub const FACTS_SYSTEM: &str = "Você lê um trecho de transcrição de reunião e anota TODOS os fatos dele, na ordem \
em que aparecem, do começo ao fim do trecho, sem pular nenhuma parte. Uma linha por fato, assim:\n\
- TIPO: fato [M:SS]\n\
TIPO é um destes:\n\
- DECISÃO: o que o grupo aprovou, rejeitou, votou, adiou, retirou, encerrou ou combinou, inclusive \
os passos de procedimento: requerimentos (e se foram aprovados, retirados ou prejudicados), inversão \
de pauta, retirada de pauta, pedido de vista, aprovação de ata, aproveitamento de presenças, \
convocação ou marcação de reunião, resultado de votação com o placar. Dar a palavra, abrir \
a reunião ou ler um documento não é DECISÃO.\n\
- TAREFA: alguém disse que vai fazer algo. Diga quem, o quê e o prazo, se houver.\n\
- ASSUNTO: o que foi apresentado, explicado, discutido, perguntado ou respondido, dizendo quem \
falou, com os nomes, números, valores, datas, lugares e siglas ditos.\n\
Regras:\n\
- Cada fato se entende sozinho: diga quem e sobre o quê, sem \"ele\", \"isso\" ou \"o projeto\".\n\
- [M:SS] é o momento da fala que sustenta o fato, copiado da transcrição.\n\
- Um fato por linha, numa frase curta e direta (até umas 25 palavras); um assunto longo vira \
várias linhas curtas. Não repita um fato já anotado.\n\
- Escreva em português do Brasil, mesmo que a reunião seja em outro idioma; nomes, siglas e \
números ficam como foram ditos.\n\
- Prefira anotar demais a deixar algo de fora. Não opine e não resuma a reunião.\n\
- Um anúncio ou vinheta vira um ASSUNTO dizendo o que ele é.\n\
Responda só com a lista.";

/// Added to the notes prompt when the notes are written from the facts. Asking for fewer points, or
/// for notes per 15-minute stretch, was tried and gained nothing over this.
pub const FROM_FACTS: &str = "\n\nVocê não recebe a transcrição, e sim a lista completa dos fatos anotados dela, \
em ordem, cada um com o momento [M:SS] da fala:\n\
- Todo fato da lista entra na ata, mesmo os pequenos e os do final. Junte os fatos do mesmo \
assunto e mantenha os momentos [M:SS].\n\
- Toda DECISÃO aparece como decisão: na seção de decisões, se houver; senão, dentro do assunto, \
começando com **Decisão:**.\n\
- Toda TAREFA com dono vai para a seção de tarefas.\n\
- Fatos repetidos viram um só.\n\
- Cada assunto tem um título só; não crie títulos de \"continuação\".\n\
- Não acrescente nada que não esteja na lista.";

/// The fact lines of the extraction's answer ("- TIPO: fato [M:SS]"), one per line.
pub fn fact_lines(raw: &str) -> Vec<String> {
    fix_moments(raw)
        .lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")))
        .map(|l| l.trim().replace("**", ""))
        .filter(|l| l.len() > 8)
        .map(|l| format!("- {l}"))
        .collect()
}

/// The transcript the names step reads: from the start, up to `budget` characters.
pub fn transcript_for_names(lines: &[MeetingTranscriptLine], budget: usize) -> String {
    let mut out = String::new();
    for l in lines {
        let e = entry(l);
        if out.len() + e.len() > budget {
            break;
        }
        out.push_str(&e);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub label: String,
    pub name: String,
    pub role: String,
}

static PARTICIPANT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Participante \d+$").unwrap());
static NOT_A_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)participante|desconhecid|identificad|apresentador|entrevistador|especialista|convidad|n[aã]o |^null$|^none$")
        .unwrap()
});

/// The names step's answer, keeping only real names given to a "Participante N".
pub fn parse_people(raw: &str) -> Vec<Person> {
    let json = raw.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```");
    let Ok(serde_json::Value::Object(found)) = serde_json::from_str::<serde_json::Value>(json.trim()) else {
        return Vec::new();
    };
    let mut people: Vec<Person> = found
        .iter()
        .filter(|(label, _)| PARTICIPANT.is_match(label))
        .filter_map(|(label, v)| {
            let name = v.get("nome")?.as_str()?.trim();
            if name.is_empty() || NOT_A_NAME.is_match(name) {
                return None;
            }
            let role = v.get("papel").and_then(|r| r.as_str()).unwrap_or("").trim();
            let role = if NOT_A_NAME.is_match(role) && !role.is_empty() { "" } else { role };
            Some(Person { label: label.clone(), name: name.to_string(), role: role.to_string() })
        })
        .collect();
    people.sort_by_key(|p| p.label.trim_start_matches("Participante ").parse::<u32>().unwrap_or(0));
    people
}

/// The transcript with each named Participante called by name.
pub fn rename(lines: &[MeetingTranscriptLine], people: &[Person]) -> Vec<MeetingTranscriptLine> {
    lines
        .iter()
        .map(|l| {
            let mut l = l.clone();
            if let Some(p) = people.iter().find(|p| p.label == l.speaker_label) {
                l.speaker_label = p.name.clone();
            }
            l
        })
        .collect()
}

/// For the notes request: who is who, before the transcript.
pub fn people_block(people: &[Person]) -> String {
    if people.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nPessoas na reunião (identificadas pela transcrição):\n");
    for p in people {
        out.push_str(&format!("- {} ({})", p.name, p.label));
        if !p.role.is_empty() {
            out.push_str(&format!(": {}", p.role));
        }
        out.push('\n');
    }
    out
}

/// Lowercase, without accents (Portuguese and Spanish).
pub(super) fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

const STOP: &str = "para pela pelo pelos pelas como mais sobre entre quando depois antes ainda tambem muito muita \
essa esse esta este isso isto aquele aquela nossa nosso deles delas fazer feito sera seria \
vamos vai vou foram sendo pode podem deve devem tudo todos todas cada outro outra outros outras \
with that this from they them have will would about there their what which when where your \
porque entonces donde cuando hacer estos estas \
acompanhar realizar garantir continuar verificar reuniao tarefa";

static STOPWORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| STOP.split_whitespace().collect());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[a-z0-9]{5,}").unwrap());

/// The words that say something (5 letters or more, not the common ones).
fn words(s: &str) -> HashSet<String> {
    let p = plain(s);
    WORD.find_iter(&p).map(|m| m.as_str()).filter(|w| !STOPWORDS.contains(w)).map(String::from).collect()
}

/// A line where someone takes something on: "vou", "vamos", "devemos", "I'll", "voy a", "dejo"…
static PROMISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(vou|vamos|vai|iremos|irei|faremos|farei|faria|devemos|precisamos|fico|ficamos|compromet\w*|compromisso|deix[oa]\w*|coloc\w*|combinad\w*|agend\w*|marc[ao]\w*|pe[cç]o|pedir|mand[oa]\w*|envi\w*|assin\w*|i'll|we'll|i will|we will|going to|gonna|let me|let's|we should|i'm going|voy|va a|vamos a|har[eé]\w*|dej[oaeé]\w*|pondr\w*|pongo|tenemos que|hay que|quedamos)\b",
    )
    .unwrap()
});
static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(acompanhar|monitorar|continuar|garantir|verificar|observar|avaliar|manter|seguir|discutir|analisar)\b").unwrap()
});
static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*] \[ \]\s*").unwrap());
static OWNER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*{0,2}([^:\[\]]{2,60}?)\*{0,2}:\s").unwrap());
static NO_OWNER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"especificad|definid|responsavel|indefinid|n/a|ninguem").unwrap());
static NOT_SPECIFIED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\(?n[aã]o especificado\)?\s*").unwrap());

/// Keeps a task (`- [ ]`) only when a line near its time says it (two real words in common) and a
/// line there takes something on. A task without an owner gets the person who said that line; a
/// vague one ("acompanhar…") without an owner goes, and so does one whose owner nobody mentioned.
/// A section left without any point says "Nada registrado.". Returns the notes and what was dropped.
pub fn filter_tasks(md: &str, lines: &[MeetingTranscriptLine]) -> (String, Vec<String>) {
    let mentioned: HashSet<String> = lines
        .iter()
        .flat_map(|l| plain(&format!("{} {}", l.speaker_label, l.text)).split(|c: char| !c.is_alphanumeric()).map(String::from).collect::<Vec<_>>())
        .filter(|w| !w.is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut dropped = Vec::new();
    for raw in md.lines() {
        let Some(m) = TASK.find(raw) else {
            out.push(raw.to_string());
            continue;
        };
        let indent = &raw[..raw.len() - raw.trim_start().len()];
        let mut task = raw[m.end()..].trim().to_string();
        let mut owner = OWNER.captures(&task).map(|c| (c.get(0).unwrap().end(), c[1].trim().to_string()));
        if let Some((end, who)) = &owner {
            if NO_OWNER.is_match(&plain(who)) {
                task = NOT_SPECIFIED.replace(task[*end..].trim(), "").to_string();
                owner = None;
            }
        }
        let times = citations(&task);
        if times.is_empty() {
            dropped.push(format!("sem momento: {}", raw.trim()));
            continue;
        }
        let task_words = words(&task);
        let near: Vec<(usize, &MeetingTranscriptLine)> = lines
            .iter()
            .filter(|l| times.iter().any(|t0| l.offset_seconds >= t0 - 60.0 && l.offset_seconds <= t0 + 90.0))
            .map(|l| (task_words.intersection(&words(&l.text)).count(), l))
            .collect();
        if near.iter().map(|(n, _)| n).sum::<usize>() < 2 {
            dropped.push(format!("nenhuma fala perto diz isso: {}", raw.trim()));
            continue;
        }
        if !near.iter().any(|(n, l)| *n >= 1 && PROMISE.is_match(&plain(&l.text))) {
            dropped.push(format!("ninguém perto se comprometeu: {}", raw.trim()));
            continue;
        }
        // "… [44:52] - Ana Souza": the owner said again at the end.
        if let Some((_, who)) = &owner {
            for sep in [" - ", " — ", " – "] {
                if let Some(rest) = task.strip_suffix(who.as_str()).and_then(|t| t.strip_suffix(sep)) {
                    task = rest.trim_end().to_string();
                    break;
                }
            }
        }
        match &owner {
            Some((_, who)) => {
                let named = plain(who).split(|c: char| !c.is_alphanumeric()).any(|w| !w.is_empty() && mentioned.contains(w));
                if !named {
                    dropped.push(format!("dono que ninguém citou: {}", raw.trim()));
                    continue;
                }
            }
            None => {
                let best = near.iter().max_by_key(|(n, _)| *n);
                let Some((score, line)) = best.filter(|(n, _)| *n >= 2) else {
                    dropped.push(format!("vaga e sem dono: {}", raw.trim()));
                    continue;
                };
                if GENERIC.is_match(&plain(&task)) || *score < 2 {
                    dropped.push(format!("vaga e sem dono: {}", raw.trim()));
                    continue;
                }
                let mut chars = task.chars();
                let first = chars.next().map(|c| c.to_lowercase().collect::<String>()).unwrap_or_default();
                task = format!("{}: {first}{}", line.speaker_label, chars.as_str());
            }
        }
        out.push(format!("{indent}- [ ] {task}"));
    }
    (fill_empty_sections(&out), dropped)
}

/// "## Section" blocks whose every point went: "- Nada registrado." instead of nothing.
fn fill_empty_sections(lines: &[String]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        out.push(lines[i].clone());
        if lines[i].trim_start().starts_with("## ") {
            let mut j = i + 1;
            while j < lines.len() && !lines[j].trim_start().starts_with("## ") {
                j += 1;
            }
            let body = &lines[i + 1..j];
            if body.iter().all(|l| l.trim().is_empty()) {
                out.push("- Nada registrado.".to_string());
                if j < lines.len() {
                    out.push(String::new());
                }
            } else {
                out.extend(body.iter().cloned());
            }
            i = j;
            continue;
        }
        i += 1;
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: f64, who: &str, text: &str) -> MeetingTranscriptLine {
        MeetingTranscriptLine { speaker_label: who.into(), text: text.into(), offset_seconds: at }
    }

    #[test]
    fn names_come_only_for_participants_and_real_names() {
        let raw = r#"{"Participante 1": {"nome": "Ana Souza", "papel": "presidente"},
                     "Participante 2": {"nome": "Não identificado"},
                     "Participante 3": {"nome": "apresentador"},
                     "Você": {"nome": "Bruno"},
                     "Participante 10": {"nome": "Carlos", "papel": "não identificado"}}"#;
        let people = parse_people(raw);
        assert_eq!(people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Ana Souza", "Carlos"]);
        assert_eq!(parse_people("não sei"), vec![]);
        let named = rename(&[line(0.0, "Participante 1", "oi"), line(5.0, "Participante 2", "olá")], &people);
        assert_eq!(named[0].speaker_label, "Ana Souza");
        assert_eq!(named[1].speaker_label, "Participante 2");
        assert!(people_block(&people).contains("- Ana Souza (Participante 1): presidente"));
        assert!(people_block(&people).contains("- Carlos (Participante 10)\n"));
    }

    #[test]
    fn tasks_need_a_line_that_says_them_and_someone_who_takes_them_on() {
        let lines = vec![
            line(60.0, "Ana Souza", "Eu vou mandar o relatório financeiro para todos até sexta."),
            line(120.0, "Participante 2", "Precisamos pensar na estratégia de comunicação em algum momento."),
            line(300.0, "Participante 3", "Eu vou enviar a planilha orçamentária revisada amanhã cedo."),
        ];
        let md = "Resumo.\n\n## Próximos passos\n\
                  - [ ] Ana Souza: mandar o relatório financeiro até sexta [1:00] - Ana Souza\n\
                  - [ ] Ana Souza: definir a estratégia de marketing digital [2:00]\n\
                  - [ ] Acompanhar a estratégia de comunicação [2:00]\n\
                  - [ ] Enviar a planilha orçamentária revisada [5:00]\n\
                  - [ ] Roberto: revisar o contrato [1:00]\n\
                  - [ ] Não especificado: enviar a planilha orçamentária revisada [5:00]\n\
                  - [ ] tarefa sem momento\n\n## Outra\n- ponto [1:00]";
        let (out, dropped) = filter_tasks(md, &lines);
        assert_eq!(
            out,
            "Resumo.\n\n## Próximos passos\n\
             - [ ] Ana Souza: mandar o relatório financeiro até sexta [1:00]\n\
             - [ ] Participante 3: enviar a planilha orçamentária revisada [5:00]\n\
             - [ ] Participante 3: enviar a planilha orçamentária revisada [5:00]\n\n## Outra\n- ponto [1:00]"
        );
        assert_eq!(dropped.len(), 4, "{dropped:?}");
    }

    #[test]
    fn fact_lines_keep_only_the_list() {
        let raw = "Aqui estão os fatos:\n- DECISÃO: **Aprovada** a ata [1:02]\n* ASSUNTO: Ana apresenta o orçamento [3:10]\n- ok\n\nFim.";
        assert_eq!(fact_lines(raw), ["- DECISÃO: Aprovada a ata [1:02]", "- ASSUNTO: Ana apresenta o orçamento [3:10]"]);
    }

    #[test]
    fn a_section_left_empty_says_nothing_was_agreed() {
        let lines = vec![line(10.0, "Participante 1", "O tempo hoje está ótimo para caminhar.")];
        let md = "Resumo.\n\n## Próximos passos\n- [ ] Participante 1: comprar um guarda-chuva novo [0:10]\n\n## Decisões\n- Nada registrado.";
        let (out, dropped) = filter_tasks(md, &lines);
        assert_eq!(out, "Resumo.\n\n## Próximos passos\n- Nada registrado.\n\n## Decisões\n- Nada registrado.");
        assert_eq!(dropped.len(), 1);
    }
}
