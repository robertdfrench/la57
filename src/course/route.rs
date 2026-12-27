//! The passage is the source of the lesson. Each sentence depends on its vocabulary
//! and forms. Each comprehension question depends on all sentences in the passage.
use super::{Course, Entry, Exercise, Kind, ROUTE_KM, Store, normalized, trip};
use anyhow::Result;
use rand::seq::SliceRandom;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

struct Node {
    exercise: Exercise,
    key: String,
    needs: Vec<usize>,
}

#[derive(Default)]
struct Lesson {
    title: [String; 2],
    cards: Vec<Node>,
    questions: Vec<usize>,
}

impl Lesson {
    fn add(&mut self, exercise: Exercise, needs: Vec<usize>) -> usize {
        let key = exercise.identity();
        if let Some(i) = self.cards.iter().position(|n| n.key == key) {
            return i;
        }
        self.cards.push(Node {
            exercise,
            key,
            needs,
        });
        self.cards.len() - 1
    }

    fn word_pair(&mut self, word: &str, needs: Vec<usize>) -> Option<(usize, usize)> {
        let display = trip::spelling(word);
        let glosses = trip::glosses(word);
        if display.starts_with(char::is_uppercase) && glosses.iter().any(|g| normalized(g) == word)
        {
            return None;
        }
        let meaning = Exercise::meaning(display.into(), glosses.to_vec()).unwrap();
        let translation = meaning.route_translation();
        let recognition = self.add(meaning, needs);
        let recall = self.add(translation, vec![recognition]);
        Some((recognition, recall))
    }

    fn sentence_prerequisites(&mut self, scene: &trip::Scene) -> Vec<usize> {
        let mut needs = Vec::new();
        let mut words = HashMap::new();
        for word in scene.words().filter(|w| !w.contains(' ')) {
            if words.contains_key(word) {
                continue;
            }
            if let Some((recognition, recall)) = self.word_pair(word, vec![]) {
                words.insert(word, recognition);
                needs.extend([recognition, recall]);
            }
        }
        for slot in &scene.forms {
            let id = slot.drill_id();
            needs.push(self.add(
                Exercise::drill(slot.clone(), id),
                vec![words[slot.verb.as_str()]],
            ));
        }
        let components = needs.clone();
        for phrase in scene.words().filter(|w| w.contains(' ')) {
            if let Some((recognition, recall)) = self.word_pair(phrase, components.clone()) {
                needs.extend([recognition, recall]);
            }
        }
        needs
    }

    fn parse(source: &str, level: usize) -> Self {
        let (stop, lines) = source.split_once('\n').unwrap();
        let [city, en, es]: [&str; 3] = stop.split(" | ").collect::<Vec<_>>().try_into().unwrap();
        assert_eq!(city, trip::route_stop(level).0);
        let mut lesson = Self {
            title: [en.to_owned(), es.to_owned()],
            ..Self::default()
        };
        let mut passage = String::new();
        let mut sentences = Vec::new();
        for line in lines.trim().lines() {
            if line.is_empty() {
                passage.push_str("\n\n");
                continue;
            }
            if let Some(row) = line.strip_prefix("? ") {
                let (question, choices) = row.split_once(" | ").unwrap();
                let options: Vec<_> = choices.split(" | ").map(String::from).collect();
                let mut card = text_card(
                    Kind::MultipleChoice,
                    format!("{}\n\n{question}", passage.trim()),
                    &options[0],
                );
                card.choices = options;
                card.validate()
                    .expect("four distinct comprehension choices");
                let i = lesson.add(card, sentences.clone());
                lesson.questions.push(i);
                continue;
            }
            let [marked, blank, english]: [&str; 3] =
                line.split(" | ").collect::<Vec<_>>().try_into().unwrap();
            let mut scene = trip::Scene::default();
            let sentence = scene.parse_line(marked);
            if !passage.is_empty() && !passage.ends_with('\n') {
                passage.push(' ');
            }
            passage.push_str(&sentence);
            let mut needs = lesson.sentence_prerequisites(&scene);
            // Preserve the original capitalization and replace only the authored span.
            let offset = sentence
                .find(blank)
                .unwrap_or_else(|| panic!("missing blank {blank} in {sentence}"));
            let mut scaffold = sentence.clone();
            scaffold.replace_range(offset..offset + blank.len(), "____");
            let mut card = text_card(
                Kind::Blank,
                scaffold,
                &sentence[offset..offset + blank.len()],
            );
            card.english_cue = Some(english.into());
            needs.sort_unstable();
            needs.dedup();
            sentences.push(lesson.add(card, needs));
        }
        assert!(!sentences.is_empty() && lesson.questions.len() >= 2);
        lesson
    }
}

