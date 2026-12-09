use super::{Conjugation, Course, Entry, Exercise, Kind, normalized};
use crate::deck::{Form, Slot};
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

// Older edited or retired sentence cards can lack the original per-blank subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VocabularyTask {
    pub sentence: String,
    pub kind: TaskKind,
    pub answers: Vec<String>,
    choices: Vec<String>,
    prompt: String,
    instructions: Option<String>,
    targets: Vec<(usize, Slot)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Sentence,
    Definition,
    IdentifyVerbs,
}

pub struct PreparedVocabulary {
    pub task: VocabularyTask,
    pub words: Vec<Word>,
    pub subjects: Vec<String>,
}

impl VocabularyTask {
    fn from_exercise(exercise: &Exercise) -> Option<Self> {
        let sentence = exercise.vocabulary_sentence()?.to_owned();
        let targets = exercise
            .conjugation()?
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.form.is_tense() && s.person().is_none())
            .map(|(i, s)| (i, s.clone()))
            .collect();
        Some(Self {
            sentence,
            kind: TaskKind::Sentence,
            answers: vec![],
            choices: vec![],
            prompt: exercise.prompt.clone(),
            instructions: exercise.instructions.clone(),
            targets,
        })
    }

    fn identify(exercise: &Exercise) -> Self {
        Self {
            kind: TaskKind::IdentifyVerbs,
            sentence: exercise.prompt.clone(),
            prompt: String::new(),
            instructions: exercise.instructions.clone(),
            choices: exercise.choices.clone(),
            answers: exercise.answers.clone(),
            targets: vec![],
        }
    }

    pub fn validate_subjects(&self, subjects: &[String]) -> bool {
        self.targets.len() == subjects.len()
            && self.targets.iter().zip(subjects).all(|((_, s), subject)| {
                let mut slot = s.clone();
                slot.subject = Some(subject.clone());
                slot.person().is_some()
            })
    }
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
    fn needs_verb_targets(&self) -> bool {
        matches!(self.kind, Kind::Blank | Kind::MultipleChoice) && self.target_verbs.is_none()
    }

    fn verbs(&self) -> impl Iterator<Item = &str> {
        self.conjugation()
            .into_iter()
            .flat_map(|c| &c.slots)
            .map(|s| s.verb.as_str())
            .chain(self.target_verbs.iter().flatten().map(String::as_str))
    }

    pub fn vocabulary_sentence(&self) -> Option<&str> {
        self.conjugation()
            .filter(|c| c.requires_sentence())?
            .sentence
            .as_deref()
    }
}

impl Vocabulary {
    pub(super) fn remember(&mut self, sentence: String, words: Vec<Word>) {
        let required = self.remember_words(words);
        self.sentences.insert(sentence, required);
    }

    fn remember_words(&mut self, words: Vec<Word>) -> Vec<String> {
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
        required
    }

