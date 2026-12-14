mod badges;
mod card;
mod shortcuts;
use crate::{
    course::{Exercise, Kind, ReviewSource, Store},
    digraph::Digraph,
    reading::Reading,
    review::{Review, now, wait_label},
    tutor::{self, CardInquiry, Clarification, Proposal, Verdict, WritingJob},
};
use anyhow::Result;
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::event::{
        self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    },
    prelude::*,
    widgets::Paragraph,
};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

fn direction_style() -> Style {
    Style::new().cyan()
}

// Older correction cards stored directions and the exercise in a single string.
// Keep the wording and order, using the blank or quoted example to locate the exercise.
fn legacy_prompt_parts(prompt: &str) -> (&str, &str, &str) {
    let Some(blank) = prompt.find("____") else {
        // Choice questions often give a situation, then ask which option fits.
        let (situation, question) = prompt.split_at(prompt.find('¿').unwrap_or(0));
        return ("", situation, question);
    };
    let before = &prompt[..blank];
    let after = &prompt[blank + 4..];
    if let Some(open) = before.rfind('«') {
        let quoted = &before[open..];
        if !quoted.contains('»')
            && let Some(close) = after.find('»')
        {
            let end = blank + 4 + close + '»'.len_utf8();
            return (&prompt[..open], &prompt[open..end], &prompt[end..]);
        }
        if quoted
            .rsplit_once('»')
            .is_some_and(|(_, suffix)| suffix.trim().trim_matches(['.', '!', '?']).is_empty())
            && after.trim().is_empty()
        {
            return (&prompt[..open], &prompt[open..], "");
        }
    }
    let start = before
        .char_indices()
        .rev()
        .find(|&(i, ch)| {
            ch == '\n' || (".?!:".contains(ch) && before[i + 1..].starts_with(char::is_whitespace))
        })
        .map_or(0, |(i, _)| i + 1);
    let end = after
        .char_indices()
        .find(|&(i, ch)| {
            ch == '\n' || (".?!".contains(ch) && after[i + 1..].starts_with(char::is_whitespace))
        })
        .map_or(prompt.len(), |(i, _)| blank + 4 + i + 1);
    (&prompt[..start], &prompt[start..end], &prompt[end..])
}

fn exercise_lines(exercise: &Exercise) -> Vec<Line<'_>> {
    if exercise.kind == Kind::Meaning {
        return vec![Line::styled(exercise.prompt.as_str(), Style::new().bold())];
    }
    let mut lines = prompt_lines(exercise);
    if let Some(english) = &exercise.english_cue {
        lines.insert(0, Line::styled(english.as_str(), direction_style()));
    }
    if let Some(reading) = &exercise.reading
        && !reading.hint.is_empty()
    {
        lines.insert(0, Line::styled(reading.hint.as_str(), direction_style()));
    }
    lines
}

fn prompt_lines(exercise: &Exercise) -> Vec<Line<'_>> {
    let parts = match (&exercise.kind, &exercise.instructions) {
        (_, Some(instructions)) => (instructions.as_str(), exercise.prompt.as_str(), ""),
        (Kind::Conjugation(_), _) => {
            let (sentence, cues) = exercise
                .prompt
                .split_once('\n')
                .unwrap_or((&exercise.prompt, ""));
            ("", sentence, cues)
        }
        (Kind::Translation | Kind::Meaning | Kind::Sense | Kind::Introduction, _) => {
            ("", exercise.prompt.as_str(), "")
        }
        _ => {
            let parts = legacy_prompt_parts(&exercise.prompt);
            if parts.0.is_empty()
                && parts.2.is_empty()
                && let Some((before, after)) = exercise.prompt.split_once("____")
            {
                // With no clear boundary, emphasize the answer slot in place.
                return vec![Line::from(vec![
                    Span::raw(before),
                    Span::styled("____", Style::new().bold()),
                    Span::raw(after),
                ])];
            }
            parts
        }
    };
    [
        (parts.0, direction_style()),
        (parts.1, Style::new().bold()),
        (parts.2, direction_style()),
    ]
    .into_iter()
    .flat_map(|(part, style)| {
        part.trim()
            .lines()
            .map(move |line| Line::styled(line, style))
    })
    .collect()
}