fn text_card(kind: Kind, prompt: String, answer: &str) -> Exercise {
    Exercise {
        kind,
        prompt,
        instructions: None,
        sense_id: None,
        translation: None,
        english_cue: None,
        reading: None,
        target_verbs: Some(Vec::new()),
        answers: vec![answer.into()],
        choices: vec![],
    }
}

static LESSONS: LazyLock<Vec<Lesson>> = LazyLock::new(|| {
    let lessons: Vec<_> = include_str!("../../data/route-readings.txt")
        .split("# ")
        .filter(|s| !s.is_empty())
        .enumerate()
        .map(|(i, s)| Lesson::parse(s, i + 1))
        .collect();
    assert_eq!(lessons.len(), ROUTE_KM.len());
    lessons
});

static ROUTE_KEYS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    LESSONS
        .iter()
        .flat_map(|lesson| lesson.cards.iter().map(|n| n.key.as_str()))
        .collect()
});

#[derive(Clone, Copy)]
enum RouteHistory<'a> {
    Live(&'a super::Review),
    Retired,
}

impl RouteHistory<'_> {
    fn completed(self) -> bool {
        match self {
            Self::Live(review) => review.correct > 0,
            Self::Retired => true,
        }
    }
}

impl Course {
    pub(crate) fn route_goal(&self) -> String {
        let lesson = &LESSONS[self.level() - 1];
        let history = self.route_history();
        let done = |n: &Node| history.get(&n.key).is_some_and(|r| r.completed());
        let total = lesson.cards.len() - lesson.questions.len();
        let prepared = lesson
            .cards
            .iter()
            .filter(|n| n.exercise.kind != Kind::MultipleChoice && done(n))
            .count();
        let answered = lesson
            .questions
            .iter()
            .filter(|&&i| done(&lesson.cards[i]))
            .count();
        let mx = self.in_mexico();
        if self.level() == LESSONS.len() && answered == lesson.questions.len() {
            return "Recorrido completo · Cuernavaca".into();
        }
        let goal = if mx {
            "Meta de lectura"
        } else {
            "Reading goal"
        };
        let title = &lesson.title[usize::from(mx)];
        if prepared < total {
            let practice = if mx { "Preparación" } else { "Preparation" };
            format!("{goal} · {title} · {practice} {prepared}/{total}")
        } else {
            let quiz = if mx { "Preguntas" } else { "Questions" };
            format!(
                "{goal} · {title} · {quiz} {answered}/{}",
                lesson.questions.len()
            )
        }
    }

    pub(crate) fn is_route_card(&self, card: &Exercise) -> bool {
        if self.mode != super::StudyMode::Route {
            return false;
        }
        let key = card.identity();
        ROUTE_KEYS.contains(key.as_str())
            || self.card_ids.get(&key).is_some_and(|id| {
                self.withdrawn.iter().any(|e| {
                    let old = e.exercise.identity();
                    ROUTE_KEYS.contains(old.as_str()) && self.card_ids.get(&old) == Some(id)
                })
            })
    }

    pub(crate) fn is_route_quiz(&self, card: &Exercise) -> bool {
        card.kind == Kind::MultipleChoice && self.is_route_card(card)
    }

    pub(super) fn reading_passage(&self) -> &str {
        let lesson = &LESSONS[self.level() - 1];
        lesson.cards[lesson.questions[0]]
            .exercise
            .prompt
            .rsplit_once("\n\n")
            .unwrap()
            .0
    }

