use super::{Card, Exercise, Form, Slot};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::rc::Rc;

const TENSES: [Form; 16] = [
    Form::Present,
    Form::Preterite,
    Form::Imperfect,
    Form::Future,
    Form::Conditional,
    Form::PresentSubjunctive,
    Form::ImperfectSubjunctive,
    Form::FutureSubjunctive,
    Form::PresentPerfect,
    Form::PastPerfect,
    Form::PreteriteAnterior,
    Form::FuturePerfect,
    Form::ConditionalPerfect,
    Form::PresentPerfectSubjunctive,
    Form::PastPerfectSubjunctive,
    Form::FuturePerfectSubjunctive,
];

#[derive(Deserialize)]
struct Clause {
    verb: String,
    subject: String,
    clause: String,
    simple: [String; 7],
    participle: String,
    english: EnglishClause,
}

#[derive(Deserialize)]
struct EnglishClause {
    subject: String,
    base: String,
    present: String,
    past: String,
    participle: String,
    complement: String,
    preterite: Option<String>,
}

// Both the -se imperfect and the literary future share the -ra form's stem,
// including its written stress in the first-person plural.
pub(super) fn subjunctive_variant(word: &str, future: bool) -> Option<String> {
    for (ending, imperfect, literary_future) in [
        ("ramos", "semos", "remos"),
        ("ran", "sen", "ren"),
        ("ras", "ses", "res"),
        ("ra", "se", "re"),
    ] {
        if let Some(stem) = word.strip_suffix(ending) {
            return Some(format!(
                "{stem}{}",
                if future { literary_future } else { imperfect }
            ));
        }
    }
    None
}

impl Clause {
    fn english_clause(&self, form: Form) -> String {
        use Form::*;
        let e = &self.english;
        if form == Preterite
            && let Some(clause) = &e.preterite
        {
            return clause.clone();
        }
        let have = match self.subject.as_str() {
            "él" | "impersonal" => "has",
            _ => "have",
        };
        let base = &e.base;
        let pp = &e.participle;
        let action = match form {
            Present | FutureSubjunctive => e.present.clone(),
            Preterite | Imperfect => e.past.clone(),
            Future | PresentSubjunctive => format!("will {base}"),
            Conditional | ImperfectSubjunctive => format!("would {base}"),
            PresentPerfect | PresentPerfectSubjunctive | FuturePerfectSubjunctive => {
                format!("{have} {pp}")
            }
            PastPerfect => format!("had already {pp}"),
            PreteriteAnterior | PastPerfectSubjunctive => format!("had {pp}"),
            FuturePerfect => format!("will already have {pp}"),
            ConditionalPerfect => format!("would have {pp}"),
            Gerund | Participle | AffirmativeImperative | NegativeImperative => {
                unreachable!("no finite English clause")
            }
        };
        format!("{} {action}{}", e.subject, e.complement)
    }

    fn answer(&self, form: Form) -> Result<String> {
        use Form::*;
        let simple = match form {
            Present => Some(0),
            Preterite => Some(1),
            Imperfect => Some(2),
            Future => Some(3),
            Conditional => Some(4),
            PresentSubjunctive => Some(5),
            ImperfectSubjunctive => Some(6),
            _ => None,
        };
        if let Some(index) = simple {
            return Ok(self.simple[index].clone());
        }
        if form == FutureSubjunctive {
            return subjunctive_variant(&self.simple[6], true)
                .context("expected an imperfect subjunctive in -ra");
        }
        let auxiliary =
            auxiliary(form, &self.subject).context("expected a compound tense and subject")?;
        let prefix = self.simple[0]
            .split('|')
            .next()
            .unwrap()
            .rsplit_once(' ')
            .map(|(p, _)| p);
        let compound = format!("{auxiliary} {}", self.participle);
        Ok(match prefix {
            Some(clitics) => format!("{clitics} {compound}"),
            None => compound,
        })
    }
}

