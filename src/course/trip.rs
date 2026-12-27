pub(crate) const GLOSS_INSTRUCTION: &str = "Give the English meaning of the marked word or expression here. For a verb, give the meaning of its infinitive.";
use super::vocabulary::{Prerequisite, Skill, headword};
use super::{Course, Entry, Exercise, Kind, Store, normalized, same_meaning, senses::ReadingUses};
use crate::deck::{Form, Slot};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

// Rendered in route order with figlet.js and Glenn Chappell's Big font from
// https://patorjk.com/software/taag/fonts/Big.flf. Keep the original accents.
const BANNERS: &str = include_str!("../../data/level-banners.txt");

pub(crate) fn route_stop(level: usize) -> (&'static str, &'static str) {
    BANNERS
        .split("\n\n")
        .nth(level - 1)
        .and_then(|entry| entry.split_once('\n'))
        .expect("each route level has a name and Big banner")
}

struct Lexicon {
    display: HashMap<String, String>,
    glosses: HashMap<String, Vec<String>>,
    forms: HashMap<String, Slot>,
}

fn lexicon() -> &'static Lexicon {
    static WORDS: OnceLock<Lexicon> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut display = HashMap::new();
        let mut glosses = HashMap::new();
        let mut forms = HashMap::new();
        for line in include_str!("../../data/trip-words.tsv").lines() {
            let (words, answers) = line.split_once('\t').unwrap();
            for word in words.split('|') {
                let key = normalized(word);
                if word != key {
                    display.insert(key.clone(), word.to_owned());
                }
                assert!(
                    glosses
                        .insert(key, answers.split('|').map(str::to_owned).collect())
                        .is_none(),
                    "duplicate trip word {word}"
                );
            }
        }
        for line in include_str!("../../data/trip-verbs.tsv").lines() {
            let mut cols = line.split('\t');
            let verb = cols.next().unwrap();
            let answers = cols.next().unwrap().split('|').map(str::to_owned).collect();
            assert!(glosses.insert(verb.into(), answers).is_none());
            for item in cols.next().unwrap().split_whitespace() {
                let mut parts = item.split(':');
                let surface = parts.next().unwrap().replace('_', " ");
                let subject = parts.next().unwrap_or("él").to_owned();
                let form: Form = serde_json::from_value(serde_json::Value::from(
                    parts.next().unwrap_or("present"),
                ))
                .unwrap();
                let slot = Slot {
                    verb: verb.into(),
                    subject: Some(subject),
                    form,
                    answers: vec![surface.clone()],
                };
                assert!(slot.person().is_some() && parts.next().is_none());
                assert!(
                    forms.insert(surface.clone(), slot).is_none(),
                    "duplicate trip form {surface}"
                );
            }
        }
        Lexicon {
            glosses,
            forms,
            display,
        }
    })
}

pub(super) fn spelling(word: &str) -> &str {
    lexicon().display.get(word).map_or(word, String::as_str)
}

pub(super) fn glosses(word: &str) -> &'static [String] {
    lexicon().glosses.get(word).map_or(&[], Vec::as_slice)
}

#[derive(Debug)]
struct Term {
    word: String,
    // A local excerpt for checking a different meaning of an already familiar word.
    context: String,
}

#[derive(Default)]
pub struct Scene {
    pub description: String,
    pub question: String,
    terms: Vec<Term>,
    pub(super) forms: Vec<Slot>,
}

impl Scene {
    pub(super) fn words(&self) -> impl Iterator<Item = &str> {
        self.terms
            .iter()
            .map(|term| term.word.as_str())
            .chain(self.forms.iter().map(|slot| slot.verb.as_str()))
    }

    fn add_unit(&mut self, surface: &str, start: usize, plain: &str) {
        let key = normalized(surface);
        let word = if let Some(slot) = lexicon().forms.get(&key) {
            if !self.forms.contains(slot) {
                self.forms.push(slot.clone());
            }
            slot.verb.clone()
        } else {
            assert!(
                lexicon().glosses.contains_key(&key),
                "missing trip vocabulary: {surface} in {plain}"
            );
            headword(&key)
        };
        if self.terms.iter().any(|t| t.word == word) {
            return;
        }
        let before = plain[..start]
            .rsplit(['.', '?', '!'])
            .next()
            .unwrap()
            .trim_start();
        let after = &plain[start + surface.len()..];
        let end = after.find(['.', '?', '!']).map_or(after.len(), |n| n + 1);
        self.terms.push(Term {
            word,
            context: format!("{before}«{surface}»{}", &after[..end]),
        });
    }

