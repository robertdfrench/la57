use super::{
    Course, Exercise, Kind, normalized, same_meaning,
    vocabulary::{Skill, headword},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct TranslationSource {
    // The original English cue identifies the shared reverse card even after a tutor edit.
    pub(super) key: String,
    readings: Vec<Recognition>,
    generated_answers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
struct Recognition {
    word: String,
    glosses: Vec<String>,
    contexts: Vec<String>,
    #[serde(default)]
    single_reading: bool,
}

struct Cue {
    glosses: Vec<&'static str>,
    prompt: &'static str,
    answers: Vec<&'static str>,
}

static AUTHORED: LazyLock<HashMap<String, Vec<Cue>>> = LazyLock::new(|| {
    let mut table = HashMap::<String, Vec<_>>::new();
    for line in include_str!("../../data/translation-cues.tsv")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let [word, gloss, prompt, answers]: [&str; 4] = line
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .expect("four translation cue columns");
        let answers: Vec<_> = answers.split('|').collect();
        let mut words = vec![word];
        for answer in &answers {
            if !words.contains(answer) {
                words.push(answer);
            }
        }
        // An independently introduced synonym can reuse this vetted interpretation.
        for candidate in words {
            table.entry(normalized(candidate)).or_default().push(Cue {
                glosses: gloss.split('|').collect(),
                prompt,
                answers: answers.clone(),
            });
        }
    }
    table
});

// Compare whole words. "a" is both an English article and a Spanish preposition,
// so a coincidental article inside a qualified cue is not a spelling hint.
fn reveals_answer(prompt: &str, answer: &str) -> bool {
    let words = |text: &str| {
        text.nfd()
            .filter(|c| !is_combining_mark(*c))
            .flat_map(char::to_lowercase)
            .collect::<String>()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let cue = words(prompt);
    let key = words(answer);
    !key.is_empty()
        && (cue == key
            || (key.iter().any(|w| w.len() > 1)
                && cue.windows(key.len()).any(|window| window == key)))
}

impl Exercise {
    pub(super) fn route_translation(&self) -> Self {
        let word = headword(&self.prompt);
        let rows = &AUTHORED[&word];
        // Prefer a cue authored for this headword over a row that merely accepts it as a synonym.
        let mut matching = rows
            .iter()
            .rev()
            .filter(|row| row.glosses.iter().any(|g| self.accepts(g)));
        let row = matching
            .clone()
            .find(|row| normalized(row.answers[0]) == word)
            .or_else(|| matching.next())
            .unwrap_or_else(|| panic!("missing production cue for {word}"));
        let mut pair = Pair::default();
        pair.add(
            row.prompt,
            &row.answers,
            Recognition {
                word,
                glosses: row.glosses.iter().map(|g| g.to_string()).collect(),
                contexts: Vec::new(),
                single_reading: false,
            },
        );
        pair.exercise(normalized(row.prompt))
    }

    /// Tutor-created topic words must be usable in both directions on arrival.
    pub(crate) fn new_topic_word(word: String, answers: Vec<String>) -> Result<Self> {
        let word = Self::meaning(word, answers)?;
        let mut pairs = BTreeMap::new();
        Course::default().word_translations(&word, &mut pairs, &mut HashMap::new());
        ensure!(
            !pairs.is_empty(),
            "Give a concise English gloss for this Mexican Spanish word that does not spell the answer"
        );
        Ok(word)
    }

    pub(super) fn translates_any(&self, words: &HashSet<String>) -> bool {
        self.translation
            .as_ref()
            .is_some_and(|source| source.readings.iter().any(|r| words.contains(&r.word)))
    }

    pub(super) fn validate_translation(&self) -> Result<()> {
        ensure!(
            self.translation.as_ref().is_some_and(|s| !s.key.is_empty()),
            "A translation requires its source word and sense"
        );
        ensure!(
            !self.prompt.contains("____")
                && !self.answers.iter().any(|a| reveals_answer(&self.prompt, a)),
            "A word translation needs an English cue that does not spell the Spanish answer"
        );
        Ok(())
    }
}

fn add_distinct(items: &mut Vec<String>, text: &str) {
    if !items.iter().any(|item| item == text) {
        items.push(text.into());
    }
}

#[derive(Default)]
struct Pair {
    prompt: String,
    answers: Vec<String>,
    readings: Vec<Recognition>,
    authored: bool,
}

impl Pair {
    fn add(&mut self, prompt: &str, answers: &[&str], reading: Recognition) {
        if self.prompt.is_empty() {
            self.prompt = prompt.into();
        }
        for answer in answers {
            add_distinct(&mut self.answers, answer);
        }
        if !self.readings.contains(&reading) {
            self.readings.push(reading);
        }
    }

    fn exercise(self, key: String) -> Exercise {
        Exercise {
            kind: Kind::Translation,
            instructions: None,
            prompt: self.prompt,
            translation: Some(Box::new(TranslationSource {
                key,
                readings: self.readings,
                generated_answers: self.answers.clone(),
            })),
            answers: self.answers,
            choices: vec![],
            sense_id: None,
            reading: None,
            target_verbs: None,
            english_cue: None,
        }
    }
}

impl Course {
    fn word_translations(
        &self,
        source: &Exercise,
        pairs: &mut BTreeMap<String, Pair>,
        aliases: &mut HashMap<String, Pair>,
    ) {
        let word = headword(&source.prompt);
        if source.answers.is_empty() || !word.chars().any(char::is_alphabetic) || word.contains('+')
        {
            return;
        }
        let mut seen_contexts = HashSet::new();
        let senses: Vec<_> = self
            .inventory
            .for_word(&word)
            .filter(|s| seen_contexts.insert(&s.context) && !self.retired_sense(&s.context))
            .map(|s| {
                let mut glosses = Vec::new();
                for g in self
                    .sense_translations(s)
                    .flat_map(|g| g.split(';').map(str::trim))
                    .filter(|a| source.accepts(a))
                {
                    add_distinct(&mut glosses, g);
                }
                (s.context.as_str(), glosses)
            })
            .filter(|(_, g)| !g.is_empty())
            .collect();
        let suitable = |gloss: &str| {
            !gloss.trim().is_empty()
                && !gloss.contains(['\n', '«', '»', '_', '+'])
                && !reveals_answer(gloss, &source.prompt)
        };
        let evidence =
            |glosses: Vec<String>, contexts: Vec<String>| Recognition {
                word: word.clone(),
                single_reading: !self.withdrawn.iter().any(|e| {
                    e.exercise.kind == Kind::Meaning && headword(&e.exercise.prompt) == word
                }) && source
                    .answers
                    .iter()
                    .flat_map(|a| a.split(';'))
                    .all(|a| glosses.iter().any(|g| same_meaning(a, g))),
                glosses,
                contexts,
            };
        let safe_alias = |alias: &str| suitable(alias) && !alias.contains(['(', ')', ';', '/']);
        let mut register = |prompt: &str,
                            answers: &[&str],
                            reading: Recognition,
                            eligible_aliases: &[&str],
                            authored: bool| {
            if answers.iter().any(|a| reveals_answer(prompt, a)) {
                return;
            }
            let pair = pairs.entry(normalized(prompt)).or_default();
            pair.authored |= authored;
            pair.add(prompt, answers, reading.clone());
            for alias in eligible_aliases
                .iter()
                .filter(|a| safe_alias(a) && !answers.iter().any(|k| reveals_answer(a, k)))
            {
                aliases
                    .entry(normalized(alias))
                    .or_default()
                    .add(alias, answers, reading.clone());
            }
        };
        let matching = |gs: &[String], gloss: &str| gs.iter().any(|g| same_meaning(g, gloss));
        let unique = |g: &str| senses.iter().filter(|(_, gs)| matching(gs, g)).count() == 1;
        let authored: Vec<_> = AUTHORED
            .get(word.as_str())
            .into_iter()
            .flatten()
            .filter(|row| row.glosses.iter().any(|g| source.accepts(g)))
            .collect();
        // Only the reviewed source glosses can export an authored translation to
        // a plain English prompt. E.g. a saved "to like" alias for gustar must
        // not invert the grammatical roles of its "to be pleasing" cue.
        for row in &authored {
            let originals: Vec<_> = row
                .glosses
                .iter()
                .copied()
                .filter(|g| source.accepts(g))
                .collect();
            let mut glosses: Vec<_> = originals.iter().copied().map(String::from).collect();
            let mut contexts = vec![];
            for (context, sense_aliases) in &senses {
                if originals
                    .iter()
                    .any(|g| unique(g) && matching(sense_aliases, g))
                {
                    add_distinct(&mut contexts, context);
                    for g in sense_aliases.iter().filter(|g| unique(g)) {
                        add_distinct(&mut glosses, g);
                    }
                }
            }
            register(
                row.prompt,
                &row.answers,
                evidence(glosses, contexts),
                &originals,
                true,
            );
        }
        // Lexical glosses can provide recall prompts. A contextual comprehension
        // question's answer may be an arbitrary full sentence and stays one-way.
        for (context, glosses) in &senses {
            if authored.iter().any(|row| {
                row.glosses
                    .iter()
                    .any(|g| unique(g) && matching(glosses, g))
            }) {
                continue;
            }
            let glosses: Vec<_> = glosses.iter().filter(|g| unique(g)).cloned().collect();
            if let Some(prompt) = glosses.iter().find(|g| suitable(g)) {
                let eligible: Vec<_> = glosses.iter().map(String::as_str).collect();
                register(
                    prompt,
                    &[&source.prompt],
                    evidence(glosses.clone(), vec![(*context).into()]),
                    &eligible,
                    false,
                );
            }
        }
        if authored.is_empty() && senses.is_empty() {
            let glosses: Vec<_> = source
                .answers
                .iter()
                .flat_map(|a| a.split(';').map(str::trim))
                .filter(|g| suitable(g))
                .collect();
            if let Some(&prompt) = glosses.first() {
                register(
                    prompt,
                    &[&source.prompt],
                    evidence(vec![prompt.into()], vec![]),
                    &[prompt],
                    false,
                );
                // Alternate live English readings count as translations of their own
                // exact cue. They do not prove that the learner recalled the primary reading.
                for gloss in glosses.into_iter().skip(1).filter(|g| safe_alias(g)) {
                    aliases.entry(normalized(gloss)).or_default().add(
                        gloss,
                        &[&source.prompt],
                        evidence(vec![gloss.into()], vec![]),
                    );
                }
            }
        }
    }

    // Reconcile the same way after upgrades, new writing vocabulary, prerequisite
    // creation, and disputes. Recognition and production own independent Review values.
    pub(super) fn sync_translations(&mut self) -> bool {
        let sources: BTreeMap<_, _> = self
            .active
            .iter()
            .chain(&self.postponed)
            .map(|e| &e.exercise)
            .chain(&self.waiting)
            .filter(|e| e.kind == Kind::Meaning)
            .map(|e| (&e.prompt, e))
            .collect();
        let mut hash = DefaultHasher::new();
        for (word, card) in &sources {
            word.hash(&mut hash);
            card.answers.hash(&mut hash);
            for sense in self.inventory.for_word(&headword(word)) {
                sense.context.hash(&mut hash);
                for gloss in self.sense_translations(sense) {
                    gloss.hash(&mut hash);
                }
            }
        }
        self.withdrawn.len().hash(&mut hash);
        let hash = hash.finish();
        if self.translation_inputs == Some(hash) {
            return false;
        }
        let mut pairs = BTreeMap::new();
        let mut aliases = HashMap::new();
        for card in sources.values() {
            self.word_translations(card, &mut pairs, &mut aliases);
        }
        for (cue, pair) in &mut pairs {
            if !pair.authored
                && let Some(alternatives) = aliases.remove(cue)
            {
                for answer in &alternatives.answers {
                    add_distinct(&mut pair.answers, answer);
                }
                for reading in alternatives.readings {
                    if !pair.readings.contains(&reading) {
                        pair.readings.push(reading);
                    }
                }
            }
        }
        self.translation_inputs = Some(hash);
        let mut changed = false;
        let edited: HashSet<_> = self
            .withdrawn
            .iter()
            .filter_map(|e| e.exercise.translation.as_ref().map(|s| s.key.clone()))
            .collect();
        let mut update = |card: &mut Exercise| {
            let Some(old) = card.translation.as_mut() else {
                return true;
            };
            if let Some(pair) = pairs.remove(&old.key) {
                if !edited.contains(&old.key) {
                    let mut answers = pair.answers.clone();
                    for added in card
                        .answers
                        .iter()
                        .filter(|a| !old.generated_answers.contains(a))
                    {
                        add_distinct(&mut answers, added);
                    }
                    if card.answers != answers {
                        card.answers = answers;
                        changed = true;
                    }
                }
                if old.readings != pair.readings || old.generated_answers != pair.answers {
                    old.readings = pair.readings;
                    old.generated_answers = pair.answers;
                    changed = true;
                }
                true
            } else {
                if !old.readings.is_empty() {
                    old.readings.clear();
                    changed = true;
                }
                false
            }
        };
        for entry in self.active.iter_mut().chain(&mut self.postponed) {
            update(&mut entry.exercise);
        }
        let before = self.waiting.len();
        self.waiting.retain_mut(update);
        changed |= before != self.waiting.len();
        for (key, pair) in pairs {
            if !edited.contains(&key) {
                self.waiting.push_back(pair.exercise(key));
                changed = true;
            }
        }
        changed
    }

    // Only move active entries between questions, when no UI index refers to them.
    pub(super) fn postpone_orphaned_translations(&mut self) -> bool {
        let mut changed = false;
        for i in (0..self.active.len()).rev() {
            if self.active[i]
                .exercise
                .translation
                .as_ref()
                .is_some_and(|s| s.readings.is_empty())
            {
                self.postponed.push_back(self.active.remove(i));
                changed = true;
            }
        }
        changed
    }

    pub(super) fn recognizes_translation(
        &self,
        card: &Exercise,
        associated: &HashSet<Skill>,
    ) -> bool {
        card.translation.as_ref().is_some_and(|source| {
            source.readings.iter().any(|reading| {
                (reading.single_reading
                    && associated.contains(&Skill::BareWord(reading.word.clone())))
                    || reading
                        .contexts
                        .iter()
                        .any(|c| associated.contains(&Skill::Sense(c.clone())))
                    || self
                        .recalled_meanings
                        .get(&reading.word)
                        .is_some_and(|answers| {
                            answers
                                .iter()
                                .any(|a| reading.glosses.iter().any(|g| same_meaning(a, g)))
                        })
            })
        })
    }

    // Preserve queue order within each direction. Prefer a reverse on the first
    // admission after migration, even if an older backlog precedes every new pair.
    pub(super) fn mixed_waiting_index(
        &self,
        mut eligible: impl FnMut(&Exercise) -> bool,
    ) -> Option<usize> {
        let mut first = |translation| {
            self.waiting
                .iter()
                .position(|card| (card.kind == Kind::Translation) == translation && eligible(card))
        };
        first(!self.last_waiting_was_translation)
            .or_else(|| first(self.last_waiting_was_translation))
    }

    pub(super) fn take_waiting(&mut self, index: usize) -> Exercise {
        let exercise = self.waiting.remove(index).unwrap();
        self.last_waiting_was_translation = exercise.kind == Kind::Translation;
        exercise
    }

    pub(super) fn next_waiting_admission(&mut self) -> Option<Exercise> {
        let mut known = None;
        let index = self.mixed_waiting_index(|card| {
            card.kind != Kind::Translation
                || self.recognizes_translation(
                    card,
                    known.get_or_insert_with(|| self.practiced_skills(true)),
                )
        })?;
        Some(self.take_waiting(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{Entry, Store};

    #[test]
    fn authored_word_pairs_have_usable_glosses_and_hidden_spanish_answers() {
        for (word, rows) in AUTHORED.iter() {
            for row in rows {
                assert!(
                    !row.prompt.trim().is_empty() && !row.prompt.contains("____"),
                    "{word}"
                );
                assert!(row.glosses.iter().all(|g| !g.trim().is_empty()), "{word}");
                for answer in &row.answers {
                    assert!(!answer.trim().is_empty() && !answer.contains('+'), "{word}");
                    assert!(
                        !reveals_answer(row.prompt, answer),
                        "{} reveals {answer}",
                        row.prompt
                    );
                }
            }
        }
    }

    fn meaning(word: &str, answers: &[&str]) -> Exercise {
        Exercise::meaning(
            word.into(),
            answers.iter().copied().map(String::from).collect(),
        )
        .unwrap()
    }

    fn entry(card: Exercise) -> Entry {
        Entry {
            exercise: card,
            review: Default::default(),
        }
    }

    #[test]
    fn translation_directions_earn_progress_and_lose_streaks_independently() {
        let mut course = Course::default();
        course.active.push(entry(meaning("guayaba", &["guava"])));
        assert!(course.sync_translations());
        let reverse = course.waiting.pop_front().unwrap();
        course.active.push(entry(reverse));
        for _ in 0..4 {
            for (i, answer) in ["guava", "guayaba"].into_iter().enumerate() {
                let due = course.active[i].review.due;
                assert!(course.record_answer(i, answer, due));
            }
        }
        assert_eq!(course.earned_km, 20);

        let forward_due = course.active[0].review.due;
        let reverse_due = course.active[1].review.due;
        assert!(!course.record_answer(1, "manzana", reverse_due));
        assert_eq!(course.active[0].review.due, forward_due);
        assert_eq!(course.earned_km, 20);
        assert!(course.record_answer(0, "guava", forward_due));
        assert_eq!(course.earned_km, 25);
        assert!(course.record_answer(1, "guayaba", reverse_due + 60));
        assert_eq!(course.earned_km, 26);
    }

    #[test]
    fn reverse_direction_tracks_the_recalled_sense_and_its_own_review() {
        let mut course = Course::default();
        course
            .active
            .push(entry(meaning("manzana", &["apple", "city block"])));
        course
            .active
            .push(entry(meaning("cuadra", &["city block"])));
        assert!(course.sync_translations());
        course.assign_card_ids();
        let apple = course
            .waiting
            .iter()
            .find(|e| e.prompt.contains("fruit"))
            .unwrap()
            .clone();
        let block = course
            .waiting
            .iter()
            .find(|e| e.prompt.contains("two cross streets"))
            .unwrap()
            .clone();
        assert_ne!(
            course.card_id(&apple),
            course.card_id(&course.active[0].exercise)
        );
        assert!(!course.prerequisites_met(&apple));
        assert!(!course.prerequisites_met(&block));
        assert!(!course.record_answer(0, "pear", 1));
        assert!(!course.prerequisites_met(&apple));
        assert!(course.record_answer(0, "apple", 10));
        assert!(course.prerequisites_met(&apple));
        assert!(!course.prerequisites_met(&block));
        assert!(block.grade("cuadra") && block.grade("manzana"));
        assert!(apple.grade("manzana") && !apple.grade("cuadra"));
        let i = course.continue_practice(11).unwrap();
        assert_eq!(course.active[i].exercise.identity(), apple.identity());
        assert_eq!(course.active[i].review.correct, 0);
        assert!(!course.record_answer(i, "apple", 12));
        assert_eq!(course.active[0].review.incorrect, 1);
        assert_eq!(course.active[0].review.correct, 1);
        assert!(course.record_answer(1, "city block", 20));
        assert!(course.prerequisites_met(&block));
    }

    #[test]
    fn lexical_source_edits_and_reverse_retirement_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut store = Store::open_at(&path, &[], &[], &[]).unwrap();
        let existing = store.course.active.len();
        let meaning = meaning("guayaba", &["guava"]);
        store.course.active.push(entry(meaning.clone()));
        store.save().unwrap();
        let reverse = store
            .course
            .waiting
            .iter()
            .find(|c| c.prompt == "guava")
            .unwrap()
            .clone();
        let id = store.course.card_id(&reverse);
        let n = store.course.active.len();
        store.course.waiting.retain(|c| !c.same_card(&reverse));
        store.course.active.push(entry(reverse.clone()));
        let mut revised = reverse.clone();
        revised.prompt = "a guava (the fruit)".into();
        store.course.revise(n, Some(revised.clone())).unwrap();
        store.save().unwrap();
        assert_eq!(store.course.card_id(&revised), id);
        let mut other = meaning;
        other.answers = vec!["red guava".into()];
        store.course.revise(existing, Some(other)).unwrap();
        store.save().unwrap();
        assert!(
            !store
                .course
                .prerequisites_met(&store.course.active[n].exercise)
        );
        assert!(store.course.waiting.iter().any(|e| e.prompt == "red guava"));
        drop(store);
        let mut reopened = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert!(
            reopened
                .course
                .postponed
                .iter()
                .any(|e| reopened.course.card_id(&e.exercise) == id)
        );
        let index = reopened
            .course
            .waiting
            .iter()
            .position(|c| c.prompt == "red guava")
            .unwrap();
        let reverse = reopened.course.waiting.remove(index).unwrap();
        let next = reopened.course.active.len();
        reopened.course.active.push(entry(reverse.clone()));
        reopened.course.revise(next, None).unwrap();
        reopened.save().unwrap();
        drop(reopened);
        let reopened = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert!(
            !reopened
                .course
                .waiting
                .iter()
                .any(|c| c.same_card(&reverse))
        );
    }

    #[test]
    fn old_backlogs_mix_with_translations_in_both_admission_paths() {
        for between_reviews in [false, true] {
            let mut course = Course::starter();
            for e in &mut course.active {
                e.review.grade(true, 123);
                course.recalled_meanings.insert(
                    headword(&e.exercise.prompt),
                    e.exercise.answers.iter().map(|a| normalized(a)).collect(),
                );
            }
            for (word, english) in [
                ("lechuga", "lettuce"),
                ("rábano", "radish"),
                ("tomate", "tomato"),
                ("cebolla", "onion"),
            ] {
                course.waiting.push_back(meaning(word, &[english]));
            }
            course.sync_translations();
            if between_reviews {
                for _ in 0..4 {
                    course.continue_practice(124).unwrap();
                }
            } else {
                course.admit();
            }
            assert_eq!(course.active[100].exercise.kind, Kind::Translation);
            assert_eq!(course.active[101].exercise.prompt, "lechuga");
            assert_eq!(course.active[102].exercise.kind, Kind::Translation);
            assert_eq!(course.active[103].exercise.prompt, "rábano");
        }
    }

    #[test]
    fn adding_words_reuses_shared_meanings_and_requires_the_recognized_reading() {
        let mut course = Course::default();
        for (word, glosses) in [
            ("huella", vec!["trace"]),
            ("rastro", vec!["trail", "trace"]),
            ("casi", vec!["almost", "nearly"]),
            ("carro", vec!["car"]),
            ("ir a + infinitivo", vec!["to be going to"]),
            ("acortar", vec!["to shorten; to curtail"]),
        ] {
            course.active.push(entry(meaning(word, &glosses)));
        }
        assert!(course.active.last().unwrap().exercise.grade("to curtail"));
        course.sync_translations();
        let trace = course
            .waiting
            .iter()
            .find(|c| c.prompt == "trace")
            .unwrap()
            .clone();
        assert!(trace.grade("huella") && trace.grade("rastro"));
        assert!(course.record_answer(1, "trail", 10));
        assert!(!course.prerequisites_met(&trace));
        assert!(course.record_answer(1, "trace", 11));
        assert!(course.prerequisites_met(&trace));
        let nearly = course
            .waiting
            .iter()
            .find(|c| c.answers.contains(&"casi".to_owned()))
            .unwrap()
            .clone();
        assert!(course.record_answer(2, "nearly", 12));
        assert!(course.prerequisites_met(&nearly));
        let car = course
            .waiting
            .iter()
            .find(|c| c.answers.contains(&"carro".to_owned()))
            .unwrap();
        assert!(car.grade("coche") && car.grade("auto"));
        assert!(
            course
                .waiting
                .iter()
                .all(|c| !c.answers.iter().any(|a| a.contains('+')) && !c.prompt.contains(';'))
        );
    }

    #[test]
    fn uses_only_lexical_glosses_and_preserves_disputed_alternatives() {
        let mut course = Course::default();
        for (word, glosses) in [
            ("tratar", vec!["to try", "to provide medical care for"]),
            ("Kevin", vec!["Kevin"]),
            ("57", vec!["fifty-seven", "57"]),
            ("pozole", vec!["pozole", "hominy stew"]),
        ] {
            course.active.push(entry(meaning(word, &glosses)));
        }
        course.sync_translations();
        assert!(course.waiting.iter().all(|card| card.validate().is_ok()));
        assert!(
            !course
                .waiting
                .iter()
                .any(|e| e.answers == ["Kevin"] || e.answers == ["57"])
        );
        let trying = course
            .waiting
            .iter()
            .find(|e| e.answers.iter().any(|a| a == "tratar de"))
            .unwrap();
        assert!(trying.grade("tratar de") && !trying.grade("tratar"));
        let pos = course
            .waiting
            .iter()
            .position(|e| e.answers == ["pozole"])
            .unwrap();
        course.waiting[pos].accept_dispute("pozole rojo");
        course
            .active
            .push(entry(meaning("sandía", &["watermelon"])));
        course.sync_translations();
        assert!(course.waiting[pos].grade("pozole rojo"));
    }
}
