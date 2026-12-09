use super::{Course, Entry, Exercise, Kind, normalized};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::OnceLock,
};

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct Vocabulary {
    meanings: BTreeMap<String, Vec<String>>,
    sentences: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct Word {
    pub headword: String,
    pub meanings: Vec<String>,
}

pub fn headword(text: &str) -> String {
    let text = normalized(text);
    // Topic vocabulary may already have been saved with a noun's article.
    if let Some((article, noun)) = text.split_once(' ')
        && matches!(article, "el" | "la" | "los" | "las")
        && !noun.contains(' ')
    {
        return noun.to_owned();
    }
    text
}

impl Exercise {
    pub fn vocabulary_sentence(&self) -> Option<&str> {
        self.conjugation()
            .filter(|c| c.requires_sentence())?
            .sentence
            .as_deref()
    }
}

impl Vocabulary {
    pub(super) fn remember(&mut self, sentence: String, words: Vec<Word>) {
        let mut required = Vec::new();
        for word in words {
            let key = headword(&word.headword);
            let answers = self.meanings.entry(key.clone()).or_default();
            for meaning in word.meanings {
                if !answers
                    .iter()
                    .any(|a| normalized(a) == normalized(&meaning))
                {
                    answers.push(meaning.trim().into());
                }
            }
            if !required.contains(&key) {
                required.push(key);
            }
        }
        self.sentences.insert(sentence, required);
    }

    fn bundled() -> &'static Self {
        static BUNDLED: OnceLock<Vocabulary> = OnceLock::new();
        BUNDLED.get_or_init(|| {
            serde_json::from_str(include_str!("../../data/sentence-vocabulary.json"))
                .expect("valid bundled sentence vocabulary")
        })
    }

    fn required(&self, sentence: &str) -> Option<&Vec<String>> {
        self.sentences
            .get(sentence)
            .or_else(|| Self::bundled().sentences.get(sentence))
    }

    fn glosses(&self, word: &str) -> impl Iterator<Item = &String> {
        self.meanings
            .get(word)
            .into_iter()
            .chain(Self::bundled().meanings.get(word))
            .flatten()
    }
}

impl Course {
    pub fn remember_vocabulary(&mut self, sentence: String, words: Vec<Word>) {
        self.vocabulary.remember(sentence.clone(), words);
        let required = &self.vocabulary.sentences[&sentence];
        for card in self
            .active
            .iter_mut()
            .map(|e| &mut e.exercise)
            .chain(&mut self.waiting)
        {
            if card.kind != Kind::Meaning {
                continue;
            }
            let key = headword(&card.prompt);
            if required.contains(&key) && !self.withdrawn.iter().any(|e| e.exercise.same_card(card))
            {
                for answer in self.vocabulary.glosses(&key) {
                    if !card.accepts(answer) {
                        card.answers.push(answer.clone());
                    }
                }
            }
        }
    }

    pub fn vocabulary_batch(&self, now: u64) -> Vec<String> {
        let mut due: Vec<_> = self
            .active
            .iter()
            .filter(|e| e.review.due <= now)
            .filter_map(|e| Some((e.review.due, e.exercise.vocabulary_sentence()?)))
            .filter(|(_, s)| self.vocabulary.required(s).is_none())
            .collect();
        due.sort_by_key(|(when, _)| *when);
        let mut seen = HashSet::new();
        due.into_iter()
            .map(|(_, s)| s)
            .filter(|s| seen.insert(*s))
            .take(6)
            .map(str::to_owned)
            .collect()
    }

    pub(super) fn meaning_keys(&self, associated_only: bool) -> HashSet<String> {
        self.active
            .iter()
            .chain(&self.withdrawn)
            .filter(|e| {
                e.exercise.kind == Kind::Meaning && (!associated_only || e.review.correct > 0)
            })
            .map(|e| headword(&e.exercise.prompt))
            .collect()
    }

    pub(super) fn ready_for_sentence(
        &self,
        exercise: &Exercise,
        associated: &HashSet<String>,
    ) -> bool {
        exercise.vocabulary_sentence().is_none_or(|s| {
            self.vocabulary
                .required(s)
                .is_some_and(|words| words.iter().all(|w| associated.contains(w)))
        })
    }