// The same forms of haber appear in auxiliary exercises and compound tenses.
pub(super) fn auxiliary(form: Form, subject: &str) -> Option<&'static str> {
    use Form::*;
    let person = match subject {
        "yo" => 0,
        "tú" => 1,
        "él" | "impersonal" => 2,
        "nosotros" => 3,
        "Uds." => 4,
        _ => return None,
    };
    Some(
        match form {
            Present | PresentPerfect => ["he", "has", "ha", "hemos", "han"],
            Imperfect | PastPerfect => ["había", "habías", "había", "habíamos", "habían"],
            Preterite | PreteriteAnterior => ["hube", "hubiste", "hubo", "hubimos", "hubieron"],
            Future | FuturePerfect => ["habré", "habrás", "habrá", "habremos", "habrán"],
            Conditional | ConditionalPerfect => {
                ["habría", "habrías", "habría", "habríamos", "habrían"]
            }
            PresentSubjunctive | PresentPerfectSubjunctive => {
                ["haya", "hayas", "haya", "hayamos", "hayan"]
            }
            ImperfectSubjunctive | PastPerfectSubjunctive => {
                ["hubiera", "hubieras", "hubiera", "hubiéramos", "hubieran"]
            }
            FutureSubjunctive | FuturePerfectSubjunctive => {
                ["hubiere", "hubieres", "hubiere", "hubiéremos", "hubieren"]
            }
            _ => return None,
        }[person],
    )
}

struct Pattern {
    sentence: &'static str,
    english: &'static str,
    partner: Slot,
}

fn pattern(form: Form) -> Pattern {
    use Form::*;
    let (sentence, english, verb, tense, subject, answer) = match form {
        Present => (
            "La maestra {other} que {clause}.",
            "The teacher knows that {clause}.",
            "saber",
            Present,
            "ella",
            "sabe",
        ),
        Preterite => (
            "Ayer, la encargada {other} que {clause}.",
            "Yesterday, the manager said that {clause}.",
            "contar",
            Preterite,
            "ella",
            "contó",
        ),
        Imperfect => (
            "Por aquel entonces, nadie {other} que {clause}.",
            "Back then, no one knew that {clause}.",
            "saber",
            Imperfect,
            "él",
            "sabía",
        ),
        Future => (
            "Según lo que tú me {other} ayer, {clause}.",
            "According to what you told me yesterday, {clause}.",
            "contar",
            Preterite,
            "tú",
            "contaste",
        ),
        Conditional => (
            "Si las circunstancias {other} distintas, {clause}.",
            "If circumstances were different, {clause}.",
            "ser",
            ImperfectSubjunctive,
            "ellas",
            "fueran",
        ),
        PresentSubjunctive => (
            "Todavía {other} posible que {clause}.",
            "It is still possible that {clause}.",
            "ser",
            Present,
            "impersonal",
            "es",
        ),
        ImperfectSubjunctive => (
            "La directora no {other} que {clause}.",
            "The principal didn't expect that {clause}.",
            "esperar",
            Imperfect,
            "ella",
            "esperaba",
        ),
        PresentPerfect => (
            "Los vecinos {other} que últimamente {clause}.",
            "The neighbors say that lately {clause}.",
            "decir",
            Present,
            "ellos",
            "dicen",
        ),
        PastPerfect => (
            "Cuando tú me {other}, ya {clause}.",
            "When you called me, {clause}.",
            "llamar",
            Preterite,
            "tú",
            "llamaste",
        ),
        PreteriteAnterior => (
            "Apenas {clause}, la cronista lo {other} por escrito.",
            "As soon as {clause}, the chronicler put it in writing.",
            "dejar",
            Preterite,
            "ella",
            "dejó",
        ),
        FuturePerfect => (
            "Cuando tú {other} la noticia mañana, ya {clause}.",
            "By the time you get the news tomorrow, {clause}.",
            "recibir",
            PresentSubjunctive,
            "tú",
            "recibas",
        ),
        ConditionalPerfect => (
            "Según nos {other} la testigo, en otras circunstancias {clause}.",
            "According to what the witness told us, under other circumstances {clause}.",
            "explicar",
            Preterite,
            "ella",
            "explicó",
        ),
        PresentPerfectSubjunctive => (
            "No {other} seguro que {clause}.",
            "It is uncertain whether {clause}.",
            "ser",
            Present,
            "impersonal",
            "es",
        ),
        PastPerfectSubjunctive => (
            "A nadie le {other} posible que para entonces {clause}.",
            "No one thought it possible that {clause} by then.",
            "parecer",
            Imperfect,
            "impersonal",
            "parecía",
        ),
        FutureSubjunctive => (
            "Si {clause}, quien dé fe de ello lo {other} por escrito.",
            "If {clause}, whoever attests to it will do so in writing.",
            "hacer",
            Future,
            "él",
            "hará",
        ),
        FuturePerfectSubjunctive => (
            "Si al cierre del plazo {clause}, la autoridad lo {other} en el informe.",
            "If {clause} by the deadline, the authorities will note it in the report.",
            "apuntar",
            Future,
            "ella",
            "apuntará",
        ),
        Gerund | Participle | AffirmativeImperative | NegativeImperative => {
            unreachable!("no paired scenario for this form")
        }
    };
    Pattern {
        sentence,
        english,
        partner: Slot::new(verb, tense, answer).for_subject(subject),
    }
}

