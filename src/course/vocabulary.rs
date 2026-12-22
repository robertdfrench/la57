use super::senses::{ReadingUses, Sense, marked_word};
use super::{Course, Entry, Exercise, Kind, normalized};
use crate::deck::{Form, Slot};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::OnceLock,
};

#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct Vocabulary {
    #[serde(default)]
    uses: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    context_forms: BTreeMap<String, Vec<Slot>>,
    #[serde(default, alias = "introductions")]
    sense_translations: BTreeMap<String, SenseTranslations>,
    meanings: BTreeMap<String, Vec<String>>,
    sentences: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SenseTranslations {
    pub answers: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Word {
    pub surface: String,
    pub headword: String,
    pub meanings: Vec<String>,
}

// Older edited or retired sentence cards can lack the original per-blank subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VocabularyTask {
    pub sentence: String,
    pub forms_only: bool,
    pub kind: TaskKind,
    pub answers: Vec<String>,
    pub target_verbs: Vec<String>,
    choices: Vec<String>,
    prompt: String,
    instructions: Option<String>,
    targets: Vec<(usize, Slot)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    Sentence,
    IdentifyVerbs,
    SenseContext,
}

pub struct PreparedVocabulary {
    pub task: VocabularyTask,
    pub forms: Vec<Slot>,
    pub words: Vec<Word>,
    pub subjects: Vec<String>,
    pub senses: Vec<Sense>,
    pub hint: String,
    pub verbs: Vec<String>,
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
            forms_only: false,
            kind: TaskKind::Sentence,
            target_verbs: exercise.verbs().map(str::to_owned).collect(),
            answers: exercise.answers.clone(),
            choices: exercise.choices.clone(),
            prompt: exercise.prompt.clone(),
            instructions: exercise.instructions.clone(),
            targets,
        })
    }

    fn identify(exercise: &Exercise) -> Self {
        Self {
            forms_only: false,
            kind: TaskKind::IdentifyVerbs,
            sentence: exercise.prompt.clone(),
            prompt: String::new(),
            instructions: exercise.instructions.clone(),
            choices: exercise.choices.clone(),
            target_verbs: exercise.verbs().map(str::to_owned).collect(),
            answers: exercise.answers.clone(),
            targets: vec![],
        }
    }

    fn sense_context(exercise: &Exercise) -> Self {
        Self {
            forms_only: false,
            kind: TaskKind::SenseContext,
            sentence: exercise.prompt.clone(),
            prompt: String::new(),
            instructions: exercise.instructions.clone(),
            choices: vec![],
            target_verbs: vec![],
            answers: vec![],
            targets: vec![],
        }
    }

    pub(crate) fn form_evidence(&self) -> String {
        let mut sources = vec![self.sentence.clone()];
        sources.extend(self.instructions.iter().cloned());
        for answer in &self.answers {
            sources.push(answer.clone());
            sources.push(self.sentence.replacen("____", answer, 1));
        }
        sources
            .iter()
            .map(|s| {
                let words = s
                    .split(|c: char| !c.is_alphabetic())
                    .filter(|w| !w.is_empty())
                    .map(normalized)
                    .collect::<Vec<_>>();
                format!(" {} ", words.join(" "))
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    pub fn supporting_text(&self) -> Option<String> {
        if self.kind != TaskKind::SenseContext {
            return None;
        }
        let (before, marked) = self.sentence.split_once('«')?;
        let (_, after) = marked.split_once('»')?;
        // The marker can enclose the dictionary form inside an inflected word,
        // as in «todo»s. Its attached letters are part of the target occurrence.
        let before = before.trim_end_matches(char::is_alphabetic);
        let after = after.trim_start_matches(char::is_alphabetic);
        Some(format!("{before} {after}"))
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
        && super::trip::glosses(&text).is_empty()
    // Keep authored phrases such as “los lleva”.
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

    fn glosses(&self, word: &str) -> impl Iterator<Item = &String> {
        self.meanings
            .get(word)
            .into_iter()
            .chain(Self::bundled().meanings.get(word))
            .flatten()
            .chain(super::trip::glosses(word))
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) enum Skill {
    Word(String),
    Sense(String),
    BareWord(String),
    Verb(String, Form, &'static str),
}

impl Slot {
    pub(super) fn skill(&self) -> Option<Skill> {
        Some(Skill::Verb(
            normalized(&self.verb),
            self.form,
            self.person()?,
        ))
    }
}

// The course has a single dialect. Only strip a standalone country tag
// from an English definition, keeping sense, register and grammar notes.
fn unlabelled_gloss(answer: &str) -> &str {
    [" (Mexico)", " (México)"]
        .into_iter()
        .find_map(|suffix| answer.trim_end().strip_suffix(suffix))
        .map(str::trim_end)
        .filter(|meaning| !meaning.is_empty())
        .unwrap_or(answer)
}

impl Exercise {
    pub(super) fn clean_definition_labels(&mut self) -> bool {
        if self.kind != Kind::Meaning || !self.answers.iter().any(|a| unlabelled_gloss(a) != a) {
            return false;
        }
        let mut seen = HashSet::new();
        self.answers.retain_mut(|answer| {
            answer.truncate(unlabelled_gloss(answer).len());
            seen.insert(answer.clone())
        });
        true
    }
}

impl Course {
    pub(super) fn clean_definition_labels(&mut self) -> bool {
        let mut changed = false;
        for card in self.saved_exercises_mut() {
            changed |= card.clean_definition_labels();
        }
        if let Some(checkpoint) = self.checkpoint.as_mut() {
            changed |= checkpoint.clean_definition_labels();
        }
        changed
    }
}

impl Exercise {
    pub(super) fn practiced_skill(&self) -> Option<Skill> {
        if self.kind == Kind::Meaning {
            return Some(Skill::Word(headword(&self.prompt)));
        }
        if let Some(key) = self.lexical_key() {
            return Some(Skill::Sense(key.into()));
        }
        let c = self.conjugation()?;
        match c.slots.as_slice() {
            [s] if !c.requires_sentence() && s.form.is_tense() => s.skill(),
            _ => None,
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Prerequisite {
    Meaning(String),
    Sense(String),
    Drill(Slot),
}

impl Prerequisite {
    pub(super) fn skill(&self) -> Skill {
        match self {
            Self::Meaning(word) => Skill::Word(word.clone()),
            Self::Sense(key) => Skill::Sense(key.clone()),
            Self::Drill(slot) => slot.skill().expect("a tense prerequisite has a subject"),
        }
    }
}

impl Course {
    pub fn vocabulary_batch(&self, now: u64) -> Vec<VocabularyTask> {
        let mut due: Vec<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .filter(|e| {
                (e.review.due <= now || self.priority_rank(&e.exercise) != usize::MAX)
                    && !matches!(
                        e.exercise.kind,
                        Kind::Meaning | Kind::Translation | Kind::Introduction
                    )
            })
            .collect();
        if !self.pending_custom.is_empty()
            || self.corrections_remaining() > 0
            || !self.adaptive.pending.is_empty()
        {
            due.sort_by_cached_key(|e| (self.priority_rank(&e.exercise), e.review.due));
        } else {
            due.sort_by_key(|e| e.review.due);
        }
        let mut batch = Vec::new();
        for e in due {
            let exercise = &e.exercise;
            let needs_lexicon = self.reading_keys(exercise).is_none()
                || exercise.needs_verb_targets()
                || exercise.conjugation().is_some_and(|c| {
                    c.slots
                        .iter()
                        .any(|s| s.form.is_tense() && s.person().is_none())
                });
            if !exercise.needs_reading()
                || (!needs_lexicon && self.context_forms(exercise).is_some())
            {
                continue;
            }
            let mut task = match exercise.kind {
                Kind::Blank | Kind::MultipleChoice => VocabularyTask::identify(exercise),
                Kind::Sense => VocabularyTask::sense_context(exercise),
                _ => VocabularyTask::from_exercise(exercise).expect("sentence exercise"),
            };
            task.forms_only = !needs_lexicon;
            if !batch.contains(&task) {
                batch.push(task);
                if batch.len() == 6 {
                    return batch;
                }
            }
        }
        batch
    }

    pub(super) fn retire_plural_suffix(&mut self) -> bool {
        let suffix_card = |card: &Exercise| card.kind == Kind::Meaning && card.prompt == "-s";
        let mut changed = false;
        for card in self.saved_exercises_mut() {
            if card.kind == Kind::Sense
                && card.prompt.contains("»s")
                && let Some(reading) = &mut card.reading
            {
                let before = reading.keys.len();
                reading
                    .keys
                    .retain(|key| marked_word(key).as_deref() != Some("-s"));
                changed |= reading.keys.len() != before;
            }
        }
        // Withdraw the definition using its lexical identity. Numeric IDs are per course.
        for i in (0..self.active.len()).rev() {
            if suffix_card(&self.active[i].exercise) {
                self.complete_priority_review(i);
                self.withdrawn.push(self.active.remove(i));
                changed = true;
            }
        }
        for i in (0..self.postponed.len()).rev() {
            if suffix_card(&self.postponed[i].exercise) {
                self.withdrawn.push(self.postponed.remove(i).unwrap());
                changed = true;
            }
        }
        self.waiting.retain(|card| {
            if suffix_card(card) {
                self.withdrawn.push(Entry {
                    exercise: card.clone(),
                    review: Default::default(),
                });
                changed = true;
                false
            } else {
                true
            }
        });
        changed
    }

    pub fn finish_vocabulary_task(&mut self, prepared: PreparedVocabulary) {
        let PreparedVocabulary {
            mut task,
            forms,
            words,
            subjects,
            senses,
            hint,
            verbs,
        } = prepared;
        let forms_only = std::mem::take(&mut task.forms_only);
        let mut keys = Vec::new();
        for (i, sense) in senses.iter().enumerate() {
            if let Some(word) = words.get(i) {
                let aliases = self
                    .vocabulary
                    .sense_translations
                    .entry(sense.context.clone())
                    .or_insert_with(|| SenseTranslations { answers: vec![] });
                for answer in &word.meanings {
                    if !aliases.answers.contains(answer) {
                        aliases.answers.push(answer.clone());
                    }
                }
            }
            if !keys.contains(&sense.context) {
                keys.push(sense.context.clone());
            }
        }
        for sense in senses {
            self.inventory.insert(sense);
        }
        let mut learned = self.vocabulary.remember_words(words);
        learned.extend(keys.iter().filter_map(|k| marked_word(k)));
        learned.sort();
        learned.dedup();
        for word in learned {
            self.refresh_word(&word);
        }
        for e in self.active.iter_mut().chain(&mut self.postponed) {
            let card = &mut e.exercise;
            let matches = match task.kind {
                TaskKind::SenseContext => {
                    card.kind == Kind::Sense && VocabularyTask::sense_context(card) == task
                }
                TaskKind::Sentence => VocabularyTask::from_exercise(card).as_ref() == Some(&task),
                TaskKind::IdentifyVerbs => {
                    matches!(card.kind, Kind::Blank | Kind::MultipleChoice)
                        && VocabularyTask::identify(card) == task
                }
            };
            if matches {
                if forms_only {
                    if let Some(reading) = &mut card.reading {
                        reading.forms = Some(forms.clone());
                    } else if let Some(keys) = Vocabulary::bundled()
                        .uses
                        .get(card.vocabulary_sentence().unwrap_or(&card.prompt))
                    {
                        card.reading = Some(Box::new(ReadingUses {
                            keys: keys.clone(),
                            forms: Some(forms.clone()),
                            hint: String::new(),
                        }));
                    }
                    continue;
                }
                card.reading = Some(Box::new(ReadingUses {
                    forms: Some(forms.clone()),
                    keys: keys
                        .iter()
                        .filter(|key| card.sense_key() != Some(key.as_str()))
                        .cloned()
                        .collect(),
                    hint: if card.leaks_spelling(&hint) {
                        String::new()
                    } else {
                        hint.clone()
                    },
                }));
                if task.kind == TaskKind::IdentifyVerbs {
                    card.target_verbs = Some(verbs.clone());
                }
                if let Kind::Conjugation(c) = &mut card.kind {
                    for ((index, _), subject) in task.targets.iter().zip(&subjects) {
                        c.slots[*index].subject = Some(subject.clone());
                    }
                }
            }
        }
    }

    pub(super) fn sense_translations<'a>(
        &'a self,
        sense: &'a Sense,
    ) -> impl Iterator<Item = &'a String> {
        sense
            .answers
            .iter()
            .filter(|_| sense.question.is_none())
            .chain(&sense.translations)
            .chain(
                self.vocabulary
                    .sense_translations
                    .get(&sense.context)
                    .into_iter()
                    .chain(Vocabulary::bundled().sense_translations.get(&sense.context))
                    .flat_map(|item| &item.answers),
            )
    }

    pub(super) fn word_answers(&self, word: &str) -> Vec<String> {
        // Existing cards already carry the approved answers. Do not merge a superseded
        // definition back into its replacement during automatic vocabulary preparation.
        let previous: Vec<_> = self
            .withdrawn
            .iter()
            .map(|e| &e.exercise)
            .filter(|c| c.kind == Kind::Meaning && headword(&c.prompt) == word)
            .collect();
        let mut answers = Vec::new();
        for answer in self.vocabulary.glosses(word).chain(
            self.inventory
                .for_word(word)
                .flat_map(|s| self.sense_translations(s)),
        ) {
            let answer = unlabelled_gloss(answer);
            if !answers.iter().any(|a| a == answer) && !previous.iter().any(|c| c.accepts(answer)) {
                answers.push(answer.to_owned());
            }
        }
        answers
    }

    pub(super) fn prepare_word(&self, card: &mut Exercise) {
        let word = headword(&card.prompt);
        card.prompt = super::trip::spelling(&word).into();
        card.instructions = None;
        card.reading = None;
        card.target_verbs = None;
        for answer in self.word_answers(&word) {
            if !card.accepts(&answer) {
                card.answers.push(answer);
            }
        }
    }

    pub(super) fn refresh_word(&mut self, word: &str) -> bool {
        let mut changed = false;
        let answers = self.word_answers(word);
        for card in self
            .active
            .iter_mut()
            .chain(&mut self.postponed)
            .map(|e| &mut e.exercise)
            .chain(&mut self.waiting)
            .filter(|c| c.kind == Kind::Meaning && headword(&c.prompt) == word)
        {
            for answer in &answers {
                if !card.accepts(answer) {
                    card.answers.push(answer.clone());
                    changed = true;
                }
            }
        }
        changed
    }

    pub(super) fn reading_keys<'a>(&self, exercise: &'a Exercise) -> Option<&'a [String]> {
        if exercise.kind == Kind::Sense {
            let keys = exercise
                .reading
                .as_ref()
                .map(|r| &r.keys)
                .or_else(|| Vocabulary::bundled().uses.get(&exercise.prompt))?;
            return keys
                .iter()
                .all(|k| {
                    exercise.sense_key() != Some(k)
                        && self.inventory.lookup(k).is_some()
                        && !self.retired_sense(k)
                })
                .then_some(keys.as_slice());
        }
        if let Some(reading) = exercise.reading.as_ref() {
            return Some(&reading.keys);
        }
        if exercise.instructions.is_some() || !exercise.answers.is_empty() {
            return None;
        }
        Vocabulary::bundled()
            .uses
            .get(exercise.vocabulary_sentence()?)
            .filter(|keys| keys.iter().all(|k| !self.retired_sense(k)))
            .map(Vec::as_slice)
    }

    pub(super) fn practiced_skills(&self, associated_only: bool) -> HashSet<Skill> {
        let mut skills = HashSet::new();
        for entry in self
            .active
            .iter()
            .filter(|e| !associated_only || e.review.correct > 0)
            .chain(
                self.withdrawn
                    .iter()
                    .chain(&self.postponed)
                    .filter(|e| e.review.correct > 0),
            )
        {
            skills.extend(entry.exercise.practiced_skill());
            if let Some(word) = entry.exercise.definition_word() {
                skills.insert(Skill::Word(word.clone()));
                if entry.exercise.kind == Kind::Meaning {
                    skills.insert(Skill::BareWord(word.clone()));
                    if !associated_only && entry.review.correct == 0 {
                        // Let the learner supply a meaning before scheduling a narrower question.
                        skills.extend(
                            self.inventory
                                .for_word(&word)
                                .map(|s| Skill::Sense(s.context.clone())),
                        );
                    }
                }
            }
        }
        for (word, answers) in &self.recalled_meanings {
            for answer in answers {
                let mut matching = self.inventory.for_word(word).filter(|sense| {
                    self.sense_translations(sense)
                        .any(|alias| super::same_meaning(alias, answer))
                });
                if let Some(sense) = matching.next()
                    && matching.next().is_none()
                {
                    skills.insert(Skill::Sense(sense.context.clone()));
                }
            }
        }
        skills
    }

    pub(super) fn context_forms<'a>(&self, exercise: &'a Exercise) -> Option<&'a [Slot]> {
        let authored = if exercise.instructions.as_deref() == Some(super::trip::GLOSS_INSTRUCTION) {
            super::trip::context_forms(&exercise.prompt)
        } else {
            let text = match &exercise.kind {
                Kind::Sense => Some(exercise.prompt.as_str()),
                Kind::Conjugation(_) => exercise.vocabulary_sentence(),
                _ => None,
            };
            text.and_then(|text| Vocabulary::bundled().context_forms.get(text))
                .map(Vec::as_slice)
        };
        authored.or_else(|| exercise.reading.as_ref()?.forms.as_deref())
    }

    fn required_forms<'a>(&self, exercise: &'a Exercise) -> impl Iterator<Item = &'a Slot> {
        exercise
            .conjugation()
            .filter(|c| c.requires_sentence())
            .into_iter()
            .flat_map(|c| &c.slots)
            .chain(self.context_forms(exercise).into_iter().flatten())
            .filter(|s| s.form.is_tense())
    }

    fn required_words<'a>(&self, exercise: &'a Exercise) -> impl Iterator<Item = String> + 'a {
        exercise
            .verbs()
            .chain(
                self.context_forms(exercise)
                    .into_iter()
                    .flatten()
                    .map(|s| s.verb.as_str()),
            )
            .map(headword)
    }

    pub(super) fn ready_for_review(
        &self,
        exercise: &Exercise,
        associated: &HashSet<Skill>,
    ) -> bool {
        if exercise.kind == Kind::Translation {
            return self.recognizes_translation(exercise, associated);
        }
        if exercise.kind == Kind::Meaning {
            return !exercise.answers.is_empty();
        }
        exercise.kind != Kind::Introduction
            && (!exercise.comprehension_question() || !exercise.choices.is_empty())
            && !exercise.needs_verb_targets()
            && (!exercise.needs_reading()
                || self.reading_keys(exercise).is_some_and(|keys| {
                    keys.iter()
                        .all(|k| associated.contains(&Skill::Sense(k.clone())))
                }))
            && self
                .required_words(exercise)
                .all(|word| associated.contains(&Skill::Word(word)))
            && (!exercise.needs_reading() || self.context_forms(exercise).is_some())
            && self
                .required_forms(exercise)
                .all(|s| s.skill().is_some_and(|key| associated.contains(&key)))
    }

    pub fn prerequisites_met(&self, exercise: &Exercise) -> bool {
        self.ready_for_review(exercise, &self.practiced_skills(true))
    }

    // A bare word has no dependencies. Use it to break a loop among sentence examples.
    fn context_would_cycle(&self, dependency: &str, parent: &str) -> bool {
        let mut pending = vec![dependency.to_owned()];
        let mut visited = HashSet::new();
        while let Some(key) = pending.pop() {
            if key == parent {
                return true;
            }
            if !visited.insert(key.clone()) {
                continue;
            }
            if let Some(entry) = self
                .active
                .iter()
                .find(|e| e.exercise.sense_key() == Some(&key))
                && let Some(keys) = self.reading_keys(&entry.exercise)
            {
                pending.extend(keys.iter().cloned());
            }
        }
        false
    }

    pub(super) fn missing_prerequisite(
        &self,
        exercise: &Exercise,
        scheduled: &HashSet<Skill>,
    ) -> Option<Prerequisite> {
        if exercise.needs_reading() {
            let required = self.reading_keys(exercise)?;
            for key in required {
                let word = marked_word(key)?;
                let cyclic = exercise.sense_key().is_some_and(|parent| {
                    scheduled.contains(&Skill::Sense(key.clone()))
                        && self.context_would_cycle(key, parent)
                });
                if cyclic && !scheduled.contains(&Skill::BareWord(word.clone())) {
                    return Some(Prerequisite::Meaning(word));
                }
                if !scheduled.contains(&Skill::Sense(key.clone()))
                    && self.inventory.lookup(key).is_some()
                {
                    if !scheduled.contains(&Skill::Word(word.clone())) {
                        return Some(Prerequisite::Meaning(word));
                    }
                    return Some(Prerequisite::Sense(key.clone()));
                }
            }
        }
        if let Some(word) = self
            .required_words(exercise)
            .find(|word| !scheduled.contains(&Skill::Word(word.clone())))
        {
            return Some(Prerequisite::Meaning(word));
        }
        self.required_forms(exercise)
            .find(|s| s.skill().is_some_and(|k| !scheduled.contains(&k)))
            .cloned()
            .map(Prerequisite::Drill)
    }

    // The scheduler can move an existing replacement, but must not recreate a
    // withdrawn prerequisite from the same template when no replacement exists.
    pub(super) fn can_stage_skill(&self, skill: &Skill) -> bool {
        let matches = |card: &Exercise| card.practiced_skill().as_ref() == Some(skill);
        !self
            .withdrawn
            .iter()
            .any(|e| e.exercise.kind != Kind::Introduction && matches(&e.exercise))
            || self
                .active
                .iter()
                .chain(&self.postponed)
                .any(|e| matches(&e.exercise))
            || self.waiting.iter().any(matches)
    }

    pub(super) fn prerequisite_entry(&mut self, prerequisite: Prerequisite) -> Entry {
        let slot = match prerequisite {
            Prerequisite::Sense(key) => {
                if let Some(i) = self
                    .postponed
                    .iter()
                    .position(|e| e.exercise.sense_key() == Some(&key))
                {
                    return self.postponed.remove(i).unwrap();
                }
                let card = self
                    .waiting
                    .iter()
                    .position(|e| e.sense_key() == Some(&key))
                    .and_then(|i| self.waiting.remove(i))
                    .unwrap_or_else(|| self.inventory.lookup(&key).unwrap().card());
                return Entry {
                    exercise: card,
                    review: Default::default(),
                };
            }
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
        let id = slot.drill_id();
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
            Exercise::drill(slot, id)
        };
        Entry {
            exercise,
            review: Default::default(),
        }
    }

    // Prefer headwords that occur in the learner's backlog, then upcoming
    // scenes and the local vocabulary catalog. Bare definitions need no reading
    // prerequisites. Never manufacture a second copy of a cooling or retired card.
    pub(super) fn next_unseen_word(&self) -> Option<String> {
        let existing: HashSet<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .chain(&self.withdrawn)
            .map(|e| &e.exercise)
            .filter(|c| c.kind == Kind::Meaning)
            .filter_map(Exercise::definition_word)
            .collect();
        let backlog = self
            .postponed
            .iter()
            .map(|e| &e.exercise)
            .chain(&self.waiting)
            .chain(self.active.iter().map(|e| &e.exercise));
        let mut frequency = BTreeMap::<String, usize>::new();
        for card in backlog {
            for word in card
                .definition_word()
                .into_iter()
                .chain(self.required_words(card))
                .chain(
                    self.reading_keys(card)
                        .into_iter()
                        .flatten()
                        .filter_map(|k| marked_word(k)),
                )
            {
                *frequency.entry(word).or_default() += 1;
            }
        }
        let mut ranked: Vec<_> = frequency.into_iter().collect();
        ranked.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let scenes = super::trip::scenes()
            .iter()
            .skip(self.trip_step().unwrap_or(0))
            .flat_map(|s| s.words());
        let mut checked = existing;
        ranked
            .into_iter()
            .map(|(word, _)| word)
            .chain(scenes.map(str::to_owned))
            .chain(
                self.vocabulary
                    .meanings
                    .keys()
                    .chain(Vocabulary::bundled().meanings.keys())
                    .cloned(),
            )
            .find(|word| checked.insert(word.clone()) && !self.word_answers(word).is_empty())
    }

    pub(super) fn word_entry(&mut self, word: String) -> Entry {
        if let Some(i) = self.postponed.iter().position(|e| {
            e.exercise.kind == Kind::Meaning && e.exercise.definition_word().as_ref() == Some(&word)
        }) {
            return self.postponed.remove(i).unwrap();
        }
        let queued = self
            .waiting
            .iter()
            .position(|e| e.kind == Kind::Meaning && headword(&e.prompt) == word)
            .and_then(|i| self.waiting.remove(i));
        let mut exercise = queued.unwrap_or_else(|| Exercise {
            sense_id: None,
            translation: None,
            english_cue: None,
            reading: None,
            target_verbs: None,
            kind: Kind::Meaning,
            instructions: None,
            prompt: word.clone(),
            answers: Vec::new(),
            choices: Vec::new(),
        });
        self.prepare_word(&mut exercise);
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
                let prerequisite = if matches!(needed_here, Prerequisite::Meaning(_)) {
                    needed_here
                } else {
                    self.postponed
                        .iter()
                        .find_map(|e| self.missing_prerequisite(&e.exercise, &scheduled))
                        .unwrap_or(needed_here)
                };
                if !self.can_stage_skill(&prerequisite.skill()) {
                    continue;
                }
                let entry = self.prerequisite_entry(prerequisite);
                scheduled.insert(entry.exercise.practiced_skill().unwrap());
                if entry.exercise.kind == Kind::Meaning {
                    let word = headword(&entry.exercise.prompt);
                    scheduled.insert(Skill::BareWord(word.clone()));
                    scheduled.extend(
                        self.inventory
                            .for_word(&word)
                            .map(|s| Skill::Sense(s.context.clone())),
                    );
                }
                if let Some(word) = entry.exercise.definition_word() {
                    scheduled.insert(Skill::Word(word));
                }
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
            if let Some(word) = self.missing_prerequisite(card, &scheduled)
                && self.can_stage_skill(&word.skill())
            {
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
            .flat_map(|(i, e)| {
                [
                    e.exercise.practiced_skill(),
                    e.exercise
                        .lexical_key()
                        .and_then(marked_word)
                        .map(Skill::Word),
                ]
                .into_iter()
                .flatten()
                .map(move |key| (key, i))
            })
            .collect();
        for e in self
            .postponed
            .iter()
            .chain(self.active.iter().filter(|e| e.review.due <= now))
        {
            let words = self.required_words(&e.exercise).map(Skill::Word);
            let forms = self.required_forms(&e.exercise).filter_map(Slot::skill);
            if let Some(index) = self
                .reading_keys(&e.exercise)
                .into_iter()
                .flatten()
                .cloned()
                .flat_map(|key| {
                    [
                        Some(Skill::Sense(key.clone())),
                        marked_word(&key).map(Skill::Word),
                    ]
                    .into_iter()
                    .flatten()
                })
                .chain(words)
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

    pub(crate) fn readings(words: &[&str]) -> Option<Box<ReadingUses>> {
        Some(Box::new(ReadingUses {
            forms: Some(vec![]),
            keys: words
                .iter()
                .map(|w| super::super::senses::first_card(w).prompt)
                .collect(),
            hint: String::new(),
        }))
    }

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

    fn context_entry(word: &str) -> Entry {
        Entry {
            exercise: super::super::senses::first_card(word),
            review: Review::default(),
        }
    }

    #[test]
    fn saved_mexican_glosses_keep_their_meanings_and_review_on_reload() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("progress.json");
        let path = dir.path().join("course.json");
        let mut course = Course::starter();
        let card: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"meaning", "prompt":"alzar",
            "answers":["to lift something up", "to lift", "to raise", "to hold up",
                "to raise one’s voice", "to put something away (Mexico)", "to clear the table (Mexico)"]
        })).unwrap();
        let mut review = Review::default();
        review.grade(false, 50);
        review.grade(false, 100);
        course.active.push(Entry {
            exercise: card,
            review: review.clone(),
        });
        course.assign_card_ids();
        let id = course.card_ids["meaning/alzar"];
        course.checkpoint = Some(Box::new(course.clone()));
        crate::review::save_state(&path, &course).unwrap();
        drop(Store::open_at(&legacy, &[], &[], &[]).unwrap());
        let mut saved: Course =
            serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
        for snapshot in [&saved, saved.checkpoint.as_deref().unwrap()] {
            let entry = snapshot
                .active
                .iter()
                .find(|e| e.exercise.prompt == "alzar")
                .unwrap();
            assert_eq!(snapshot.card_id(&entry.exercise), id);
            assert_eq!(
                serde_json::to_value(&entry.review).unwrap(),
                serde_json::to_value(&review).unwrap()
            );
            assert_eq!(entry.exercise.answers.len(), 7);
            assert!(entry.exercise.grade("put something away"));
            assert!(entry.exercise.grade("to clear the table"));
            assert!(entry.exercise.grade("lift"));
            assert!(
                !entry
                    .exercise
                    .answers
                    .iter()
                    .any(|a| a.contains("(Mexico)"))
            );
        }
        assert!(!saved.clean_definition_labels());
    }

    #[test]
    fn new_and_refreshed_glosses_keep_useful_qualifiers() {
        let card = Exercise::meaning(
            "alzar".into(),
            vec![
                "to lift".into(),
                "to lift (Mexico)".into(),
                "to raise (a flag)".into(),
                "to put away (informal) (México)".into(),
            ],
        )
        .unwrap();
        assert_eq!(
            card.answers,
            ["to lift", "to raise (a flag)", "to put away (informal)"]
        );
        let mut course = Course::default();
        course.active.push(Entry {
            exercise: card,
            review: Review::default(),
        });
        course.vocabulary.remember_words(vec![Word {
            surface: "alzar".into(),
            headword: "alzar".into(),
            meanings: vec!["to clear the table (Mexico)".into()],
        }]);
        assert!(course.refresh_word("alzar"));
        assert!(course.active[0].exercise.grade("clear the table"));
        assert!(!course.refresh_word("alzar"));
    }

    #[test]
    fn a_disputed_definition_survives_refresh_and_retirement() {
        let mut course = Course::default();
        let word = "encantar";
        course.vocabulary.remember_words(vec![Word {
            surface: word.into(),
            headword: word.into(),
            meanings: vec!["to love".into(), "to enchant".into()],
        }]);
        let entry = course.word_entry(word.into());
        course.active.push(entry);
        let mut revised = course.active[0].exercise.clone();
        revised.answers = vec!["to delight".into(), "to enchant".into()];
        course.revise(0, Some(revised)).unwrap();
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        course.vocabulary.remember_words(vec![Word {
            surface: word.into(),
            headword: word.into(),
            meanings: vec!["love".into(), "to charm".into()],
        }]);
        assert!(course.refresh_word(word));
        let card = &course.active[0].exercise;
        assert!(!card.grade("to love"));
        assert!(card.grade("to charm") && card.grade("to enchant") && card.grade("to delight"));
        course.revise(0, None).unwrap();
        assert!(!course.can_stage_skill(&Skill::Word(word.into())));
    }

    #[test]
    fn bare_recall_credits_the_supplied_reading_and_keeps_both_uses_in_a_sentence() {
        let mut course = Course::default();
        let bare = course.word_entry("manzana".into());
        let fruit = context_entry("manzana").exercise;
        let required = course.reading_keys(&fruit).unwrap();
        let block = required
            .iter()
            .find(|k| marked_word(k).as_deref() == Some("manzana"))
            .unwrap()
            .clone();
        assert_eq!(bare.exercise.prompt, "manzana");
        assert!(bare.exercise.instructions.is_none() && course.prerequisites_met(&bare.exercise));
        assert!(bare.exercise.grade("city block"));
        course.active.push(bare);
        assert!(!course.record_answer(0, "street", 10));
        assert!(course.record_answer(0, "apple", 70));
        let learned = course.practiced_skills(true);
        assert!(learned.contains(&Skill::Sense(fruit.prompt.clone())));
        assert!(!learned.contains(&Skill::Sense(block.clone())));
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert!(course.record_answer(0, "city block", 200));
        assert!(course.practiced_skills(true).contains(&Skill::Sense(block)));
        assert!(!course.prerequisites_met(&fruit)); // Walking, counting and buying are also required.
    }

    #[test]
    fn a_shared_translation_can_pass_without_claiming_two_distinct_readings() {
        let mut course = Course::default();
        let card = course.word_entry("tratar".into());
        assert!(!card.exercise.grade("respectfully"));
        course.active.push(card);
        assert!(course.record_answer(0, "to treat", 100));
        assert!(
            course
                .practiced_skills(true)
                .contains(&Skill::Word("tratar".into()))
        );
        for sense in course.inventory.for_word("tratar") {
            assert!(
                !course
                    .practiced_skills(true)
                    .contains(&Skill::Sense(sense.context.clone()))
            );
        }
        assert!(course.record_answer(0, "to provide medical care for", 101));
        assert!(
            course
                .practiced_skills(true)
                .contains(&Skill::Sense(context_entry("tratar").exercise.prompt))
        );
    }

    #[test]
    fn reported_definition_waits_for_every_supporting_word_across_restarts() {
        let mut course = Course::default();
        course.active.push(context_entry("adueñarse"));
        course.assign_card_ids();
        let original = course.active[0].exercise.clone();
        let id = course.card_id(&original);
        assert!(course.next(100).is_none());
        assert!(course.stage_prerequisites(None));
        for (i, word) in ["invasor", "intentar", "terreno", "familia"]
            .iter()
            .enumerate()
        {
            let t = 100 + (i as u64) * 61;
            let index = course.next(t).unwrap();
            let card = &course.active[index].exercise;
            assert_eq!(card.kind, Kind::Meaning);
            assert!(card.instructions.is_none());
            assert_eq!(card.prompt, *word);
            assert!(!course.prerequisites_met(&original));
            course.record(index, false, t);
            assert!(course.next(t + 59).is_none());
            assert!(!course.prerequisites_met(&original));
            let answer = course.active[index].exercise.answers[0].clone();
            assert!(course.record_answer(index, &answer, t + 60));
            course.assign_card_ids();
            course = serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        }
        let index = course.next(400).unwrap();
        let slot = course.active[index].exercise.conjugation().unwrap().slots[0].clone();
        assert_eq!(
            (slot.verb.as_str(), slot.form, slot.person()),
            ("intentar", Form::Preterite, Some("él"))
        );
        for (subject, form, answer) in [
            ("yo", Form::Preterite, "intenté"),
            ("él", Form::Present, "intenta"),
        ] {
            let mut other = course.prerequisite_entry(Prerequisite::Drill(Slot {
                verb: "intentar".into(),
                form,
                subject: Some(subject.into()),
                answers: vec![answer.into()],
            }));
            other.review.grade(true, 400);
            course.withdrawn.push(other);
        }
        assert!(!course.prerequisites_met(&original));
        assert!(!course.record_answer(index, "intento", 400));
        assert!(!course.prerequisites_met(&original));
        course = serde_json::from_slice(&serde_json::to_vec(&course).unwrap()).unwrap();
        let i = course.next(460).unwrap();
        assert!(course.record_answer(i, "intentó", 460));
        let index = course.next(460).unwrap();
        assert!(course.active[index].exercise.same_card(&original));
        assert_eq!(course.card_id(&course.active[index].exercise), id);
    }

    #[test]
    fn indirect_definition_cycle_gets_a_terminal_intro_without_waiving_the_word() {
        let mut course = Course::default();
        for word in ["invasor", "terreno", "familia"] {
            course.active.push(context_entry(word));
        }
        let originals: Vec<_> = course.active.iter().map(|e| e.exercise.clone()).collect();
        for (i, e) in course.active.iter_mut().enumerate() {
            e.exercise.reading = Some(Box::new(ReadingUses {
                forms: Some(vec![]),
                keys: vec![originals[(i + 1) % originals.len()].prompt.clone()],
                hint: String::new(),
            }));
        }
        assert!(course.next(10).is_none());
        assert!(course.stage_prerequisites(None));
        let i = course.next(10).unwrap();
        assert_eq!(course.active[i].exercise.kind, Kind::Meaning);
        course.record(i, false, 10);
        assert!(!course.prerequisites_met(&course.postponed[0].exercise));
        for time in 70..90 {
            course.stage_prerequisites(None);
            if course.postponed.is_empty() && original_keys_learned(&course, &originals) {
                break;
            }
            let i = course.next(time).expect("cycle has a learnable card");
            let answer = course.active[i].exercise.answers[0].clone();
            assert!(course.record_answer(i, &answer, time));
        }
        assert!(original_keys_learned(&course, &originals));
        fn original_keys_learned(c: &Course, originals: &[Exercise]) -> bool {
            originals.iter().all(|o| {
                c.active
                    .iter()
                    .any(|e| e.exercise.same_card(o) && e.review.correct > 0)
            })
        }
    }

    #[test]
    fn plural_letters_attached_to_the_marked_word_are_not_prerequisites() {
        let mut course = Course::default();
        let mut example = context_entry("abrir");
        example.exercise.prompt = "Se rieron «todo»s cuando oyeron el chiste.".into();
        let keep = "Hoy te voy a contar un «chiste».";
        let suffix = "Fíjate en la «-s» al final de gatos.";
        example.exercise.reading = Some(Box::new(ReadingUses {
            keys: vec![keep.into(), suffix.into()],
            ..Default::default()
        }));
        let task = VocabularyTask::sense_context(&example.exercise);
        assert_eq!(
            task.supporting_text()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["Se", "rieron", "cuando", "oyeron", "el", "chiste."]
        );
        course.postponed.push_back(example);
        course.active.push(Entry {
            exercise: Exercise::meaning("-s".into(), vec!["plural ending".into()]).unwrap(),
            review: Default::default(),
        });
        assert!(course.retire_plural_suffix());
        assert!(course.active.is_empty());
        assert_eq!(course.withdrawn[0].exercise.prompt, "-s");
        assert_eq!(
            course.postponed[0].exercise.reading.as_ref().unwrap().keys,
            [keep]
        );
        assert!(!course.retire_plural_suffix());
    }

    #[test]
    fn contextual_analysis_cannot_add_a_self_dependency() {
        let mut course = Course::default();
        course.active.push(context_entry("abrir"));
        let card = course.active[0].exercise.clone();
        let task = course.vocabulary_batch(1).pop().unwrap();
        assert_eq!(task.kind, TaskKind::SenseContext);
        assert!(!task.supporting_text().unwrap().contains("abrir"));
        let sense = course.inventory.lookup(&card.prompt).unwrap().clone();
        course.finish_vocabulary_task(PreparedVocabulary {
            forms: vec![],
            task,
            words: vec![Word {
                headword: "abrir".into(),
                surface: "abrir".into(),
                meanings: sense.answers.clone(),
            }],
            senses: vec![sense],
            subjects: vec![],
            verbs: vec![],
            hint: String::new(),
        });
        assert!(
            course.active[0]
                .exercise
                .reading
                .as_ref()
                .unwrap()
                .keys
                .is_empty()
        );
        assert!(course.prerequisites_met(&course.active[0].exercise));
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
        let mut parent = Exercise::from_card(card);
        parent.reading = readings(&["irse"]);
        course.active.push(Entry {
            exercise: parent,
            review: Review::default(),
        });
        assert_eq!(course.next(100), None);
        assert!(course.stage_prerequisites(None));
        assert_eq!(course.active.len(), 2);
        assert_eq!(
            course.active[0].exercise.definition_word().as_deref(),
            Some("irse")
        );
        assert!(course.active[0].exercise.grade("to leave"));
        assert_eq!(course.active[1].review.incorrect, 1);
        course.mark_test_contexts_analyzed();
        assert_eq!(course.next(100), Some(0));
        course.record(0, false, 100);
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert_eq!(course.next(159), None);
        assert_eq!(course.next(160), Some(0));
        assert!(course.record_answer(0, "to leave", 160));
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
        let reading = course.inventory.for_word("leer").next().unwrap().clone();
        course.finish_vocabulary_task(PreparedVocabulary {
            forms: vec![],
            verbs: vec!["leer".into()],
            hint: String::new(),
            senses: vec![reading],
            task,
            subjects: vec![],
            words: vec![Word {
                surface: "leí".into(),
                headword: "leer".into(),
                meanings: vec!["to read".into()],
            }],
        });
        assert!(course.stage_prerequisites(None));
        assert_eq!(
            course.active[0].exercise.definition_word().as_deref(),
            Some("leer")
        );
        assert!(course.record_answer(0, "to read", 100));
        assert_eq!(course.next(100), Some(1));
        assert!(course.vocabulary_batch(100).is_empty());
    }

    #[test]
    fn backfill_an_existing_reading_without_losing_its_keys_hint_or_schedule() {
        let mut c = Course::starter();
        let mut original: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"sense", "prompt":"Ella intentaba leer el «libro».", "answers":["book"],
            "reading":{"keys":[],"hint":"Something she wanted to read."}
        }))
        .unwrap();
        c.active[0].exercise = original.clone();
        c.active[0].review.grade(false, 100);
        assert!(!c.prerequisites_met(&original));
        let task = c.vocabulary_batch(160).remove(0);
        assert!(task.forms_only);
        let slot = Slot {
            verb: "intentar".into(),
            form: Form::Imperfect,
            subject: Some("ella".into()),
            answers: vec!["intentaba".into()],
        };
        c.finish_vocabulary_task(PreparedVocabulary {
            task,
            forms: vec![slot.clone()],
            words: vec![],
            verbs: vec![],
            subjects: vec![],
            senses: vec![],
            hint: String::new(),
        });
        original = c.active[0].exercise.clone();
        assert_eq!(
            original.reading.as_ref().unwrap().hint,
            "Something she wanted to read."
        );
        assert_eq!(c.active[0].review.due, 160);
        assert!(c.vocabulary_batch(160).is_empty());
        assert!(!c.prerequisites_met(&original));
        let mut word = c.word_entry("intentar".into());
        word.review.grade(true, 160);
        c.withdrawn.push(word);
        let mut wrong = slot.clone();
        wrong.subject = Some("yo".into());
        let mut entry = c.prerequisite_entry(Prerequisite::Drill(wrong));
        entry.review.grade(true, 160);
        c.withdrawn.push(entry);
        assert!(!c.prerequisites_met(&original));
        assert!(c.stage_prerequisites(None));
        let i = c.next(160).unwrap();
        assert_eq!(c.active[i].exercise.practiced_skill(), slot.skill());
        assert!(c.record_answer(i, "intentaba", 160));
        assert!(c.prerequisites_met(&original));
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
            store.course.mark_test_contexts_analyzed();
            let next = store.next_review(300).unwrap().unwrap();
            assert_eq!(
                store.course.active[next]
                    .exercise
                    .definition_word()
                    .as_deref(),
                Some(*word)
            );
            assert!(store.course.vocabulary_batch(300).is_empty());
            let answer = super::super::senses::first_card(word).answers[0].clone();
            assert!(store.course.record_answer(next, &answer, 300));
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
        let next = store.next_review(300).unwrap().unwrap();
        assert_eq!(
            store.course.active[next].exercise.conjugation().unwrap().id,
            "salir/preterite/conjugation/él"
        );
        assert!(store.course.record_answer(next, "salió", 300));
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
                .find(|e| e.exercise.definition_word().as_deref() == Some("moretón"))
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
        course.active[0].exercise.reading = readings(&["suegra", "pozole", "comer"]);
        for word in ["suegra", "pozole"] {
            let entry = course.word_entry(word.into());
            course.active.push(entry);
        }
        course.restore_subjects(&crate::deck::load(&["comer".into()], &[], &[]).unwrap());
        let slot = course.active[0].exercise.conjugation().unwrap().slots[0].clone();
        let mut known = course.prerequisite_entry(Prerequisite::Drill(slot));
        known.review.grade(true, 100);
        course.withdrawn.push(known);
        let mut meaning = context_entry("comer");
        meaning.review.grade(true, 100);
        course.withdrawn.push(meaning);
        course.mark_test_contexts_analyzed();
        course.record_answer(1, "mother-in-law", 100);
        course.record(2, false, 100);
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        assert_eq!(course.next(159), None);
        assert_eq!(course.next(160), Some(2));
        assert!(course.record_answer(2, "pozole", 160));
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
        let mut pair = Exercise::from_card(card);
        pair.reading = readings(&["trabajar", "decir"]);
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
            c.mark_test_contexts_analyzed();
            assert_eq!(c.next(100), Some(i));
            assert_eq!(
                c.active[i].exercise.definition_word().as_deref(),
                Some(verb)
            );
            let answer = super::super::senses::first_card(verb).answers[0].clone();
            assert!(c.record_answer(i, &answer, 100));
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
            if entry.exercise.vocabulary_sentence().is_some() {
                entry.exercise.reading = readings(&["trabajar"]);
                course.active.push(entry);
            } else {
                entry.review.grade(true, 100);
                course.withdrawn.push(entry);
            }
        }
        crate::review::save_state(&dir.path().join("course.json"), &course).unwrap();
        let mut store = Store::open_at(&path, &["ir".into()], &[Form::Future], &[]).unwrap();
        store.course.mark_test_contexts_analyzed();
        let next = store.next_review(101).unwrap().unwrap();
        assert_eq!(
            store.course.active[next]
                .exercise
                .definition_word()
                .as_deref(),
            Some("trabajar")
        );
        store.course.record_answer(next, "to work", 101);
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
        let mut meaning = context_entry("tocarse");
        meaning.review.grade(true, 1);
        c.withdrawn.push(meaning);
        c.active.push(parent);
        assert_eq!(c.next(10), None);
        assert_eq!(
            c.vocabulary_batch(10)[0].sentence,
            "Mi hermana se tocó la mejilla."
        );
        c.active[0].exercise.reading = readings(&["mejilla", "tocarse"]);
        let queued = super::super::senses::first_card("mejilla");
        c.waiting.push_back(queued);
        c.active.push(sentence());
        assert!(c.stage_prerequisites(None));
        assert!(c.waiting.iter().any(|e| e.kind == Kind::Sense));
        assert_eq!(
            c.active[0].exercise.definition_word().as_deref(),
            Some("mejilla")
        );
        assert!(c.active[0].exercise.grade("cheek"));
        assert_eq!(
            c.active[1].exercise.definition_word().as_deref(),
            Some("moretón")
        );
        c.record(0, false, 10);
        assert!(!c.prerequisites_met(&c.postponed[0].exercise));
        assert!(!c.prerequisites_met(&c.postponed[1].exercise));
        assert_eq!(c.answered_correctly(), 0);
        c.mark_test_contexts_analyzed();
        assert_eq!(c.next(10), Some(1));
        assert!(c.record_answer(0, "cheek", 70));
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
