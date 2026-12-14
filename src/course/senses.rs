use super::{Course, Exercise, Kind, normalized, vocabulary::headword};
use anyhow::{Result, ensure};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sense {
    pub context: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub translations: Vec<String>,
    pub answers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub distractors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Serialize)]
pub struct SenseRequest {
    pub word: String,
    pub glosses: Vec<String>,
    pub known: Vec<Sense>,
}

#[derive(Deserialize)]
pub struct WordSenses {
    pub word: String,
    pub senses: Vec<Sense>,
}

impl WordSenses {
    pub fn validate(&self, requested: &str) -> Result<()> {
        ensure!(
            self.word == requested && !self.senses.is_empty(),
            "Missing senses for {requested}"
        );
        let target = format!("«{}»", normalized(requested));
        let mut contexts = HashSet::new();
        let mut translation_sets = HashSet::new();
        for sense in &self.senses {
            let context = normalized(&sense.context);
            ensure!(
                context.matches('«').count() == 1
                    && context.matches('»').count() == 1
                    && context.contains(&target)
                    && context != target
                    && contexts.insert(context),
                "Each sense of {requested} needs a distinct example with «{requested}» in context"
            );
            ensure!(
                !sense.answers.is_empty() && sense.answers.iter().all(|a| !a.trim().is_empty()),
                "Missing English translations for {requested}"
            );
            if let Some(question) = &sense.question {
                let card = sense.card();
                ensure!(
                    !question.trim().is_empty()
                        && (!card.comprehension_question()
                            || card.valid_comprehension_options(&card.choices)),
                    "A comprehension question for {requested} needs three distinct incorrect options"
                );
            } else {
                ensure!(
                    sense.distractors.is_empty(),
                    "Translation cards use short English answers"
                );
                let mut equivalents: Vec<_> = sense
                    .answers
                    .iter()
                    .map(|a| normalized(a).trim_start_matches("to ").to_owned())
                    .collect();
                equivalents.sort();
                equivalents.dedup();
                ensure!(
                    translation_sets.insert(equivalents),
                    "Use a comprehension question to distinguish readings of {requested} with identical translations"
                );
            }
        }
        Ok(())
    }
}

fn bundled() -> &'static BTreeMap<String, Vec<Sense>> {
    static SENSES: OnceLock<BTreeMap<String, Vec<Sense>>> = OnceLock::new();
    SENSES.get_or_init(|| {
        let mut words: BTreeMap<String, Vec<Sense>> =
            serde_json::from_str(include_str!("../../data/word-senses.json"))
                .expect("bundled senses");
        for row in include_str!("../../data/first-senses.tsv").lines() {
            let mut parts = row.split('\t');
            let (word, context, answers) = (
                parts.next().unwrap(),
                parts.next().unwrap(),
                parts.next().unwrap(),
            );
            words.entry(word.into()).or_default().push(Sense {
                distractors: vec![],
                translations: vec![],
                context: context.into(),
                answers: answers.split('|').map(str::to_owned).collect(),
                question: None,
                source: None,
            });
        }
        words
    })
}

#[derive(Default, Clone, Debug, Deserialize, Serialize)]
pub struct ReadingUses {
    pub keys: Vec<String>,
    // None is an older lexical analysis that did not check conjugations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forms: Option<Vec<crate::deck::Slot>>,
    pub hint: String,
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct Inventory(BTreeMap<String, Vec<Sense>>);

impl Inventory {
    pub(super) fn for_word(&self, word: &str) -> impl Iterator<Item = &Sense> {
        self.0
            .get(word)
            .into_iter()
            .flatten()
            .chain(bundled().get(word).into_iter().flatten())
    }

    pub(super) fn lookup(&self, key: &str) -> Option<&Sense> {
        self.for_word(&marked_word(key)?).find(|s| s.context == key)
    }