// In these scenarios both actions matter to the meaning of the English cue.
fn paired_scenario(verb: &str, form: Form) -> Option<(&'static str, Slot, &'static str)> {
    use Form::*;
    let (sentence, other, tense, subject, answer, english) = match (verb, form) {
        ("trabajar", Imperfect) => (
            "Yo ya ____ antes de que tú me lo {other}.",
            "decir",
            ImperfectSubjunctive,
            "tú",
            "dijeras",
            "I was already working before you told me.",
        ),
        ("salir", PastPerfect) => (
            "Cuando tú {other} a mi casa, yo ya ____ rumbo a la central.",
            "llegar",
            Preterite,
            "tú",
            "llegaste",
            "When you arrived at my house, I had already left for the bus station.",
        ),
        ("comprar", Preterite) => (
            "Yo ____ los boletos mientras tú {other} dónde estacionarte.",
            "buscar",
            Imperfect,
            "tú",
            "buscabas",
            "I bought the tickets while you were looking for a place to park.",
        ),
        ("llamar", Future) => (
            "Mi abuela ____ al consultorio en cuanto yo le {other} el número.",
            "dar",
            PresentSubjunctive,
            "yo",
            "dé",
            "My grandmother will call the clinic as soon as I give her the number.",
        ),
        ("venir", Conditional) => (
            "Mi tía ____ a la comida si nosotros la {other} a buscar a su casa.",
            "ir",
            ImperfectSubjunctive,
            "nosotros",
            "fuéramos",
            "My aunt would come to lunch if we went to pick her up at home.",
        ),
        ("poder", ImperfectSubjunctive) => (
            "Si tú ____ venir, nosotros te {other} en la entrada.",
            "esperar",
            Conditional,
            "nosotros",
            "esperaríamos",
            "If you could come, we would wait for you at the entrance.",
        ),

        ("hacer", PresentPerfect) => (
            "Nosotros ya ____ el mandado, así que tú {other} descansar.",
            "poder",
            Present,
            "tú",
            "puedes",
            "We have already done the grocery shopping, so you can rest.",
        ),
        ("escribir", FuturePerfect) => (
            "Cuando tú {other} de trabajar, yo ya ____ el recado.",
            "terminar",
            PresentSubjunctive,
            "tú",
            "termines",
            "By the time you finish work, I will have written the note.",
        ),
        ("ver", Preterite) => (
            "Nosotros ____ el cerro en cuanto la neblina {other}.",
            "irse",
            Preterite,
            "ella",
            "se fue",
            "We saw the hill as soon as the fog lifted.",
        ),
        ("pedir", Present) => (
            "Cada vez que mi hermano ____ la cuenta, yo {other} la propina.",
            "dejar",
            Present,
            "yo",
            "dejo",
            "Whenever my brother asks for the check, I leave the tip.",
        ),
        ("abrir", Preterite) => (
            "Ayer yo ____ el taller antes de que ustedes {other}.",
            "llegar",
            ImperfectSubjunctive,
            "ustedes",
            "llegaran",
            "Yesterday I opened the workshop before you all arrived.",
        ),
        ("quedar", Imperfect) => (
            "La tienda ____ cerca de donde nosotros {other} el camión cada mañana.",
            "tomar",
            Imperfect,
            "nosotros",
            "tomábamos",
            "The store was near where we used to catch the bus every morning.",
        ),
        ("volver", ConditionalPerfect) => (
            "Yo ____ por mi chamarra si tú me {other} que iba a hacer frío.",
            "decir",
            PastPerfectSubjunctive,
            "tú",
            "hubieras dicho",
            "I would have gone back for my jacket if you had told me it was going to be cold.",
        ),
        ("traer", PresentSubjunctive) => (
            "Mi mamá {other} que nosotros ____ la comida para todos.",
            "querer",
            Present,
            "ella",
            "quiere",
            "My mom wants us to bring food for everyone.",
        ),
        ("ir", Preterite) => (
            "Mientras yo {other} el desayuno, tú ____ por las tortillas.",
            "hacer",
            Imperfect,
            "yo",
            "hacía",
            "While I was making breakfast, you went to get the tortillas.",
        ),
        _ => return None,
    };
    Some((
        sentence,
        Slot::new(other, tense, answer).for_subject(subject),
        english,
    ))
}