    pub fn vocabulary_ready(&self, exercise: &Exercise) -> bool {
        self.ready_for_sentence(exercise, &self.meaning_keys(true))
    }

    fn missing_word(&self, exercise: &Exercise, scheduled: &HashSet<String>) -> Option<String> {
        self.vocabulary
            .required(exercise.vocabulary_sentence()?)?
            .iter()
            .find(|w| !scheduled.contains(*w))
            .cloned()
    }

    fn word_entry(&mut self, word: String) -> Entry {
        let queued = self
            .waiting
            .iter()
            .position(|e| e.kind == Kind::Meaning && headword(&e.prompt) == word)
            .and_then(|i| self.waiting.remove(i));
        let mut exercise = queued.unwrap_or_else(|| Exercise {
            kind: Kind::Meaning,
            instructions: None,
            prompt: word.clone(),
            answers: Vec::new(),
            choices: Vec::new(),
        });
        for answer in self.vocabulary.glosses(&word) {
            if !exercise.accepts(answer) {
                exercise.answers.push(answer.clone());
            }
        }
        Entry {
            exercise,
            review: Default::default(),
        }
    }

    // Use the sentence's own learning-set slot for a prerequisite. Other words and
    // the original, including its reviews, enter at the normal admission threshold.
    pub fn stage_vocabulary(&mut self, current: Option<usize>) -> bool {
        let mut scheduled = self.meaning_keys(false);
        let mut changed = false;
        for i in 0..self.active.len() {
            if current == Some(i) {
                continue;
            }
            if let Some(needed_here) = self.missing_word(&self.active[i].exercise, &scheduled) {
                // Finish the vocabulary for an earlier sentence before starting another.
                let word = self
                    .postponed
                    .iter()
                    .find_map(|e| self.missing_word(&e.exercise, &scheduled))
                    .unwrap_or(needed_here);
                scheduled.insert(word.clone());
                let entry = self.word_entry(word);
                let sentence = std::mem::replace(&mut self.active[i], entry);
                self.postponed.push_back(sentence);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn vocabulary_admission(&mut self) -> Option<Entry> {
        if self.postponed.is_empty() {
            return None;
        }
        let associated = self.meaning_keys(true);
        let scheduled = self.meaning_keys(false);
        for i in 0..self.postponed.len() {
            let card = &self.postponed[i].exercise;
            if self.ready_for_sentence(card, &associated) {
                return self.postponed.remove(i);
            }
            if let Some(word) = self.missing_word(card, &scheduled) {
                return Some(self.word_entry(word));
            }
        }
        None
    }

    pub(super) fn next_prerequisite(
        &self,
        now: u64,
        associated: &HashSet<String>,
    ) -> Option<usize> {
        let due: HashMap<_, _> = self
            .active
            .iter()
            .enumerate()
            .filter(|(_, e)| e.review.due <= now && e.exercise.kind == Kind::Meaning)
            .map(|(i, e)| (headword(&e.exercise.prompt), i))
            .collect();
        self.postponed
            .iter()
            .chain(self.active.iter().filter(|e| e.review.due <= now))
            .filter_map(|e| self.vocabulary.required(e.exercise.vocabulary_sentence()?))
            .flatten()
            .filter(|w| !associated.contains(*w))
            .find_map(|word| due.get(word).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::Store;
    use crate::review::Review;

    fn sentence() -> Entry {
        let text = "Mi hermano ____ la mejilla donde le salió un moretón";
        let id = format!(
            "tocarse/future/sentence/{text}/{}",
            text.replace("____", "se tocará")
        );
        Entry {
            exercise: Exercise::from_card(crate::deck::restore_retired(&id).unwrap()),
            review: Review::default(),
        }
    }

    #[test]
    fn words_get_independent_reviews_and_the_original_sentence_keeps_its_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("progress.json");
        let mut original = sentence();
        original.review.grade(true, 200);
        let due = original.review.due;
        let mut course = Course::default();
        course.active.push(original);
        crate::review::save_state(&dir.path().join("course.json"), &course).unwrap();
        let mut store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
        for (i, word) in ["mejilla", "moretón", "hermano", "tocarse", "salir"]
            .iter()
            .enumerate()
        {
            assert_eq!(store.course.active.len(), i + 1);
            let next = store.next_review(300).unwrap().unwrap();
            assert_eq!(store.course.active[next].exercise.prompt, *word);
            assert!(store.course.vocabulary_batch(300).is_empty());
            store.course.record(next, true, 300);
            store.save().unwrap();
            if i == 1 {
                drop(store);
                store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
            }
        }
        assert!(store.course.postponed.is_empty());
        let learned = store
            .course
            .active
            .iter()
            .find(|e| e.exercise.same_card(&sentence().exercise))
            .unwrap();
        assert_eq!((learned.review.correct, learned.review.due), (1, due));
        assert!(store.course.vocabulary_ready(&learned.exercise));
        assert!(
            store
                .course
                .active
                .iter()
                .find(|e| e.exercise.prompt == "moretón")
                .unwrap()
                .exercise
                .grade("bruise")
        );
    }

    #[test]
    fn due_sentence_stays_locked_after_a_missed_word_and_unlocks_on_first_success() {
        let text = "Mi hermana ____ pozole en casa de su suegra.";
        let full = text.replace("____", "comió");
        let id = format!("comer/preterite/sentence/{text}/{full}");
        let mut course = Course::default();
        course.active.push(Entry {
            exercise: Exercise::from_card(crate::deck::restore_retired(&id).unwrap()),
            review: Review::default(),
        });
        let mut words = Vec::new();
        for (headword, meaning) in [("suegra", "mother-in-law"), ("pozole", "hominy soup")] {
            words.push(Word {
                headword: headword.into(),
                meanings: vec![meaning.into()],
            });
        }
        course.remember_vocabulary(full, words);
        for word in ["suegra", "pozole"] {
            let entry = course.word_entry(word.into());
            course.active.push(entry);
        }
        course.record(1, true, 100);
        course.record(2, false, 100);
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert_eq!(course.next(159), None);
        assert_eq!(course.next(160), Some(2));
        course.record(2, true, 160);
        assert_eq!(course.next(160), Some(0));
        course.record(2, false, 86_560);
        assert!(course.vocabulary_ready(&course.active[0].exercise));
    }

    #[test]
    fn postponed_sentences_require_correct_answers_on_shared_vocabulary() {
        let mut c = Course::default();
        let mut parent = sentence();
        let Kind::Conjugation(card) = &mut parent.exercise.kind else {
            unreachable!()
        };
        card.sentence = Some("Mi hermana se tocó la mejilla.".into());
        c.active.push(parent);
        assert_eq!(c.next(10), None);
        assert_eq!(
            c.vocabulary_batch(10),
            vec!["Mi hermana se tocó la mejilla."]
        );
        let word = Word {
            headword: "mejilla".into(),
            meanings: vec!["cheek".into()],
        };
        c.vocabulary
            .remember(c.vocabulary_batch(10).remove(0), vec![word]);
        let queued = Exercise {
            kind: Kind::Meaning,
            prompt: "la mejilla".into(),
            answers: vec!["a cheek".into()],
            instructions: None,
            choices: vec![],
        };
        c.waiting.push_back(queued);
        c.active.push(sentence());
        assert!(c.stage_vocabulary(None));
        assert!(c.waiting.is_empty());
        assert_eq!(c.active[0].exercise.prompt, "la mejilla");
        assert!(c.active[0].exercise.grade("cheek"));
        assert_eq!(c.active[1].exercise.prompt, "moretón");
        c.record(0, false, 10);
        assert!(!c.vocabulary_ready(&c.postponed[0].exercise));
        assert!(!c.vocabulary_ready(&c.postponed[1].exercise));
        assert_eq!(c.associated(), 0);
        assert_eq!(c.next(10), Some(1));
        c.record(0, true, 70);
        assert!(c.vocabulary_ready(&c.postponed[0].exercise));
        assert!(!c.vocabulary_ready(&c.postponed[1].exercise));
        assert_eq!(
            c.vocabulary_admission()
                .unwrap()
                .exercise
                .vocabulary_sentence(),
            Some("Mi hermana se tocó la mejilla.")
        );
    }
}
