pub mod senses;
pub mod vocabulary;
use crate::{
    deck::{self, Card, HEADWORDS, Slot},
    review::{Review, lock_state, save_state, state_path},
};
use anyhow::{Context, Result, ensure};
use rand::{
    SeedableRng,
    rngs::StdRng,
    seq::{IteratorRandom, SliceRandom},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet, VecDeque},
    fs::File,
    io,
    path::{Path, PathBuf},
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "conjugation", rename_all = "snake_case")]
pub enum Kind {
    Meaning,
    Sense,
    Blank,
    MultipleChoice,
    Conjugation(Conjugation),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Conjugation {
    pub id: String,
    pub slots: Vec<Slot>,
    pub sentence: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) alternatives: Vec<Vec<String>>,
}

impl Conjugation {
    pub fn requires_sentence(&self) -> bool {
        // Older clarification edits also set 'sentence' on bare catalog drills.
        self.sentence.is_some()
            && !matches!(self.id.split('/').nth(2), Some("conjugation" | "nonfinite"))
    }

    fn accepts_sentence(&self, template: &str, input: &str) -> bool {
        fn matches_slots(template: &str, slots: &[Slot], input: &str) -> bool {
            match slots.split_first() {
                None => normalized(template) == input,
                Some((slot, rest)) => slot.answers.iter().any(|answer| {
                    matches_slots(&template.replacen("____", answer, 1), rest, input)
                }),
            }
        }
        let input = normalized(input);
        if template.matches("____").count() != self.slots.len() {
            return false;
        }
        matches_slots(template, &self.slots, &input)
            || self.alternatives.iter().any(|forms| {
                forms.len() == self.slots.len()
                    && normalized(&forms.iter().fold(template.to_owned(), |sentence, form| {
                        sentence.replacen("____", form, 1)
                    })) == input
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Exercise {
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_verbs: Option<Vec<String>>,
    pub answers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

pub fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .nfc()
        .collect()
}

impl Exercise {
    fn from_card(card: Card) -> Self {
        let mut cues = vec![card.prompt];
        if let Some(subject) = card.subject {
            cues.push(format!("Subject: {subject}"));
        }
        if !card.english.is_empty() {
            cues.push(card.english.join(" · "));
        }
        cues.extend(card.english_sentence);
        Self {
            instructions: None,
            prompt: cues.join("\n"),
            target_verbs: None,
            kind: Kind::Conjugation(Conjugation {
                id: card.id,
                slots: card.slots,
                sentence: card.sentence,
                alternatives: vec![],
            }),
            answers: vec![],
            choices: vec![],
        }
    }

    fn same_card(&self, other: &Exercise) -> bool {
        if self.kind == Kind::Meaning && other.kind == Kind::Meaning {
            return vocabulary::headword(&self.prompt) == vocabulary::headword(&other.prompt);
        }
        if let (Some(a), Some(b)) = (self.conjugation(), other.conjugation()) {
            return a.id == b.id;
        }
        self.kind == other.kind
            && normalized(&self.prompt) == normalized(&other.prompt)
            && normalized(self.instructions.as_deref().unwrap_or_default())
                == normalized(other.instructions.as_deref().unwrap_or_default())
            && self.choices.len() == other.choices.len()
            && self.choices.iter().all(|c| other.choices.contains(c))
    }

    pub fn conjugation(&self) -> Option<&Conjugation> {
        match &self.kind {
            Kind::Conjugation(card) => Some(card),
            _ => None,
        }
    }

    pub fn grade(&self, input: &str) -> bool {
        if let Some(card) = self.conjugation() {
            if card.requires_sentence() {
                // Imported catalog prompts append English and subject cues on subsequent lines.
                // Clarification edits already store directions separately.
                let template = if self.instructions.is_some() {
                    self.prompt.as_str()
                } else {
                    self.prompt.lines().next().unwrap_or_default()
                };
                return self.accepts(input) || card.accepts_sentence(template, input);
            }
            return card.slots.first().is_some_and(|slot| slot.accepts(input))
                || card.alternatives.iter().any(|forms| matches!(forms.as_slice(), [form] if normalized(form) == normalized(input)));
        }
        self.accepts(input)
    }

    pub fn accept_dispute(&mut self, input: &str) {
        let answer = input.trim().to_owned();
        if let Kind::Conjugation(card) = &mut self.kind
            && !card.requires_sentence()
        {
            card.alternatives.push(vec![answer]);
        } else {
            self.answers.push(answer);
        }
    }

    pub fn accepts(&self, input: &str) -> bool {
        let key = |s: &str| {
            let s = normalized(s);
            if matches!(self.kind, Kind::Meaning | Kind::Sense) {
                s.strip_prefix("to ").unwrap_or(&s).to_owned()
            } else {
                s
            }
        };
        let input = key(input);
        self.answers.iter().any(|a| key(a) == input)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.prompt.trim().is_empty(),
            "The exercise needs a prompt"
        );
        ensure!(
            self.kind != Kind::Blank || self.prompt.matches("____").count() == 1,
            "A fill-in exercise needs exactly one ____"
        );
        ensure!(
            !self.answers.is_empty()
                && self
                    .answers
                    .iter()
                    .all(|a| !a.trim().is_empty() && !a.contains("____")),
            "Supply accepted answers"
        );
        if self.kind == Kind::MultipleChoice {
            let choices: std::collections::HashSet<_> =
                self.choices.iter().map(|s| normalized(s)).collect();
            ensure!(
                self.choices.len() == 4 && choices.len() == 4 && !choices.contains(""),
                "Supply four distinct choices"
            );
            ensure!(
                self.answers.len() == 1 && choices.contains(&normalized(&self.answers[0])),
                "Supply the exact text of the single correct choice"
            );
        } else {
            ensure!(
                self.choices.is_empty(),
                "Only multiple-choice exercises take choices"
            );
        }
        Ok(())
    }
}

pub const FAMILY_SIZE: usize = 5;

pub fn practice_family(exercises: Vec<Exercise>) -> Result<Vec<Exercise>> {
    use std::collections::HashSet;
    ensure!(
        exercises.len() == FAMILY_SIZE,
        "Each correction needs {FAMILY_SIZE} exercises"
    );
    let mut prompts = HashSet::new();
    for exercise in &exercises {
        exercise.validate()?;
        ensure!(
            matches!(exercise.kind, Kind::Blank | Kind::MultipleChoice)
                && prompts.insert(normalized(&exercise.prompt)),
            "Use distinct prompts targeting the same correction"
        );
    }
    let (choices, blanks): (Vec<_>, Vec<_>) = exercises
        .into_iter()
        .partition(|e| e.kind == Kind::MultipleChoice);
    ensure!(
        choices.len() == 2,
        "Supply three blanks and two multiple-choice questions"
    );
    // Alternate recall and recognition as the family enters the learning set.
    let mut choices = choices.into_iter();
    let mut family = Vec::with_capacity(FAMILY_SIZE);
    for blank in blanks {
        family.push(blank);
        family.extend(choices.next());
    }
    Ok(family)
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct Course {
    pub active: Vec<Entry>,
    pub waiting: VecDeque<Exercise>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    withdrawn: Vec<Entry>,
    pub writing: Vec<Submission>,
    #[serde(default)]
    vocabulary: vocabulary::Vocabulary,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    senses_prepared: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub postponed: VecDeque<Entry>,
    #[serde(default)]
    catalog_admitted: usize,
    #[serde(default)]
    writing_turn: bool,
    #[serde(default)]
    drills_imported: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    retired_reviews: HashMap<String, Review>,
    #[serde(default)]
    last_review_was_conjugation: Option<bool>,
    #[serde(skip)]
    reserve: Reserve,
}

#[derive(Default, Debug)]
struct Reserve {
    singles: Vec<Card>,
    pairs: Vec<Card>,
}

impl Reserve {
    fn take(&mut self, admitted: usize) -> Option<Card> {
        if admitted.is_multiple_of(2) {
            self.pairs.pop().or_else(|| self.singles.pop())
        } else {
            self.singles.pop().or_else(|| self.pairs.pop())
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Entry {
    pub exercise: Exercise,
    pub review: Review,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Mistake {
    pub excerpt: String,
    pub correction: String,
    pub explanation: String,
    // Keep the original exercise when expanding saved corrections.
    pub exercise: Exercise,
    #[serde(default)]
    pub variants: Vec<Exercise>,
}

impl Mistake {
    pub fn exercises(&self) -> impl Iterator<Item = &Exercise> {
        std::iter::once(&self.exercise).chain(&self.variants)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Submission {
    pub prompt: String,
    pub original: String,
    pub corrected: String,
    pub feedback: String,
    pub follow_up: String,
    pub mistakes: Vec<Mistake>,
    pub vocabulary: Vec<Exercise>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<crate::reading::Reading>,
}

pub struct Store {
    pub course: Course,
    path: PathBuf,
    _lock: File,
}

impl Store {
    pub fn open(verbs: &[String], forms: &[deck::Form], types: &[deck::Exercise]) -> Result<Self> {
        Self::open_at(&state_path()?, verbs, forms, types)
    }

    fn open_at(
        legacy: &Path,
        verbs: &[String],
        forms: &[deck::Form],
        types: &[deck::Exercise],
    ) -> Result<Self> {
        let path = legacy.with_file_name("course.json");
        let lock = lock_state(&path)?;
        let mut course: Course = match File::open(&path) {
            Ok(file) => serde_json::from_reader(io::BufReader::new(file))
                .with_context(|| format!("Reading {}", path.display()))?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Course::starter(),
            Err(err) => return Err(err.into()),
        };
        let catalog = deck::load(verbs, forms, types)?;
        let migrating = !course.drills_imported;
        if migrating {
            let _legacy_lock = lock_state(legacy)?;
            let history: HashMap<String, Review> = match File::open(legacy) {
                Ok(file) => serde_json::from_reader(io::BufReader::new(file))
                    .with_context(|| format!("Reading {}", legacy.display()))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => HashMap::new(),
                Err(e) => return Err(e.into()),
            };
            if !history.is_empty() {
                // Filters govern future admissions. Migrate all previously attempted cards.
                if verbs.is_empty() && forms.is_empty() && types.is_empty() {
                    course.import_reviews(&catalog, history);
                } else {
                    course.import_reviews(&deck::load(&[], &[], &[])?, history);
                }
            }
            course.drills_imported = true;
        }
        let missing_subjects = course
            .active
            .iter()
            .chain(&course.postponed)
            .chain(&course.withdrawn)
            .any(|e| {
                e.exercise.conjugation().is_some_and(|c| {
                    c.slots
                        .iter()
                        .any(|s| s.form.is_tense() && s.person().is_none())
                })
            });
        let restored =
            if missing_subjects && !(verbs.is_empty() && forms.is_empty() && types.is_empty()) {
                course.restore_subjects(&deck::load(&[], &[], &[])?)
            } else if missing_subjects {
                course.restore_subjects(&catalog)
            } else {
                false
            };
        let initial = course.active.len();
        course.prepare_reserve(catalog);
        let staged = course.stage_prerequisites(None);
        let added_senses = course.prepare_bundled_senses();
        course.admit();
        if added_senses || migrating || restored || staged || initial != course.active.len() {
            save_state(&path, &course)?;
        }
        Ok(Self {
            course,
            path,
            _lock: lock,
        })
    }

    pub fn next_review(&mut self, now: u64) -> Result<Option<usize>> {
        if self.course.stage_prerequisites(None) {
            self.course.admit();
            self.save()?;
        }
        Ok(self.course.next(now))
    }

    pub fn save(&self) -> Result<()> {
        save_state(&self.path, &self.course)
    }
}

pub fn admissions_needed(associated: usize, active: usize) -> usize {
    (20 * associated / 19 + 1).saturating_sub(active)
}

impl Course {
    pub fn starter() -> Self {
        let active = include_str!("../data/starter.tsv")
            .lines()
            .map(|line| {
                let (word, answers) = line.split_once('\t').expect("starter definition");
                Entry {
                    exercise: Exercise {
                        kind: Kind::Meaning,
                        instructions: None,
                        choices: vec![],
                        prompt: word.into(),
                        target_verbs: None,
                        answers: answers.split('|').map(String::from).collect(),
                    },
                    review: Review::default(),
                }
            })
            .collect();
        Self {
            active,
            ..Self::default()
        }
    }

    pub fn associated(&self) -> usize {
        self.active.iter().filter(|e| e.review.correct > 0).count()
    }

    pub fn needed(&self) -> usize {
        admissions_needed(self.associated(), self.active.len())
    }

    fn import_reviews(&mut self, catalog: &[Card], mut history: HashMap<String, Review>) {
        for card in catalog {
            if let Some(review) = history.remove(&card.id) {
                self.active.push(Entry {
                    exercise: Exercise::from_card(card.clone()),
                    review,
                });
            }
        }
        for (id, review) in history {
            if let Some(card) = deck::restore_retired(&id) {
                self.active.push(Entry {
                    exercise: Exercise::from_card(card),
                    review,
                });
            } else {
                self.retired_reviews.insert(id, review);
            }
        }
    }

    fn restore_subjects(&mut self, catalog: &[Card]) -> bool {
        let originals: HashMap<_, _> = catalog.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut restored = false;
        for entry in self
            .active
            .iter_mut()
            .chain(&mut self.withdrawn)
            .chain(&mut self.postponed)
        {
            let exercise = &mut entry.exercise;
            let Kind::Conjugation(c) = &mut exercise.kind else {
                continue;
            };
            let original = originals.get(c.id.as_str()).filter(|old| {
                old.sentence == c.sentence
                    && exercise.prompt.lines().next() == Some(&old.prompt)
                    && old.slots.len() == c.slots.len()
            });
            let bare = !c.requires_sentence();
            for (i, slot) in c.slots.iter_mut().enumerate() {
                if !slot.form.is_tense() || slot.person().is_some() {
                    continue;
                }
                let subject = original
                    .and_then(|old| {
                        let target = &old.slots[i];
                        (target.verb == slot.verb && target.form == slot.form)
                            .then_some(target.subject.as_deref())
                            .flatten()
                    })
                    .or_else(|| {
                        if bare {
                            exercise.prompt.lines().next()?.split(" + ").nth(1)
                        } else if exercise.instructions.is_none() {
                            exercise
                                .prompt
                                .lines()
                                .find_map(|line| line.strip_prefix("Subject: "))
                        } else {
                            None
                        }
                    });
                if let Some(subject) = subject {
                    slot.subject = Some(subject.to_owned());
                    if slot.person().is_some() {
                        restored = true
                    } else {
                        slot.subject = None
                    }
                }
            }
        }
        restored
    }

    fn prepare_reserve(&mut self, mut catalog: Vec<Card>) {
        let active: HashSet<_> = self
            .active
            .iter()
            .chain(&self.withdrawn)
            .chain(&self.postponed)
            .filter_map(|e| e.exercise.conjugation())
            .map(|c| c.id.as_str())
            .collect();
        catalog.retain(|c| !active.contains(c.id.as_str()));
        catalog.shuffle(&mut StdRng::seed_from_u64(7291));
        // Introduce everyday tenses before the formal and less frequent paradigms.
        catalog.sort_by_key(|c| {
            c.slots.iter().all(|s| {
                matches!(
                    s.form,
                    deck::Form::Present | deck::Form::Imperfect | deck::Form::Preterite
                )
            })
        });
        let (pairs, singles) = catalog.into_iter().partition(|c| c.slots.len() == 2);
        self.reserve = Reserve { pairs, singles };
    }

    pub fn admit(&mut self) {
        while self.needed() > 0 {
            if let Some(entry) = self.prerequisite_admission() {
                self.active.push(entry);
                continue;
            }
            let mut exercise = if !self.writing_turn
                && let Some(card) = self.reserve.take(self.catalog_admitted)
            {
                self.catalog_admitted += 1;
                self.writing_turn = true;
                Exercise::from_card(card)
            } else if let Some(exercise) = self.waiting.pop_front() {
                self.writing_turn = false;
                exercise
            } else {
                // Leave the writing turn open for a correction or related vocabulary.
                break;
            };
            exercise.add_bundled_meanings();
            self.active.push(Entry {
                exercise,
                review: Review::default(),
            });
        }
    }

    pub fn record(&mut self, index: usize, right: bool, when: u64) {
        let entry = &mut self.active[index];
        entry.review.grade(right, when);
        self.last_review_was_conjugation = Some(entry.exercise.conjugation().is_some());
        if right && entry.review.correct == 1 && entry.exercise.kind == Kind::Meaning {
            let word = vocabulary::headword(&entry.exercise.prompt);
            self.queue_bundled_senses(word);
        }
        self.admit();
    }

    pub fn next(&self, now: u64) -> Option<usize> {
        // Mix formats even when importing a backlog of overdue verb reviews.
        // Within each source, review the oldest due card before introducing an unseen one.
        let associated = self.practiced_skills(true);
        if let Some(i) = self.next_prerequisite(now, &associated) {
            return Some(i);
        }
        let ready = || {
            self.active.iter().enumerate().filter(|(_, e)| {
                e.review.due <= now && self.ready_for_review(&e.exercise, &associated)
            })
        };
        let preferred = self
            .last_review_was_conjugation
            .map(|was_verb| !was_verb)
            .filter(|want_verb| {
                ready().any(|(_, e)| e.exercise.conjugation().is_some() == *want_verb)
            });
        let candidates = || {
            ready().filter(|(_, e)| {
                preferred.is_none_or(|want_verb| want_verb == e.exercise.conjugation().is_some())
            })
        };
        candidates()
            .filter(|(_, e)| e.review.due > 0)
            .min_by_key(|(_, e)| e.review.due)
            .or_else(|| candidates().choose(&mut rand::thread_rng()))
            .map(|(i, _)| i)
    }

    pub fn word_list(&self) -> Vec<String> {
        let mut words: Vec<_> = HEADWORDS.iter().map(|s| s.to_string()).collect();
        words.extend(
            self.active
                .iter()
                .chain(&self.withdrawn)
                .map(|e| &e.exercise)
                .chain(&self.waiting)
                .filter(|e| e.kind == Kind::Meaning)
                .map(|e| normalized(&e.prompt)),
        );
        words.sort();
        words.dedup();
        words
    }

    // Keep old versions and their history so catalog rebuilds and generated families
    // cannot put a withdrawn question back into practice.
    pub fn revise(&mut self, index: usize, replacement: Option<Exercise>) -> Result<()> {
        let entry = &self.active[index];
        if let Some(card) = replacement.as_ref() {
            ensure!(
                !self
                    .active
                    .iter()
                    .enumerate()
                    .any(|(i, e)| i != index && e.exercise.same_card(card))
                    && !self.postponed.iter().any(|e| e.exercise.same_card(card)),
                "The suggested correction duplicates another active card."
            );
        }
        self.waiting.retain(|e| {
            !e.same_card(&entry.exercise) && !replacement.as_ref().is_some_and(|c| e.same_card(c))
        });
        let previous = if let Some(exercise) = replacement {
            let review = if entry.exercise.practiced_skill() == exercise.practiced_skill() {
                entry.review.clone()
            } else {
                Review::default()
            };
            std::mem::replace(&mut self.active[index], Entry { exercise, review })
        } else {
            self.active.remove(index)
        };
        self.withdrawn.push(previous);
        self.admit();
        Ok(())
    }

    fn queue(&mut self, exercise: &Exercise) {
        if self
            .withdrawn
            .iter()
            .any(|e| e.exercise.same_card(exercise))
        {
            return;
        }
        let existing = self
            .active
            .iter_mut()
            .chain(&mut self.postponed)
            .map(|e| &mut e.exercise)
            .chain(self.waiting.iter_mut())
            .find(|e| e.same_card(exercise));
        if let Some(existing) = existing {
            for answer in &exercise.answers {
                if !existing.accepts(answer) {
                    existing.answers.push(answer.clone());
                }
            }
        } else {
            let mut card = exercise.clone();
            card.choices.shuffle(&mut rand::thread_rng());
            self.waiting.push_back(card);
        }
    }

    pub fn finish_writing(&mut self, mut submission: Submission) {
        // Interleave corrections so the first few admissions cover different skills.
        for i in 0..FAMILY_SIZE {
            for mistake in &submission.mistakes {
                if let Some(exercise) = mistake.exercises().nth(i) {
                    self.queue(exercise);
                }
            }
        }
        self.admit();
        submission.vocabulary.truncate(self.needed());
        for word in &submission.vocabulary {
            self.queue(word);
        }
        self.admit();
        self.writing.push(submission);
    }

    pub fn expand_saved(&mut self, locations: &[(usize, usize)], families: Vec<Vec<Exercise>>) {
        for (&(s, m), variants) in locations.iter().zip(families) {
            self.writing[s].mistakes[m].variants = variants;
        }
        // The original exercises are already active or waiting.
        for i in 0..FAMILY_SIZE - 1 {
            for &(s, m) in locations {
                let variant = self.writing[s].mistakes[m].variants[i].clone();
                self.queue(&variant);
            }
        }
        self.admit();
    }

    pub fn writing_prompt(&self) -> String {
        const FRESH: [&str; 12] = [
            "Escríbele a un amigo para contarle qué hiciste ayer y qué planes tienes para mañana.",
            "Pídele a una vecina que te recomiende un puesto de comida. Cuéntale qué se te antoja.",
            "Llegaste tarde a una reunión. Manda un mensaje para explicar qué pasó en el camino.",
            "Describe tu colonia y dile a alguien que acaba de mudarse dónde puede hacer el mandado.",
            "Quieres organizar una comida con tus amigos. Propón un lugar y pónganse de acuerdo sobre qué llevar.",
            "Cuenta cómo era un día de escuela cuando eras niño o niña y qué ha cambiado desde entonces.",
            "Necesitas cambiar una cita. Escribe un mensaje, explica el motivo y propone otro horario.",
            "Recomiéndale una película a alguien de tu familia. Cuéntale por qué te gustó.",
            "Se te perdió algo en el camión. Describe el objeto y pregunta dónde puedes recogerlo.",
            "Invita a un amigo a pasar el fin de semana contigo y explícale cómo llegar a tu casa.",
            "Cuenta cómo preparas tu desayuno favorito y qué ingredientes necesitas.",
            "Compraste algo que salió defectuoso. Explica qué pasó y pide una solución.",
        ];
        let n = self.writing.len();
        if n % 2 == 1
            && let Some(last) = self
                .writing
                .iter()
                .rev()
                .take(2)
                .find(|s| !s.mistakes.is_empty())
        {
            return last.follow_up.clone();
        }
        let fresh_count = self
            .writing
            .iter()
            .filter(|s| FRESH.contains(&s.prompt.as_str()))
            .count();
        FRESH[fresh_count % FRESH.len()].into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn blank(n: usize) -> Exercise {
        Exercise {
            kind: Kind::Blank,
            target_verbs: Some(vec![]),
            instructions: None,
            choices: vec![],
            prompt: format!("{n}. Yo ____ (ir, pretérito) al mercado."),
            answers: vec!["fui".into()],
        }
    }

    #[test]
    fn revision_preserves_history_and_withdrawn_cards_stay_out_after_reload() {
        let mut course = Course::starter();
        let original = blank(0);
        course.active[0].exercise = original.clone();
        course.record(0, true, 1_700_000_000);
        let before = serde_json::to_value(&course.active[0].review).unwrap();
        let corrected = blank(1);
        course.revise(0, Some(corrected.clone())).unwrap();
        assert_eq!(
            serde_json::to_value(&course.active[0].review).unwrap(),
            before
        );
        course.queue(&original);
        assert!(course.waiting.is_empty());
        course.revise(0, None).unwrap();
        let mut course: Course =
            serde_json::from_value(serde_json::to_value(course).unwrap()).unwrap();
        course.queue(&corrected);
        assert!(course.waiting.is_empty());
        assert_eq!(course.active.len(), 99);
        assert_eq!(course.associated(), 0);
        assert_eq!(
            serde_json::to_value(&course.withdrawn[1].review).unwrap(),
            before
        );

        let verb = deck::context_cards(&["trabajar".into()], &[deck::Form::Imperfect], false, true)
            .unwrap()
            .pop()
            .unwrap();
        let id = verb.id.clone();
        course.active[0].exercise = Exercise::from_card(verb.clone());
        course.revise(0, None).unwrap();
        course.prepare_reserve(vec![verb]);
        assert!(course.reserve.pairs.iter().all(|card| card.id != id));
    }

    #[test]
    fn starter_has_the_selected_hundred_and_accepts_english_variants() {
        let c = Course::starter();
        let words: HashSet<_> = c.active.iter().map(|e| &e.exercise.prompt).collect();
        assert_eq!(words.len(), 100);
        assert_eq!(c.active.len(), 100);
        assert!(words.iter().all(|word| word.starts_with('a')));
        let hug = &c
            .active
            .iter()
            .find(|e| e.exercise.prompt == "abrazar")
            .unwrap()
            .exercise;
        assert!(hug.accepts("  TO   EMBRACE "));
        assert!(hug.accepts("hug"));
        assert!(!hug.accepts("hold up"));
        assert!(!blank(0).accepts("to fui"));
    }

    #[test]
    fn admits_the_smallest_number_that_brings_association_below_95_percent() {
        let mut c = Course::starter();
        c.waiting.extend((0..4).map(blank));
        for e in &mut c.active[..94] {
            e.review.correct = 1;
        }
        c.admit();
        assert_eq!(c.active.len(), 100);
        c.active[94].review.correct = 1;
        assert_eq!(c.needed(), 1);
        c.active[95].review.correct = 1;
        assert_eq!(c.needed(), 2);
        c.admit();
        assert_eq!((c.active.len(), c.waiting.len(), c.needed()), (102, 2, 0));
        assert_eq!(c.active[100].exercise.prompt, blank(0).prompt);
    }

    #[test]
    fn insufficient_pending_cards_leave_demand_for_writing() {
        let mut c = Course::starter();
        for e in &mut c.active[..96] {
            e.review.correct = 1;
        }
        c.queue(&blank(0));
        c.queue(&blank(0));
        c.admit();
        assert_eq!((c.active.len(), c.needed()), (101, 1));
        c.queue(&blank(1));
        c.admit();
        assert_eq!((c.active.len(), c.needed()), (102, 0));
    }
    #[test]
    fn expanding_a_legacy_correction_preserves_its_progress_and_the_admission_threshold() {
        let legacy = serde_json::json!({"prompt":"Cuenta qué hiciste ayer.","original":"Ayer yo voy.","corrected":"Ayer yo fui.",
            "feedback":"Past tense.","follow_up":"Cuenta qué hiciste el sábado.","vocabulary":[],
            "mistakes":[{"excerpt":"voy","correction":"fui","explanation":"Completed trip.","exercise":blank(0)}]});
        let submission: Submission = serde_json::from_value(legacy).unwrap();
        assert!(submission.reading.is_none());
        let mut c = Course::starter();
        c.active[0].exercise = blank(0);
        for e in &mut c.active[..95] {
            e.review.correct = 1;
        }
        c.writing.push(submission);
        c.expand_saved(&[(0, 0)], vec![(1..5).map(blank).collect()]);
        assert_eq!(c.writing[0].mistakes[0].exercises().count(), 5);
        assert_eq!(
            (c.associated(), c.active.len(), c.waiting.len()),
            (95, 101, 3)
        );
        let reloaded: Course = serde_json::from_slice(&serde_json::to_vec(&c).unwrap()).unwrap();
        assert_eq!(reloaded.active[0].review.correct, 1);
        assert_eq!(reloaded.writing[0].mistakes[0].variants.len(), 4);
    }

    #[test]
    fn due_reviews_precede_unseen_cards() {
        let mut c = Course::starter();
        c.active[3].review.grade(false, 100);
        assert_ne!(c.next(159), Some(3));
        assert_eq!(c.next(160), Some(3));
    }

    #[test]
    fn catalog_and_written_work_share_admissions_and_review_selection() {
        let mut c = Course::starter();
        c.prepare_reserve(
            deck::context_cards(&["trabajar".into()], &[deck::Form::Imperfect], true, true)
                .unwrap(),
        );
        for e in &mut c.active[..96] {
            e.review.correct = 1;
            e.review.due = 1_000;
        }
        c.admit();
        assert_eq!((c.active.len(), c.needed()), (101, 1));
        let pair = &c.active[100].exercise;
        let card = pair.conjugation().unwrap();
        assert_eq!(card.slots.len(), 2);
        assert!(pair.grade(card.sentence.as_deref().unwrap()));
        assert!(!pair.grade(&card.slots[0].answers[0]));
        assert!(!pair.grade(&format!(
            "{} {}",
            card.slots[0].answers[0], card.slots[1].answers[0]
        )));

        c.queue(&blank(0));
        c.admit();
        assert_eq!((c.active.len(), c.needed()), (102, 0));
        assert_eq!(c.active[101].exercise.prompt, blank(0).prompt);
        c.record(100, true, 100);
        assert_eq!(c.associated(), 97);
        assert_eq!(c.active.len(), 103);
        assert_eq!(c.active[102].exercise.conjugation().unwrap().slots.len(), 1);
        c.active[0].exercise.prompt = "trabajar".into();
        let sentence = c.active[102]
            .exercise
            .vocabulary_sentence()
            .unwrap()
            .to_owned();
        c.vocabulary.remember(
            sentence,
            vec![vocabulary::Word {
                headword: "trabajar".into(),
                meanings: vec!["to work".into()],
            }],
        );
        let prior = Exercise::from_card(
            deck::load(
                &["trabajar".into()],
                &[deck::Form::Imperfect],
                &[deck::Exercise::Conjugation],
            )
            .unwrap()
            .into_iter()
            .find(|c| c.id == "trabajar/imperfect/conjugation/yo")
            .unwrap(),
        );
        let review = c.active[0].review.clone();
        c.withdrawn.push(Entry {
            exercise: prior,
            review,
        });
        let next = c.next(200).unwrap();
        assert!(c.active[next].exercise.conjugation().is_none());
        c.record(next, false, 200);
        assert_eq!(c.next(200), Some(102));
    }

    #[test]
    fn every_catalog_card_accepts_its_displayed_answer_in_the_right_format() {
        for card in deck::load(&[], &[], &[]).unwrap() {
            assert!(
                card.slots
                    .iter()
                    .all(|s| !s.form.is_tense() || s.person().is_some()),
                "{}",
                card.id
            );
            let full = card.sentence.is_some();
            let key = card
                .sentence
                .as_ref()
                .unwrap_or(&card.slots[0].answers[0])
                .clone();
            let e = Exercise::from_card(card);
            let conjugation = e.conjugation().unwrap();
            assert_eq!(conjugation.requires_sentence(), full);
            assert!(e.grade(&key), "{}", conjugation.id);
            if full && normalized(&key) != normalized(&conjugation.slots[0].answers[0]) {
                assert!(
                    !e.grade(&conjugation.slots[0].answers[0]),
                    "{}",
                    conjugation.id
                );
            }
        }
    }

    #[test]
    fn sentence_review_accepts_variants_and_remembers_disputes_after_restart() {
        let mut e: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"conjugation","conjugation":{"id":"context/trabajar/imperfect/paired",
                "sentence":"Yo ya trabajaba antes de que tú me lo dijeras.",
                "slots":[{"verb":"trabajar","form":"imperfect","answers":["trabajaba","estaba trabajando"]},
                         {"verb":"decir","form":"imperfect_subjunctive","answers":["dijeras","dijeses"]}],
                "alternatives":[["andaba trabajando","dijeras"]]},
            "prompt":"Yo ya ____ antes de que tú me lo ____.\nI was already working before you told me.",
            "answers":[]
        })).unwrap();
        assert!(e.grade("  YO ya estaba trabajando antes de que tú me lo dijeses. "));
        assert!(e.grade("Yo ya andaba trabajando antes de que tú me lo dijeras."));
        assert!(!e.grade("Yo ya andaba trabajando antes de que tú me lo dijeses."));
        assert!(!e.grade("trabajaba dijeras"));
        assert!(!e.grade("Yo ya trabajaba antes de que tu me lo dijeras."));
        let alternative = "Ya trabajaba antes de que tú me lo dijeras.";
        assert!(!e.grade(alternative));
        e.accept_dispute(alternative);
        let saved: Exercise = serde_json::from_value(serde_json::to_value(e).unwrap()).unwrap();
        assert!(saved.grade(alternative));
        assert!(!saved.grade("trabajaba"));
    }

    #[test]
    fn upgrade_merges_legacy_reviews_once_even_on_a_filtered_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let id = "context/trabajar/imperfect/paired";
        let mut review = Review::default();
        review.grade(false, 100);
        review.grade(true, 160);
        let mut history = HashMap::new();
        history.insert(id, &review);
        let retired = "enseñar/imperfect/sentence/¿Ustedes ____ a leer?/¿Ustedes enseñaban a leer?";
        history.insert(retired, &review);
        history.insert("haber/present/conjugation/él", &review);
        save_state(&path, &history).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut store = Store::open_at(&path, &["ir".into()], &[deck::Form::Future], &[]).unwrap();
        assert_eq!(store.course.active.len(), 103);
        let imported = &store.course.active[100];
        assert_eq!(imported.exercise.conjugation().unwrap().id, id);
        assert_eq!(
            serde_json::to_value(&imported.review).unwrap(),
            serde_json::to_value(&review).unwrap()
        );
        for (old_id, answer) in [
            (retired, "¿Ustedes enseñaban a leer?"),
            ("haber/present/conjugation/él", "ha"),
        ] {
            let entry = store
                .course
                .active
                .iter()
                .chain(&store.course.postponed)
                .find(|e| e.exercise.conjugation().is_some_and(|c| c.id == old_id))
                .unwrap();
            assert!(entry.exercise.grade(answer));
            assert_eq!(entry.review.due, review.due);
        }
        let later = review.due;
        store.course.record(100, true, later);
        store.save().unwrap();
        drop(store);
        let store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert_eq!(store.course.active.len(), 103);
        assert_eq!(store.course.active[100].review.correct, 2);
        assert!(store.course.reserve.pairs.iter().all(|c| c.id != id));
        assert_eq!(std::fs::read(path).unwrap(), original);
    }

    #[test]
    fn streak_resets_without_losing_association() {
        let mut r = Review::default();
        let start = 1_700_000_000;
        r.grade(false, start);
        r.grade(true, start + 60);
        r.grade(true, start + 120);
        assert_eq!(r.streak, 1);
        r.grade(true, r.due);
        r.grade(true, r.due);
        assert_eq!(r.streak, 3);
        r.grade(false, r.due);
        assert!(r.correct > 0);
        assert_eq!(r.streak, 0);
        r.grade(true, r.due);
        assert_eq!(r.streak, 1);
    }
}
