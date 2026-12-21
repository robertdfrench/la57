mod conjugation;
pub(crate) use conjugation::context_cards;

use std::{collections::BTreeMap, rc::Rc};

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

include!(concat!(env!("OUT_DIR"), "/verb_data.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Present,
    Preterite,
    Imperfect,
    Future,
    Conditional,
    PresentSubjunctive,
    ImperfectSubjunctive,
    PresentPerfect,
    PastPerfect,
    PreteriteAnterior,
    FuturePerfect,
    ConditionalPerfect,
    PresentPerfectSubjunctive,
    PastPerfectSubjunctive,
    FutureSubjunctive,
    FuturePerfectSubjunctive,
    AffirmativeImperative,
    NegativeImperative,
    Gerund,
    Participle,
}

impl Form {
    fn finite(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Present => ("indicative", "present"),
            Self::Preterite => ("indicative", "preterite"),
            Self::Imperfect => ("indicative", "imperfect"),
            Self::Future => ("indicative", "future"),
            Self::Conditional => ("indicative", "conditional"),
            Self::PresentSubjunctive => ("subjunctive", "present"),
            Self::ImperfectSubjunctive => ("subjunctive", "imperfect"),
            _ => return None,
        })
    }

    pub fn is_tense(self) -> bool {
        !matches!(self, Self::Gerund | Self::Participle)
    }

    pub fn spanish_label(self) -> &'static str {
        match self {
            Self::Present => "presente",
            Self::Preterite => "pretérito",
            Self::Imperfect => "copretérito",
            Self::Future => "futuro",
            Self::Conditional => "pospretérito",
            Self::PresentSubjunctive => "presente de subjuntivo",
            Self::ImperfectSubjunctive => "pretérito imperfecto de subjuntivo",
            Self::PresentPerfect => "antepresente",
            Self::PastPerfect => "antecopretérito",
            Self::PreteriteAnterior => "antepretérito",
            Self::FuturePerfect => "antefuturo",
            Self::ConditionalPerfect => "antepospretérito",
            Self::PresentPerfectSubjunctive => "pretérito perfecto de subjuntivo",
            Self::PastPerfectSubjunctive => "pretérito pluscuamperfecto de subjuntivo",
            Self::FutureSubjunctive => "futuro de subjuntivo",
            Self::FuturePerfectSubjunctive => "futuro perfecto de subjuntivo",
            Self::AffirmativeImperative => "imperativo afirmativo",
            Self::NegativeImperative => "imperativo negativo",
            Self::Gerund => "gerundio",
            Self::Participle => "participio",
        }
    }

    pub fn label(self) -> String {
        self.to_possible_value()
            .expect("form has a name")
            .get_name()
            .to_owned()
    }
}