    pub(super) fn insert(&mut self, sense: Sense) {
        if self.lookup(&sense.context).is_none()
            && let Some(word) = marked_word(&sense.context)
        {
            self.0.entry(word).or_default().push(sense);
        }
    }
}

pub fn marked_word(context: &str) -> Option<String> {
    Some(headword(context.split_once('«')?.1.split_once('»')?.0))
}

impl Sense {
    pub(super) fn card(&self) -> Exercise {
        let mut card = Exercise {
            kind: Kind::Sense,
            instructions: self.question.clone(),
            prompt: self.context.clone(),
            answers: self.answers.clone(),
            sense_id: Some(self.context.clone()),
            translation: None,
            english_cue: None,
            reading: None,
            target_verbs: None,
            choices: vec![],
        };
        if card.comprehension_question() && !self.distractors.is_empty() {
            card.choices.extend(self.answers.first().cloned());
            card.choices.extend(self.distractors.iter().cloned());
            card.choices.shuffle(&mut rand::thread_rng());
        } else {
            card.apply_bundled_options();
        }
        card
    }
}

#[cfg(test)]
pub(super) fn first_card(word: &str) -> Exercise {
    bundled()[word][0].card()
}

impl Exercise {
    pub fn comprehension_question(&self) -> bool {
        self.kind == Kind::Sense
            && self
                .instructions
                .as_deref()
                .is_some_and(|text| text != super::trip::GLOSS_INSTRUCTION)
    }

    fn apply_bundled_options(&mut self) -> bool {
        if !self.comprehension_question() || !self.choices.is_empty() {
            return false;
        }
        for row in include_str!("../../data/comprehension-options.tsv").lines() {
            let mut fields = row.split('\t');
            if fields.next() == Some(self.prompt.as_str())
                && fields.next() == self.instructions.as_deref()
            {
                let choices: Vec<_> = fields.map(str::to_owned).collect();
                if self.valid_comprehension_options(&choices) {
                    self.choices = choices;
                    self.choices.shuffle(&mut rand::thread_rng());
                    return true;
                }
            }
        }
        false
    }

    pub fn valid_comprehension_options(&self, choices: &[String]) -> bool {
        choices.len() == 4
            && choices.iter().all(|c| !c.trim().is_empty())
            && choices
                .iter()
                .map(|c| normalized(c))
                .collect::<HashSet<_>>()
                .len()
                == 4
            && choices.iter().filter(|c| self.accepts(c)).count() == 1
    }
}
impl Exercise {
    pub(crate) fn sense_key(&self) -> Option<&str> {
        (self.kind == Kind::Sense).then(|| self.sense_id.as_deref().unwrap_or(&self.prompt))
    }

    pub(super) fn lexical_key(&self) -> Option<&str> {
        if self.kind == Kind::Introduction {
            self.sense_id.as_deref()
        } else {
            self.sense_key()
        }
    }

    pub(super) fn definition_word(&self) -> Option<String> {
        if self.kind == Kind::Meaning {
            Some(headword(&self.prompt))
        } else {
            marked_word(self.lexical_key()?)
        }
    }

    pub(super) fn needs_reading(&self) -> bool {
        matches!(self.kind, Kind::Sense | Kind::Blank | Kind::MultipleChoice)
            || self.vocabulary_sentence().is_some()
    }
}

impl Course {
    pub fn sense_catalog(&self) -> BTreeMap<String, Vec<Sense>> {
        let mut all = bundled().clone();
        for (word, senses) in &self.inventory.0 {
            all.entry(word.clone())
                .or_default()
                .extend(senses.iter().cloned());
        }
        let active: HashSet<_> = self
            .active
            .iter()
            .filter_map(|e| e.exercise.sense_key())
            .collect();
        let retired: HashSet<_> = self
            .withdrawn
            .iter()
            .filter(|e| e.review.correct == 0)
            .filter_map(|e| e.exercise.sense_key())
            .filter(|key| !active.contains(key))
            .collect();
        for options in all.values_mut() {
            options.retain(|s| !retired.contains(s.context.as_str()));
        }
        all
    }

    pub(super) fn retired_sense(&self, key: &str) -> bool {
        self.withdrawn
            .iter()
            .any(|e| e.review.correct == 0 && e.exercise.sense_key() == Some(key))
            && !self
                .active
                .iter()
                .any(|e| e.exercise.sense_key() == Some(key))
    }

