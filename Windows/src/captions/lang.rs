//! Which language a phrase is in, from its small words: what the local subtitles go by, since
//! neither local recognizer says it. Only the languages the translators here read, Portuguese
//! (which needs none) and German, so it isn't taken for one of them.

use std::collections::HashSet;
use std::sync::OnceLock;

const WORDS: [(&str, &str); 6] = [
    ("pt", "\
        a o os as um uma uns umas e é de do da dos das em no na nos nas ao à aos às não que com para pra pro por mais \
        mas você vocês eu me ele ela eles elas isso esse essa este esta esses essas isto aqui ali lá muito muita \
        muitos tem têm tinha foi está estão estou tá tô são ser era eram também já até quando então né gente vai vão \
        vou vamos meu minha seu sua seus suas pelo pela ou boa bom obrigado obrigada qual quais nós sim fazer faz \
        feito ter bem agora porque se como só tudo todos toda todas ainda onde quem depois antes outro outra outros \
        coisa coisas dia hoje ano anos foram sobre sem mesmo mesma pode podem quer cada nem aí dele dela num numa te \
        lhe fala falar olha ver pessoa pessoas pessoal tarde noite número nome "),
    ("es", "\
        a el la los las un una unos unas y e es de del en al no que con para por más pero usted ustedes yo me él ella \
        ellos ellas eso ese esa este esta esto estos estas esos esas aquí allí allá muy mucho mucha muchos muchas \
        tiene tienen había fue está están estoy son ser era eran también ya hasta cuando entonces lo le les se su sus \
        hay ha he han cómo como qué hoy nosotros bien gracias buenas buenos buena bueno cuál cuáles sí si hacer hace \
        hecho o ahora porque nos mi tu te sólo solo todo todos toda todas todavía donde quien después antes otro otra \
        otros cosa cosas día días año años fueron sobre sin mismo misma puede pueden quiere cada ni uno dos tengo va \
        van voy vamos persona personas gente tarde tardes noche noches número nombre acabo "),
    ("en", "\
        the a an and is are was were of to in on at that this these those it it's its i you he she we they me him her \
        us them with for but not no have has had be been so what when where who why which there their my your his our \
        do does did don't didn't can can't could would will won't should just like about if or from as how all some \
        any more most than then that's i'm we're you're they're there's let's yes yeah okay good thank thanks hello by \
        one two now because up out into over know think going get got go make really very well people time year years \
        way thing things want need see say said "),
    ("fr", "\
        a le la les l des du de et est dans en au aux un une ne pas que qui avec pour par sur mais vous je tu il elle \
        on nous ils elles ce cet cette ces c'est très ont été sont était aussi plus quand alors bonjour merci oui non \
        j'ai ai à ou où bien fait se son sa ses leur leurs mon ma mes votre notre comme tout tous toute si y qu'il \
        d'un d'une parce être avoir faire "),
    ("it", "\
        a il lo la i gli le l e è di del dello della dei degli delle che chi non con per più ma lei io lui noi voi \
        loro questo questa questi queste sono anche già quando allora un uno una nel nella nei si se ho hai ha hanno \
        abbiamo molto grazie buongiorno buonasera sì come perché al alla ai alle c'è essere fare fatto tutto tutti da \
        dal dalla su sul sulla mi ti ci cosa era stato "),
    ("de", "\
        der die das und ist nicht ein eine einen einem einer ich du er sie es wir ihr mit für auf von zu zum zur den \
        dem des im in an am auch aber oder wie was wer wo wenn dann haben habe hat sind war waren wird werden ja nein \
        danke guten sehr noch nur schon kann können dass ob mir mich uns so da hier jetzt alle mehr aus bei nach "),
];

/// Letters and marks only one of them writes.
const MARKS: [(&str, &[char]); 5] = [
    ("pt", &['ã', 'õ', 'ê', 'ô']),
    ("es", &['ñ', '¿', '¡']),
    ("fr", &['ù', 'œ', 'ë', 'î', 'û']),
    ("it", &['ì', 'ò']),
    ("de", &['ß', 'ä', 'ö', 'ü']),
];

/// The words of `WORDS[i]`, to look up.
fn words_in(i: usize) -> &'static HashSet<&'static str> {
    static SETS: OnceLock<Vec<HashSet<&'static str>>> = OnceLock::new();
    &SETS.get_or_init(|| WORDS.iter().map(|(_, list)| list.split_whitespace().collect()).collect())[i]
}