    // Brackets teach an expression alongside its components. Braces group a name
    // or lexical unit. A marked pronominal verb has a single conjugation slot.
    pub(super) fn parse_line(&mut self, marked: &str) -> String {
        let plain = marked.replace(['[', ']', '{', '}'], "");
        let mut chars = marked.chars().peekable();
        let mut pos = 0;
        while let Some(c) = chars.next() {
            if c == '[' || c == '{' {
                let end = if c == '[' { ']' } else { '}' };
                let mut span = String::new();
                loop {
                    let next = chars
                        .next()
                        .expect("unterminated trip vocabulary annotation");
                    if next == end {
                        break;
                    }
                    assert!(
                        !matches!(next, '[' | ']' | '{' | '}'),
                        "nested trip annotation"
                    );
                    span.push(next);
                }
                self.add_unit(&span, pos, &plain);
                if c == '[' && !lexicon().forms.contains_key(&normalized(&span)) {
                    let mut offset = pos;
                    for word in span.split(' ') {
                        self.add_unit(word, offset, &plain);
                        offset += word.len() + 1;
                    }
                }
                pos += span.len();
            } else if c.is_alphanumeric() {
                let mut word = c.to_string();
                while chars.peek().is_some_and(|c| c.is_alphanumeric()) {
                    word.push(chars.next().unwrap());
                }
                self.add_unit(&word, pos, &plain);
                pos += word.len();
            } else {
                assert!(!matches!(c, ']' | '}'));
                pos += c.len_utf8();
            }
        }
        plain
    }

    pub fn prompt(&self) -> String {
        format!("{}\n{}", self.description, self.question)
    }
}

pub fn scenes() -> &'static [Scene] {
    static SCENES: OnceLock<Vec<Scene>> = OnceLock::new();
    SCENES.get_or_init(|| {
        include_str!("../../data/trip-scenes.txt")
            .lines()
            .map(|line| {
                let (description, question) =
                    line.split_once(" | ").expect("trip scene and question");
                let mut scene = Scene {
                    description: String::new(),
                    question: String::new(),
                    terms: vec![],
                    forms: vec![],
                };
                scene.description = scene.parse_line(description);
                scene.question = scene.parse_line(question);
                scene
            })
            .collect()
    })
}

// Keep previously saved scene cards attached to the same authored conjugations.
pub(super) fn context_forms(context: &str) -> Option<&'static [Slot]> {
    static FORMS: OnceLock<HashMap<String, Vec<Slot>>> = OnceLock::new();
    FORMS
        .get_or_init(|| {
            let mut by_context = HashMap::new();
            for scene in scenes() {
                for term in &scene.terms {
                    let words = term
                        .context
                        .split(|c: char| !c.is_alphabetic())
                        .filter(|w| !w.is_empty())
                        .map(normalized)
                        .collect::<Vec<_>>();
                    let forms = scene
                        .forms
                        .iter()
                        .filter(|slot| {
                            slot.answers.iter().any(|a| {
                                let parts: Vec<_> = a.split_whitespace().collect();
                                words.windows(parts.len()).any(|w| w == parts.as_slice())
                            })
                        })
                        .cloned()
                        .collect();
                    by_context.insert(term.context.clone(), forms);
                }
            }
            by_context
        })
        .get(context)
        .map(Vec::as_slice)
}

impl Course {
    pub fn trip_step(&self) -> Option<usize> {
        let step = self
            .writing
            .iter()
            .rev()
            .find_map(|s| s.trip_step)
            .map_or(0, |step| step + 1);
        (step < scenes().len()).then_some(step)
    }

    fn knows_trip_use(&self, term: &Term, skills: &HashSet<Skill>) -> bool {
        if skills.contains(&Skill::Sense(term.context.clone())) {
            return true;
        }
        let meanings = &lexicon().glosses[&term.word];
        if self
            .recalled_meanings
            .get(&term.word)
            .is_some_and(|answers| {
                answers
                    .iter()
                    .any(|a| meanings.iter().any(|b| same_meaning(a, b)))
            })
        {
            return true;
        }
        self.inventory.for_word(&term.word).any(|sense| {
            skills.contains(&Skill::Sense(sense.context.clone()))
                && self
                    .sense_translations(sense)
                    .any(|a| meanings.iter().any(|b| same_meaning(a, b)))
        })
    }

