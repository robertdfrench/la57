use std::{collections::BTreeMap, rc::Rc};

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::Deserialize;

include!(concat!(env!("OUT_DIR"), "/verb_data.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Form {
    Present,
    Preterite,
    Imperfect,
    Future,
    Conditional,
    PresentSubjunctive,
    ImperfectSubjunctive,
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
            Self::Gerund | Self::Participle => return None,
        })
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
}

pub struct Card {
    pub id: String,
    pub verb: String,
    pub form: Form,
    pub exercise: Exercise,
    pub prompt: String,
    pub answer: String,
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
                        verb: verb.clone(),
                        form,
                        exercise: Exercise::Conjugation,
                        prompt: format!("{verb} + {subject} + {label} = ____"),
                        answer: answer.clone(),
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
                            verb: verb.clone(),
                            form,
                            exercise: Exercise::Nonfinite,
                            prompt: format!(
                                "{label}({verb}) + {subject} (pronoun attached) = ____"
                            ),
                            answer: answer.clone(),
                            sentence: None,
                            subject: None,
                            english: Rc::clone(&english),
                            english_sentence: None,
                        });
                    }
                } else {
                    cards.push(Card {
                        id: format!("{verb}/{label}/nonfinite"),
                        verb: verb.clone(),
                        form,
                        exercise: Exercise::Nonfinite,
                        prompt: format!("{label}({verb}) = ____"),
                        answer: answer.clone(),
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
                    verb: verb.clone(),
                    form,
                    exercise: Exercise::Sentence,
                    prompt: example.blanked.clone(),
                    answer: answer.to_owned(),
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

pub fn load(verbs: &[String], forms: &[Form], exercises: &[Exercise]) -> Result<Vec<Card>> {
    let mut deck = Vec::new();
    let mut found = Vec::new();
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
        found.push(verb.infinitive.clone());
        deck.extend(
            verb.cards()
                .with_context(|| format!("reading embedded {filename}"))?
                .into_iter()
                .filter(|card| forms.is_empty() || forms.contains(&card.form))
                .filter(|card| exercises.is_empty() || exercises.contains(&card.exercise)),
        );
    }
    let missing: Vec<_> = verbs.iter().filter(|verb| !found.contains(verb)).collect();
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
