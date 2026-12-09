use super::{Course, Exercise, Kind, normalized, vocabulary::headword};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
pub struct Sense {
    pub context: String,
    pub answers: Vec<String>,
}

#[derive(Serialize)]
pub struct SenseRequest {
    pub word: String,
    pub glosses: Vec<String>,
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
        }
        Ok(())
    }
}

fn bundled() -> &'static BTreeMap<String, Vec<Sense>> {
    static SENSES: OnceLock<BTreeMap<String, Vec<Sense>>> = OnceLock::new();
    SENSES.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/word-senses.json"))
            .expect("valid bundled word senses")
    })
}

impl Exercise {
    fn add_sense_answers(&mut self, senses: &[Sense]) -> bool {
        let before = self.answers.len();
        for answer in senses.iter().flat_map(|s| &s.answers) {
            if !self.accepts(answer) {
                self.answers.push(answer.clone());
            }
        }
        self.answers.len() != before
    }

    pub(super) fn add_bundled_meanings(&mut self) -> bool {
        self.kind == Kind::Meaning
            && bundled()
                .get(&headword(&self.prompt))
                .is_some_and(|senses| self.add_sense_answers(senses))
    }
}

impl Course {
    // Older saves record success on the general meaning card, without the answer
    // the learner gave. Every contextual card therefore starts with its own review.
    pub(super) fn prepare_bundled_senses(&mut self) -> bool {
        let mut changed = false;
        for entry in &mut self.active {
            changed |= entry.exercise.add_bundled_meanings();
        }
        let words: Vec<_> = self
            .active
            .iter()
            .filter(|e| e.exercise.kind == Kind::Meaning && e.review.correct > 0)
            .map(|e| headword(&e.exercise.prompt))
            .filter(|w| !self.senses_prepared.contains(w) && bundled().contains_key(w))
            .collect();
        changed |= !words.is_empty();
        for word in words {
            self.queue_bundled_senses(word);
        }
        changed
    }

    pub(super) fn queue_bundled_senses(&mut self, word: String) {
        if let Some(senses) = bundled().get(&word) {
            self.queue_senses(WordSenses {
                word,
                senses: senses.clone(),
            });
        }
    }

    pub fn sense_batch(&self) -> Vec<SenseRequest> {
        // Keep a small supply ahead of admissions, even for a large saved course.
        if self
            .waiting
            .iter()
            .filter(|e| e.kind == Kind::Sense)
            .take(6)
            .count()
            == 6
        {
            return Vec::new();
        }
        self.active
            .iter()
            .filter(|e| e.exercise.kind == Kind::Meaning && e.review.correct > 0)
            .filter_map(|e| {
                let word = headword(&e.exercise.prompt);
                (!self.senses_prepared.contains(&word)).then(|| SenseRequest {
                    word,
                    glosses: e.exercise.answers.clone(),
                })
            })
            .take(4)
            .collect()
    }

    pub fn queue_senses(&mut self, item: WordSenses) {
        let Some(parent) = self.active.iter_mut().find(|e| {
            e.exercise.kind == Kind::Meaning
                && e.review.correct > 0
                && headword(&e.exercise.prompt) == item.word
        }) else {
            return;
        };
        if !self.senses_prepared.insert(item.word) {
            return;
        }
        parent.exercise.add_sense_answers(&item.senses);
        if item.senses.len() > 1 {
            for sense in item.senses {
                self.queue(&Exercise {
                    kind: Kind::Sense,
                    instructions: None,
                    prompt: sense.context,
                    target_verbs: None,
                    answers: sense.answers,
                    choices: vec![],
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{Entry, Store};
    use crate::review::{Review, save_state};

    fn definition(word: &str, answer: &str) -> Entry {
        Entry {
            exercise: Exercise {
                kind: Kind::Meaning,
                instructions: None,
                prompt: word.into(),
                answers: vec![answer.into()],
                target_verbs: None,
                choices: vec![],
            },
            review: Review::default(),
        }
    }

    #[test]
    fn existing_tratar_history_unlocks_independent_context_cards_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut course = Course {
            writing_turn: true,
            ..Default::default()
        };
        let mut tratar = definition("tratar", "to try");
        tratar.review.grade(true, 100);
        course.active.push(tratar);
        save_state(&dir.path().join("course.json"), &course).unwrap();
        let mut store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert!(store.course.active[0].exercise.grade("to try"));
        assert_eq!(store.course.active[0].review.correct, 1);
        let index = store.next_review(101).unwrap().unwrap();
        let medical = &store.course.active[index];
        assert_eq!(medical.exercise.kind, Kind::Sense);
        assert_eq!(medical.review.correct, 0);
        assert!(medical.exercise.grade("provide medical care for"));
        assert!(medical.exercise.grade("to treat"));
        assert!(!medical.exercise.grade("to try"));
        store.course.record(index, false, 101);
        store.save().unwrap();
        drop(store);

        let mut store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert_eq!(store.next_review(160).unwrap(), None);
        assert_eq!(store.next_review(161).unwrap(), Some(index));
        assert_eq!(store.course.active[index].review.incorrect, 1);
        assert_eq!(store.course.waiting.len(), bundled()["tratar"].len() - 1);
        let attempt = store
            .course
            .waiting
            .iter()
            .find(|e| e.grade("to attempt"))
            .unwrap();
        assert!(attempt.grade("try"));
        assert!(!attempt.grade("provide medical care for"));
        assert!(store.course.sense_batch().is_empty());
        store.course.record(index, true, 161);
        assert_eq!(store.course.active[index].review.correct, 1);
        assert_eq!(store.course.active[0].review.correct, 1);
    }

    #[test]
    fn synonyms_stay_on_one_card_and_new_words_can_have_multiple_senses() {
        for (word, senses) in bundled() {
            WordSenses {
                word: word.clone(),
                senses: senses.clone(),
            }
            .validate(word)
            .unwrap();
        }
        let mut course = Course::default();
        course.active.push(definition("moretón", "bruise"));
        course.active.push(definition("la llave", "key"));
        assert!(course.sense_batch().is_empty());
        for entry in &mut course.active {
            entry.review.grade(true, 100);
        }
        let words: Vec<_> = course.sense_batch().into_iter().map(|r| r.word).collect();
        assert_eq!(words, ["moretón", "llave"]);
        course.queue_senses(WordSenses {
            word: "moretón".into(),
            senses: vec![Sense {
                context: "Me salió un «moretón» en la rodilla.".into(),
                answers: vec!["bruise".into(), "contusion".into()],
            }],
        });
        assert!(course.waiting.is_empty());
        assert!(course.active[0].exercise.grade("contusion"));
        course.queue_senses(WordSenses {
            word: "llave".into(),
            senses: vec![
                Sense {
                    context: "Perdí la «llave» de la puerta.".into(),
                    answers: vec!["key".into()],
                },
                Sense {
                    context: "Cierra la «llave» para que no se tire el agua.".into(),
                    answers: vec!["tap".into(), "faucet".into()],
                },
            ],
        });
        assert_eq!(course.waiting.len(), 2);
        assert!(course.waiting[1].grade("faucet"));
        assert!(!course.waiting[1].grade("key"));
        assert!(course.sense_batch().is_empty());
    }
}