    fn trip_review(&mut self, scene: &Scene, now: u64) -> (TripTurn, bool) {
        let known = self.practiced_skills(true);
        let mut needed: Vec<_> = scene
            .terms
            .iter()
            .filter(|t| !t.word.contains(' '))
            .map(|t| Skill::Word(t.word.clone()))
            .filter(|skill| !known.contains(skill))
            .collect();
        for slot in &scene.forms {
            if known.contains(&Skill::Word(slot.verb.clone())) {
                let skill = slot.skill().unwrap();
                if !known.contains(&skill) {
                    needed.push(skill);
                }
            }
        }
        if needed.is_empty() {
            needed.extend(
                scene
                    .terms
                    .iter()
                    .filter(|t| t.word.contains(' '))
                    .map(|t| Skill::Word(t.word.clone()))
                    .filter(|skill| !known.contains(skill)),
            );
        }
        if needed.is_empty() {
            needed.extend(
                scene
                    .terms
                    .iter()
                    .filter(|t| !self.knows_trip_use(t, &known))
                    .map(|t| Skill::Sense(t.context.clone())),
            );
        }
        if needed.is_empty() {
            return (TripTurn::Ready, false);
        }
        // Prefer an existing due prerequisite, then introduce one missing item.
        let mut new_skill = None;
        for skill in &needed {
            if let Some((i, entry)) = self
                .active
                .iter()
                .enumerate()
                .find(|(_, e)| e.exercise.practiced_skill().as_ref() == Some(skill))
            {
                if entry.review.due <= now
                    && let Skill::Word(word) = skill
                {
                    let changed = self.refresh_word(word);
                    return (TripTurn::Review(i), changed);
                }
                if entry.review.due <= now && self.ready_for_review(&entry.exercise, &known) {
                    return (TripTurn::Review(i), false);
                }
            } else if new_skill.is_none() && self.can_stage_skill(skill) {
                new_skill = Some(skill);
            }
        }
        let Some(skill) = new_skill else {
            return (TripTurn::Waiting, false);
        };
        // Keep the learning-set cap. A displaced review retains its history and
        // is eligible for readmission through the usual postponed queue.
        let replace = if self.mode != super::StudyMode::Route && self.needed() == 0 {
            let slot = self.active.iter().rposition(|e| {
                e.review.correct == 0
                    && !e
                        .exercise
                        .practiced_skill()
                        .is_some_and(|s| needed.contains(&s))
            });
            if slot.is_none() {
                return (TripTurn::Waiting, false);
            }
            slot
        } else {
            None
        };
        let entry = match skill {
            Skill::Word(word) => self.word_entry(word.clone()),
            Skill::Verb(..) => {
                let slot = scene
                    .forms
                    .iter()
                    .find(|s| s.skill().as_ref() == Some(skill))
                    .unwrap();
                self.prerequisite_entry(Prerequisite::Drill(slot.clone()))
            }
            Skill::Sense(key) => {
                let term = scene.terms.iter().find(|t| t.context == *key).unwrap();
                let exercise = Exercise {
                    kind: Kind::Sense,
                    prompt: key.clone(),
                    sense_id: Some(key.clone()),
                    translation: None,
                    english_cue: None,
                    instructions: Some(GLOSS_INSTRUCTION.into()),
                    reading: Some(Box::new(ReadingUses::default())),
                    target_verbs: None,
                    answers: lexicon().glosses[&term.word].clone(),
                    choices: vec![],
                };
                if let Some(i) = self
                    .postponed
                    .iter()
                    .position(|e| e.exercise.same_card(&exercise))
                {
                    self.postponed.remove(i).unwrap()
                } else {
                    self.waiting.retain(|e| !e.same_card(&exercise));
                    Entry {
                        exercise,
                        review: Default::default(),
                    }
                }
            }
            Skill::BareWord(_) => unreachable!(),
        };
        let due = entry.review.due;
        let i = if let Some(i) = replace {
            self.postponed
                .push_back(std::mem::replace(&mut self.active[i], entry));
            i
        } else {
            self.active.push(entry);
            self.active.len() - 1
        };
        (
            if due <= now && self.ready_for_review(&self.active[i].exercise, &known) {
                TripTurn::Review(i)
            } else {
                TripTurn::Waiting
            },
            true,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TripTurn {
    Ready,
    Review(usize),
    Waiting,
}

impl Store {
    pub fn prepare_trip(&mut self, step: usize, now: u64, requested: bool) -> Result<TripTurn> {
        // An automatic route turn can teach one scene prerequisite, then return
        // to the city reading. An explicit writing request follows the scene through.
        let first = !self.course.trip_requested
            && (requested || self.course.mode != super::StudyMode::Route);
        self.course.trip_requested |= first;
        let (turn, changed) = self.course.trip_review(&scenes()[step], now);
        if matches!(turn, TripTurn::Review(_)) {
            self.course.review_source = super::ReviewSource::ScenePrerequisite;
        }
        if first || changed {
            self.save()?;
        }
        Ok(turn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::Submission;

    fn submission(step: Option<usize>) -> Submission {
        serde_json::from_value(
            serde_json::json!({"trip_step":step, "prompt":"saved assignment",
            "original":"Sí.", "corrected":"Sí.", "feedback":"OK", "follow_up":"Otro día.",
            "mistakes":[], "vocabulary":[]}),
        )
        .unwrap()
    }

    #[test]
    fn itinerary_and_every_displayed_word_are_covered() {
        let all = scenes();
        assert!(all.len() >= 100);
        assert_eq!(
            all.iter().map(Scene::prompt).collect::<HashSet<_>>().len(),
            all.len()
        );
        let text: Vec<_> = all.iter().map(|s| s.description.as_str()).collect();
        let mut after = 0;
        for stop in [
            "Knoxville",
            "Tuscaloosa",
            "Nueva Orleans",
            "En Laredo",
            "Nuevo Laredo",
            "de Monterrey",
            "Saltillo",
            "En San Luis Potosí",
            "En Querétaro",
            "Paul ya",
            "Museo Nacional de Antropología",
            "vegetariano",
            "hacia Cuernavaca",
            "veinticuatro de diciembre",
        ] {
            after += text[after..]
                .iter()
                .position(|line| line.contains(stop))
                .unwrap_or_else(|| panic!("missing {stop}"))
                + 1;
        }
        assert!(
            all.iter()
                .all(|s| !s.prompt().contains(['[', ']', '{', '}']) && s.question.ends_with('?'))
        );
        let phrase = all
            .iter()
            .find(|s| s.description.contains("da miedo"))
            .unwrap();
        assert!(phrase.terms.iter().any(|t| t.word == "les da miedo"));
        assert!(
            phrase
                .forms
                .iter()
                .any(|s| s.verb == "dar" && s.person() == Some("él"))
        );
        assert!(
            all[0]
                .forms
                .iter()
                .any(|s| s.verb == "guardar" && s.person() == Some("tú"))
        );
    }

    #[test]
    fn expressions_wrong_senses_and_nearby_conjugations_do_not_unlock_a_scene() {
        let scene = scenes()
            .iter()
            .find(|s| s.description.contains("de punta en blanco"))
            .unwrap();
        let mut course = Course::starter();
        // Build the same evidence as a learner who has answered every prerequisite.
        for term in &scene.terms {
            let e = course.word_entry(term.word.clone());
            course.active.push(e);
            let i = course.active.len() - 1;
            assert!(course.record_answer(i, &glosses(&term.word)[0], 100));
        }
        for slot in &scene.forms {
            let card = course.prerequisite_entry(Prerequisite::Drill(slot.clone()));
            course.active.push(card);
            let i = course.active.len() - 1;
            assert!(course.record_answer(i, &slot.answers[0], 100));
        }
        assert_eq!(course.trip_review(scene, 200).0, TripTurn::Ready);
        let phrase = "de punta en blanco";
        // A successful old bare card without a recorded translation is insufficient.
        course.recalled_meanings.remove(phrase);
        let (TripTurn::Review(i), _) = course.trip_review(scene, 200) else {
            panic!()
        };
        assert_eq!(course.active[i].exercise.kind, Kind::Sense);
        assert!(
            course.active[i]
                .exercise
                .prompt
                .contains("«de punta en blanco»")
        );
        assert!(course.record_answer(i, "dressed to the nines", 200));
        let form = scene.forms.iter().find(|s| s.verb == "ir").unwrap();
        assert_eq!(form.form, Form::Imperfect);
        let i = course
            .active
            .iter()
            .position(|e| e.exercise.practiced_skill() == form.skill())
            .unwrap();
        course.active.remove(i);
        let mut other = form.clone();
        other.subject = Some("yo".into()); // Both yo and él can be iba.
        let card = course.prerequisite_entry(Prerequisite::Drill(other));
        course.active.push(card);
        let i = course.active.len() - 1;
        assert!(course.record_answer(i, "iba", 200));
        let (TripTurn::Review(i), _) = course.trip_review(scene, 200) else {
            panic!()
        };
        assert_eq!(course.active[i].exercise.practiced_skill(), form.skill());
        assert!(course.record_answer(i, "iba", 200));
        assert_eq!(course.trip_review(scene, 200).0, TripTurn::Ready);
    }

    #[test]
    fn every_scene_unlocks_with_its_authored_prerequisites() {
        let mut course = Course::default();
        let mut included = HashSet::new();
        for scene in scenes() {
            for term in &scene.terms {
                if included.insert(Skill::Word(term.word.clone())) {
                    let mut entry = course.word_entry(term.word.clone());
                    assert!(
                        !glosses(&term.word).is_empty(),
                        "missing gloss for {}",
                        term.word
                    );
                    assert!(entry.exercise.grade(&glosses(&term.word)[0]));
                    entry.review.correct = 1;
                    course.active.push(entry);
                    course
                        .recalled_meanings
                        .entry(term.word.clone())
                        .or_default()
                        .insert(glosses(&term.word)[0].clone());
                }
            }
            for slot in &scene.forms {
                if included.insert(slot.skill().unwrap()) {
                    let mut entry = course.prerequisite_entry(Prerequisite::Drill(slot.clone()));
                    assert!(entry.exercise.grade(&slot.answers[0]));
                    entry.review.correct = 1;
                    course.active.push(entry);
                }
            }
            assert_eq!(
                course.trip_review(scene, 100).0,
                TripTurn::Ready,
                "{}",
                scene.question
            );
        }
    }

    #[test]
    fn the_final_submission_finishes_the_trip_and_clear_starts_at_knoxville() {
        let mut course = Course::starter();
        for i in 0..scenes().len() {
            assert_eq!(course.trip_step(), Some(i));
            course.finish_writing(submission(Some(i)));
            course.finish_writing(submission(None));
        }
        assert!(course.trip_step().is_none());
        assert_eq!(Course::starter().trip_step(), Some(0));
    }

    #[test]
    fn wrong_answers_wait_and_grading_is_the_only_way_to_advance() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("progress.json");
        let mut store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
        store.course.finish_writing(submission(None)); // Older work and explicit readings.
        let now = 100;
        let TripTurn::Review(first) = store.prepare_trip(0, now, true).unwrap() else {
            panic!()
        };
        let key = store.course.active[first].exercise.identity();
        assert!(!store.course.record_answer(first, "wrong", now));
        store.save().unwrap();
        drop(store);
        let mut store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
        assert_eq!(store.course.trip_step(), Some(0));
        assert!(store.course.trip_requested);
        let mut time = now;
        for _ in 0..100 {
            match store.prepare_trip(0, time, true).unwrap() {
                TripTurn::Ready => break,
                TripTurn::Waiting => time += 60,
                TripTurn::Review(i) => {
                    let e = &store.course.active[i].exercise;
                    if e.identity() == key {
                        assert!(time >= now + 60);
                    }
                    if let Some(c) = e.conjugation() {
                        assert!(
                            store
                                .course
                                .practiced_skills(true)
                                .contains(&Skill::Word(c.slots[0].verb.clone()))
                        );
                    }
                    let answer = if let Some(c) = e.conjugation() {
                        c.slots[0].answers[0].clone()
                    } else if e.kind == Kind::Meaning {
                        glosses(&headword(&e.prompt))[0].clone()
                    } else {
                        e.answers[0].clone()
                    };
                    assert!(store.course.record_answer(i, &answer, time));
                    time += 1;
                }
            }
        }
        assert_eq!(store.prepare_trip(0, time, true).unwrap(), TripTurn::Ready);
        assert_eq!(store.course.active.len(), 100);
        store.save().unwrap();
        drop(store);
        let mut store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
        assert_eq!(store.prepare_trip(0, time, true).unwrap(), TripTurn::Ready);
        store.course.finish_writing(submission(Some(0)));
        store.save().unwrap();
        drop(store);
        let store = Store::open_at(&legacy, &[], &[], &[]).unwrap();
        assert_eq!(store.course.trip_step(), Some(1));
        assert!(!store.course.trip_requested);
    }
}