    fn bundled() -> &'static Self {
        static BUNDLED: OnceLock<Vocabulary> = OnceLock::new();
        BUNDLED.get_or_init(|| {
            serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/vocabulary.json")))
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

#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) enum Skill {
    Word(String),
    Verb(String, Form, &'static str),
}

impl Slot {
    fn skill(&self) -> Option<Skill> {
        Some(Skill::Verb(
            normalized(&self.verb),
            self.form,
            self.person()?,
        ))
    }
}

impl Exercise {
    pub(super) fn practiced_skill(&self) -> Option<Skill> {
        if self.kind == Kind::Meaning {
            return Some(Skill::Word(headword(&self.prompt)));
        }
        let c = self.conjugation()?;
        match c.slots.as_slice() {
            [s] if !c.requires_sentence() && s.form.is_tense() => s.skill(),
            _ => None,
        }
    }
}

enum Prerequisite {
    Meaning(String),
    Drill(Slot),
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

    pub fn vocabulary_batch(&self, now: u64) -> Vec<VocabularyTask> {
        let scheduled = std::cell::OnceCell::new();
        let mut due: Vec<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .filter(|e| {
                e.review.due <= now && !matches!(e.exercise.kind, Kind::Meaning | Kind::Sense)
            })
            .collect();
        due.sort_by_key(|e| e.review.due);
        let mut batch = Vec::new();
        for e in due {
            let exercise = &e.exercise;
            let identify = exercise
                .needs_verb_targets()
                .then(|| VocabularyTask::identify(exercise));
            let sentence_task = exercise.vocabulary_sentence().and_then(|sentence| {
                (self.vocabulary.required(sentence).is_none()
                    || exercise
                        .conjugation()?
                        .slots
                        .iter()
                        .any(|s| s.form.is_tense() && s.person().is_none()))
                .then(|| VocabularyTask::from_exercise(exercise).unwrap())
            });
            let definitions = exercise
                .verbs()
                .map(headword)
                .filter(|verb| {
                    !self.can_introduce_word(verb)
                        && !scheduled
                            .get_or_init(|| self.practiced_skills(false))
                            .contains(&Skill::Word(verb.clone()))
                })
                .map(|verb| VocabularyTask {
                    sentence: verb,
                    kind: TaskKind::Definition,
                    answers: vec![],
                    choices: vec![],
                    prompt: String::new(),
                    instructions: None,
                    targets: vec![],
                });
            for task in identify.into_iter().chain(sentence_task).chain(definitions) {
                if !batch.iter().any(|other: &VocabularyTask| {
                    *other == task
                        || (other.sentence == task.sentence
                            && other.kind == TaskKind::Sentence
                            && task.kind == TaskKind::Sentence
                            && other.targets.is_empty()
                            && task.targets.is_empty())
                }) {
                    batch.push(task);
                    if batch.len() == 6 {
                        return batch;
                    }
                }
            }
        }
        batch
    }

    pub fn finish_vocabulary_task(&mut self, prepared: PreparedVocabulary) {
        let PreparedVocabulary {
            task,
            words,
            subjects,
        } = prepared;
        if task.kind == TaskKind::IdentifyVerbs {
            let verbs = self.vocabulary.remember_words(words);
            for e in self.active.iter_mut().chain(&mut self.postponed) {
                if e.exercise.needs_verb_targets()
                    && e.exercise.prompt == task.sentence
                    && VocabularyTask::identify(&e.exercise) == task
                {
                    e.exercise.target_verbs = Some(verbs.clone());
                }
            }
            return;
        }
        if task.kind == TaskKind::Definition {
            self.vocabulary.remember_words(words);
            return;
        }
        if !task.targets.is_empty() {
            for e in self.active.iter_mut().chain(&mut self.postponed) {
                if e.exercise.vocabulary_sentence() == Some(&task.sentence)
                    && VocabularyTask::from_exercise(&e.exercise).as_ref() == Some(&task)
                    && let Kind::Conjugation(card) = &mut e.exercise.kind
                {
                    for ((index, _), subject) in task.targets.iter().zip(&subjects) {
                        card.slots[*index].subject = Some(subject.clone());
                    }
                }
            }
        }
        if self.vocabulary.required(&task.sentence).is_none() {
            self.remember_vocabulary(task.sentence, words);
        }
    }

    pub(super) fn practiced_skills(&self, associated_only: bool) -> HashSet<Skill> {
        self.active
            .iter()
            .filter(|e| !associated_only || e.review.correct > 0)
            .chain(
                self.withdrawn
                    .iter()
                    .chain(&self.postponed)
                    .filter(|e| e.review.correct > 0),
            )
            .filter_map(|e| e.exercise.practiced_skill())
            .collect()
    }

    fn required_words<'a>(&'a self, exercise: &'a Exercise) -> impl Iterator<Item = String> + 'a {
        let words = exercise
            .vocabulary_sentence()
            .and_then(|s| self.vocabulary.required(s));
        words
            .into_iter()
            .flatten()
            .cloned()
            .chain(exercise.verbs().map(headword))
    }

    pub(super) fn ready_for_review(
        &self,
        exercise: &Exercise,
        associated: &HashSet<Skill>,
    ) -> bool {
        !exercise.needs_verb_targets()
            && self
                .required_words(exercise)
                .all(|word| associated.contains(&Skill::Word(word)))
            && exercise.vocabulary_sentence().is_none_or(|sentence| {
                self.vocabulary.required(sentence).is_some()
                    && exercise
                        .conjugation()
                        .unwrap()
                        .slots
                        .iter()
                        .filter(|s| s.form.is_tense())
                        .all(|s| s.skill().is_some_and(|key| associated.contains(&key)))
            })
    }

    pub fn prerequisites_met(&self, exercise: &Exercise) -> bool {
        self.ready_for_review(exercise, &self.practiced_skills(true))
    }

    fn can_introduce_word(&self, word: &str) -> bool {
        self.vocabulary.glosses(word).next().is_some()
            || self.waiting.iter().any(|e| {
                e.kind == Kind::Meaning && headword(&e.prompt) == word && !e.answers.is_empty()
            })
    }

    fn missing_prerequisite(
        &self,
        exercise: &Exercise,
        scheduled: &HashSet<Skill>,
    ) -> Option<Prerequisite> {
        // Prepare the sentence vocabulary as a whole before staging its prerequisites.
        if let Some(sentence) = exercise.vocabulary_sentence() {
            self.vocabulary.required(sentence)?;
        }
        if let Some(word) = self.required_words(exercise).find(|word| {
            !scheduled.contains(&Skill::Word(word.clone())) && self.can_introduce_word(word)
        }) {
            return Some(Prerequisite::Meaning(word));
        }
        let c = exercise.conjugation()?;
        if !c.requires_sentence() {
            return None;
        }
        c.slots
            .iter()
            .find(|s| s.form.is_tense() && s.skill().is_some_and(|k| !scheduled.contains(&k)))
            .cloned()
            .map(Prerequisite::Drill)
    }

    fn prerequisite_entry(&mut self, prerequisite: Prerequisite) -> Entry {
        let slot = match prerequisite {
            Prerequisite::Meaning(word) => return self.word_entry(word),
            Prerequisite::Drill(slot) => slot,
        };
        let skill = slot.skill();
        if let Some(index) = self
            .postponed
            .iter()
            .position(|e| e.exercise.practiced_skill() == skill)
        {
            return self.postponed.remove(index).unwrap();
        }
        let label = slot.form.label();
        let id = format!(
            "{}/{label}/conjugation/{}",
            slot.verb,
            slot.person().unwrap()
        );
        let subject = slot.subject.as_deref().unwrap();
        let prompt = format!("{} + {subject} + {label} = ____", slot.verb);
        let exercise = if let Some(i) = self.reserve.singles.iter().position(|c| c.id == id) {
            let mut card = self.reserve.singles.swap_remove(i);
            card.prompt = prompt;
            card.slots[0].subject = Some(subject.to_owned());
            Exercise::from_card(card)
        } else {
            // A clarification may have reassigned or retired the original drill ID.
            let conflicts = self
                .active
                .iter()
                .chain(&self.withdrawn)
                .filter_map(|e| e.exercise.conjugation())
                .filter(|c| c.id == id || c.id.starts_with(&format!("{id}/practice/")))
                .count();
            let id = if conflicts == 0 {
                id
            } else {
                format!("{id}/practice/{conflicts}")
            };
            Exercise {
                target_verbs: None,
                kind: Kind::Conjugation(Conjugation {
                    id,
                    slots: vec![slot],
                    sentence: None,
                    alternatives: vec![],
                }),
                instructions: None,
                prompt,
                answers: vec![],
                choices: vec![],
            }
        };
        Entry {
            exercise,
            review: Default::default(),
        }
    }

    fn word_entry(&mut self, word: String) -> Entry {
        let queued = self
            .waiting
            .iter()
            .position(|e| e.kind == Kind::Meaning && headword(&e.prompt) == word)
            .and_then(|i| self.waiting.remove(i));
        let mut exercise = queued.unwrap_or_else(|| Exercise {
            target_verbs: None,
            kind: Kind::Meaning,
            instructions: None,
            prompt: word.clone(),
            answers: Vec::new(),
            choices: Vec::new(),
        });
        exercise.add_bundled_meanings();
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

    // Use the exercise's own learning-set slot for a prerequisite. Remaining prerequisites and
    // the original, including its reviews, enter at the normal admission threshold.
    pub fn stage_prerequisites(&mut self, current: Option<usize>) -> bool {
        let mut scheduled = self.practiced_skills(false);
        let mut changed = false;
        for i in 0..self.active.len() {
            if current == Some(i) {
                continue;
            }
            if let Some(needed_here) =
                self.missing_prerequisite(&self.active[i].exercise, &scheduled)
            {
                // Finish the prerequisites for an earlier sentence before starting another.
                let prerequisite = self
                    .postponed
                    .iter()
                    .find_map(|e| self.missing_prerequisite(&e.exercise, &scheduled))
                    .unwrap_or(needed_here);
                let entry = self.prerequisite_entry(prerequisite);
                scheduled.insert(entry.exercise.practiced_skill().unwrap());
                let original = std::mem::replace(&mut self.active[i], entry);
                let moved_drill = original.exercise.practiced_skill().is_some();
                self.postponed.push_back(original);
                if moved_drill {
                    scheduled = self.practiced_skills(false);
                }
                changed = true;
            }
        }
        changed
    }

    pub(super) fn prerequisite_admission(&mut self) -> Option<Entry> {
        if self.postponed.is_empty() {
            return None;
        }
        let associated = self.practiced_skills(true);
        let scheduled = self.practiced_skills(false);
        for i in 0..self.postponed.len() {
            let card = &self.postponed[i].exercise;
            if self.ready_for_review(card, &associated) {
                return self.postponed.remove(i);
            }
            if let Some(word) = self.missing_prerequisite(card, &scheduled) {
                return Some(self.prerequisite_entry(word));
            }
        }
        None
    }

    pub(super) fn next_prerequisite(&self, now: u64, associated: &HashSet<Skill>) -> Option<usize> {
        let due: HashMap<_, _> = self
            .active
            .iter()
            .enumerate()
            .filter(|(_, e)| e.review.due <= now && self.ready_for_review(&e.exercise, associated))
            .filter_map(|(i, e)| Some((e.exercise.practiced_skill()?, i)))
            .collect();
        for e in self
            .postponed
            .iter()
            .chain(self.active.iter().filter(|e| e.review.due <= now))
        {
            let words = self.required_words(&e.exercise).map(Skill::Word);
            let forms = e
                .exercise
                .conjugation()
                .filter(|c| c.requires_sentence())
                .into_iter()
                .flat_map(|c| &c.slots)
                .filter(|s| s.form.is_tense())
                .filter_map(Slot::skill);
            if let Some(index) = words
                .chain(forms)
                .filter(|k| !associated.contains(k))
                .find_map(|k| due.get(&k))
            {
                return Some(*index);
            }
        }
        None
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
    fn due_drill_and_dependent_sentence_wait_for_the_exact_verb_definition() {
        let mut course = Course::default();
        let card = crate::deck::context_cards(&["irse".into()], &[Form::Preterite], true, false)
            .unwrap()
            .into_iter()
            .find(|c| c.id == "context/irse/preterite/context")
            .unwrap();
        let mut base = course.word_entry("ir".into());
        base.review.grade(true, 1);
        course.withdrawn.push(base);
        let mut drill = course.prerequisite_entry(Prerequisite::Drill(card.slots[0].clone()));
        drill.review.grade(false, 1);
        course.active.push(drill);
        course
            .vocabulary
            .remember(card.sentence.clone().unwrap(), vec![]);
        course.active.push(Entry {
            exercise: Exercise::from_card(card),
            review: Review::default(),
        });
        assert_eq!(course.next(100), None);
        assert!(course.stage_prerequisites(None));
        assert_eq!(course.active.len(), 2);
        assert_eq!(course.active[0].exercise.prompt, "irse");
        assert!(course.active[0].exercise.grade("to leave"));
        assert_eq!(course.active[1].review.incorrect, 1);
        assert_eq!(course.next(100), Some(0));
        course.record(0, false, 100);
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert_eq!(course.next(159), None);
        assert_eq!(course.next(160), Some(0));
        course.record(0, true, 160);
        assert_eq!(course.next(160), Some(1));
        course.record(1, true, 160);
        assert_eq!(course.next(160), Some(2));
        course.record(0, false, 1000);
        assert!(course.prerequisites_met(&course.active[1].exercise));
        assert!(course.prerequisites_met(&course.active[2].exercise));
    }

    #[test]
    fn legacy_writing_card_waits_for_its_verb_definition() {
        let mut course = Course::default();
        let exercise: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"multiple_choice", "prompt":"Ayer yo ____ dos libros.",
            "choices":["leí","leo","leeré","leía"], "answers":["leí"]
        }))
        .unwrap();
        course.active.push(Entry {
            exercise,
            review: Review::default(),
        });
        assert_eq!(course.next(100), None);
        let task = course.vocabulary_batch(100).pop().unwrap();
        assert_eq!(task.kind, TaskKind::IdentifyVerbs);
        course.finish_vocabulary_task(PreparedVocabulary {
            task,
            subjects: vec![],
            words: vec![Word {
                headword: "leer".into(),
                meanings: vec!["to read".into()],
            }],
        });
        assert!(course.stage_prerequisites(None));
        assert_eq!(course.active[0].exercise.prompt, "leer");
        course.record(0, true, 100);
        assert_eq!(course.next(100), Some(1));
        assert!(course.vocabulary_batch(100).is_empty());
    }

    #[test]
    fn every_catalog_verb_has_an_offline_definition() {
        for verb in crate::deck::HEADWORDS {
            assert!(
                Vocabulary::bundled()
                    .glosses(verb)
                    .any(|a| !a.trim().is_empty()),
                "{verb}"
            );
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
        let next = store.next_review(300).unwrap().unwrap();
        let drill = &store.course.active[next].exercise;
        assert_eq!(
            drill.conjugation().unwrap().id,
            "tocarse/future/conjugation/él"
        );
        assert!(drill.grade("se tocará"));
        store.course.record(next, true, 300);
        assert!(store.course.postponed.is_empty());
        let learned = store
            .course
            .active
            .iter()
            .find(|e| e.exercise.same_card(&sentence().exercise))
            .unwrap();
        assert_eq!((learned.review.correct, learned.review.due), (1, due));
        assert!(store.course.prerequisites_met(&learned.exercise));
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
        course.restore_subjects(&crate::deck::load(&["comer".into()], &[], &[]).unwrap());
        let slot = course.active[0].exercise.conjugation().unwrap().slots[0].clone();
        let mut known = course.prerequisite_entry(Prerequisite::Drill(slot));
        known.review.grade(true, 100);
        course.withdrawn.push(known);
        let mut meaning = course.word_entry("comer".into());
        meaning.review.grade(true, 100);
        course.withdrawn.push(meaning);
        course.record(1, true, 100);
        course.record(2, false, 100);
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert_eq!(course.next(159), None);
        assert_eq!(course.next(160), Some(2));
        course.record(2, true, 160);
        assert_eq!(course.next(160), Some(0));
        course.record(2, false, 86_560);
        assert!(course.prerequisites_met(&course.active[0].exercise));
    }

    #[test]
    fn paired_sentence_requires_each_subject_even_when_forms_sound_identical() {
        let mut c = Course::default();
        let id = "context/trabajar/imperfect/paired";
        let card =
            crate::deck::context_cards(&["trabajar".into()], &[Form::Imperfect], false, true)
                .unwrap()
                .into_iter()
                .find(|c| c.id == id)
                .unwrap();
        let slots = card.slots.clone();
        assert_eq!(
            (slots[0].person(), slots[1].person()),
            (Some("yo"), Some("tú"))
        );
        c.vocabulary
            .remember(card.sentence.clone().unwrap(), vec![]);
        let pair = Exercise::from_card(card);
        let mut wrong = slots[0].clone();
        wrong.subject = Some("ella".into());
        let mut reviewed = c.prerequisite_entry(Prerequisite::Drill(wrong));
        assert!(reviewed.exercise.grade("trabajaba"));
        reviewed.review.grade(true, 100);
        c.withdrawn.push(reviewed);
        c.active.push(Entry {
            exercise: pair,
            review: Review::default(),
        });
        assert!(c.stage_prerequisites(None));
        for (i, verb) in ["trabajar", "decir"].into_iter().enumerate() {
            assert_eq!(c.next(100), Some(i));
            assert_eq!(c.active[i].exercise.prompt, verb);
            c.record(i, true, 100);
        }
        assert_eq!(c.active[2].exercise.practiced_skill(), slots[0].skill());
        c.record(2, false, 100);
        assert_eq!(c.next(159), None);
        c.record(2, true, 160);
        assert_eq!(c.active[3].exercise.practiced_skill(), slots[1].skill());
        assert!(!c.prerequisites_met(&c.postponed[0].exercise));
        let mut reloaded: Course =
            serde_json::from_value(serde_json::to_value(c).unwrap()).unwrap();
        assert_eq!(reloaded.next(160), Some(3));
        reloaded.record(3, true, 160);
        assert_eq!(reloaded.next(160), Some(4));
        assert_eq!(reloaded.active[4].exercise.conjugation().unwrap().id, id);
    }

    #[test]
    fn old_drill_reviews_retain_their_subject_and_tense_on_a_filtered_launch() {
        let catalog = crate::deck::load(&["trabajar".into()], &[], &[]).unwrap();
        let mut course = Course::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        for id in [
            "trabajar/imperfect/conjugation/él",
            "trabajar/preterite/conjugation/yo",
            "context/trabajar/imperfect/context",
        ] {
            let mut exercise =
                Exercise::from_card(catalog.iter().find(|c| c.id == id).unwrap().clone());
            let Kind::Conjugation(c) = &mut exercise.kind else {
                unreachable!()
            };
            for slot in &mut c.slots {
                slot.subject = None;
            }
            let mut entry = Entry {
                exercise,
                review: Default::default(),
            };
            if let Some(sentence) = entry.exercise.vocabulary_sentence() {
                course.vocabulary.remember(sentence.into(), vec![]);
                course.active.push(entry);
            } else {
                entry.review.grade(true, 100);
                course.withdrawn.push(entry);
            }
        }
        crate::review::save_state(&dir.path().join("course.json"), &course).unwrap();
        let mut store = Store::open_at(&path, &["ir".into()], &[Form::Future], &[]).unwrap();
        let next = store.next_review(101).unwrap().unwrap();
        assert_eq!(store.course.active[next].exercise.prompt, "trabajar");
        store.course.record(next, true, 101);
        let next = store.next_review(101).unwrap().unwrap();
        let drill = store.course.active[next].exercise.conjugation().unwrap();
        assert_eq!(drill.id, "trabajar/imperfect/conjugation/yo");
        assert!(
            !store
                .course
                .prerequisites_met(&store.course.postponed[0].exercise)
        );
        store.course.record(next, true, 101);
        store.save().unwrap();
        drop(store);
        let store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert_eq!(
            store.course.active[store.course.next(101).unwrap()]
                .exercise
                .conjugation()
                .unwrap()
                .id,
            "context/trabajar/imperfect/context"
        );
    }

    #[test]
    fn postponed_sentences_require_correct_answers_on_shared_vocabulary() {
        let mut c = Course::default();
        let mut parent = sentence();
        let Kind::Conjugation(card) = &mut parent.exercise.kind else {
            unreachable!()
        };
        card.sentence = Some("Mi hermana se tocó la mejilla.".into());
        card.slots[0].subject = Some("ella".into());
        card.slots[0].form = Form::Preterite;
        card.slots[0].answers = vec!["se tocó".into()];
        let mut known = c.prerequisite_entry(Prerequisite::Drill(card.slots[0].clone()));
        known.review.grade(true, 1);
        c.withdrawn.push(known);
        let mut meaning = c.word_entry("tocarse".into());
        meaning.review.grade(true, 1);
        c.withdrawn.push(meaning);
        c.active.push(parent);
        assert_eq!(c.next(10), None);
        assert_eq!(
            c.vocabulary_batch(10)[0].sentence,
            "Mi hermana se tocó la mejilla."
        );
        let word = Word {
            headword: "mejilla".into(),
            meanings: vec!["cheek".into()],
        };
        c.vocabulary
            .remember(c.vocabulary_batch(10).remove(0).sentence, vec![word]);
        let queued = Exercise {
            target_verbs: None,
            kind: Kind::Meaning,
            prompt: "la mejilla".into(),
            answers: vec!["a cheek".into()],
            instructions: None,
            choices: vec![],
        };
        c.waiting.push_back(queued);
        c.active.push(sentence());
        assert!(c.stage_prerequisites(None));
        assert!(c.waiting.is_empty());
        assert_eq!(c.active[0].exercise.prompt, "la mejilla");
        assert!(c.active[0].exercise.grade("cheek"));
        assert_eq!(c.active[1].exercise.prompt, "moretón");
        c.record(0, false, 10);
        assert!(!c.prerequisites_met(&c.postponed[0].exercise));
        assert!(!c.prerequisites_met(&c.postponed[1].exercise));
        assert_eq!(c.associated(), 0);
        assert_eq!(c.next(10), Some(1));
        c.record(0, true, 70);
        assert!(c.prerequisites_met(&c.postponed[0].exercise));
        assert!(!c.prerequisites_met(&c.postponed[1].exercise));
        assert_eq!(
            c.prerequisite_admission()
                .unwrap()
                .exercise
                .vocabulary_sentence(),
            Some("Mi hermana se tocó la mejilla.")
        );
    }
}