/// The language of `text`; `before` (what was being spoken) stands when the words can't tell.
/// None: too little said, and nothing before it.
pub fn of(text: &str, before: Option<&str>) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let mut score = [0f32; WORDS.len()];
    let mut words = 0usize;
    for word in lower.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’')).filter(|w| !w.is_empty()) {
        words += 1;
        let word = word.replace('’', "'");
        // A word several languages share says less about each.
        let hits: Vec<usize> = (0..WORDS.len()).filter(|&i| words_in(i).contains(word.as_str())).collect();
        for &i in &hits {
            score[i] += 1.0 / hits.len() as f32;
        }
    }
    for (lang, marks) in MARKS {
        let n = lower.chars().filter(|c| marks.contains(c)).count();
        if let Some(i) = WORDS.iter().position(|(l, _)| *l == lang) {
            score[i] += n as f32;
        }
    }
    let known = before.and_then(|b| WORDS.iter().position(|(l, _)| *l == b));
    if let Some(i) = known {
        // People mostly go on in the language they were speaking.
        score[i] += 0.4;
    }
    let mut order: Vec<usize> = (0..WORDS.len()).collect();
    order.sort_by(|&a, &b| score[b].total_cmp(&score[a]));
    let (best, next) = (score[order[0]], score[order[1]]);
    let sure = best >= 0.5 && best - next >= if words < 4 { 0.45 } else { 0.25 };
    if sure { Some(WORDS[order[0]].0) } else { known.map(|i| WORDS[i].0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_languages_of_a_meeting_apart() {
        assert_eq!(of("So in college I was a government major", None), Some("en"));
        assert_eq!(of("Me gustaría invitaros a ver estas gráficas, los suicidios están más altos", None), Some("es"));
        assert_eq!(of("A gente vai olhar para os custos de operação", None), Some("pt"));
        assert_eq!(of("Nous avons un problème avec les clients et le prix est très haut", None), Some("fr"));
        assert_eq!(of("Questo è il problema che abbiamo con gli altri", None), Some("it"));
        assert_eq!(of("Das ist nicht das Problem und wir haben es schon", None), Some("de"));
    }

    #[test]
    fn close_pairs_by_their_own_words() {
        assert_eq!(of("Buenas tardes", Some("pt")), Some("es"));
        assert_eq!(of("Boa tarde", Some("es")), Some("pt"));
        assert_eq!(of("¿Cuál es tu nombre?", Some("pt")), Some("es"));
        assert_eq!(of("Qual é o seu nome?", Some("es")), Some("pt"));
    }

    #[test]
    fn short_phrases_of_a_talk() {
        assert_eq!(of("Me gustaría invitaros a ver estas gráficas.", Some("es")), Some("es"));
        assert_eq!(of("Una persona se ha quitado la vida.", None), Some("es"));
        assert_eq!(of("Bom dia a todos.", None), Some("pt"));
        assert_eq!(of("This is how the year would go.", Some("pt")), Some("en"));
    }

    /// Dev: ENTRELINHAS_LANG_DIR=<folder with NNN.ref.txt and NNN.lang>
    #[test]
    #[ignore]
    fn over_transcribed_clips() {
        let Ok(dirs) = std::env::var("ENTRELINHAS_LANG_DIR") else { return };
        let (mut right, mut none, mut wrong) = (0, 0, 0);
        for dir in dirs.split(';') {
            for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
                let Some(stem) = f.to_string_lossy().strip_suffix(".lang").map(str::to_string) else { continue };
                let lang = std::fs::read_to_string(&f).unwrap().trim().to_string();
                let Ok(text) = std::fs::read_to_string(format!("{stem}.ref.txt")) else { continue };
                // As short as a phrase's beginning: six words.
                for said in text.split_whitespace().collect::<Vec<_>>().chunks(6).filter(|c| c.len() == 6) {
                    let said = said.join(" ");
                    match of(&said, None) {
                        Some(l) if l == lang => right += 1,
                        None => none += 1,
                        Some(l) => {
                            wrong += 1;
                            println!("{lang} taken for {l}: {said}");
                        }
                    }
                }
            }
        }
        println!("right {right}, unsure {none}, wrong {wrong}");
    }

    #[test]
    fn a_word_or_two_keep_what_was_spoken() {
        assert_eq!(of("Marketing", Some("en")), Some("en"));
        assert_eq!(of("Marketing", None), None);
    }
}