fn clarification_card_lines(card: &Exercise, show_key: bool) -> Vec<Line<'_>> {
    let mut lines = exercise_lines(card);
    lines.extend(
        card.choices
            .iter()
            .enumerate()
            .map(|(i, s)| Line::from(format!("{}. {s}", i + 1))),
    );
    if let Some(c) = card.conjugation() {
        for slot in &c.slots {
            let cue = if show_key {
                format!("{} · {}", slot.cue(), slot.answers.join(" / "))
            } else {
                slot.cue()
            };
            lines.push(Line::styled(cue, direction_style()));
        }
        if show_key {
            lines.extend(c.alternatives.iter().map(|a| Line::from(a.join(" / "))));
            lines.extend(card.answers.iter().map(|s| Line::from(s.as_str())));
            if c.requires_sentence()
                && let Some(sentence) = &c.sentence
            {
                lines.push(Line::from(sentence.as_str()));
            }
        }
    } else if show_key {
        lines.push(Line::from(format!(
            "Accepted: {}",
            card.answers.join(" / ")
        )));
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptRequest {
    Automatic,
    Write,
    Read,
}

enum Screen {
    Review,
    Explanation {
        lines: Vec<String>,
        review_scroll: u16,
    },
    Writing,
    Feedback,
    CardFeedback {
        kind: CardInquiry,
        card: Box<Exercise>,
        id: u64,
        saved_answer: String,
        saved_cursor: usize,
        saved_digraph: Digraph,
        reply: Option<Box<Clarification>>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReviewAction {
    Submit,
    GiveUp,
}

struct Attempt {
    action: ReviewAction,
    corrections_before: usize,
    before: Review,
    when: u64,
    right: bool,
    verdict: Option<String>,
}

impl Attempt {
    fn disputable(&self) -> bool {
        self.action == ReviewAction::Submit && !self.right && self.verdict.is_none()
    }
}

enum Reply {
    Graded(Box<crate::course::Submission>),
    Disputed(Verdict),
    Clarified(Box<Clarification>),
}

struct Pending<T> {
    label: String,
    started: Instant,
    reply: Receiver<Result<T>>,
    cancel: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl<T: Send + 'static> Pending<T> {
    fn start(
        label: impl Into<String>,
        job: impl FnOnce(Receiver<()>) -> Result<T> + Send + 'static,
    ) -> Self {
        let (tx, reply) = mpsc::channel();
        let (cancel, stop) = mpsc::channel();
        let worker = thread::spawn(move || {
            let _ = tx.send(job(stop));
        });
        Self {
            label: label.into(),
            started: Instant::now(),
            reply,
            cancel,
            worker: Some(worker),
        }
    }

    fn poll(slot: &mut Option<Self>) -> Option<Result<T>> {
        let result = match slot.as_ref()?.reply.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Codex worker stopped unexpectedly"))
            }
            Ok(result) => result,
        };
        *slot = None;
        Some(result)
    }
}

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        // Let the worker terminate and reap its Codex child before the TUI exits.
        let _ = self.cancel.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Expansion {
    locations: Vec<(usize, usize)>,
    families: Vec<Vec<Exercise>>,
}

enum SenseBatch {
    NewWord(Box<Exercise>),
    Meanings(Vec<crate::course::senses::WordSenses>),
    Choices(Vec<(Exercise, Vec<String>)>),
}

struct Study {
    vocabulary_job: Option<Pending<Vec<crate::course::vocabulary::PreparedVocabulary>>>,
    vocabulary_error: Option<String>,
    sense_job: Option<Pending<SenseBatch>>,
    missing_cues: Vec<Exercise>,
    cue_job: Option<Pending<Vec<(Exercise, String)>>>,
    cue_error: Option<String>,
    sense_error: Option<String>,
    store: Store,
    screen: Screen,
    debug_action: Option<&'static str>,
    debug_error: Option<String>,
    current: Option<usize>,
    bar: shortcuts::ShortcutBar,
    badges: badges::Badges,
    attempt: Option<Attempt>,
    input: String,
    cursor: usize,
    digraph: Digraph,
    prompt: String,
    trip_step: Option<usize>,
    reading: Option<Reading>,
    question: usize,
    pending: Option<Pending<Reply>>,
    expansion: Option<Pending<Expansion>>,
    expansion_error: Option<String>,
    error: String,
    scroll: u16,
    follow_cursor: bool,
}

impl Study {
    fn review(&mut self) -> Result<()> {
        self.screen = Screen::Review;
        self.current = self.store.scheduled_review(now())?;
        self.attempt = None;
        self.reset_input();
        Ok(())
    }

    fn next(&mut self) -> Result<()> {
        self.review()?;
        if self.store.course.corrections_remaining() == 0
            && (self.store.course.trip_requested
                || self.current.is_none()
                || self.store.course.needed() > 0)
        {
            self.write(PromptRequest::Automatic)?;
        }
        Ok(())
    }

    fn reset_input(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.digraph = Digraph::Inactive;
        self.error.clear();
        self.scroll = 0;
        self.follow_cursor = false;
    }

    fn prompt_notice(&mut self, message: String) {
        self.error = message;
        self.scroll = 0;
        self.follow_cursor = false;
    }

    fn write(&mut self, request: PromptRequest) -> Result<()> {
        use crate::course::trip::{TripTurn, scenes};
        let course = &self.store.course;
        let remaining = course.corrections_remaining();
        if remaining > 0 {
            if request == PromptRequest::Automatic {
                return self.review();
            }
            let activity = if request == PromptRequest::Read {
                "Reading"
            } else {
                "Writing"
            };
            let noun = if remaining == 1 { "card" } else { "cards" };
            self.prompt_notice(format!("{activity} is waiting for {remaining} correction {noun}. Continue reviewing to practice them and their prerequisites."));
            return Ok(());
        }
        let step = course.trip_step();
        let want_story = request == PromptRequest::Read
            || (request == PromptRequest::Automatic
                && step.is_none()
                && course.writing.len() % 3 == 2);
        let story = if want_story {
            let introduced = course.introduced_spanish();
            match Reading::select(
                course
                    .writing
                    .iter()
                    .filter(|s| s.reading.is_some())
                    .count(),
                &introduced,
            ) {
                Ok(story) => Some(story),
                Err(missing) if request == PromptRequest::Read => {
                    let noun = if missing == 1 {
                        "word or form"
                    } else {
                        "words or forms"
                    };
                    self.prompt_notice(format!("The closest reading still has {missing} unfamiliar {noun} in its title, passage, and questions. Continue reviewing to unlock it."));
                    return Ok(());
                }
                Err(_) => None,
            }
        } else {
            None
        };
        self.reading = story;
        self.question = 0;
        self.trip_step = None;
        if self.reading.is_none()
            && let Some(step) = step
        {
            let previous = self
                .current
                .filter(|_| matches!(self.screen, Screen::Review | Screen::Explanation { .. }))
                .map(|i| course.card_id(&course.active[i].exercise));
            match self.store.prepare_trip(step, now())? {
                TripTurn::Ready => {
                    self.trip_step = Some(step);
                    self.prompt = scenes()[step].prompt();
                    self.screen = Screen::Writing;
                    self.reset_input();
                }
                turn => {
                    self.screen = Screen::Review;
                    self.current = if let TripTurn::Review(i) = turn {
                        Some(i)
                    } else {
                        self.store.next_review(now())?
                    };
                    let selected = self.current.map(|i| {
                        self.store
                            .course
                            .card_id(&self.store.course.active[i].exercise)
                    });
                    if previous.is_none() || previous != selected {
                        self.attempt = None;
                        self.reset_input();
                    }
                    if request == PromptRequest::Write {
                        let reason = if matches!(turn, TripTurn::Review(_)) {
                            "Practice this prerequisite to work toward the scene."
                        } else {
                            "Its remaining prerequisites are not ready yet. You can keep reviewing."
                        };
                        self.prompt_notice(format!(
                            "Writing · Trip scene {} needs more vocabulary practice. {reason}",
                            step + 1
                        ));
                    }
                }
            }
            return Ok(());
        }
        let Some(prompt) = self
            .reading
            .as_ref()
            .map(|r| r.title.clone())
            .or_else(|| course.post_trip_prompt())
        else {
            self.error = "Review a vocabulary card to unlock a writing prompt.".into();
            return Ok(());
        };
        self.prompt = prompt;
        self.screen = Screen::Writing;
        self.reset_input();
        Ok(())
    }

    fn poll_vocabulary(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.vocabulary_job) {
            match result {
                Ok(batch) => {
                    for prepared in batch {
                        self.store.course.finish_vocabulary_task(prepared);
                    }
                    self.store.course.stage_prerequisites(self.current);
                    self.store.course.admit();
                    self.store.save()?;
                }
                Err(e) => self.vocabulary_error = Some(format!("Vocabulary · {e:#}")),
            }
        }
        if self.vocabulary_job.is_none()
            && self.vocabulary_error.is_none()
            && self.sense_job.is_none()
        {
            let batch = self.store.course.vocabulary_batch(now());
            if !batch.is_empty() {
                let catalog = self.store.course.sense_catalog();
                self.vocabulary_job = Some(Pending::start(
                    format!("Preparing vocabulary for {} item(s)", batch.len()),
                    move |cancel| tutor::prepare_vocabulary(batch, catalog, cancel),
                ));
            }
        }
        Ok(())
    }

    fn poll_sentence_cues(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.cue_job) {
            match result {
                Ok(rows) => {
                    self.missing_cues
                        .truncate(self.missing_cues.len().saturating_sub(rows.len()));
                    self.store.course.finish_sentence_cues(rows);
                    self.store.save()?;
                }
                Err(e) => self.cue_error = Some(format!("Sentence translations · {e:#}")),
            }
        }
        if self.cue_job.is_none() && self.cue_error.is_none() && !self.missing_cues.is_empty() {
            let start = self.missing_cues.len().saturating_sub(8);
            let cards = self.missing_cues[start..].to_vec();
            self.cue_job = Some(Pending::start(
                "Translating saved sentences",
                move |cancel| tutor::translate_saved_sentences(cards, cancel),
            ));
        }
        Ok(())
    }

    fn poll_senses(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.sense_job) {
            match result {
                Ok(batch) => {
                    match batch {
                        SenseBatch::NewWord(card) => self.store.course.queue(&card),
                        SenseBatch::Meanings(items) => {
                            for item in items {
                                self.store.course.queue_senses(item);
                            }
                        }
                        SenseBatch::Choices(items) => {
                            for (card, choices) in items {
                                self.store.course.finish_choices(&card, choices);
                            }
                        }
                    }
                    self.store.course.admit();
                    self.store.save()?;
                }
                Err(e) => self.sense_error = Some(format!("Word meanings · {e:#}")),
            }
        }
        if self.sense_job.is_none() && self.sense_error.is_none() {
            let cards = self.store.course.choice_batch(now());
            if !cards.is_empty() {
                self.sense_job = Some(Pending::start(
                    "Preparing comprehension choices",
                    move |cancel| tutor::prepare_choices(cards, cancel).map(SenseBatch::Choices),
                ));
                return Ok(());
            }
            if self.vocabulary_job.is_some() {
                return Ok(());
            }
            let batch = self.store.course.sense_batch();
            if !batch.is_empty() {
                self.sense_job = Some(Pending::start("Preparing word meanings", move |cancel| {
                    tutor::prepare_senses(batch, cancel).map(SenseBatch::Meanings)
                }));
            }
        }
        Ok(())
    }

    fn expand_saved(&mut self) {
        let missing = self
            .store
            .course
            .writing
            .iter()
            .enumerate()
            .flat_map(|(s, submission)| {
                submission
                    .mistakes
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.variants.is_empty())
                    .map(move |(i, m)| ((s, i), m))
            });
        let remaining = missing.clone().count();
        if remaining == 0 {
            return;
        }
        let (locations, mistakes): (Vec<_>, Vec<_>) = missing
            .take(4)
            .map(|(location, m)| (location, m.clone()))
            .unzip();
        let label = format!(
            "Expanding {} saved corrections · {} remaining",
            locations.len(),
            remaining
        );
        self.expansion_error = None;
        self.expansion = Some(Pending::start(label, move |cancel| {
            Ok(Expansion {
                locations,
                families: tutor::expand_saved(mistakes, cancel)?,
            })
        }));
    }

    fn poll_expansion(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.expansion) {
            match result {
                Ok(batch) => {
                    // Merge into current progress; reviews and writing may have continued.
                    self.store
                        .course
                        .expand_saved(&batch.locations, batch.families);
                    self.store.save()?;
                    self.expand_saved();
                }
                Err(error) => self.expansion_error = Some(format!("Saved corrections · {error:#}")),
            }
        }
        Ok(())
    }

    fn review_choices(&self) -> &[String] {
        if matches!(self.screen, Screen::Review)
            && let Some(i) = self.current
        {
            &self.store.course.active[i].exercise.choices
        } else {
            &[]
        }
    }

    fn switch_question(&mut self, previous: bool) {
        if let Some(r) = &mut self.reading {
            r.answers[self.question] = std::mem::take(&mut self.input);
            let count = r.answers.len();
            self.question = (self.question + if previous { count - 1 } else { 1 }) % count;
            self.input = r.answers[self.question].clone();
            self.cursor = self.input.len();
            self.digraph = Digraph::Inactive;
            self.error.clear();
            self.scroll = 0;
        }
    }

    fn explain_review(&mut self, index: usize) {
        let course = &self.store.course;
        let entry = &course.active[index];
        let id = course.card_id(&entry.exercise);
        let review = self.attempt.as_ref().map_or(&entry.review, |a| &a.before);
        let mut lines = vec![match course.review_source {
            ReviewSource::Regular if review.correct == 0 && review.incorrect == 0 => {
                "This card is in your learning set and ready for its first review.".into()
            }
            ReviewSource::Regular => "This card was due for spaced review.".into(),
            ReviewSource::ContinuedPractice => "Your active cards were scheduled for later or needed prerequisites. This card was ready to practice now.".into(),
            ReviewSource::RepeatedCorrection => {
                "This exercise from an earlier writing correction was due for spaced review.".into()
            }
            ReviewSource::WritingCorrection => {
                "This exercise practices a mistake from your writing before your next prompt."
                    .into()
            }
            ReviewSource::CorrectionPrerequisite { correction_id } => format!(
                "You need to get this card right to unlock writing correction #{correction_id}."
            ),
            ReviewSource::ScenePrerequisite => {
                "This card practices vocabulary or a verb form needed for your next trip scene."
                    .into()
            }
        }];
        let source_id = match course.review_source {
            ReviewSource::CorrectionPrerequisite { correction_id } => correction_id,
            _ => id,
        };
        if let Some(mistake) = course
            .writing
            .iter()
            .rev()
            .flat_map(|s| &s.mistakes)
            .find(|m| m.exercises().any(|e| course.card_id(e) == source_id))
        {
            lines.push(String::new());
            lines.push("From your writing".into());
            lines.push(format!("{} → {}", mistake.excerpt, mistake.correction));
            lines.push(mistake.explanation.clone());
        }
        let remaining = course.corrections_remaining();
        if remaining > 0
            || matches!(
                course.review_source,
                ReviewSource::WritingCorrection
                    | ReviewSource::RepeatedCorrection
                    | ReviewSource::CorrectionPrerequisite { .. }
            )
        {
            lines.push(String::new());
            let progress = self
                .attempt
                .as_ref()
                .filter(|a| a.corrections_before > remaining)
                .map_or(String::new(), |a| format!("{} → ", a.corrections_before));
            lines.push(format!(
                "{progress}{remaining} correction cards remaining before your next writing prompt."
            ));
        }
        if remaining == 0
            && course.trip_requested
            && let Some(step) = course.trip_step()
        {
            lines.push(format!(
                "Upcoming trip scene {} of {}.",
                step + 1,
                crate::course::trip::scenes().len()
            ));
        }
        self.screen = Screen::Explanation {
            lines,
            review_scroll: std::mem::take(&mut self.scroll),
        };
    }

    fn open_card_feedback(&mut self, kind: CardInquiry) {
        let card = &self.store.course.active[self.current.unwrap()].exercise;
        self.screen = Screen::CardFeedback {
            kind,
            id: self.store.course.card_id(card),
            card: Box::new(card.clone()),
            saved_answer: std::mem::take(&mut self.input),
            saved_cursor: std::mem::take(&mut self.cursor),
            saved_digraph: std::mem::take(&mut self.digraph),
            reply: None,
        };
        self.error.clear();
        self.scroll = 0;
    }

    fn close_card_feedback(&mut self) -> Result<()> {
        if let Screen::CardFeedback {
            kind,
            reply,
            saved_answer,
            saved_cursor,
            saved_digraph,
            ..
        } = std::mem::replace(&mut self.screen, Screen::Review)
        {
            if kind == CardInquiry::Dispute
                && reply.is_some_and(|r| !matches!(r.proposal, Proposal::Keep))
            {
                if self.current.is_some_and(|i| {
                    self.attempt.is_none()
                        && self
                            .store
                            .course
                            .prerequisites_met(&self.store.course.active[i].exercise)
                }) {
                    self.reset_input();
                    return Ok(());
                }
                return self.next();
            }
            self.input = saved_answer;
            self.cursor = saved_cursor;
            self.digraph = saved_digraph;
            self.error.clear();
            self.scroll = 0;
        }
        Ok(())
    }

    fn card_feedback_key(&mut self, key: KeyEvent) -> Result<()> {
        let Screen::CardFeedback {
            kind, card, reply, ..
        } = &self.screen
        else {
            return Ok(());
        };
        let kind = *kind;
        match (key.code, reply.as_deref().map(|r| &r.proposal)) {
            (KeyCode::Esc, _) | (KeyCode::Enter, Some(_)) => self.close_card_feedback()?,
            (KeyCode::PageUp, _) => self.scroll = self.scroll.saturating_sub(5),
            (KeyCode::PageDown, _) => self.scroll = self.scroll.saturating_add(5),
            (code, None)
                if !self.input.trim().is_empty()
                    && match kind {
                        CardInquiry::Clarify => code == KeyCode::Enter,
                        CardInquiry::Dispute => {
                            code == KeyCode::Char('s') && key.modifiers == KeyModifiers::CONTROL
                        }
                    } =>
            {
                let card = card.as_ref().clone();
                let feedback = self.input.trim().to_owned();
                let status = match kind {
                    CardInquiry::Clarify => "Asking Codex…",
                    CardInquiry::Dispute => "Reviewing disputed card…",
                };
                self.background(status, move |stop| {
                    tutor::review_card(kind, card, feedback, stop)
                        .map(Box::new)
                        .map(Reply::Clarified)
                });
            }
            (KeyCode::Char('a'), Some(Proposal::Correct(card))) if kind == CardInquiry::Clarify => {
                let index = self.current.unwrap();
                if let Err(error) = self.store.course.revise(index, Some(card.as_ref().clone())) {
                    self.error = error.to_string();
                    return Ok(());
                }
                self.store.save()?;
                self.debug_action = Some("card_revised");
                self.close_card_feedback()?;
                if self.attempt.is_some()
                    || !self
                        .store
                        .course
                        .prerequisites_met(&self.store.course.active[index].exercise)
                {
                    self.next()?;
                } else {
                    self.reset_input();
                }
            }
            (KeyCode::Char('r'), Some(Proposal::Retire)) if kind == CardInquiry::Clarify => {
                let index = self.current.unwrap();
                self.store.course.revise(index, None)?;
                self.debug_action = Some("card_retired");
                self.store.save()?;
                self.next()?;
            }
            (_, None) => self.edit(key),
            _ => {}
        }
        Ok(())
    }

    fn background(
        &mut self,
        label: &'static str,
        job: impl FnOnce(Receiver<()>) -> Result<Reply> + Send + 'static,
    ) {
        self.pending = Some(Pending::start(label, job));
        self.error.clear();
    }

    fn poll_reply(&mut self) -> Result<()> {
        let Some(result) = Pending::poll(&mut self.pending) else {
            return Ok(());
        };
        match result {
            Err(e) => {
                self.error = format!("{e:#}");
                self.scroll = 0;
                self.follow_cursor = false;
            }
            Ok(Reply::Clarified(result)) => {
                if matches!(
                    self.screen,
                    Screen::CardFeedback {
                        kind: CardInquiry::Dispute,
                        ..
                    }
                ) {
                    let index = self.current.expect("disputing an active card");
                    let update = match &result.proposal {
                        Proposal::Keep => Ok(()),
                        Proposal::Correct(card) => {
                            self.store.course.revise(index, Some(card.as_ref().clone()))
                        }
                        Proposal::Retire => self.store.course.revise(index, None),
                    };
                    if let Err(error) = update {
                        self.error = format!("Could not apply the card dispute: {error}");
                        return Ok(());
                    }
                    if !matches!(result.proposal, Proposal::Keep) {
                        self.store.save()?;
                    }
                    self.debug_action = Some(match result.proposal {
                        Proposal::Keep => "card_kept",
                        Proposal::Correct(_) => "card_revised",
                        Proposal::Retire => {
                            self.current = None;
                            "card_retired"
                        }
                    });
                    self.follow_cursor = true;
                }
                if let Screen::CardFeedback { reply, .. } = &mut self.screen {
                    *reply = Some(result);
                    self.scroll = 0;
                }
            }
            Ok(Reply::Graded(s)) => {
                self.store.course.finish_writing(*s);
                self.store.save()?;
                self.debug_action = Some("writing_graded");
                self.screen = Screen::Feedback;
                self.reset_input();
            }
            Ok(Reply::Disputed(v)) => {
                let attempt = self.attempt.as_mut().expect("pending dispute");
                self.debug_action = Some("answer_disputed");
                attempt.verdict = Some(v.explanation);
                if v.accepted {
                    let entry = &mut self.store.course.active[self.current.unwrap()];
                    entry.exercise.accept_dispute(&self.input);
                    entry.review = attempt.before.clone();
                    attempt.right = true;
                    self.store.course.record_answer(
                        self.current.unwrap(),
                        &self.input,
                        attempt.when,
                    );
                    self.store.save()?;
                }
            }
        }
        Ok(())
    }

    fn answer(&mut self, action: ReviewAction) -> Result<()> {
        let Some(i) = self.current else { return Ok(()) };
        if self.attempt.is_some() {
            return Ok(());
        }
        let before = self.store.course.active[i].review.clone();
        let corrections_before = self.store.course.corrections_remaining();
        let when = now();
        let right = match action {
            ReviewAction::Submit => {
                if self.input.trim().is_empty() {
                    return Ok(());
                }
                self.debug_action = Some("answer_recorded");
                self.store.course.record_answer(i, &self.input, when)
            }
            ReviewAction::GiveUp => {
                self.reset_input();
                self.debug_action = Some("gave_up");
                self.store.course.record(i, false, when);
                false
            }
        };
        self.follow_cursor = true;
        self.attempt = Some(Attempt {
            action,
            corrections_before,
            before,
            when,
            right,
            verdict: None,
        });
        self.store.save()
    }

    fn key(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.kind == KeyEventKind::Release {
            return Ok(true);
        }
        self.flash_shortcut(key);
        if key.code == KeyCode::Char('c') && ctrl {
            return Ok(false);
        }
        if let Some(pending) = &self.pending {
            if key.code == KeyCode::Esc {
                let _ = pending.cancel.send(());
                if matches!(
                    self.screen,
                    Screen::CardFeedback {
                        kind: CardInquiry::Dispute,
                        ..
                    }
                ) {
                    // Discard even a decision that finished just as the learner cancelled.
                    self.pending = None;
                }
            }
            return Ok(true);
        }
        if matches!(
            self.screen,
            Screen::Review | Screen::Feedback | Screen::Explanation { .. }
        ) {
            let request = match key.code {
                KeyCode::F(2) => Some(PromptRequest::Write),
                KeyCode::F(3) => Some(PromptRequest::Read),
                _ => None,
            };
            if let Some(request) = request {
                self.write(request)?;
                return Ok(true);
            }
        }
        if let Screen::Explanation { review_scroll, .. } = self.screen {
            match key.code {
                KeyCode::Esc | KeyCode::F(7) => {
                    self.scroll = review_scroll;
                    self.screen = Screen::Review;
                }
                KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
                _ => {}
            }
            return Ok(true);
        }
        if matches!(self.screen, Screen::CardFeedback { .. }) {
            self.card_feedback_key(key)?;
            return Ok(true);
        }
        match key.code {
            KeyCode::F(7) if matches!(self.screen, Screen::Review) => {
                if let Some(i) = self.current {
                    self.explain_review(i);
                }
            }
            KeyCode::F(n @ (1 | 6))
                if matches!(self.screen, Screen::Review) && self.current.is_some() =>
            {
                self.open_card_feedback(if n == 6 {
                    CardInquiry::Dispute
                } else {
                    CardInquiry::Clarify
                })
            }
            KeyCode::F(5)
                if self.vocabulary_error.is_some()
                    || self.sense_error.is_some()
                    || self.cue_error.is_some() =>
            {
                self.vocabulary_error = None;
                self.sense_error = None;
                self.cue_error = None;
            }
            KeyCode::F(4) if self.expansion_error.is_some() => self.expand_saved(),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            KeyCode::Esc => match self.screen {
                Screen::Review => self.answer(ReviewAction::GiveUp)?,
                _ => {
                    if matches!(self.screen, Screen::Writing) && self.store.course.trip_requested {
                        self.store.course.trip_requested = false;
                        self.store.save()?;
                    }
                    self.reset_input();
                    self.attempt = None;
                    self.current = self.store.next_review(now())?;
                    self.screen = Screen::Review;
                }
            },
            KeyCode::Tab | KeyCode::BackTab
                if matches!(self.screen, Screen::Writing) && self.reading.is_some() =>
            {
                self.switch_question(key.code == KeyCode::BackTab)
            }
            KeyCode::Char(d @ '1'..='4')
                if self.attempt.is_none() && !self.review_choices().is_empty() =>
            {
                if let Some(choice) = self.review_choices().get(d as usize - '1' as usize) {
                    self.input = choice.clone();
                    self.follow_cursor = true;
                    self.cursor = self.input.len();
                }
            }
            KeyCode::Enter if matches!(self.screen, Screen::Feedback) => self.next()?,
            KeyCode::Enter if matches!(self.screen, Screen::Review) => {
                if self.attempt.is_some() {
                    self.next()?;
                } else {
                    self.answer(ReviewAction::Submit)?;
                }
            }
            KeyCode::Char('d')
                if matches!(self.screen, Screen::Review)
                    && self.attempt.as_ref().is_some_and(Attempt::disputable) =>
            {
                let exercise = self.store.course.active[self.current.unwrap()]
                    .exercise
                    .clone();
                let answer = self.input.clone();
                self.background("Reviewing disputed answer…", move |stop| {
                    tutor::dispute(exercise, answer, stop).map(Reply::Disputed)
                });
            }
            KeyCode::Char('s')
                if ctrl
                    && matches!(self.screen, Screen::Writing)
                    && (!self.input.trim().is_empty() || self.reading.is_some()) =>
            {
                let original = if let Some(r) = &mut self.reading {
                    r.answers[self.question] = self.input.clone();
                    if let Some(missing) = r.answers.iter().position(|a| a.trim().is_empty()) {
                        self.error = format!("Answer question {} before submitting.", missing + 1);
                        return Ok(true);
                    }
                    r.original()
                } else {
                    self.input.clone()
                };
                let job = WritingJob::new(
                    &self.store.course,
                    self.prompt.clone(),
                    original,
                    self.reading.clone(),
                    self.trip_step,
                );
                self.background("Grading your answers…", move |stop| {
                    job.grade(stop).map(Box::new).map(Reply::Graded)
                });
            }
            _ if self.editable() => self.edit(key),
            _ => {}
        }
        Ok(true)
    }

    fn multiline(&self) -> bool {
        matches!(
            self.screen,
            Screen::Writing
                | Screen::CardFeedback {
                    kind: CardInquiry::Dispute,
                    ..
                }
        )
    }

    fn editable(&self) -> bool {
        self.pending.is_none()
            && (matches!(
                self.screen,
                Screen::Writing | Screen::CardFeedback { reply: None, .. }
            ) || (matches!(self.screen, Screen::Review)
                && self.current.is_some()
                && self.attempt.is_none()
                && self.review_choices().is_empty()))
    }

    fn insert(&mut self, text: &str) {
        self.follow_cursor = true;
        self.input.insert_str(self.cursor, text);
        self.cursor += text.len();
    }

    fn edit(&mut self, key: KeyEvent) {
        self.follow_cursor = true;
        let prev = self.input[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.input[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8());
        match key.code {
            KeyCode::Left => self.cursor = prev,
            KeyCode::Right => self.cursor = next,
            KeyCode::Home => {
                self.cursor = self.input[..self.cursor].rfind('\n').map_or(0, |i| i + 1)
            }
            KeyCode::End => {
                self.cursor += self.input[self.cursor..]
                    .find('\n')
                    .unwrap_or(self.input.len() - self.cursor)
            }
            KeyCode::Backspace => {
                self.input.drain(prev..self.cursor);
                self.cursor = prev;
                self.digraph = Digraph::Inactive;
            }
            KeyCode::Delete => {
                self.input.drain(self.cursor..next);
            }
            KeyCode::Enter if self.multiline() => self.insert("\n"),
            KeyCode::Char('k') if key.modifiers == KeyModifiers::CONTROL => {
                self.digraph = Digraph::First
            }
            KeyCode::Char(c)
                if !key.modifiers.intersects(
                    KeyModifiers::CONTROL | KeyModifiers::SUPER | KeyModifiers::ALT,
                ) =>
            {
                let mut text = String::new();
                self.digraph.push(c, &mut text);
                self.insert(&text);
            }
            _ => {}
        }
    }

    fn input_line(&self) -> String {
        if self.editable() {
            format!(
                "{}{}▏{}",
                &self.input[..self.cursor],
                self.digraph
                    .pending()
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
                &self.input[self.cursor..]
            )
        } else {
            self.input.clone()
        }
    }

    #[cfg(unix)]
    fn debug_state(&self) -> serde_json::Value {
        use serde_json::json;
        let course = &self.store.course;
        let screen = match &self.screen {
            Screen::Review => "review",
            Screen::Explanation { .. } => "explanation",
            Screen::Writing if self.reading.is_some() => "reading",
            Screen::Writing => "writing",
            Screen::Feedback => "feedback",
            Screen::CardFeedback {
                kind: CardInquiry::Clarify,
                ..
            } => "clarifying",
            Screen::CardFeedback { .. } => "disputing_card",
        };
        let card = self.current.filter(|_| matches!(self.screen,Screen::Review | Screen::Explanation {..} | Screen::CardFeedback {..})).map(|i| {
            let entry = &course.active[i];
            json!({"id":course.card_id(&entry.exercise), "prompt":entry.exercise.prompt,
                "instructions":entry.exercise.instructions,"english_cue":entry.exercise.english_cue,"kind":entry.exercise.kind,"choices":entry.exercise.choices,"selection":course.review_source,"review":entry.review})
        });
        let attempt = self.attempt.as_ref().filter(|_| card.is_some()).map(|a| {
            let submitted = match &self.screen {
                Screen::CardFeedback { saved_answer, .. } => saved_answer,
                _ => &self.input,
            };
            json!({"correct":a.right,"submitted":(a.action == ReviewAction::Submit).then_some(submitted),"gave_up":a.action == ReviewAction::GiveUp,"time":a.when})
        });
        json!({"screen":screen,"card":card,"attempt":attempt,"corrections_remaining":course.corrections_remaining(),
            "pending_ids":course.pending_correction_ids(),"active":course.active.len(),"associated":course.associated(),
            "waiting":course.waiting.len(),"postponed":course.postponed.len(),"submissions":course.writing.len(),
            "next_scene":course.trip_step().map(|step|step+1),"jobs":{"sentence_translations":self.cue_job.as_ref().map(|j| &j.label),
               "vocabulary":self.vocabulary_job.as_ref().map(|j| &j.label),"senses":self.sense_job.as_ref().map(|j| &j.label),
               "tutor":self.pending.as_ref().map(|j| &j.label),"expansion":self.expansion.as_ref().map(|j| &j.label)},
            "errors":[&self.vocabulary_error,&self.sense_error,&self.expansion_error,&self.cue_error],"message":self.error})
    }

    fn draw(&mut self, frame: &mut Frame) {
        let expansion_status = self
            .expansion
            .as_ref()
            .map(|job| {
                format!(
                    "{} · {}s elapsed",
                    job.label,
                    job.started.elapsed().as_secs()
                )
            })
            .or_else(|| self.expansion_error.clone());
        let footer_height = self.draw_shortcuts(frame);
        let vocabulary_status = self
            .vocabulary_error
            .as_deref()
            .or(self.sense_error.as_deref())
            .or(self.cue_error.as_deref())
            .or_else(|| self.cue_job.as_ref().map(|j| j.label.as_str()))
            .or_else(|| self.vocabulary_job.as_ref().map(|j| j.label.as_str()))
            .or_else(|| self.sense_job.as_ref().map(|j| j.label.as_str()));
        let [study_area, background, _footer] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(footer_height),
        ])
        .areas(frame.area());
        let background_status = self
            .pending
            .as_ref()
            .map(|job| job.label.as_str())
            .into_iter()
            .chain(vocabulary_status)
            .chain(expansion_status.as_deref())
            .collect::<Vec<_>>()
            .join(" · ");
        frame.render_widget(
            Paragraph::new(background_status).style(direction_style()),
            background,
        );
        let course = &self.store.course;
        let mastered = course
            .active
            .iter()
            .filter(|e| e.review.streak >= 3)
            .count();
        let total = course.active.len();
        let associated = course.associated();
        let content = self.badges.draw(frame, study_area, mastered, associated);
        let [heading, counts, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(content);
        frame.render_widget(card::heading(), heading);
        frame.render_widget(
            Line::from(format!(
                "{associated}/{total} associated · {mastered} mastered · {} waiting",
                course.waiting.len() + course.postponed.len()
            )),
            counts,
        );
        let mut response = Vec::new();
        let mut focus = None;
        let following = std::mem::take(&mut self.follow_cursor);
        let mut color = card::NEUTRAL;
        let (title, mut lines) = match &self.screen {
            Screen::Explanation { lines, .. } => (
                "Why this card?",
                lines
                    .iter()
                    .flat_map(|line| line.split('\n'))
                    .map(Line::from)
                    .collect(),
            ),
            Screen::Review => {
                if let Some(i) = self.current {
                    let e = &course.active[i];
                    color = card::exercise_color(&e.exercise);
                    let title = match &e.exercise.kind {
                        Kind::Conjugation(c) if c.requires_sentence() => {
                            "Write the complete sentence"
                        }
                        Kind::Conjugation(_) => "Supply the verb form",
                        Kind::Translation => "Give the Mexican Spanish word or phrase",
                        Kind::Meaning | Kind::Introduction => "Give an English meaning",
                        Kind::Sense if e.exercise.comprehension_question() => "Choose an answer",
                        Kind::Sense => "What does the marked word mean here? Answer in English",
                        Kind::Blank => "Fill in the blank",
                        Kind::MultipleChoice => "Choose an answer",
                    };
                    let mut lines = exercise_lines(&e.exercise);
                    if let Some(card) = e.exercise.conjugation() {
                        for (n, slot) in card.slots.iter().enumerate() {
                            lines.push(Line::styled(
                                format!("{}. {}", n + 1, slot.cue()),
                                direction_style(),
                            ));
                        }
                    }
                    if e.exercise.choices.is_empty() {
                        if following {
                            focus = Some((
                                response.len(),
                                format!("> {}▏", &self.input[..self.cursor]),
                            ));
                        }
                        response.push(Line::from(vec![
                            Span::styled("> ", direction_style()),
                            Span::raw(self.input_line()),
                        ]));
                    } else {
                        for (n, choice) in e.exercise.choices.iter().enumerate() {
                            let selected = self.input == *choice;
                            if following && selected {
                                focus = Some((response.len(), String::new()));
                            }
                            let marker = if selected { "›" } else { " " };
                            let style = if selected {
                                Style::new().fg(Color::Black).bg(color).bold()
                            } else {
                                Style::new()
                            };
                            response
                                .push(Line::styled(format!("{marker} {}. {choice}", n + 1), style));
                        }
                    }
                    if let Some(a) = &self.attempt {
                        response.push(Line::default());
                        if following {
                            focus = Some((response.len(), String::new()));
                        }
                        response.push(Line::styled(
                            match (a.action, a.right) {
                                (ReviewAction::GiveUp, _) => "Gave up",
                                (_, true) => "Correct",
                                (_, false) => "Incorrect",
                            },
                            if a.right {
                                Style::new().green()
                            } else {
                                Style::new().red()
                            },
                        ));
                        if let Some(card) = e.exercise.conjugation() {
                            if !card.requires_sentence()
                                && !a.right
                                && let Some(slot) = card.slots.first()
                            {
                                response.push(Line::styled(
                                    format!("Accepted: {}", slot.answers.join(" / ")),
                                    Style::new().yellow(),
                                ));
                            }
                            if let Some(sentence) = &card.sentence {
                                response.push(Line::from(sentence.as_str()));
                            }
                        } else if !e.exercise.choices.is_empty() {
                            let accepted = e
                                .exercise
                                .choices
                                .iter()
                                .filter(|option| e.exercise.accepts(option))
                                .cloned()
                                .collect::<Vec<_>>();
                            response.push(Line::from(accepted.join(" · ")));
                        } else {
                            response.push(Line::from(e.exercise.answers.join(" · ")));
                        }
                        if let Some(v) = &a.verdict {
                            response.push(Line::from(v.as_str()));
                        }
                        response.push(Line::from(format!(
                            "Next review in {} · {} correct / {} incorrect",
                            wait_label(e.review.due.saturating_sub(now())),
                            e.review.correct,
                            e.review.incorrect
                        )));
                    }
                    (title, lines)
                } else {
                    let mut lines = vec![Line::from(if self.vocabulary_job.is_some() {
                        "Preparing vocabulary for upcoming exercises."
                    } else if self.sense_job.is_some() {
                        "Preparing contextual meaning cards."
                    } else {
                        "No cards due."
                    })];
                    if let Some(due) = course
                        .active
                        .iter()
                        .map(|e| e.review.due)
                        .filter(|&due| due > now())
                        .min()
                    {
                        lines.push(Line::from(format!(
                            "Next review in {}",
                            wait_label(due.saturating_sub(now()))
                        )));
                    }
                    ("Review", lines)
                }
            }
            Screen::Writing => {
                color = if self.reading.is_some() {
                    card::READING
                } else {
                    card::WRITING
                };
                let mut lines = Vec::new();
                if let Some(step) = self.trip_step {
                    lines.push(Line::styled(
                        format!(
                            "Trip journal · {} of {}",
                            step + 1,
                            crate::course::trip::scenes().len()
                        ),
                        direction_style(),
                    ));
                    let scene = &crate::course::trip::scenes()[step];
                    lines.push(Line::from(scene.description.as_str()));
                    lines.push(Line::default());
                    lines.push(Line::styled(scene.question.as_str(), Style::new().bold()));
                } else {
                    lines.push(Line::styled(self.prompt.as_str(), Style::new().bold()));
                }
                lines.push(Line::default());
                if let Some(r) = &self.reading {
                    lines.push(Line::from(r.passage.as_str()));
                    lines.push(Line::default());
                    lines.push(Line::styled(
                        format!(
                            "Question {} of {} · Answer in Spanish",
                            self.question + 1,
                            r.questions.len()
                        ),
                        direction_style(),
                    ));
                    lines.push(Line::styled(
                        r.questions[self.question].as_str(),
                        Style::new().bold(),
                    ));
                    lines.push(Line::default());
                }
                if course.needed() > 0 {
                    lines.push(Line::from(format!(
                        "Your learning set needs {} more card(s).",
                        course.needed()
                    )));
                    lines.push(Line::default());
                }
                response.push(Line::styled("Your response", direction_style()));
                if following {
                    let before = &self.input[..self.cursor];
                    focus = Some((
                        response.len() + before.bytes().filter(|&b| b == b'\n').count(),
                        format!("{}▏", before.rsplit('\n').next().unwrap_or("")),
                    ));
                }
                response.extend(
                    self.input_line()
                        .split('\n')
                        .map(|s| Line::from(s.to_owned())),
                );
                (
                    if self.reading.is_some() {
                        "Reading comprehension"
                    } else {
                        "Writing"
                    },
                    lines,
                )
            }
            Screen::CardFeedback {
                kind, card, reply, ..
            } => {
                let dispute = *kind == CardInquiry::Dispute;
                color = card::exercise_color(card);
                let lines = clarification_card_lines(card, dispute);
                response.push(Line::styled(
                    if dispute {
                        "What should change on this card, and why?"
                    } else {
                        "Your question"
                    },
                    direction_style(),
                ));
                if following {
                    let before = &self.input[..self.cursor];
                    focus = Some((
                        response.len() + before.bytes().filter(|&b| b == b'\n').count(),
                        format!("{}▏", before.rsplit('\n').next().unwrap_or("")),
                    ));
                }
                response.extend(
                    self.input_line()
                        .split('\n')
                        .map(|s| Line::from(s.to_owned())),
                );
                if let Some(result) = reply {
                    response.push(Line::default());
                    if dispute {
                        if following {
                            focus = Some((response.len(), String::new()));
                        }
                        response.push(Line::styled(
                            match &result.proposal {
                                Proposal::Keep => "Card kept",
                                Proposal::Retire => "Card retired",
                                Proposal::Correct(_) => "Card revised",
                            },
                            direction_style(),
                        ));
                    }
                    response.extend(result.explanation.lines().map(Line::from));
                    match &result.proposal {
                        Proposal::Retire if !dispute => {
                            response.push(Line::styled(
                                "Suggested change: retire this card from review.",
                                direction_style(),
                            ));
                        }
                        Proposal::Correct(card) => {
                            response.push(Line::default());
                            response.push(Line::styled(
                                if dispute {
                                    "Revised card"
                                } else {
                                    "Suggested correction"
                                },
                                direction_style(),
                            ));
                            response.extend(clarification_card_lines(card, true));
                        }
                        _ => {}
                    }
                }
                (kind.title(), lines)
            }
            Screen::Feedback => {
                color = card::WRITING;
                let s = course.writing.last().unwrap();
                let mut lines = Vec::new();
                for (heading, body) in [
                    ("Your writing", &s.original),
                    ("Corrected", &s.corrected),
                    ("Feedback", &s.feedback),
                ] {
                    lines.push(Line::styled(heading, direction_style()));
                    lines.extend(body.lines().map(Line::from));
                    lines.push(Line::default());
                }
                if let Some(r) = &s.reading {
                    lines.push(Line::styled(r.title.as_str(), Style::new().bold()));
                    lines.push(Line::from(r.passage.as_str()));
                    for ((q, a), f) in r.questions.iter().zip(&r.answers).zip(&r.feedback) {
                        lines.push(Line::default());
                        lines.push(Line::styled(q.as_str(), Style::new().bold()));
                        lines.push(Line::from(a.as_str()));
                        lines.push(Line::from(f.as_str()));
                    }
                    lines.push(Line::default());
                }
                for m in &s.mistakes {
                    lines.push(Line::from(format!("{} → {}", m.excerpt, m.correction)));
                    lines.push(Line::from(m.explanation.as_str()));
                    lines.push(Line::styled(
                        format!("{} practice exercises", m.exercises().count()),
                        direction_style(),
                    ));
                    for (i, e) in m.exercises().enumerate() {
                        let mut preview = exercise_lines(e);
                        if let Some(first) = preview.first_mut() {
                            first.spans.insert(
                                0,
                                Span::raw(format!("#{} · {}. ", course.card_id(e), i + 1)),
                            );
                        }
                        lines.extend(preview);
                    }
                    lines.push(Line::default());
                }
                for v in &s.vocabulary {
                    lines.push(Line::from(format!(
                        "#{} · Topic vocabulary: {}",
                        course.card_id(v),
                        v.prompt
                    )));
                }
                ("Writing feedback", lines)
            }
        };
        if matches!(self.screen, Screen::Feedback) && course.corrections_remaining() > 0 {
            lines.insert(
                0,
                Line::styled(
                    format!(
                        "Before the next writing prompt · {} correction cards remaining",
                        course.corrections_remaining()
                    ),
                    direction_style(),
                ),
            );
        }
        if let Some(message) = &self.debug_error {
            lines.insert(
                0,
                Line::styled(message.as_str(), Style::new().fg(Color::Rgb(110, 64, 10))),
            );
        }
        if !self.error.is_empty() {
            lines.insert(
                0,
                Line::styled(
                    self.error.as_str(),
                    Style::new().fg(Color::Rgb(137, 34, 44)),
                ),
            );
        }
        let title = match (&self.screen, self.current) {
            (Screen::CardFeedback { id, .. }, _) => format!("#{id} · {title}"),
            (Screen::Review | Screen::Explanation { .. }, Some(i)) => {
                format!("#{} · {title}", course.card_id(&course.active[i].exercise))
            }
            _ => title.to_owned(),
        };
        // Use dark ink on the pastel face. Emphasis still distinguishes the exercise from its directions.
        for line in &mut lines {
            if line.style.fg == Some(Color::Cyan) {
                line.style.fg = Some(Color::Rgb(64, 62, 83));
            }
        }
        while lines.last().is_some_and(|line| line.width() == 0) {
            lines.pop();
        }
        lines.insert(0, Line::default());
        lines.insert(0, Line::from(title));
        card::CardView {
            face: lines,
            response,
            color,
            focus,
        }
        .draw(frame, body, &mut self.scroll);
    }
}

