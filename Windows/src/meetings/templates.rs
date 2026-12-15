use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::local_notes::plain;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SectionKind {
    Overview,
    KeyPoints,
    Decisions,
    ActionItems,
    Blockers,
    Questions,
    Custom,
    Topics,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionSpec {
    pub id: String,
    pub title: String,
    pub guidance: String,
    pub kind: SectionKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTemplate {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub icon_name: String,
    pub is_built_in: bool,
    #[serde(default)]
    pub auto_match_keywords: Vec<String>,
    pub sections: Vec<SectionSpec>,
}

impl MeetingTemplate {
    /// The setting's value for "pick by the meeting's title"; no template has this id.
    pub const AUTOMATIC: &'static str = "auto";

    /// In the order the app lists them. The first is what a meeting gets when nothing else fits.
    pub fn built_in_templates() -> Vec<MeetingTemplate> {
        use SectionKind::*;
        vec![
            built_in(
                "topics",
                "Tópicos",
                "Um título para cada assunto, as decisões e, no fim, os próximos passos. Serve para quase tudo.",
                "list.bullet.indent",
                &[],
                &[
                    ("topics", "Discussão", "Um título por assunto, com o nome do assunto. Cada tópico começa com uma abertura em negrito; detalhes aninhados; cite [MM:SS].", Topics),
                    ("decisions", "Decisões", "O que ficou decidido ou combinado, numa frase por decisão.", Decisions),
                    ("next_steps", "Próximos passos", "Tarefas como - [ ] com responsável e prazo.", ActionItems),
                ],
            ),
            built_in(
                "default",
                "Resumo geral",
                "Curto e direto: pontos principais, decisões e próximos passos.",
                "doc.text.fill",
                &[],
                &[
                    ("key_points", "Pontos principais", "Assuntos, prós e contras, números e contexto discutidos.", KeyPoints),
                    ("decisions", "Decisões", "Acordos, aprovações e escolhas finais.", Decisions),
                    ("next_steps", "Próximos passos", "Tarefas concretas com responsável e prazo.", ActionItems),
                ],
            ),
            built_in(
                "weekly_team_sync",
                "Reunião de equipe",
                "Destaques, decisões, o que ficou em aberto e quem faz o quê.",
                "rectangle.3.group.fill",
                &["semanal", "quinzenal", "weekly", "reunião de equipe", "reunião da equipe", "reunião de time", "reunião do time", "reunião geral", "team sync", "team meeting", "all hands", "staff meeting"],
                &[
                    ("highlights", "Números e destaques", "Andamento das frentes, entregas e números apresentados.", KeyPoints),
                    ("decisions", "Decisões", "Prioridades, mudanças de escopo e escolhas resolvidas.", Decisions),
                    ("questions", "Em aberto", "Itens que precisam de resposta depois ou de acompanhamento.", Questions),
                    ("next_steps", "Tarefas", "Ações atribuídas, com responsáveis.", ActionItems),
                ],
            ),
            built_in(
                "project",
                "Reunião de projeto",
                "Andamento, decisões, riscos e prazos, com os responsáveis.",
                "calendar.badge.clock",
                &["projeto", "projetos", "project", "cronograma", "kickoff", "kick-off", "status report", "sprint", "implantação"],
                &[
                    ("progress", "Andamento", "Por frente ou entrega: o que foi feito, o que está em curso e o que atrasou, com datas e números.", KeyPoints),
                    ("decisions", "Decisões", "Escolhas de escopo, prazo, custo ou solução, com o motivo quando dito.", Decisions),
                    ("risks", "Riscos e pendências", "O que pode atrasar, do que depende e o que falta definir.", Blockers),
                    ("next_steps", "Próximos passos", "Tarefas com responsável e prazo.", ActionItems),
                ],
            ),
            built_in(
                "one_on_one",
                "Conversa 1:1",
                "Entre duas pessoas: prioridades, andamento, bloqueios e combinados.",
                "person.2.fill",
                &["1:1", "1-1", "1x1", "1 a 1", "one on one", "one-on-one", "catch up", "conversa individual", "alinhamento individual"],
                &[
                    ("top_of_mind", "Em primeiro lugar", "O que pareceu mais urgente ou importante para cada um.", Overview),
                    ("progress", "Andamento e conquistas", "Projetos que avançaram e conquistas recentes.", KeyPoints),
                    ("blockers", "Bloqueios e ajuda", "Obstáculos, falta de tempo ou ajuda pedida.", Blockers),
                    ("next_steps", "Combinados", "Compromissos e assuntos para a próxima conversa.", ActionItems),
                ],
            ),
            built_in(
                "customer_discovery",
                "Conversa com cliente",
                "O que o cliente precisa, o que pediu, as dúvidas dele e os próximos passos.",
                "bubble.left.and.text.bubble.right.fill",
                &["cliente", "clientes", "prospecção", "prospect", "demonstração", "demo", "proposta comercial", "visita comercial", "entrevista com usuário", "customer", "discovery", "sales call", "user interview"],
                &[
                    ("context", "Contexto do cliente", "Como trabalha hoje, ferramentas, tamanho da equipe e objetivos.", Overview),
                    ("pain_points", "Necessidades e pedidos", "Problemas contados, o que pediu e a reação a preço e prazo, com as palavras do cliente quando ajudarem.", KeyPoints),
                    ("questions", "Dúvidas e preocupações", "Perguntas e ressalvas sobre preço, contrato, segurança ou parte técnica, e o que foi respondido.", Questions),
                    ("next_steps", "Próximos passos", "Materiais a enviar, testes ou a próxima conversa.", ActionItems),
                ],
            ),
            built_in(
                "interview",
                "Entrevista de candidato",
                "O que a pessoa contou e perguntou. A avaliação fica com você.",
                "person.text.rectangle.fill",
                &["entrevista", "entrevistas", "candidato", "candidata", "processo seletivo", "interview", "candidate"],
                &[
                    ("background", "Trajetória", "Experiência, formação e momento atual, como a pessoa contou.", Overview),
                    ("answers", "Respostas e exemplos", "O que foi perguntado e o que a pessoa respondeu, com os exemplos concretos. Não avalie a pessoa nem diga se ela serve para a vaga.", KeyPoints),
                    ("questions", "Perguntas da pessoa", "O que ela quis saber sobre a vaga e a empresa, e o que foi respondido.", Questions),
                    ("next_steps", "Combinados", "Próxima etapa, prazos e o que cada lado ficou de enviar.", ActionItems),
                ],
            ),
            built_in(
                "lecture",
                "Aula ou treinamento",
                "O conteúdo por assunto, as perguntas e o que ficou para estudar.",
                "book.fill",
                &["aula", "aulas", "palestra", "palestras", "treinamento", "treinamentos", "capacitação", "curso de", "minicurso", "workshop", "seminário", "webinar", "lecture", "training"],
                &[
                    ("content", "Conteúdo", "Um título por assunto, com o nome do assunto. Explique os conceitos com clareza, com as definições e os exemplos dados; cite [MM:SS].", Topics),
                    ("questions", "Perguntas e respostas", "Um tópico por pergunta: a pergunta em negrito e, na mesma linha, a resposta.", Questions),
                    ("study", "Para estudar depois", "Leituras, materiais, exercícios, provas e datas citados.", Custom),
                ],
            ),
            built_in(
                "formal",
                "Ata formal",
                "Para condomínio, conselho ou associação: pauta, deliberações e votações. Revise antes de assinar.",
                "building.columns.fill",
                &["assembleia", "assembleias", "condomínio", "conselho", "ata formal", "reunião ordinária", "reunião extraordinária", "sessão ordinária", "sessão extraordinária", "audiência pública"],
                &[
                    ("opening", "Abertura", "Quem presidiu e quem participou. Data, local, secretário e quórum só entram se alguém os disser em voz alta; senão, não fale deles.", Overview),
                    ("agenda", "Pauta e discussão", "Cada item da pauta, na ordem, com o que foi apresentado e quem se manifestou. Linguagem formal e impessoal.", KeyPoints),
                    ("decisions", "Deliberações", "O que foi aprovado, rejeitado ou adiado, com o resultado da votação quando dito.", Decisions),
                    ("next_steps", "Encaminhamentos", "O que fazer a partir das deliberações, com responsável e prazo.", ActionItems),
                ],
            ),
            built_in(
                "standup",
                "Daily",
                "O dia de cada pessoa, o que travou e o que fazer hoje.",
                "bolt.fill",
                &["daily", "standup", "stand-up", "reunião diária"],
                &[
                    ("updates", "Por pessoa", "Um tópico por pessoa, com o nome em negrito: o que concluiu e no que está trabalhando.", KeyPoints),
                    ("blockers", "Bloqueios e riscos", "Dependências, atrasos ou problemas que precisam de atenção.", Blockers),
                    ("next_steps", "Ações de hoje", "Tarefas para destravar o trabalho, com responsáveis, para hoje.", ActionItems),
                ],
            ),
            built_in(
                "retrospective",
                "Retrospectiva",
                "O que deu certo, o que atrapalhou e o que mudar no próximo ciclo.",
                "arrow.triangle.2.circlepath",
                &["retro", "retrospectiva", "retrospective", "post-mortem", "postmortem", "pós-mortem", "lições aprendidas"],
                &[
                    ("went_well", "O que deu certo", "Práticas, colaboração e entregas para repetir.", KeyPoints),
                    ("slowed_down", "O que atrapalhou", "Gargalos, surpresas e atritos que se repetem.", Blockers),
                    ("decisions", "Causas e acordos", "Conclusões em comum sobre o que precisa mudar.", Decisions),
                    ("experiments", "O que mudar", "Mudanças práticas para o próximo ciclo, com responsável.", ActionItems),
                ],
            ),
        ]
    }

    pub fn prompt_section_list(&self) -> String {
        self.sections
            .iter()
            .map(|s| format!("- {}: {}", s.title, s.guidance))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn built_in(
    id: &str,
    name: &str,
    summary: &str,
    icon_name: &str,
    keywords: &[&str],
    sections: &[(&str, &str, &str, SectionKind)],
) -> MeetingTemplate {
    MeetingTemplate {
        id: id.into(),
        name: name.into(),
        summary: summary.into(),
        icon_name: icon_name.into(),
        is_built_in: true,
        auto_match_keywords: keywords.iter().map(|k| k.to_string()).collect(),
        sections: sections
            .iter()
            .map(|(id, title, guidance, kind)| SectionSpec {
                id: (*id).into(),
                title: (*title).into(),
                guidance: (*guidance).into(),
                kind: *kind,
            })
            .collect(),
    }
}

/// Which template a title means when it fits more than one: what the meeting is ("retrospectiva")
/// before what it is about ("do projeto"), and a client interview is about the client.
const MATCH_ORDER: [&str; 9] = [
    "one_on_one",
    "standup",
    "retrospective",
    "lecture",
    "formal",
    "customer_discovery",
    "interview",
    "project",
    "weekly_team_sync",
];

/// Whether the title has the keyword as whole words: "ux" is not in "fluxo", nor "1:1" in "11:15".
fn mentions(title: &str, keyword: &str) -> bool {
    let (title, keyword) = (plain(title), plain(keyword));
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    title.match_indices(&keyword).any(|(at, found)| {
        edge(title[..at].chars().next_back()) && edge(title[at + found.len()..].chars().next())
    })
}

pub struct MeetingTemplateStore {
    storage_path: PathBuf,
    custom_templates: Vec<MeetingTemplate>,
}

impl MeetingTemplateStore {
    pub fn load_from(storage_path: PathBuf) -> Self {
        let custom_templates = std::fs::read_to_string(&storage_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<MeetingTemplate>>(&raw).ok())
            .unwrap_or_default();
        Self {
            storage_path,
            custom_templates,
        }
    }

    pub fn storage_path(&self) -> &Path {
        &self.storage_path
    }

    pub fn all_templates(&self) -> Vec<MeetingTemplate> {
        let mut all = MeetingTemplate::built_in_templates();
        all.extend(self.custom_templates.iter().cloned());
        all
    }

    pub fn template_for(&self, id: Option<&str>) -> MeetingTemplate {
        if let Some(id) = id.filter(|s| !s.is_empty()) {
            if let Some(hit) = self.all_templates().into_iter().find(|t| t.id == id) {
                return hit;
            }
        }
        MeetingTemplate::built_in_templates().remove(0)
    }

    /// The template for a new meeting: the one picked in the settings or, left on automatic (or if
    /// that one was deleted), the one its title calls for.
    pub fn suggested_template(&self, title: &str, default_template_id: &str) -> MeetingTemplate {
        let all = self.all_templates();
        if let Some(chosen) = all.iter().find(|t| t.id == default_template_id) {
            return chosen.clone();
        }
        MATCH_ORDER
            .iter()
            .filter_map(|id| all.iter().find(|t| t.id == *id))
            .find(|t| t.auto_match_keywords.iter().any(|k| mentions(title, k)))
            .cloned()
            .unwrap_or_else(|| self.template_for(None))
    }

    pub fn save_custom_template(
        &mut self,
        id: Option<String>,
        name: String,
        summary: String,
        sections: Vec<SectionSpec>,
    ) -> anyhow::Result<MeetingTemplate> {
        let clean_name = name.trim().to_string();
        anyhow::ensure!(!clean_name.is_empty(), "Template name cannot be empty.");
        anyhow::ensure!(!sections.is_empty(), "Add at least one section.");

        let tid = id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("custom_{}", uuid::Uuid::new_v4().simple()));
        let tpl = MeetingTemplate {
            id: tid.clone(),
            name: clean_name,
            summary: summary.trim().to_string(),
            icon_name: "doc.text.fill".to_string(),
            is_built_in: false,
            auto_match_keywords: vec![],
            sections,
        };
        if let Some(pos) = self.custom_templates.iter().position(|t| t.id == tid) {
            self.custom_templates[pos] = tpl.clone();
        } else {
            self.custom_templates.push(tpl.clone());
        }
        self.persist()?;
        Ok(tpl)
    }

    pub fn delete_custom_template(&mut self, id: &str) -> anyhow::Result<bool> {
        let before = self.custom_templates.len();
        self.custom_templates.retain(|t| t.id != id);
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

    fn store() -> (tempfile::TempDir, MeetingTemplateStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = MeetingTemplateStore::load_from(dir.path().join("templates.json"));
        (dir, store)
    }

    #[test]
    fn on_automatic_the_title_picks_the_template() {
        let (_dir, store) = store();
        for (title, id) in [
            ("Weekly 1:1 with Sam", "one_on_one"),
            ("Retrospectiva da sprint 12", "retrospective"),
            ("Daily do time de dados", "standup"),
            ("Entrevista: Ana Souza", "interview"),
            ("Entrevista com cliente", "customer_discovery"),
            ("Demonstração para o cliente", "customer_discovery"),
            ("Reunião Semanal", "weekly_team_sync"),
            ("reuniao de equipe", "weekly_team_sync"),
            ("Kickoff do projeto Vela", "project"),
            ("Retrospectiva do projeto", "retrospective"),
            ("Treinamento do sistema novo", "lecture"),
            ("Assembleia do condomínio", "formal"),
            // Pieces of other words, hours and dates mean nothing.
            ("Fluxo de caixa", "topics"),
            ("Reunião 11:15", "topics"),
            ("Alinhamento 11-12h", "topics"),
            ("Demora nas entregas", "topics"),
            ("Ajuste retroativo de salários", "topics"),
            ("Seleção de fornecedores", "topics"),
            ("Almoço", "topics"),
        ] {
            assert_eq!(store.suggested_template(title, MeetingTemplate::AUTOMATIC).id, id, "{title}");
        }
    }

    #[test]
    fn a_template_picked_in_the_settings_beats_the_title() {
        let (_dir, store) = store();
        assert_eq!(store.suggested_template("Daily", "default").id, "default");
        assert_eq!(store.suggested_template("Daily", "topics").id, "topics");
        assert_eq!(store.suggested_template("Daily", "custom_apagado").id, "standup");
    }

    #[test]
    fn every_template_is_well_formed_and_reachable() {
        let all = MeetingTemplate::built_in_templates();
        assert_eq!(all.len(), 11);
        for t in &all {
            assert_eq!(all.iter().filter(|o| o.id == t.id).count(), 1, "{}", t.id);
            assert_eq!(t.auto_match_keywords.is_empty(), !MATCH_ORDER.contains(&t.id.as_str()), "{}", t.id);
            for s in &t.sections {
                assert!(t.sections.iter().filter(|o| o.title == s.title).count() == 1, "{}: {}", t.id, s.title);
            }
        }
    }

    #[test]
    fn custom_templates_are_kept() {
        let (dir, mut store) = store();
        let path = dir.path().join("templates.json");
        let saved = store
            .save_custom_template(
                None,
                "Architecture Review".into(),
                "RFC review".into(),
                vec![SectionSpec {
                    id: "rfc".into(),
                    title: "RFC".into(),
                    guidance: "Key design choices".into(),
                    kind: SectionKind::KeyPoints,
                }],
            )
            .unwrap();
        assert_eq!(store.all_templates().len(), 12);
        let reloaded = MeetingTemplateStore::load_from(path);
        assert_eq!(reloaded.template_for(Some(&saved.id)).name, "Architecture Review");
    }
}