const FORMS: [Form; 9] = [
    Form::Present,
    Form::Preterite,
    Form::Imperfect,
    Form::Future,
    Form::Conditional,
    Form::PresentSubjunctive,
    Form::ImperfectSubjunctive,
    Form::Gerund,
    Form::Participle,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Exercise {
    Conjugation,
    Nonfinite,
    Sentence,
    Paired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub verb: String,
    pub form: Form,
    pub answers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

impl Slot {
    fn new(verb: &str, form: Form, answer: &str) -> Self {
        let mut answers: Vec<_> = answer.split('|').map(str::to_owned).collect();
        if matches!(
            form,
            Form::ImperfectSubjunctive | Form::PastPerfectSubjunctive
        ) {
            let primary = &answers[0];
            if let Some(alternate) = primary.split_whitespace().find_map(|word| {
                conjugation::subjunctive_variant(word, false)
                    .map(|alt| primary.replacen(word, &alt, 1))
            }) {
                answers.push(alternate);
            }
        }
        Self {
            verb: verb.into(),
            form,
            answers,
            subject: None,
        }
    }

    fn for_subject(mut self, subject: &str) -> Self {
        self.subject = Some(subject.to_owned());
        self
    }

    // The catalog uses one paradigm for él/ella/usted and one for ellos/ellas/ustedes.
    // Identical spellings across paradigms (e.g. yo/ella trabajaba) stay distinct.
    pub fn person(&self) -> Option<&'static str> {
        match self.subject.as_deref()? {
            "yo" => Some("yo"),
            "tú" => Some("tú"),
            "él" | "ella" | "Ud" | "Ud." | "usted" => Some("él"),
            "nosotros" | "nosotras" => Some("nosotros"),
            "ellos" | "ellas" | "Uds." | "ustedes" => Some("Uds."),
            "impersonal" => Some("impersonal"),
            _ => None,
        }
    }

    pub fn accepts(&self, input: &str) -> bool {
        let input = crate::course::normalized(input);
        self.answers
            .iter()
            .any(|a| crate::course::normalized(a) == input)
    }

    pub fn cue(&self, mx: bool) -> String {
        let label = if mx {
            self.form.spanish_label().to_owned()
        } else {
            self.form.label().replace('-', " ")
        };
        let register = if matches!(
            self.form,
            Form::PreteriteAnterior | Form::FutureSubjunctive | Form::FuturePerfectSubjunctive
        ) {
            if mx {
                " (poco común, formal)"
            } else {
                " (rare, formal)"
            }
        } else {
            ""
        };
        format!("{} · {label}{register}", self.verb)
    }
}

#[derive(Clone, Debug)]
pub struct Card {
    pub id: String,
    pub slots: Vec<Slot>,
    pub exercise: Exercise,
    pub prompt: String,
    pub sentence: Option<String>,
    pub subject: Option<String>,
    pub english: Rc<[String]>,
    pub english_sentence: Option<String>,
}

#[derive(Deserialize)]
struct Moods<T> {
    indicative: BTreeMap<String, T>,
    subjunctive: BTreeMap<String, T>,
}

impl<T> Moods<T> {
    fn get(&self, mood: &str, tense: &str) -> Result<&T> {
        let tenses = if mood == "indicative" {
            &self.indicative
        } else {
            &self.subjunctive
        };
        tenses
            .get(tense)
            .with_context(|| format!("missing {mood} {tense}"))
    }
}

#[derive(Deserialize)]
struct Conjugations {
    gerund: String,
    participle: String,
    #[serde(flatten)]
    moods: Moods<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct Example {
    full: String,
    blanked: String,
    subject: Option<String>,
    english: String,
}

impl Example {
    fn answer(&self) -> Result<&str> {
        ensure!(
            !self.english.trim().is_empty() && !self.english.contains("____"),
            "missing complete English cue"
        );
        let (before, after) = self.blanked.split_once("____").context("missing blank")?;
        ensure!(!after.contains("____"), "more than one blank");
        self.full
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
            .filter(|answer| !answer.trim().is_empty())
            .context("blanked sentence differs from the full sentence outside the blank")
    }
}

#[derive(Deserialize)]
struct Examples {
    gerundo: Vec<Example>,
    participle: Vec<Example>,
    #[serde(flatten)]
    moods: Moods<Vec<Example>>,
}

#[derive(Deserialize)]
struct Verb {
    infinitive: String,
    english: Vec<String>,
    conjugations: Conjugations,
    examples: Examples,
    pronominal_gerunds: Option<BTreeMap<String, String>>,
}

impl Verb {
    fn cards(&self) -> Result<Vec<Card>> {
        let mut cards = Vec::new();
        let english: Rc<[String]> = self.english.clone().into();
        for form in FORMS {
            let verb = &self.infinitive;
            let label = form.label();
            let examples = if let Some((mood, tense)) = form.finite() {
                for (subject, answer) in self.conjugations.moods.get(mood, tense)? {
                    cards.push(Card {
                        id: format!("{verb}/{label}/conjugation/{subject}"),
                        slots: vec![Slot::new(verb, form, answer).for_subject(subject)],
                        exercise: Exercise::Conjugation,
                        prompt: format!("{verb} + {subject} + {label} = ____"),
                        sentence: None,
                        subject: None,
                        english: Rc::clone(&english),
                        english_sentence: None,
                    });
                }
                self.examples.moods.get(mood, tense)?
            } else {
                let (answer, examples) = if form == Form::Gerund {
                    (&self.conjugations.gerund, &self.examples.gerundo)
                } else {
                    (&self.conjugations.participle, &self.examples.participle)
                };
                if let Some(gerunds) = self
                    .pronominal_gerunds
                    .as_ref()
                    .filter(|_| form == Form::Gerund)
                {
                    for (subject, answer) in gerunds {
                        cards.push(Card {
                            id: format!("{verb}/{label}/nonfinite/{subject}"),
                            slots: vec![Slot::new(verb, form, answer)],
                            exercise: Exercise::Nonfinite,
                            prompt: format!(
                                "{label}({verb}) + {subject} (pronoun attached) = ____"
                            ),
                            sentence: None,
                            subject: None,
                            english: Rc::clone(&english),
                            english_sentence: None,
                        });
                    }
                } else {
                    cards.push(Card {
                        id: format!("{verb}/{label}/nonfinite"),
                        slots: vec![Slot::new(verb, form, answer)],
                        exercise: Exercise::Nonfinite,
                        prompt: format!("{label}({verb}) = ____"),
                        sentence: None,
                        subject: None,
                        english: Rc::clone(&english),
                        english_sentence: None,
                    });
                }
                examples
            };
            for example in examples {
                let answer = example
                    .answer()
                    .with_context(|| format!("example {:?}", example.blanked))?;
                cards.push(Card {
                    id: format!(
                        "{verb}/{label}/sentence/{}/{}",
                        example.blanked, example.full
                    ),
                    slots: vec![Slot {
                        subject: example.subject.clone(),
                        ..Slot::new(verb, form, answer)
                    }],
                    exercise: Exercise::Sentence,
                    prompt: example.blanked.clone(),
                    sentence: Some(example.full.clone()),
                    subject: example.subject.clone(),
                    english: Rc::clone(&english),
                    english_sentence: Some(example.english.clone()),
                });
            }
        }
        Ok(cards)
    }
}

// Historical sentence IDs contain the exact blanked and completed sentences,
// even when the example has since been edited or its verb table was retired.
pub fn restore_retired(id: &str) -> Option<Card> {
    let mut parts = id.splitn(4, '/');
    let verb = parts.next()?;
    let form = Form::from_str(parts.next()?, false).ok()?;
    let kind = parts.next()?;
    let detail = parts.next()?;
    let (exercise, prompt, sentence, answer) = match kind {
        "sentence" => {
            let (prompt, full) = detail.split_once('/')?;
            let (before, after) = prompt.split_once("____")?;
            let answer = full.strip_prefix(before)?.strip_suffix(after)?;
            if answer.is_empty() || after.contains("____") {
                return None;
            }
            (
                Exercise::Sentence,
                prompt.to_owned(),
                Some(full.to_owned()),
                answer,
            )
        }
        "conjugation" if verb == "haber" => {
            let answer = conjugation::auxiliary(form, detail)?;
            (
                Exercise::Conjugation,
                format!("haber (auxiliary) + {detail} + {} = ____", form.label()),
                None,
                answer,
            )
        }
        _ => return None,
    };
    Some(Card {
        id: id.into(),
        slots: vec![Slot {
            subject: (kind == "conjugation").then(|| detail.to_owned()),
            ..Slot::new(verb, form, answer)
        }],
        exercise,
        prompt,
        sentence,
        subject: None,
        english: Rc::from([]),
        english_sentence: None,
    })
}

pub fn load(verbs: &[String], forms: &[Form], exercises: &[Exercise]) -> Result<Vec<Card>> {
    let mut deck = Vec::new();

    for &(filename, json) in VERBS {
        let stem = filename
            .strip_suffix(".json")
            .expect("embedded JSON filename");
        if !verbs.is_empty() && !verbs.iter().any(|verb| verb == stem) {
            continue;
        }
        let verb: Verb =
            serde_json::from_str(json).with_context(|| format!("reading embedded {filename}"))?;
        ensure!(
            verb.infinitive == stem,
            "{filename}: infinitive does not match filename"
        );

        deck.extend(
            verb.cards()
                .with_context(|| format!("reading embedded {filename}"))?
                .into_iter()
                .filter(|card| forms.is_empty() || forms.contains(&card.slots[0].form))
                .filter(|card| exercises.is_empty() || exercises.contains(&card.exercise)),
        );
    }
    let include_single = exercises.is_empty() || exercises.contains(&Exercise::Conjugation);
    let include_pair = exercises.is_empty() || exercises.contains(&Exercise::Paired);
    if include_single || include_pair {
        deck.extend(context_cards(verbs, forms, include_single, include_pair)?);
    }
    let missing: Vec<_> = verbs
        .iter()
        .filter(|verb| !HEADWORDS.contains(&verb.as_str()))
        .collect();
    ensure!(
        missing.is_empty(),
        "verbs missing from the embedded database: {missing:?}"
    );
    ensure!(
        !deck.is_empty(),
        "no practice cards match the database and filters"
    );
    let mut seen = std::collections::HashSet::new();
    deck.retain(|card| seen.insert(card.id.clone()));
    Ok(deck)
}