    pub(super) fn restore_sense_inventory(&mut self) -> bool {
        let mut changed = false;
        for entry in self
            .active
            .iter()
            .chain(&self.postponed)
            .chain(&self.withdrawn)
            .map(|e| &e.exercise)
            .chain(&self.waiting)
        {
            if let Some(key) = entry.sense_key()
                && self.inventory.lookup(key).is_none()
            {
                self.inventory.insert(Sense {
                    distractors: vec![],
                    translations: vec![],
                    context: key.into(),
                    answers: entry.answers.clone(),
                    question: entry.instructions.clone(),
                    source: None,
                });
                changed = true;
            }
        }
        // A new comprehension question tests something the older translation could not.
        for entry in self.active.iter_mut().chain(&mut self.postponed) {
            if entry.exercise.instructions.is_none()
                && let Some(key) = entry.exercise.sense_key()
                && let Some(sense) = self.inventory.lookup(key)
                && sense.question.is_some()
            {
                entry.exercise = sense.card();
                entry.review = Default::default();
                changed = true;
            }
        }
        for card in &mut self.waiting {
            if card.instructions.is_none()
                && let Some(key) = card.sense_key()
                && let Some(sense) = self.inventory.lookup(key)
                && sense.question.is_some()
            {
                *card = sense.card();
                changed = true;
            }
        }
        for card in self
            .active
            .iter_mut()
            .chain(&mut self.postponed)
            .map(|e| &mut e.exercise)
            .chain(&mut self.waiting)
        {
            changed |= card.apply_bundled_options();
        }
        changed
    }

    pub(super) fn upgrade_definitions(&mut self) -> bool {
        if self.bare_cards {
            return false;
        }
        self.bare_cards = true;
        let starters: HashSet<_> = include_str!("../../data/first-senses.tsv")
            .lines()
            .filter_map(|row| row.split('\t').nth(1))
            .collect();
        let mut seen: HashSet<_> = self
            .active
            .iter()
            .filter(|e| e.exercise.kind == Kind::Meaning)
            .filter_map(|e| e.exercise.definition_word())
            .collect();
        let mut migrated = Vec::new();
        for mut entry in std::mem::take(&mut self.active) {
            if entry.exercise.kind == Kind::Introduction
                || (entry.review.correct == 0
                    && entry
                        .exercise
                        .sense_key()
                        .is_some_and(|k| starters.contains(k)))
            {
                let word = entry.exercise.definition_word().unwrap();
                if entry.exercise.kind == Kind::Sense {
                    self.postponed.push_back(entry);
                } else {
                    self.withdrawn.push(entry);
                }
                if seen.insert(word.clone()) {
                    migrated.push(self.word_entry(word));
                }
            } else {
                if entry.exercise.kind == Kind::Meaning {
                    self.prepare_word(&mut entry.exercise);
                }
                migrated.push(entry);
            }
        }
        self.active = migrated;
        let old = std::mem::take(&mut self.postponed);
        for entry in old {
            if entry.exercise.kind == Kind::Introduction {
                let word = entry.exercise.definition_word().unwrap();
                self.withdrawn.push(entry);
                if seen.insert(word.clone()) {
                    let bare = self.word_entry(word);
                    self.postponed.push_back(bare);
                }
            } else {
                self.postponed.push_back(entry);
            }
        }
        true
    }

    pub(super) fn queue_related(&mut self, word: &str) {
        let cards: Vec<_> = self.inventory.for_word(word).map(Sense::card).collect();
        for card in cards {
            self.queue(&card);
        }
    }

    pub fn choice_batch(&self, now: u64) -> Vec<Exercise> {
        let mut cards: Vec<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .filter(|e| {
                e.exercise.comprehension_question()
                    && e.exercise.choices.is_empty()
                    && (e.review.due <= now || self.correction_rank(&e.exercise) != usize::MAX)
            })
            .collect();
        cards.sort_by_cached_key(|e| (self.correction_rank(&e.exercise), e.review.due));
        cards
            .into_iter()
            .take(6)
            .map(|e| e.exercise.clone())
            .collect()
    }

    pub fn finish_choices(&mut self, original: &Exercise, mut options: Vec<String>) {
        options.shuffle(&mut rand::thread_rng());
        if let Some(card) = self
            .active
            .iter_mut()
            .chain(&mut self.postponed)
            .map(|e| &mut e.exercise)
            .chain(&mut self.waiting)
            .find(|c| {
                c.same_card(original)
                    && c.prompt == original.prompt
                    && c.instructions == original.instructions
                    && c.choices.is_empty()
                    && c.valid_comprehension_options(&options)
            })
        {
            card.choices = options;
        }
    }