pub fn run(terminal: &mut DefaultTerminal, store: Store) -> Result<()> {
    let mut app = Study {
        missing_cues: store.course.missing_sentence_cues(),
        cue_job: None,
        cue_error: None,
        store,
        vocabulary_job: None,
        vocabulary_error: None,
        sense_job: None,
        sense_error: None,
        screen: Screen::Review,
        debug_action: None,
        debug_error: None,
        current: None,
        bar: shortcuts::ShortcutBar::default(),
        badges: badges::Badges::default(),
        attempt: None,
        input: String::new(),
        cursor: 0,
        digraph: Digraph::Inactive,
        prompt: String::new(),
        trip_step: None,
        reading: None,
        question: 0,
        pending: None,
        expansion: None,
        expansion_error: None,
        error: String::new(),
        scroll: 0,
        follow_cursor: false,
    };
    #[cfg(unix)]
    let mut debug = crate::debug::Server::open()
        .map_err(|e| {
            app.debug_error = Some(format!("Debug socket unavailable · {e:#}"));
        })
        .ok();
    app.next()?;
    app.expand_saved();
    loop {
        app.poll_vocabulary()?;
        app.poll_senses()?;
        app.poll_sentence_cues()?;
        app.poll_expansion()?;
        app.poll_reply()?;
        if matches!(app.screen, Screen::Review)
            && app.current.is_none()
            && app.store.course.trip_requested
            && app.store.course.corrections_remaining() == 0
        {
            app.write(PromptRequest::Automatic)?;
        }
        if matches!(app.screen, Screen::Review) && app.current.is_none() {
            app.current = app.store.next_review(now())?;
            if app.current.is_none()
                && app.sense_job.is_none()
                && app.sense_error.is_none()
                && app.vocabulary_job.is_none()
            {
                let known = app.store.course.word_list();
                app.sense_job = Some(Pending::start(
                    "Finding a new Mexican Spanish word",
                    move |cancel| {
                        tutor::next_common_word(known, cancel)
                            .map(Box::new)
                            .map(SenseBatch::NewWord)
                    },
                ));
            }
        }
        #[cfg(unix)]
        if let Some(server) = debug.as_mut() {
            let action = app.debug_action.take();
            if let Err(error) = server.poll(app.debug_state(), action, || {
                serde_json::json!(app.store.course.correction_diagnostics())
            }) {
                app.debug_error = Some(format!("Debug socket unavailable · {error:#}"));
                debug = None;
            }
        }
        terminal.draw(|f| app.draw(f))?;
        let idle = Duration::from_millis(if app.pending.is_some() { 150 } else { 900 });
        if !event::poll(app.bar.remaining().map_or(idle, |flash| flash.min(idle)))? {
            continue;
        }
        let key = match event::read()? {
            Event::Key(key) => Some(key),
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                app.bar.click(Position::new(mouse.column, mouse.row))
            }
            Event::Mouse(mouse)
                if matches!(
                    mouse.kind,
                    MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
                ) =>
            {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                if !app
                    .badges
                    .scroll(Position::new(mouse.column, mouse.row), down)
                {
                    app.scroll = if down {
                        app.scroll.saturating_add(3)
                    } else {
                        app.scroll.saturating_sub(3)
                    };
                }
                None
            }
            Event::Paste(s) if app.editable() => {
                let multiline = app.multiline();
                let clean: String = s
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .chars()
                    .filter(|c| !c.is_control() || (multiline && *c == '\n'))
                    .collect();
                app.insert(&clean);
                None
            }
            _ => None,
        };
        if let Some(key) = key
            && !app.key(key)?
        {
            terminal.draw(|f| app.draw(f))?;
            if let Some(remaining) = app.bar.remaining() {
                thread::sleep(remaining);
            }
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::widgets::Wrap;

    #[test]
    fn directions_and_exercises_keep_distinct_weights_when_wrapped() {
        for (prompt, instructions, direction, exercise) in [
            ("Elige el tiempo: Yo ____ al mercado.", None, "Elige", "Yo"),
            ("Yo ____ al mercado. Usa el pasado.", None, "Usa", "Yo"),
            (
                "Copia el saludo completo: «Hola Ana». ____",
                None,
                "Copia",
                "«Hola",
            ),
            (
                "Completa la pregunta. «¿Dónde ____ pan?»",
                None,
                "Completa",
                "«¿Dónde",
            ),
            ("No sé ____ hay pan.", Some("Usa una palabra."), "Usa", "No"),
        ] {
            let card = Exercise {
                sense_id: None,
                translation: None,
                english_cue: None,
                reading: None,
                target_verbs: None,
                kind: Kind::Blank,
                instructions: instructions.map(str::to_owned),
                prompt: prompt.into(),
                answers: vec![],
                choices: vec![],
            };
            let lines = exercise_lines(&card);
            let area = Rect::new(0, 0, 12, 12);
            let mut buffer = Buffer::empty(area);
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .render(area, &mut buffer);
            for (word, bold) in [(direction, false), (exercise, true), ("____", true)] {
                let cell = (0..area.height)
                    .find_map(|y| {
                        let row: String =
                            (0..area.width).map(|x| buffer[(x, y)].symbol()).collect();
                        let start = row.find(word)?;
                        Some(&buffer[(row[..start].chars().count() as u16, y)])
                    })
                    .unwrap_or_else(|| panic!("Missing {word} in {prompt}"));
                assert_eq!(
                    cell.modifier.contains(Modifier::BOLD),
                    bold,
                    "{word} in {prompt}"
                );
            }
        }
    }
}