fn make_card(row: &Clause, form: Form, paired: bool) -> Result<Card> {
    let mut main = Slot::new(&row.verb, form, &row.answer(form)?).for_subject(&row.subject);
    let (scaffold, other, english) =
        if let Some((sentence, partner, english)) = paired_scenario(&row.verb, form) {
            if row.verb == "trabajar" {
                main.answers.push("estaba trabajando".into());
            }
            (sentence.to_owned(), partner, Some(english.to_owned()))
        } else {
            let p = pattern(form);
            (
                p.sentence.replace("{clause}", &row.clause),
                p.partner,
                Some(p.english.replace("{clause}", &row.english_clause(form))),
            )
        };
    let full = scaffold
        .replace("____", &main.answers[0])
        .replace("{other}", &other.answers[0]);
    let prompt = scaffold.replace("{other}", if paired { "____" } else { &other.answers[0] });
    let slots = if !paired {
        vec![main]
    } else if scaffold.find("____") < scaffold.find("{other}") {
        vec![main, other]
    } else {
        vec![other, main]
    };
    let kind = if paired { "paired" } else { "context" };
    Ok(Card {
        id: format!("context/{}/{}/{kind}", row.verb, form.label()),
        exercise: if paired {
            Exercise::Paired
        } else {
            Exercise::Conjugation
        },
        prompt,
        slots,
        sentence: Some(full),
        subject: None,
        english: Rc::from([]),
        english_sentence: english,
    })
}