    pub fn sense_batch(&self) -> Vec<SenseRequest> {
        let mut seen = HashSet::new();
        let buffered = self
            .waiting
            .iter()
            .filter(|e| e.kind == Kind::Sense)
            .take(6)
            .count()
            == 6;
        self.active
            .iter()
            .filter(|e| e.exercise.kind == Kind::Meaning && e.exercise.answers.is_empty())
            .chain(self.active.iter().filter(|e| {
                !buffered
                    && matches!(e.exercise.kind, Kind::Sense | Kind::Meaning)
                    && e.review.correct > 0
            }))
            .filter_map(|e| {
                let word = e.exercise.definition_word()?;
                if !seen.insert(word.clone())
                    || (e.exercise.kind == Kind::Sense && self.senses_prepared.contains(&word))
                {
                    return None;
                }
                let known: Vec<_> = self
                    .inventory
                    .for_word(&word)
                    .filter(|s| !self.retired_sense(&s.context))
                    .cloned()
                    .collect();
                if !known.is_empty() && self.senses_prepared.contains(&word) {
                    return None;
                }
                Some(SenseRequest {
                    word,
                    known,
                    glosses: e.exercise.answers.clone(),
                })
            })
            .take(4)
            .collect()
    }

    pub fn queue_senses(&mut self, item: WordSenses) {
        if !self
            .active
            .iter()
            .any(|e| e.exercise.definition_word().as_ref() == Some(&item.word))
        {
            return;
        }
        self.senses_prepared.insert(item.word.clone());
        for sense in item.senses {
            let key = sense.context.clone();
            self.inventory.insert(sense);
            if let Some(canonical) = self.inventory.lookup(&key) {
                self.queue(&canonical.card());
            }
        }
        self.refresh_word(&item.word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::vocabulary::PreparedVocabulary;
    use crate::course::{Entry, Store};
    use crate::review::{Review, save_state};
    use serde_json::json;

    fn entry(exercise: Exercise) -> Entry {
        Entry {
            exercise,
            review: Review::default(),
        }
    }
    fn bare() -> Exercise {
        serde_json::from_value(
            json!({"kind":"meaning","prompt":"tratar","answers":["to try","to treat"]}),
        )
        .unwrap()
    }

    #[test]
    fn comprehension_waits_for_four_choices_and_preserves_reading_credit() {
        let mut c = Course::starter();
        let mut card = super::first_card("tratar");
        card.instructions = Some("What does the situation tell you?".into());
        card.answers = vec!["With respect".into(), "Respectfully".into()];
        card.reading = Some(Box::new(ReadingUses {
            forms: Some(vec![]),
            ..Default::default()
        }));
        card.choices.clear();
        c.active[0].exercise = card.clone();
        c.assign_card_ids();
        let id = c.card_id(&card);
        assert!(!c.prerequisites_met(&card));
        assert!(c.choice_batch(1).iter().any(|e| e.same_card(&card)));
        c.finish_choices(
            &card,
            vec![
                "With respect",
                "Respectfully",
                "With impatience",
                "With suspicion",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        );
        assert!(c.active[0].exercise.choices.is_empty());
        c.finish_choices(
            &card,
            vec![
                "With respect",
                "With impatience",
                "With suspicion",
                "With indifference",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        );
        let ready = &c.active[0].exercise;
        assert!(ready.validate().is_ok() && c.prerequisites_met(ready));
        assert_eq!(c.card_id(ready), id);
        assert_eq!(card.practiced_skill(), ready.practiced_skill());
        assert!(c.record_answer(0, "With respect", 1));
        assert_eq!(c.active[0].review.correct, 1);
    }

    #[test]
    fn migration_assigns_no_specific_reading_to_a_bare_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut course = Course::default();
        let mut parent = entry(bare());
        parent.review.grade(true, 100);
        course.active.push(parent);
        save_state(&dir.path().join("course.json"), &course).unwrap();
        let store = Store::open_at(&path, &[], &[], &[]).unwrap();
        let card = &store.course.active[0];
        assert_eq!(card.exercise.kind, Kind::Meaning);
        assert_eq!(card.review.correct, 1);
        assert!(card.exercise.grade("try"));
        assert!(card.exercise.grade("provide medical care for"));
        assert!(!store.course.practiced_skills(true).contains(
            &super::super::vocabulary::Skill::Sense(bundled()["tratar"][0].context.clone())
        ));
    }

    #[test]
    fn broad_verb_credit_and_sentence_specific_credit_are_distinct() {
        let mut course = Course::default();
        let senses = &bundled()["tratar"];
        let medical = senses[0].clone();
        let attempt = senses[1].clone();
        let mut known = entry(attempt.card());
        known.review.grade(true, 100);
        course.active.push(known);
        let drill:Exercise=serde_json::from_value(json!({"kind":"conjugation","conjugation":{"id":"tratar/preterite/conjugation/él","slots":[{"verb":"tratar","form":"preterite","subject":"ella","answers":["trató"]}],"sentence":null},"prompt":"tratar + ella + preterite = ____","answers":[]})).unwrap();
        assert!(course.prerequisites_met(&drill));
        let sentence:Exercise=serde_json::from_value(json!({"kind":"conjugation","conjugation":{"id":"medical","slots":[{"verb":"tratar","form":"preterite","subject":"ella","answers":["trató"]}],"sentence":"Ella lo trató."},"prompt":"Ella lo ____.","answers":[]})).unwrap();
        course.active.push(entry(sentence));
        let task = course.vocabulary_batch(101).pop().unwrap();
        course.finish_vocabulary_task(PreparedVocabulary {
            forms: vec![],
            task,
            senses: vec![medical.clone()],
            hint: "She is his doctor.".into(),
            words: vec![],
            verbs: vec![],
            subjects: vec![],
        });
        let mut successful = entry(drill);
        successful.review.grade(true, 100);
        course.active.push(successful);
        assert!(!course.prerequisites_met(&course.active[1].exercise));
        assert!(course.stage_prerequisites(None));
        course.mark_test_contexts_analyzed();
        assert_eq!(course.next(101), Some(1));
        assert!(!course.active[1].exercise.grade("to try"));
        course.record(1, false, 101);
        assert!(!course.prerequisites_met(&course.postponed[0].exercise));
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        course.record(1, true, 161);
        let next = course.next(161).unwrap();
        assert_eq!(
            course.active[next].exercise.conjugation().unwrap().id,
            "medical"
        );
        assert_eq!(
            course.active[next].exercise.reading.as_ref().unwrap().hint,
            "She is his doctor."
        );
    }

    #[test]
    fn a_new_expression_is_shared_by_exercises_and_gets_one_review_record() {
        let mut course = Course::default();
        let sense = Sense {
            distractors: vec![],
            translations: vec![],
            context: "Con dos hijos y doble turno, a veces no puedo «dar abasto».".into(),
            answers: vec!["to keep up".into(), "to manage".into()],
            question: None,
            source: None,
        };
        for prompt in [
            "Con tantos pedidos no doy ____.",
            "Con dos cajas abiertas ya damos ____.",
        ] {
            let e: Exercise = serde_json::from_value(
                json!({"kind":"blank","prompt":prompt,"answers":["abasto"],"target_verbs":[]}),
            )
            .unwrap();
            course.active.push(entry(e));
        }
        for task in course.vocabulary_batch(100) {
            course.finish_vocabulary_task(PreparedVocabulary {
                forms: vec![],
                task,
                words: vec![],
                subjects: vec![],
                verbs: vec![],
                senses: vec![sense.clone()],
                hint: String::new(),
            });
        }
        assert_eq!(course.sense_catalog()["dar abasto"].len(), 1);
        assert!(course.stage_prerequisites(None));
        assert_eq!(
            course
                .active
                .iter()
                .filter(|e| e.exercise.kind == Kind::Meaning)
                .count(),
            1
        );
        assert!(course.record_answer(0, "to keep up", 100));
        assert!(course.prerequisites_met(&course.active[1].exercise));
        assert!(course.prerequisites_met(&course.postponed[0].exercise));
    }

    #[test]
    fn reference_examples_and_comprehension_answers_are_separate() {
        for (word, senses) in bundled() {
            WordSenses {
                word: word.clone(),
                senses: senses.clone(),
            }
            .validate(word)
            .unwrap();
        }
        let manner = bundled()["tratar"][2].card();
        assert!(manner.instructions.as_deref().unwrap().contains("How"));
        assert!(manner.grade("respectfully"));
        assert!(!manner.grade("to treat"));
        let tap = bundled()["llave"][1].card();
        assert!(tap.grade("faucet"));
        assert!(!tap.grade("key"));
    }
}