    fn route_history(&self) -> HashMap<String, RouteHistory<'_>> {
        let mut history: HashMap<_, _> = self
            .postponed
            .iter()
            .chain(&self.active)
            .map(|e| (e.exercise.identity(), RouteHistory::Live(&e.review)))
            .collect();
        if !self.withdrawn.is_empty() {
            let live: HashMap<_, _> = history
                .iter()
                .filter_map(|(key, review)| self.card_ids.get(key).map(|id| (*id, *review)))
                .collect();
            for e in &self.withdrawn {
                let key = e.exercise.identity();
                if let Some(id) = self.card_ids.get(&key) {
                    history.insert(key, live.get(id).copied().unwrap_or(RouteHistory::Retired));
                }
            }
        }
        history
    }

    pub(crate) fn route_complete(&self) -> bool {
        self.level() == LESSONS.len() && self.reading_passed(self.level())
    }

    pub(super) fn reading_passed(&self, level: usize) -> bool {
        let lesson = &LESSONS[level - 1];
        let history = self.route_history();
        lesson.questions.iter().all(|&i| {
            history
                .get(&lesson.cards[i].key)
                .is_some_and(|r| r.completed())
        })
    }

    fn route_candidate(&self, now: u64) -> Option<&'static Node> {
        let level = self.level();
        let history = self.route_history();
        let learned = |n: &Node| history.get(&n.key).is_some_and(|r| r.completed());
        let mut due_review = None;
        let mut next = None;
        // Revisit due material from reached stops, but introduce new work only
        // for the current reading. Legacy saves can enter mid-itinerary.
        for (i, lesson) in LESSONS[..level].iter().enumerate() {
            let mut completed = Vec::<bool>::with_capacity(lesson.cards.len());
            for node in &lesson.cards {
                let state = history.get(&node.key);
                let review = match state {
                    Some(RouteHistory::Live(r)) => Some(*r),
                    _ => None,
                };
                let ready = node.needs.iter().all(|&i| completed[i]);
                completed.push(ready && learned(node));
                if !ready
                    || matches!(state, Some(RouteHistory::Retired))
                    || review.is_some_and(|r| r.due > now)
                {
                    continue;
                }
                if let Some(review) = review.filter(|r| r.correct > 0) {
                    if due_review.is_none_or(|(due, _)| review.due < due) {
                        due_review = Some((review.due, node));
                    }
                } else if i + 1 == level && next.is_none() {
                    next = Some(node);
                }
            }
        }
        // Mix spaced review into the route without making a returning player
        // clear yesterday’s entire backlog before seeing today’s reading.
        let attempts: u64 = self
            .active
            .iter()
            .map(|e| e.review.correct + e.review.incorrect)
            .sum();
        if attempts.is_multiple_of(4)
            && !next.is_some_and(|n| n.exercise.kind == Kind::MultipleChoice)
        {
            due_review.map(|(_, n)| n).or(next)
        } else {
            next.or_else(|| due_review.map(|(_, n)| n))
        }
    }
}

