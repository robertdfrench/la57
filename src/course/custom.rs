use super::{Course, Exercise, Kind};
use std::collections::HashSet;

impl Course {
    // Give the initial presentation priority. Once attempted, each direction
    // follows its own normal review schedule, even after a missed answer.
    pub(crate) fn queue_custom(&mut self, cards: Vec<Exercise>) -> usize {
        let mut ids = self.stage_practice(cards);
        let count = ids.len();
        self.pending_custom.retain(|id| !ids.contains(id));
        ids.append(&mut self.pending_custom);
        self.pending_custom = ids;
        count
    }

    pub(super) fn stage_practice(&mut self, cards: Vec<Exercise>) -> Vec<u64> {
        let mut keys = Vec::new();
        let mut words = HashSet::new();
        for mut card in cards {
            if card.kind == Kind::Meaning {
                self.prepare_word(&mut card);
                words.extend(card.definition_word());
            }
            keys.push(card.identity());
            self.queue(&card);
        }
        self.sync_translations();
        self.assign_card_ids();
        let live = self
            .active
            .iter()
            .chain(&self.postponed)
            .map(|entry| &entry.exercise)
            .chain(&self.waiting);
        let mut available = HashSet::new();
        for card in live {
            if card.translates_any(&words) {
                keys.push(card.identity());
            }
            available.insert(self.card_id(card));
        }
        let mut ids = Vec::new();
        for key in keys {
            if let Some(&id) = self.card_ids.get(&key)
                && available.contains(&id)
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        self.stage_priority_cards(&ids);
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{
        ReviewSource, Store,
        senses::Sense,
        vocabulary::{PreparedVocabulary, Word},
    };

    #[test]
    fn requested_word_and_reverse_lead_a_full_queue_and_preserve_due_dates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Store::open_at(&path, &[], &[], &[]).unwrap();
        let mut store = open();
        let word = Exercise::new_topic_word("taquería".into(), vec!["taco shop".into()]).unwrap();
        let initial = store.course.active.len();
        assert_eq!(store.course.needed(), 0);
        assert_eq!(
            store.course.queue_custom(vec![word.clone(), word.clone()]),
            2
        );
        store.save().unwrap();
        drop(store);
        let mut store = open();
        let first = store.next_review(100).unwrap().unwrap();
        assert_eq!(store.course.active.len(), initial);
        assert!(store.course.active[first].exercise.same_card(&word));
        assert!(!store.course.record_answer(first, "wrong", 100));
        assert_eq!(store.course.next_priority_review(159).0, None);
        let retry = store.next_review(160).unwrap().unwrap();
        assert!(store.course.active[retry].exercise.same_card(&word));
        assert!(store.course.record_answer(retry, "taco shop", 160));
        let reverse = store.next_review(160).unwrap().unwrap();
        let card = &store.course.active[reverse].exercise;
        assert_eq!(card.kind, Kind::Translation);
        assert!(card.grade("taquería"));
        assert!(store.course.record_answer(reverse, "taquería", 160));
        assert!(store.course.pending_custom.is_empty());
        store.course.queue_custom(vec![word]);
        assert_eq!(store.course.next_priority_review(160).0, None);
        assert_eq!(store.course.active[retry].review.incorrect, 1);
        assert_eq!(store.course.active[reverse].review.correct, 1);
    }

    #[test]
    fn custom_sentence_waits_for_analysis_a_correct_word_and_the_verb_form() {
        let mut course = Course::starter();
        let sentence: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"conjugation", "conjugation":{
                "id":"custom/sentence/yo pido una gringa.",
                "slots":[{"verb":"pedir","form":"present","subject":"yo","answers":["pido"]}],
                "sentence":"Yo pido una gringa."
            },
            "prompt":"Yo ____ una gringa.", "english_cue":"I order a grilled tortilla with pork and cheese.", "answers":[]
        })).unwrap();
        course.queue_custom(vec![sentence.clone()]);
        assert_eq!(course.next_priority_review(100).0, None);
        let task = course.vocabulary_batch(100).remove(0);
        assert_eq!(task.sentence, "Yo pido una gringa.");
        let translation = "grilled tortilla with pork and cheese";
        course.finish_vocabulary_task(PreparedVocabulary {
            task,
            forms: vec![],
            verbs: vec![],
            subjects: vec![],
            hint: String::new(),
            words: vec![Word {
                headword: "gringa".into(),
                surface: "gringa".into(),
                meanings: vec![translation.into()],
            }],
            senses: vec![Sense {
                context: "Me comí una «gringa».".into(),
                translations: vec![translation.into()],
                answers: vec![translation.into()],
                question: None,
                distractors: vec![],
                source: None,
            }],
        });
        let sentence = course
            .postponed
            .iter()
            .find(|e| e.exercise.same_card(&sentence))
            .unwrap()
            .exercise
            .clone();
        assert!(sentence.reading.is_some());
        let (Some(i), _) = course.next_priority_review(100) else {
            panic!("missing definition")
        };
        assert_eq!(course.active[i].exercise.prompt, "gringa");
        assert!(!course.record_answer(i, "wrong", 100));
        assert_eq!(course.next_priority_review(159).0, None);
        assert!(!course.prerequisites_met(&sentence));
        let i = course.next_priority_review(160).0.unwrap();
        assert!(course.record_answer(i, translation, 160));
        let i = course.next_priority_review(160).0.unwrap();
        assert_eq!(course.active[i].exercise.prompt, "pedir");
        let answer = course.active[i].exercise.answers[0].clone();
        assert!(course.record_answer(i, &answer, 160));
        let i = course.next_priority_review(160).0.unwrap();
        assert!(matches!(
            course.review_source,
            ReviewSource::CustomPrerequisite
        ));
        assert!(
            !course.active[i]
                .exercise
                .conjugation()
                .unwrap()
                .requires_sentence()
        );
        assert!(!course.prerequisites_met(&sentence));
        assert!(course.record_answer(i, "pido", 160));
        let i = course.next_priority_review(160).0.unwrap();
        assert!(matches!(course.review_source, ReviewSource::CustomPractice));
        assert!(course.active[i].exercise.same_card(&sentence));
        assert!(course.prerequisites_met(&sentence));
        assert!(course.record_answer(i, "Yo pido una gringa.", 160));
        assert!(course.pending_custom.is_empty());
    }
}
