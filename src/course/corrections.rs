use super::vocabulary::{Prerequisite, Skill};
use super::{Course, Entry, Exercise, FAMILY_SIZE};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ReviewSource {
    #[default]
    Regular,
    ContinuedPractice,
    CustomPractice,
    CustomPrerequisite,
    WritingCorrection,
    RepeatedCorrection,
    CorrectionPrerequisite {
        correction_id: u64,
    },
    ScenePrerequisite,
    AdaptivePractice,
    AdaptivePrerequisite,
}

#[derive(Clone, Copy)]
enum Place {
    Active(usize),
    Postponed(usize),
}

impl Course {
    pub fn corrections_remaining(&self) -> usize {
        self.pending_corrections.as_ref().map_or(0, Vec::len)
    }

    pub fn pending_correction_ids(&self) -> &[u64] {
        self.pending_corrections.as_deref().unwrap_or_default()
    }

    #[cfg(unix)]
    pub fn correction_diagnostics(&self) -> Vec<serde_json::Value> {
        let pending = self.pending_correction_ids();
        if pending.is_empty() {
            return vec![];
        }
        let known = self.practiced_skills(true);
        let wanted: HashSet<_> = pending.iter().copied().collect();
        let entries: HashMap<_, _> = self
            .active
            .iter()
            .map(|e| ("active", e))
            .chain(self.postponed.iter().map(|e| ("postponed", e)))
            .filter_map(|(queue, entry)| {
                let id = self.card_id(&entry.exercise);
                wanted.contains(&id).then_some((id, (queue, entry)))
            })
            .collect();
        pending.iter().map(|id| {
            let Some((queue, entry)) = entries.get(id) else {
                return serde_json::json!({"id":id,"status":"missing"});
            };
            let card = &entry.exercise;
            let ready = self.ready_for_review(card, &known);
            let prerequisite = self.missing_prerequisite(card, &known);
            serde_json::json!({"id":id,"queue":queue,"prompt":card.prompt,"ready":ready,
                "next_prerequisite":prerequisite,"reading_analyzed":self.reading_keys(card).is_some(), "context_forms":self.context_forms(card),
                "correct":entry.review.correct,"incorrect":entry.review.incorrect})
        }).collect()
    }

    fn priority_ids(&self) -> impl Iterator<Item = &u64> {
        self.pending_custom
            .iter()
            .chain(self.pending_correction_ids())
            .chain(&self.adaptive.pending)
    }

    pub(super) fn priority_rank(&self, exercise: &Exercise) -> usize {
        if self.priority_ids().next().is_none() {
            return usize::MAX;
        }
        let key = exercise.identity();
        if self.priority_support.contains(&key) {
            return 0;
        }
        self.card_ids
            .get(&key)
            .and_then(|id| self.priority_ids().position(|item| item == id))
            .map_or(usize::MAX, |rank| rank + 1)
    }

    pub(super) fn restore_corrections(&mut self) -> bool {
        if self.pending_corrections.is_some() {
            return false;
        }
        self.schedule_corrections(false);
        true
    }

    fn latest_ids(&self) -> Vec<u64> {
        let mut ids = vec![];
        if let Some(submission) = self.writing.last() {
            let mut seen = HashSet::new();
            for n in 0..FAMILY_SIZE {
                for mistake in &submission.mistakes {
                    if let Some(exercise) = mistake.exercises().nth(n) {
                        let id = self.card_id(exercise);
                        if seen.insert(id) {
                            ids.push(id);
                        }
                    }
                }
            }
        }
        ids
    }

    pub(super) fn schedule_corrections(&mut self, new_submission: bool) {
        self.assign_card_ids();
        let mut ids = self.latest_ids();
        if !ids.is_empty() {
            let live: HashSet<_> = self
                .active
                .iter()
                .chain(&self.postponed)
                .filter(|e| {
                    new_submission
                        || (e.review.correct == 0 && e.review.incorrect == 0)
                        || self
                            .pending_corrections
                            .as_ref()
                            .is_some_and(|ids| ids.contains(&self.card_id(&e.exercise)))
                })
                .map(|e| self.card_id(&e.exercise))
                .chain(self.waiting.iter().map(|e| self.card_id(e)))
                .collect();
            ids.retain(|id| live.contains(id));
        }
        self.priority_support.clear();
        self.stage_priority_cards(&ids);
        self.pending_corrections = Some(ids);
    }

    pub(super) fn stage_priority_cards(&mut self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        // Postponed cards can have their vocabulary analyzed before admission.
        self.waiting.retain(|exercise| {
            if ids.contains(&self.card_ids[&exercise.identity()]) {
                self.postponed.push_back(Entry {
                    exercise: exercise.clone(),
                    review: Default::default(),
                });
                false
            } else {
                true
            }
        });
    }

    pub(super) fn complete_priority_review(&mut self, index: usize) {
        if let Some(id) = self.card_ids.get(&self.active[index].exercise.identity()) {
            self.adaptive.pending.retain(|item| item != id);
            self.pending_custom.retain(|item| item != id);
            if let Some(ids) = &mut self.pending_corrections {
                ids.retain(|item| item != id);
            }
        }
    }

