use super::{Course, Exercise, Kind, Slot, trip, vocabulary::Skill};
use crate::{
    reading::{
        Reading, STORIES,
        puzzles::{self, Puzzle},
    },
    tutor::adaptive::{Batch, Request},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Adaptive {
    pub(super) turns: u64,
    last_turn: u64,
    writing: usize,
    batches: u64,
    pub(super) pending: Vec<u64>,
    stories: Vec<Reading>,
    pub(super) puzzles: Vec<Puzzle>,
}

impl Course {
    pub fn practice_request(&self) -> Option<Request> {
        let state = &self.adaptive;
        if state.batches > 0
            && state.writing == self.writing.len()
            && (state.turns.saturating_sub(state.last_turn) < 40 || state.pending.len() >= 20)
        {
            return None;
        }

        // Include good writing too. Keep the learner's own subjects, relationships
        // and turns of phrase even when there are no corrections to practice.
        let writing: Vec<_> = self.writing.iter().rev().take(3).map(|s| {
            json!({"prompt":s.prompt,"reading":s.reading,"original":s.original,"corrected":s.corrected,"feedback":s.feedback,
                "mistakes":s.mistakes.iter().map(|m|(&m.excerpt,&m.correction,&m.explanation)).collect::<Vec<_>>()})
        }).collect();
        let mut reviewed: Vec<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .filter(|e| e.review.correct + e.review.incorrect > 0)
            .collect();
        reviewed.sort_by_key(|e| {
            let r = &e.review;
            std::cmp::Reverse((
                r.miss_run(),
                r.incorrect * 100 / (r.incorrect + r.correct),
                r.incorrect,
                r.due,
            ))
        });
        let performance: Vec<_> = reviewed.iter().take(15).map(|e|{
            json!({"prompt":e.exercise.prompt, "answers":e.exercise.answers,
                "slots":e.exercise.conjugation().map(|c|&c.slots),
                "right":e.review.correct,"misses":e.review.incorrect,"miss_run":e.review.miss_run()})
        }).collect();
        let known = self.practiced_skills(true);
        let upcoming: Vec<_> = self.trip_step().into_iter().flat_map(|i| &trip::scenes()[i..]).take(3)
            .map(|s| json!({"prompt":s.prompt(),
                "needed_words":s.words().filter(|w|!known.contains(&Skill::Word((*w).into()))).collect::<Vec<_>>(),
                "needed_forms":s.forms.iter().filter(|slot| !known.contains(&slot.skill().unwrap())).collect::<Vec<_>>() }))
            .collect();
        let introduced = self.introduced_spanish();
        // Ask for the actual surface forms still blocking a reading, including
        // question words and names that never occur in the trip lexicon.
        let missing_story = state
            .stories
            .iter()
            .chain(STORIES.iter())
            .filter(|s| !self.read_story(s))
            .map(|s| s.missing(&introduced))
            .filter(|m| !m.is_empty())
            .min_by_key(|m| m.len());
        let recent: Vec<_> = state
            .pending
            .iter()
            .filter_map(|id| {
                self.postponed
                    .iter()
                    .find(|e| self.card_id(&e.exercise) == *id)
                    .map(|e| &e.exercise.prompt)
            })
            .take(20)
            .collect();
        let puzzle = puzzles::ENABLED && state.batches % 2 == 1;
        let mut titles: Vec<_> = state
            .stories
            .iter()
            .rev()
            .take(6)
            .map(|s| &s.title)
            .collect();
        let mut context = json!({"recent_writing":writing, "review_history":performance,
            "route": {
                "current_stop": trip::route_stop(self.level()).0,
                "next_stop": (self.level() < super::ROUTE_KM.len()).then(|| trip::route_stop(self.level()+1).0),
                "country": if self.in_mexico() { "Mexico" } else { "United States" },
            },
            "needed_for_story":missing_story,"upcoming":upcoming,"already_queued":recent});
        if self.mode == super::StudyMode::Route {
            context["current_reading"] = json!(self.reading_passage());
        }
        if puzzle {
            let missing_puzzle = state
                .puzzles
                .iter()
                .chain(super::PUZZLES.iter())
                .filter(|p| !self.puzzle_reviews.contains_key(&p.id))
                .map(|p| p.missing(&introduced))
                .filter(|m| !m.is_empty())
                .min_by_key(|m| m.len());
            let reading: Vec<_> = self
                .puzzle_reviews
                .iter()
                .map(|(id, r)| (id, r.correct, r.incorrect))
                .collect();
            context["needed_for_puzzle"] = json!(missing_puzzle);
            context["reading_results"] = json!(reading);
            titles.extend(state.puzzles.iter().rev().take(6).map(|p| &p.title));
        }
        let mut introduced: Vec<_> = introduced.into_iter().collect();
        introduced.sort();
        context["introduced"] = json!(introduced);
        context["recent_titles"] = json!(titles);
        Some(Request {
            mx: self.in_mexico(),
            turns: state.turns,
            writing: self.writing.len(),
            puzzle,
            context,
        })
    }

    pub fn finish_practice(&mut self, request: Request, batch: Batch) {
        let state = &mut self.adaptive;
        // Record the snapshot used to generate the batch. A newer submission
        // made while the tutor was working must still trigger another request.
        state.last_turn = request.turns;
        state.writing = request.writing;
        state.batches += 1;
        if let Some(story) = batch.story
            && !state
                .stories
                .iter()
                .chain(STORIES.iter())
                .any(|s| s.passage == story.passage || s.title == story.title)
        {
            state.stories.push(story);
        }
        if let Some(puzzle) = batch.puzzle
            && !state.puzzles.iter().any(|p| p.id == puzzle.id)
        {
            state.puzzles.push(puzzle);
        }
        let mut cards = batch.cards;
        for sense in batch.senses {
            if self.inventory.lookup(&sense.context).is_none() {
                cards.push(sense.card());
                self.inventory.insert(sense);
            }
        }

        // Prefer authored forms for upcoming scenes. The tutor can also introduce
        // a verb, person or tense that has never appeared in the catalog.
        let mut drills = batch.drills;
        if let Some(step) = self.trip_step() {
            let known = self.practiced_skills(true);
            drills.extend(
                trip::scenes()[step..]
                    .iter()
                    .take(3)
                    .flat_map(|s| &s.forms)
                    .filter(|s| !known.contains(&s.skill().unwrap()))
                    .take(2)
                    .cloned(),
            );
        }
        for slot in drills {
            let id = slot.drill_id();
            if self.card_ids.contains_key(&format!("verb/{id}")) {
                continue;
            }
            let card = if let Some(i) = self.reserve.singles.iter().position(|c| c.id == id) {
                Exercise::from_card(self.reserve.singles.swap_remove(i))
            } else {
                Exercise::drill(slot, id)
            };
            cards.push(card);
        }
        // Never change an existing answer key or reintroduce retired exercises.
        let mut seen: HashSet<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .chain(&self.withdrawn)
            .map(|e| e.exercise.identity())
            .chain(self.waiting.iter().map(Exercise::identity))
            .collect();
        cards.retain(|c| {
            seen.insert(c.identity())
                && !c.vocabulary_sentence().is_some_and(|sentence| {
                    self.writing.iter().any(|s| {
                        [s.original.as_str(), s.corrected.as_str()]
                            .into_iter()
                            .any(|answer| super::normalized(answer) == super::normalized(sentence))
                    })
                })
        });
        let ids = self.stage_practice(cards);
        let untried: HashSet<_> = self
            .active
            .iter()
            .chain(&self.postponed)
            .filter(|e| e.review.correct == 0 && e.review.incorrect == 0)
            .map(|e| self.card_id(&e.exercise))
            .collect();
        let pending = &mut self.adaptive.pending;
        pending.retain(|id| untried.contains(id));
        for id in ids {
            if untried.contains(&id) && !pending.contains(&id) {
                pending.push(id);
            }
        }
    }

    fn read_story(&self, story: &Reading) -> bool {
        self.writing
            .iter()
            .filter_map(|s| s.reading.as_ref())
            .any(|r| r.passage == story.passage)
    }

    pub fn next_story(&self) -> Result<Reading, Option<usize>> {
        let known = self.introduced_spanish();
        let mut closest: Option<usize> = None;
        for story in self.adaptive.stories.iter().chain(STORIES.iter()) {
            if self.read_story(story) {
                continue;
            }
            let missing = story.missing(&known).len();
            if missing == 0 {
                return Ok(story.clone());
            }
            closest = Some(closest.map_or(missing, |n| n.min(missing)));
        }
        Err(closest)
    }
}

impl Slot {
    pub(super) fn drill_id(&self) -> String {
        let label = self.form.label();
        match self.person() {
            Some(person) => format!("{}/{label}/conjugation/{person}", self.verb),
            None => format!("{}/{label}/nonfinite", self.verb),
        }
    }
}

impl Exercise {
    pub(super) fn drill(slot: Slot, id: String) -> Self {
        let label = slot.form.label();
        let prompt = match &slot.subject {
            Some(subject) => format!("{} + {subject} + {label} = ____", slot.verb),
            None => format!("{label}({}) = ____", slot.verb),
        };
        Self {
            sense_id: None,
            translation: None,
            english_cue: None,
            reading: None,
            target_verbs: None,
            kind: Kind::Conjugation(super::Conjugation {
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
    }
}