pub(crate) fn context_cards(
    verbs: &[String],
    forms: &[Form],
    single: bool,
    paired: bool,
) -> Result<Vec<Card>> {
    let rows: Vec<Clause> = serde_json::from_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/conjugation-drills.json"
    )))?;
    let mut deck = Vec::new();
    for row in &rows {
        for form in TENSES {
            for (enabled, is_pair) in [(single, false), (paired, true)] {
                if !enabled {
                    continue;
                }
                let card = make_card(row, form, is_pair)?;
                if card.slots.iter().any(|s| {
                    (verbs.is_empty() || verbs.contains(&s.verb))
                        && (forms.is_empty() || forms.contains(&s.form))
                }) {
                    deck.push(card);
                }
            }
        }
    }
    Ok(deck)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_catalog_verb_has_two_exercises_in_every_finite_tense() {
        let words: HashSet<_> = super::super::HEADWORDS
            .iter()
            .copied()
            .chain(include_str!("../../verbs/manifest.txt").split_whitespace())
            .chain(
                include_str!("../../data/starter.tsv")
                    .lines()
                    .map(|l| l.split_once('\t').unwrap().0),
            )
            .collect();
        let cards = context_cards(&[], &[], true, true).unwrap();
        let ids: HashSet<_> = cards.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), cards.len());
        for word in &words {
            for form in TENSES {
                for kind in ["context", "paired"] {
                    assert!(
                        ids.contains(format!("context/{word}/{}/{kind}", form.label()).as_str())
                    );
                }
            }
        }
        assert_eq!(cards.len(), words.len() * TENSES.len() * 2);
        for c in cards {
            let n = if c.exercise == Exercise::Paired { 2 } else { 1 };
            let english = c.english_sentence.as_deref().unwrap();
            assert!(
                english.ends_with('.') && !english.contains(['{', '}', '_']),
                "{}",
                c.id
            );
            assert_eq!(c.slots.len(), n);
            assert_eq!(c.prompt.matches("____").count(), n);
            let mut solved = c.prompt.clone();
            for slot in &c.slots {
                assert!(
                    words.contains(slot.verb.as_str()),
                    "missing library verb {}",
                    slot.verb
                );
                assert!(
                    slot.answers
                        .iter()
                        .all(|a| !a.is_empty() && !a.contains('|') && !a.contains('_'))
                );
                solved = solved.replacen("____", &slot.answers[0], 1);
            }
            assert_eq!(Some(solved), c.sentence);
        }
    }

    #[test]
    fn english_cues_match_the_inflected_clause_and_preserve_the_spanish_blanks() {
        let rows: Vec<Clause> = serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/conjugation-drills.json"
        )))
        .unwrap();
        for (verb, form, cue) in [
            (
                "alegar",
                Form::Present,
                "The teacher knows that the defense cites a lack of evidence.",
            ),
            (
                "conocer",
                Form::Preterite,
                "Yesterday, the manager said that you met the director.",
            ),
            (
                "conocer",
                Form::Imperfect,
                "Back then, no one knew that you knew the director.",
            ),
            (
                "saber",
                Form::FuturePerfectSubjunctive,
                "If we have found out the answer by the deadline, the authorities will note it in the report.",
            ),
            (
                "haber",
                Form::PresentPerfect,
                "The neighbors say that lately there has been enough water in the cistern.",
            ),
            (
                "trabajar",
                Form::Imperfect,
                "I was already working before you told me.",
            ),
        ] {
            let row = rows.iter().find(|r| r.verb == verb).unwrap();
            let single = make_card(row, form, false).unwrap();
            let pair = make_card(row, form, true).unwrap();
            assert_eq!(single.english_sentence.as_deref(), Some(cue));
            assert_eq!(pair.english_sentence, single.english_sentence);
            assert_eq!(pair.sentence, single.sentence);
            assert_eq!(single.prompt.matches("____").count(), 1);
            assert_eq!(pair.prompt.matches("____").count(), 2);
        }
    }

    #[test]
    fn parallel_actions_accept_natural_variants_in_the_correct_blank() {
        let mut cards =
            context_cards(&["trabajar".into()], &[Form::Imperfect], false, true).unwrap();
        assert_eq!(cards.len(), 1);
        let c = cards.pop().unwrap();
        assert_eq!(c.prompt, "Yo ya ____ antes de que tú me lo ____.");
        assert!(c.slots[0].accepts("  ESTABA  trabajando "));
        assert!(c.slots[0].accepts("trabajaba"));
        assert!(c.slots[1].accepts("dijeses"));
        assert!(c.slots[1].accepts("dijeras"));
        assert!(!c.slots[1].accepts("dijiste"));
        assert!(!c.slots[0].accepts("dijeras"));
        assert!(
            context_cards(
                &["decir".into()],
                &[Form::ImperfectSubjunctive],
                false,
                true
            )
            .unwrap()
            .iter()
            .any(|other| other.id == c.id)
        );
    }

    #[test]
    fn compound_pronominal_irregular_and_impersonal_forms() {
        let rows: Vec<Clause> = serde_json::from_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/conjugation-drills.json"
        )))
        .unwrap();
        for (word, form, answers) in [
            (
                "arrepentirse",
                Form::PastPerfectSubjunctive,
                vec!["me hubiera arrepentido", "me hubiese arrepentido"],
            ),
            ("hacer", Form::PresentPerfect, vec!["hemos hecho"]),
            ("haber", Form::Present, vec!["hay"]),
            ("haber", Form::FuturePerfect, vec!["habrá habido"]),
            ("venir", Form::Preterite, vec!["vino"]),
            ("abastecer", Form::PresentSubjunctive, vec!["abastezca"]),
            (
                "adecuar",
                Form::PresentSubjunctive,
                vec!["adecúe", "adecue"],
            ),
            ("avergonzar", Form::PresentSubjunctive, vec!["avergüence"]),
            ("ir", Form::FutureSubjunctive, vec!["fueres"]),
            ("ser", Form::PastPerfect, vec!["habías sido"]),
        ] {
            let row = rows.iter().find(|r| r.verb == word).unwrap();
            let card = make_card(row, form, false).unwrap();
            for answer in answers {
                assert!(card.slots[0].accepts(answer), "{word} {form:?}: {answer}");
            }
        }
    }
}