impl Store {
    pub(crate) fn next_route_card(&mut self, now: u64) -> Result<Option<usize>> {
        let node = self.course.route_candidate(now);
        // Give due tutor exercises a regular turn alongside the authored lessons.
        if node.is_none() || self.course.adaptive.turns % 4 == 2 {
            let course = &self.course;
            let known = course.practiced_skills(true);
            if let Some((i, _)) = course
                .active
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e.review.due <= now
                        && !course.is_route_card(&e.exercise)
                        && course.ready_for_review(&e.exercise, &known)
                })
                .min_by_key(|(_, e)| {
                    if e.review.due == 0 {
                        u64::MAX
                    } else {
                        e.review.due
                    }
                })
            {
                return Ok(Some(i));
            }
        }
        let Some(node) = node else {
            return Ok(None);
        };
        let course = &mut self.course;
        let id = course.card_ids.get(&node.key);
        let matches_node = |e: &Exercise| {
            let key = e.identity();
            key == node.key || id.is_some() && course.card_ids.get(&key) == id
        };
        let edited = course.withdrawn.iter().any(|e| matches_node(&e.exercise));
        let active = course.active.iter().position(|e| matches_node(&e.exercise));
        let i = if let Some(i) = active {
            i
        } else {
            let postponed = course
                .postponed
                .iter()
                .position(|e| matches_node(&e.exercise))
                .and_then(|i| course.postponed.remove(i));
            let queued = course
                .waiting
                .iter()
                .position(matches_node)
                .and_then(|i| course.waiting.remove(i));
            let entry = postponed.unwrap_or_else(|| {
                let mut exercise = queued.unwrap_or_else(|| node.exercise.clone());
                exercise.choices.shuffle(&mut rand::rng());
                Entry {
                    exercise,
                    review: Default::default(),
                }
            });
            course.active.push(entry);
            course.active.len() - 1
        };
        if edited {
            if active.is_none() {
                self.save()?;
            }
            return Ok(Some(i));
        }
        let mut expected = node.exercise.clone();
        if expected.kind == Kind::Meaning {
            course.prepare_word(&mut expected);
        }
        let card = &mut course.active[i].exercise;
        let mut changed = active.is_none();
        if card.kind == Kind::Meaning && card.prompt != expected.prompt {
            card.prompt = expected.prompt;
            changed = true;
        }
        if card.english_cue.is_none() && expected.english_cue.is_some() {
            card.english_cue = expected.english_cue;
            changed = true;
        }
        for answer in expected.answers {
            if !card.accepts(&answer) {
                card.answers.push(answer);
                changed = true;
            }
        }
        if changed {
            self.save()?;
        }
        Ok(Some(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{Review, StudyMode};

    #[test]
    fn missing_prerequisites_and_missed_quiz_answers_block_arrival() {
        let mut course = Course::new_game(StudyMode::Route);
        let lesson = &LESSONS[0];
        let missing = &lesson.cards[0];
        // Simulate an imported save with even the sentence blanks already passed.
        for node in lesson
            .cards
            .iter()
            .skip(1)
            .filter(|n| n.exercise.kind != Kind::MultipleChoice)
        {
            let mut review = Review::default();
            review.grade(true, 100);
            course.active.push(Entry {
                exercise: node.exercise.clone(),
                review,
            });
        }
        assert_eq!(course.route_candidate(110).unwrap().key, missing.key);
        let mut review = Review::default();
        review.grade(true, 110);
        course.active.push(Entry {
            exercise: missing.exercise.clone(),
            review,
        });
        course.earned_km = ROUTE_KM[1].ceil() as u64 - 1;
        for (i, &q) in lesson.questions.iter().enumerate() {
            assert_eq!(
                course.route_candidate(120).unwrap().key,
                lesson.cards[q].key
            );
            course.active.push(Entry {
                exercise: lesson.cards[q].exercise.clone(),
                review: Default::default(),
            });
            course.record(course.active.len() - 1, i == 0, 120);
            assert_eq!(course.level(), 1);
        }
        assert!(course.route_candidate(179).is_none());
        assert_eq!(
            course.route_candidate(180).unwrap().key,
            lesson.cards[*lesson.questions.last().unwrap()].key
        );
        course.record(course.active.len() - 1, true, 180);
        assert_eq!(course.level(), 2);
    }

    #[test]
    fn custom_practice_returns_to_the_reading_and_reappears_when_due() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut store = Store::open_mode(&path, &[], &[], &[], StudyMode::Route).unwrap();
        let first = store.next_review(100).unwrap().unwrap();
        let key = store.course.active[first].exercise.identity();
        let word = Exercise::new_topic_word("taquería".into(), vec!["taco shop".into()]).unwrap();
        store.course.queue_custom(vec![word.clone()]);
        for answer in ["taco shop", "taquería"] {
            let i = store.next_review(100).unwrap().unwrap();
            assert!(matches!(
                store.course.review_source,
                super::super::ReviewSource::CustomPractice
            ));
            assert!(store.course.record_answer(i, answer, 100));
        }
        let i = store.next_review(101).unwrap().unwrap();
        assert_eq!(store.course.active[i].exercise.identity(), key);
        let i = store.next_review(100 + 86_400).unwrap().unwrap();
        assert!(store.course.active[i].exercise.same_card(&word));
    }

    #[test]
    fn amended_and_retired_questions_keep_their_place_in_the_route() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Store::open_mode(&path, &[], &[], &[], StudyMode::Route).unwrap();
        let mut store = open();
        let lesson = &LESSONS[0];
        for n in lesson
            .cards
            .iter()
            .filter(|n| n.exercise.kind != Kind::MultipleChoice)
        {
            let mut review = Review::default();
            review.grade(true, 100);
            store.course.active.push(Entry {
                exercise: n.exercise.clone(),
                review,
            });
        }
        store.save().unwrap();
        let first = store.next_review(101).unwrap().unwrap();
        let mut revised = store.course.active[first].exercise.clone();
        revised.prompt.push_str(" (Choose one answer.)");
        let answer = revised.answers[0].clone();
        store.course.revise(first, Some(revised.clone())).unwrap();
        store.save().unwrap();
        drop(store);
        let mut store = open();
        let first = store.next_review(102).unwrap().unwrap();
        assert!(store.course.active[first].exercise.same_card(&revised));
        assert!(store.course.record_answer(first, &answer, 102));
        assert_eq!(store.course.level(), 1);
        let last = store.next_review(103).unwrap().unwrap();
        assert_eq!(
            store.course.active[last].exercise.identity(),
            lesson.cards[lesson.questions[1]].key
        );
        store.course.revise(last, None).unwrap();
        assert_eq!(store.course.level(), 2);
        assert!(store.course.reading_passed(1));
    }

    #[test]
    fn all_readings_follow_their_prerequisites_and_finish_in_order() {
        let mut course = Course::new_game(StudyMode::Route);
        let mut when = 10;
        for (stop, lesson) in LESSONS.iter().enumerate() {
            assert_eq!(course.level(), stop + 1);
            assert!(!course.reading_passed(stop + 1));
            for _ in 0..=lesson.cards.len() {
                let node = course.route_candidate(when).expect("reachable reading");
                let history = course.route_history();
                assert!(
                    node.needs
                        .iter()
                        .all(|&i| history[&lesson.cards[i].key].completed())
                );
                let exercise = node.exercise.clone();
                let answer = exercise
                    .conjugation()
                    .map(|c| c.slots[0].answers[0].clone())
                    .unwrap_or_else(|| exercise.answers[0].clone());
                course.active.push(Entry {
                    exercise,
                    review: Default::default(),
                });
                assert!(course.record_answer(course.active.len() - 1, &answer, when));
                when += 1;
                if course.reading_passed(stop + 1) {
                    break;
                }
                assert_eq!(course.level(), stop + 1);
            }
            assert!(course.reading_passed(stop + 1));
        }
        assert!(course.route_complete());
        assert!(course.route_candidate(when).is_none());
        assert!(course.route_candidate(when + 86_400).is_some());
    }
}