    fn at_place(&self, place: Place) -> &Entry {
        match place {
            Place::Active(i) => &self.active[i],
            Place::Postponed(i) => &self.postponed[i],
        }
    }

    fn priority_slot(&mut self, place: Place) -> (Option<usize>, bool) {
        let i = match place {
            Place::Active(i) => return (Some(i), false),
            Place::Postponed(i) => i,
        };
        if self.mode == super::StudyMode::Route || self.needed() > 0 {
            self.active.push(self.postponed.remove(i).unwrap());
            return (Some(self.active.len() - 1), true);
        }
        // Borrow an unassociated slot, preferring one with no failed review scheduled.
        let replace = self
            .active
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, e)| e.review.correct == 0)
            .min_by_key(|(_, e)| e.review.incorrect > 0)
            .map(|(index, _)| index);
        let Some(slot) = replace else {
            return (None, false);
        };
        let entry = self.postponed.remove(i).unwrap();
        let displaced = std::mem::replace(&mut self.active[slot], entry);
        self.postponed.push_back(displaced);
        (Some(slot), true)
    }

    pub(super) fn next_priority_review(&mut self, now: u64) -> (Option<usize>, bool) {
        self.review_source = ReviewSource::Regular;
        // Interleave new personalized practice with ordinary spaced reviews.
        // Never jump ahead of a requested topic, writing corrections or trip.
        let adaptive = self.pending_custom.is_empty() && self.corrections_remaining() == 0;
        if adaptive
            && (self.adaptive.pending.is_empty()
                || self.trip_requested
                || !self.adaptive.turns.is_multiple_of(3))
        {
            return (None, false);
        }
        let known = self.practiced_skills(true);
        let mut roots: Vec<_> = self
            .active
            .iter()
            .enumerate()
            .map(|(i, e)| (Place::Active(i), e))
            .chain(
                self.postponed
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (Place::Postponed(i), e)),
            )
            .filter_map(|(place, e)| {
                let id = self.card_ids.get(&e.exercise.identity())?;
                let rank = self.priority_ids().position(|item| item == id)?;
                // Requests may reuse existing cards. Keep their due dates intact.
                if !adaptive && rank >= self.pending_custom.len() + self.corrections_remaining() {
                    return None;
                }
                if (adaptive || rank < self.pending_custom.len()) && e.review.due > now {
                    return None;
                }
                Some((rank, place))
            })
            .collect();
        roots.sort_by_key(|(rank, _)| *rank);
        if let Some((rank, place)) = roots
            .iter()
            .find(|(_, p)| self.ready_for_review(&self.at_place(*p).exercise, &known))
        {
            let selected = self.priority_slot(*place);
            if selected.0.is_some() {
                self.review_source = if adaptive {
                    ReviewSource::AdaptivePractice
                } else if *rank < self.pending_custom.len() {
                    ReviewSource::CustomPractice
                } else {
                    ReviewSource::WritingCorrection
                };
            }
            return selected;
        }

        let mut changed = false;
        self.priority_support.clear();
        for (rank, mut place) in roots {
            let mut visited = HashSet::new();
            loop {
                let card = &self.at_place(place).exercise;
                if self.ready_for_review(card, &known) {
                    if self.at_place(place).review.due <= now {
                        let (index, moved) = self.priority_slot(place);
                        if index.is_some() {
                            self.review_source = if adaptive {
                                ReviewSource::AdaptivePrerequisite
                            } else if rank < self.pending_custom.len() {
                                ReviewSource::CustomPrerequisite
                            } else {
                                ReviewSource::CorrectionPrerequisite {
                                    correction_id: self.pending_correction_ids()
                                        [rank - self.pending_custom.len()],
                                }
                            };
                        }
                        return (index, changed || moved);
                    }
                    break;
                }
                if card.kind == super::Kind::Meaning && card.answers.is_empty() {
                    // Word-meaning preparation works on active vocabulary cards.
                    let (_, moved) = self.priority_slot(place);
                    if moved {
                        return (None, true);
                    }
                    break;
                }
                let Some(prerequisite) = self.missing_prerequisite(card, &known) else {
                    if !visited.is_empty() {
                        let key = card.identity();
                        self.priority_support.insert(key);
                    }
                    break;
                };
                let skill = prerequisite.skill();
                let (prerequisite, skill) = if visited.contains(&skill) {
                    // Break a loop between contextual readings with the same bare-word
                    // prerequisite used by the ordinary scheduler.
                    let Skill::Sense(key) = &skill else { break };
                    let Some(word) = super::senses::marked_word(key) else {
                        break;
                    };
                    (Prerequisite::Meaning(word.clone()), Skill::Word(word))
                } else {
                    (prerequisite, skill)
                };
                let matches = |e: &Entry| e.exercise.practiced_skill().as_ref() == Some(&skill);
                place = if let Some(i) = self.active.iter().position(matches) {
                    Place::Active(i)
                } else if let Some(i) = self.postponed.iter().position(matches) {
                    Place::Postponed(i)
                } else {
                    if !self.can_stage_skill(&skill) {
                        break;
                    }
                    let entry = self.prerequisite_entry(prerequisite);
                    self.postponed.push_back(entry);
                    changed = true;
                    Place::Postponed(self.postponed.len() - 1)
                };
                if !visited.insert(skill) {
                    break;
                }
            }
        }
        (None, changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::vocabulary::PreparedVocabulary;
    use crate::course::{Kind, Mistake, Store, Submission, senses::ReadingUses};

    fn blank(n: usize) -> Exercise {
        Exercise {
            kind: Kind::Blank,
            prompt: format!("{n}. Ayer yo ____ al mercado."),
            answers: vec!["fui".into()],
            instructions: None,
            choices: vec![],
            sense_id: None,
            translation: None,
            english_cue: None,
            reading: Some(Box::new(ReadingUses {
                forms: Some(vec![]),
                ..Default::default()
            })),
            target_verbs: Some(vec![]),
        }
    }

    fn submission(families: &[Vec<Exercise>]) -> Submission {
        Submission {
            trip_step: Some(0),
            prompt: "¿Adónde fuiste?".into(),
            original: "Yo fue.".into(),
            corrected: "Yo fui.".into(),
            feedback: "Verb agreement".into(),
            follow_up: String::new(),
            vocabulary: vec![],
            mistakes: families
                .iter()
                .map(|cards| Mistake {
                    excerpt: "fue".into(),
                    correction: "fui".into(),
                    explanation: String::new(),
                    exercise: cards[0].clone(),
                    variants: cards[1..].to_vec(),
                })
                .collect(),
            reading: None,
        }
    }

    #[test]
    fn latest_families_rotate_before_writing_and_resume_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut store = Store::open_at(&path, &[], &[], &[]).unwrap();
        let families = vec![(0..5).map(blank).collect(), (5..10).map(blank).collect()];
        store.course.finish_writing(submission(&families));
        assert_eq!(store.course.trip_step(), Some(1));
        let order = [0, 5, 1, 6, 2, 7, 3, 8, 4, 9];
        for (i, n) in order.into_iter().enumerate() {
            let index = store.next_review(1000).unwrap().unwrap();
            assert!(store.course.active[index].exercise.same_card(&blank(n)));
            assert_eq!(store.course.corrections_remaining(), 10 - i);
            assert_eq!(store.course.active.len(), 100);
            let answer = if i == 0 { "fue" } else { "fui" };
            assert_eq!(store.course.record_answer(index, answer, 1000), i != 0);
            if i == 0 {
                assert_eq!(store.course.active[index].review.due, 1060);
                store.save().unwrap();
                drop(store);
                store = Store::open_at(&path, &[], &[], &[]).unwrap();
            }
        }
        assert_eq!(store.course.corrections_remaining(), 0);
        assert_eq!(store.course.next_priority_review(1000), (None, false));

        // Reusing a previous exercise for a fresh mistake gives it another timely turn.
        store.course.finish_writing(submission(&[vec![blank(5)]]));
        let index = store.next_review(1000).unwrap().unwrap();
        assert!(store.course.active[index].exercise.same_card(&blank(5)));
        store.course.revise(index, None).unwrap();
        assert_eq!(store.course.corrections_remaining(), 0);
    }

    #[test]
    fn latest_saved_corrections_get_analyzed_first_and_wait_for_correct_prerequisites() {
        let mut course = Course::starter();
        let mut fresh = blank(1);
        fresh.reading = None;
        let mut older = blank(2);
        older.reading = None;
        course.active[0].exercise = older;
        let attempted = blank(3);
        course.active[1].exercise = attempted.clone();
        course.active[1].review.grade(false, 100);
        course.waiting.push_back(fresh.clone());
        course
            .writing
            .push(submission(&[vec![fresh.clone(), attempted]]));
        assert!(course.restore_corrections());
        assert_eq!(course.corrections_remaining(), 1);
        assert_eq!(course.next_priority_review(100).0, None);
        let task = course.vocabulary_batch(100).remove(0);
        assert_eq!(task.sentence, fresh.prompt);
        course.finish_vocabulary_task(PreparedVocabulary {
            forms: vec![],
            task,
            words: vec![],
            subjects: vec![],
            senses: vec![],
            hint: String::new(),
            verbs: vec!["ir".into()],
        });
        let (Some(vocab), _) = course.next_priority_review(100) else {
            panic!("missing definition")
        };
        assert_eq!(course.active[vocab].exercise.prompt, "ir");
        assert!(!course.record_answer(vocab, "sleep", 100));
        assert_eq!(course.next_priority_review(159).0, None);
        assert_eq!(course.next_priority_review(160).0, Some(vocab));
        assert!(course.record_answer(vocab, "to go", 160));
        let (Some(index), _) = course.next_priority_review(160) else {
            panic!("missing correction")
        };
        assert!(course.active[index].exercise.same_card(&fresh));
        course.assign_card_ids();
        course.revise(index, Some(blank(4))).unwrap();
        assert_eq!(course.next_priority_review(160).0, Some(index));
        course.record_answer(index, "fui", 160);
        assert_eq!(course.corrections_remaining(), 0);
    }
}
