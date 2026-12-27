mod badges;
mod card;
mod level_up;
mod masthead;
mod puzzle;
mod sentence_diff;
mod shortcuts;
pub mod web;
use crate::{
    course::{Course, Exercise, Kind, ReviewSource, Store, StudyMode},
    digraph::Digraph,
    reading::Reading,
    review::{Points, Review, now, wait_label},
    tutor::{self, CardInquiry, Clarification, DisputeTurn, Proposal, Verdict, WritingJob},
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

fn tr(mx: bool, english: &'static str, spanish: &'static str) -> &'static str {
    if mx { spanish } else { english }
}

macro_rules! ui_format {
    ($mx:expr,$en:literal,$es:literal $(,$arg:expr)* $(,)?) => {
        if $mx { format!($es $(,$arg)*) } else { format!($en $(,$arg)*) }
    };
}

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

fn exercise_lines<'a>(exercise: &'a Exercise, course: &Course) -> Vec<Line<'a>> {
    if exercise.kind == Kind::Meaning {
        return vec![Line::styled(exercise.prompt.as_str(), Style::new().bold())];
    }
    if course.in_mexico()
        && exercise
            .conjugation()
            .is_some_and(|c| c.requires_sentence())
    {
        // Keep the Spanish scaffold while optional directions await translation.
        // Catalog prompts can also contain a subject and English verb glosses.
        let mut lines = exercise
            .reading
            .iter()
            .map(|reading| reading.hint.as_str())
            .chain(exercise.instructions.iter().flat_map(|s| s.trim().lines()))
            .filter_map(|text| course.spanish_direction(text))
            .map(|text| Line::styled(text.to_owned(), direction_style()))
            .collect::<Vec<_>>();
        let mut prompt = exercise.prompt.trim().lines();
        if let Some(sentence) = prompt.next() {
            lines.push(Line::from(sentence).bold());
        }
        for subject in prompt.filter_map(|s| s.strip_prefix("Subject: ")) {
            lines.push(Line::styled(
                format!("Sujeto: {subject}"),
                direction_style(),
            ));
        }
        return lines;
    }
    let mut lines = prompt_lines(exercise, course);
    if let Some(english) = &exercise.english_cue {
        lines.insert(0, Line::styled(english.as_str(), direction_style()));
    }
    if let Some(reading) = &exercise.reading
        && !reading.hint.is_empty()
    {
        lines.insert(
            0,
            Line::styled(course.direction(&reading.hint), direction_style()),
        );
    }
    lines
}

// A choice card may store a second direction in its prompt. The sentence
// containing a blank and the answer options are always exercise content.
fn choice_direction(card: &Exercise) -> bool {
    card.kind == Kind::MultipleChoice && !card.prompt.contains("____")
}

fn prompt_lines<'a>(exercise: &'a Exercise, course: &Course) -> Vec<Line<'a>> {
    let mx = course.in_mexico();
    let parts = match (&exercise.kind, &exercise.instructions) {
        (Kind::MultipleChoice, _) if course.is_route_quiz(exercise) => {
            ("", exercise.prompt.as_str(), "")
        }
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
    let directions = |line: &str| {
        let label = if mx && line == crate::course::trip::GLOSS_INSTRUCTION {
            "Da el significado en inglés de la palabra o expresión subrayada. Si es un verbo, traduce el infinitivo.".to_owned()
        } else if mx && line.starts_with("Subject: ") {
            line.replacen("Subject: ", "Sujeto: ", 1)
        } else {
            course.direction(line)
        };
        Line::styled(label, direction_style())
    };
    let mut lines: Vec<_> = parts.0.trim().lines().map(directions).collect();
    // The stored markers identify the sense and its prerequisites. Only
    // replace the target pair on the displayed meaning card.
    let mut mark_target = exercise.kind == Kind::Sense && !exercise.comprehension_question();
    for line in parts.1.trim().lines() {
        let text = if mark_target
            && let Some((left, after)) = line.split_once('»')
            && let Some((before, target)) = left.rsplit_once('«')
            && !target.is_empty()
        {
            mark_target = false;
            Line::from(vec![before.into(), target.underlined(), after.into()])
        } else if mx && choice_direction(exercise) && !course.is_route_quiz(exercise) {
            Line::from(course.direction(line))
        } else if mx
            && let Some(c) = exercise.conjugation()
            && !c.requires_sentence()
            && let Some(slot) = c.slots.first()
        {
            Line::from(
                line.replace(
                    &format!(" + {} =", slot.form.label()),
                    &format!(" + {} =", slot.form.spanish_label()),
                )
                .replace(
                    &format!("{}(", slot.form.label()),
                    &format!("{}(", slot.form.spanish_label()),
                )
                .replace("(pronoun attached)", "(con el pronombre al final)")
                .replace("(auxiliary)", "(auxiliar)"),
            )
        } else {
            Line::from(line)
        };
        lines.push(text.bold());
    }
    lines.extend(parts.2.trim().lines().map(directions));
    lines
}

fn clarification_card_lines<'a>(
    card: &'a Exercise,
    show_key: bool,
    course: &Course,
) -> Vec<Line<'a>> {
    let mx = course.in_mexico();
    let mut lines = exercise_lines(card, course);
    lines.extend(
        card.choices
            .iter()
            .enumerate()
            .map(|(i, s)| Line::from(format!("{}. {s}", i + 1))),
    );
    if let Some(c) = card.conjugation() {
        for slot in &c.slots {
            let cue = if show_key {
                format!("{} · {}", slot.cue(mx), slot.answers.join(" / "))
            } else {
                slot.cue(mx)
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
        lines.push(Line::from(ui_format!(
            mx,
            "Accepted: {}",
            "Se acepta · {}",
            card.answers.join(" / ")
        )));
    }
    lines
}

fn tutor_reply_lines<'a>(
    result: &'a Clarification,
    dispute: bool,
    course: &Course,
) -> Vec<Line<'a>> {
    let mx = course.in_mexico();
    let mut lines = Vec::new();
    if dispute {
        lines.push(Line::styled(
            match result.proposal {
                Proposal::Keep => tr(mx, "Tutor · Keep this card", "Tutor · Conservar la tarjeta"),
                Proposal::Correct(_) => tr(
                    mx,
                    "Tutor · Revise this card",
                    "Tutor · Corregir la tarjeta",
                ),
                Proposal::Retire => {
                    tr(mx, "Tutor · Retire this card", "Tutor · Retirar la tarjeta")
                }
            },
            direction_style(),
        ));
    }
    lines.extend(result.explanation.lines().map(Line::from));
    match &result.proposal {
        Proposal::Retire if !dispute => lines.push(Line::styled(
            tr(
                mx,
                "Suggested change: retire this card from review.",
                "Se recomienda retirar esta tarjeta del repaso.",
            ),
            direction_style(),
        )),
        Proposal::Correct(card) => {
            lines.push(Line::default());
            lines.push(Line::styled(
                tr(mx, "Suggested correction", "Corrección sugerida"),
                direction_style(),
            ));
            lines.extend(clarification_card_lines(card, true, course));
        }
        _ => {}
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
    LevelUp(usize),
    Puzzle(puzzle::Board),
    Custom {
        previous: Box<Screen>,
        saved_answer: String,
        saved_cursor: usize,
        saved_digraph: Digraph,
        saved_scroll: u16,
    },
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
        history: Vec<DisputeTurn>,
        reply: Option<Box<Clarification>>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReviewAction {
    Submit,
    GiveUp,
}

fn point_label(value: f64) -> String {
    format!("{value:.5}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

fn score_emoji(change: f64, full: bool, bonus: bool) -> Option<&'static str> {
    if change == 0.0 {
        return None;
    }
    let amount = change.abs() as u64;
    Some(if change < 0.0 {
        match amount {
            1..10 => "😬",
            10..40 => "🤕",
            40..160 => "💔",
            _ => "💥",
        }
    } else if bonus {
        "🔥"
    } else if full {
        match amount {
            1..10 => "🚶",
            10..100 => "🚲",
            100..1_000 => "🚗",
            1_000..10_000 => "🏎️",
            _ => "🚀",
        }
    } else {
        match amount {
            1..10 => "💚",
            10..100 => "💗",
            _ => "💪",
        }
    })
}

struct Attempt {
    action: ReviewAction,
    corrections_before: usize,
    before: Review,
    points_before: Points,
    when: u64,
    right: bool,
    diff: Option<sentence_diff::Diff>,
    verdict: Option<String>,
}

impl Attempt {
    fn earned_bonus(&self) -> bool {
        self.right && self.before.was_missed()
    }

    fn disputable(&self) -> bool {
        self.action == ReviewAction::Submit && !self.right && self.verdict.is_none()
    }
}

enum Reply {
    Custom(Vec<Exercise>),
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
    practice_job: Option<Pending<(tutor::adaptive::Request, tutor::adaptive::Batch)>>,
    practice_error: Option<String>,
    directions_job: Option<Pending<Vec<(String, String)>>>,
    directions_error: Option<String>,
    checked_directions: Option<Instant>,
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
    custom_notice: Option<String>,
    score_emoji: Option<&'static str>,
    input: String,
    cursor: usize,
    digraph: Digraph,
    prompt: String,
    trip_step: Option<usize>,
    reading: Option<Reading>,

    pending: Option<Pending<Reply>>,
    expansion: Option<Pending<Expansion>>,
    expansion_error: Option<String>,
    error: String,
    scroll: u16,
    follow_cursor: bool,
}

impl Study {
    fn new(store: Store) -> Self {
        Self {
            missing_cues: store.course.missing_sentence_cues(),
            cue_job: None,
            cue_error: None,
            store,
            vocabulary_job: None,
            vocabulary_error: None,
            practice_job: None,
            practice_error: None,
            directions_job: None,
            directions_error: None,
            checked_directions: None,
            sense_job: None,
            sense_error: None,
            screen: Screen::Review,
            debug_action: None,
            debug_error: None,
            current: None,
            bar: shortcuts::ShortcutBar::default(),
            badges: badges::Badges::default(),
            attempt: None,
            custom_notice: None,
            score_emoji: None,
            input: String::new(),
            cursor: 0,
            digraph: Digraph::Inactive,
            prompt: String::new(),
            trip_step: None,
            reading: None,

            pending: None,
            expansion: None,
            expansion_error: None,
            error: String::new(),
            scroll: 0,
            follow_cursor: false,
        }
    }

    fn begin(&mut self) -> Result<()> {
        if self.store.course.mode == StudyMode::Drills {
            return self.next();
        }
        if let Some(draft) = self.store.course.draft.clone() {
            self.prompt = draft.prompt;
            self.trip_step = draft.trip_step;
            self.reading = draft.reading;
            self.input = draft.original;
            self.cursor = self.input.len();
            self.screen = Screen::Writing;
            self.follow_cursor = true;
            Ok(())
        } else {
            self.next()
        }
    }

    fn tick(&mut self) -> Result<()> {
        if self.store.course.mode == StudyMode::Drills {
            if matches!(self.screen, Screen::Review) && self.current.is_none() {
                self.current = self.store.next_review(now())?;
            }
            return Ok(());
        }
        self.poll_vocabulary()?;
        self.poll_senses()?;
        self.poll_sentence_cues()?;
        self.poll_expansion()?;
        self.poll_reply()?;
        self.poll_practice()?;
        self.poll_directions()?;
        if matches!(self.screen, Screen::Review)
            && self.current.is_none()
            && self.store.course.trip_requested
            && self.store.course.corrections_remaining() == 0
        {
            self.write(PromptRequest::Automatic)?;
        }
        if matches!(self.screen, Screen::Review) && self.current.is_none() {
            self.current = self.store.next_review(now())?;
            if self.current.is_none()
                && self.sense_job.is_none()
                && self.sense_error.is_none()
                && self.vocabulary_job.is_none()
            {
                let known = self.store.course.word_list();
                self.sense_job = Some(Pending::start(
                    "Finding a new Mexican Spanish word",
                    move |cancel| {
                        tutor::next_common_word(known, cancel)
                            .map(Box::new)
                            .map(SenseBatch::NewWord)
                    },
                ));
            }
        }
        Ok(())
    }

    fn save_draft(&mut self) -> Result<()> {
        self.store.course.draft =
            (!self.input.trim().is_empty()).then(|| crate::course::WritingDraft {
                trip_step: self.trip_step,
                prompt: self.prompt.clone(),
                original: self.input.clone(),
                reading: self.reading.clone(),
            });
        self.store.save()
    }

    fn review(&mut self) -> Result<()> {
        self.screen = Screen::Review;
        self.current = self.store.scheduled_review(now())?;
        self.attempt = None;
        self.reset_input();
        Ok(())
    }

    fn next(&mut self) -> Result<()> {
        if self.store.course.mode == StudyMode::Drills {
            self.screen = Screen::Review;
            self.current = self.store.next_review(now())?;
            self.attempt = None;
            self.reset_input();
            return Ok(());
        }
        let reviewed = self.attempt.is_some();
        self.review()?;
        let course = &self.store.course;
        if !course.trip_requested
            && matches!(course.review_source, ReviewSource::Regular)
            && let Some(puzzle) = course.next_puzzle(now(), false)
        {
            self.open_puzzle(&puzzle);
            return Ok(());
        }
        if self.store.course.corrections_remaining() == 0
            && !matches!(
                self.store.course.review_source,
                ReviewSource::CustomPractice | ReviewSource::CustomPrerequisite
            )
            && (self.store.course.trip_requested
                || self.current.is_none()
                || course.automatic_writing_due(reviewed))
        {
            self.write(PromptRequest::Automatic)?;
        }
        Ok(())
    }

    fn reset_input(&mut self) {
        self.custom_notice = None;
        self.score_emoji = None;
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
        let mx = self.store.course.in_mexico();
        use crate::course::trip::{TripTurn, scenes};
        let course = &self.store.course;
        let remaining = course.corrections_remaining();
        if remaining > 0 {
            if request == PromptRequest::Automatic {
                return self.review();
            }
            let activity = if request == PromptRequest::Read {
                tr(mx, "Reading", "La lectura")
            } else {
                tr(mx, "Writing", "Escritura")
            };
            let noun = if remaining == 1 { "card" } else { "cards" };
            self.prompt_notice(ui_format!(mx,"{activity} is waiting for {remaining} correction {noun}. Try each once. Only their prerequisites need correct answers. Your writing is saved.","{activity} · Correcciones pendientes: {remaining}. Intenta cada tarjeta una vez. Solo tienes que acertar los requisitos previos. Tu texto ya se guardó."));
            return Ok(());
        }
        let step = course.trip_step();
        let want_story = request == PromptRequest::Read
            || (request == PromptRequest::Automatic
                && !course.trip_requested
                && course.writing.len() % 3 == 2);
        let story = if want_story {
            match course.next_story() {
                Ok(story) => Some(story),
                Err(missing) if request == PromptRequest::Read => {
                    if let Some(puzzle) = course.next_puzzle(now(), true) {
                        self.open_puzzle(&puzzle);
                    } else if let Some(missing) = missing {
                        let noun = if missing == 1 {
                            tr(mx, "word or form", "palabra o forma verbal")
                        } else {
                            tr(mx, "words or forms", "palabras o formas verbales")
                        };
                        self.prompt_notice(ui_format!(mx,"The closest unread story still has {missing} unfamiliar {noun}. Continue reviewing to unlock it.","Para desbloquear la siguiente lectura, repasa el vocabulario pendiente · {missing} {noun}."));
                    } else {
                        self.prompt_notice(tr(mx,"You've completed all available stories. Keep studying to unlock new ones.","Ya terminaste todas las lecturas disponibles. Sigue practicando para desbloquear más.").into());
                    }
                    return Ok(());
                }
                Err(_) => None,
            }
        } else {
            None
        };
        self.reading = story;

        self.trip_step = None;
        if self.reading.is_none()
            && let Some(step) = step
        {
            let previous = self
                .current
                .filter(|_| matches!(self.screen, Screen::Review | Screen::Explanation { .. }))
                .map(|i| course.card_id(&course.active[i].exercise));
            match self
                .store
                .prepare_trip(step, now(), request == PromptRequest::Write)?
            {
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
                            tr(
                                mx,
                                "Practice this prerequisite to work toward the scene.",
                                "Practica esta tarjeta para desbloquear la escena.",
                            )
                        } else {
                            tr(
                                mx,
                                "Its remaining prerequisites are not ready yet. You can keep reviewing.",
                                "Todavía faltan algunos requisitos. Puedes seguir repasando.",
                            )
                        };
                        self.prompt_notice(ui_format!(mx,"Writing · Trip scene {} needs more vocabulary practice. {reason}","Escritura · Necesitas practicar más vocabulario para la escena {}. {reason}",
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
            self.error = tr(
                mx,
                "Review a vocabulary card to unlock a writing prompt.",
                "Repasa una tarjeta de vocabulario para desbloquear un ejercicio de escritura.",
            )
            .into();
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
        if self.store.course.mode == StudyMode::Drills {
            return;
        }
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

    // Pre-translate saved instructions in Laredo without changing any card
    // identities, answer keys, English translation cues or scheduling.
    fn poll_directions(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.directions_job) {
            match result {
                Ok(translations) => {
                    self.store.course.spanish_directions.extend(translations);
                    self.store.save()?;
                }
                Err(e) => {
                    self.checked_directions = Some(Instant::now());
                    self.directions_error = Some(format!("Card instructions · {e:#}"));
                }
            }
        }
        let course = &self.store.course;
        if course.level() + 1 < crate::course::FRONTERA_LEVEL
            || self.directions_job.is_some()
            || self.checked_directions.is_some_and(|t| {
                t.elapsed()
                    < Duration::from_secs(if self.directions_error.is_some() {
                        60
                    } else {
                        5
                    })
            })
        {
            return Ok(());
        }
        self.checked_directions = Some(Instant::now());
        let mut batch = vec![];
        let current = self.current.and_then(|i| course.active.get(i));
        let mut add = |s: &str| {
            if batch.len() < 32
                && !s.trim().is_empty()
                && s != crate::course::trip::GLOSS_INSTRUCTION
                && course.spanish_direction(s).is_none()
                && !batch.iter().any(|t| t == s)
            {
                batch.push(s.to_owned());
            }
        };
        for card in current
            .into_iter()
            .chain(&course.active)
            .chain(&course.postponed)
            .map(|entry| &entry.exercise)
            .chain(&course.waiting)
        {
            if course.is_route_quiz(card) {
                continue;
            }
            if choice_direction(card) {
                for line in card.prompt.trim().lines() {
                    add(line);
                }
            }
            if let Some(directions) = &card.instructions {
                for line in directions.trim().lines() {
                    add(line);
                }
            } else if matches!(card.kind, Kind::Blank | Kind::MultipleChoice) {
                let (before, _, after) = legacy_prompt_parts(&card.prompt);
                for line in before.trim().lines().chain(after.trim().lines()) {
                    add(line);
                }
            }
            if let Some(reading) = &card.reading {
                add(&reading.hint);
            }
        }
        for mistake in course.writing.iter().rev().flat_map(|s| &s.mistakes) {
            add(&mistake.explanation);
        }
        if !batch.is_empty() {
            self.directions_error = None;
            self.directions_job = Some(Pending::start(
                "Preparing Spanish instructions",
                move |cancel| tutor::translate_directions(batch, cancel),
            ));
        }
        Ok(())
    }

    fn poll_practice(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.practice_job) {
            match result {
                Ok((request, batch)) => {
                    self.store.course.finish_practice(request, batch);
                    self.store.save()?;
                }
                Err(e) => self.practice_error = Some(format!("Personalized practice · {e:#}")),
            }
        }
        if self.practice_job.is_none()
            && self.practice_error.is_none()
            && let Some(request) = self.store.course.practice_request()
        {
            self.practice_job = Some(Pending::start(
                "Preparing personalized practice",
                move |cancel| tutor::adaptive::generate(request, cancel),
            ));
        }
        Ok(())
    }

    fn vocabulary_errors(&self) -> impl Iterator<Item = &str> {
        [
            self.vocabulary_error.as_deref(),
            self.practice_error.as_deref(),
            self.directions_error.as_deref(),
            self.sense_error.as_deref(),
            self.cue_error.as_deref(),
        ]
        .into_iter()
        .flatten()
    }

    fn review_explanation(&self, index: usize) -> Vec<String> {
        let mx = self.store.course.in_mexico();
        let course = &self.store.course;
        let entry = &course.active[index];
        let id = course.card_id(&entry.exercise);
        let review = self.attempt.as_ref().map_or(&entry.review, |a| &a.before);
        if course.mode == StudyMode::Route
            && matches!(course.review_source, ReviewSource::Regular)
            && course.is_route_card(&entry.exercise)
        {
            return vec![course.route_goal(), tr(mx, "Practice the words and sentences, then answer both questions about the passage to finish this stop.", "Practica las palabras y oraciones. Para terminar la parada, contesta bien las dos preguntas de la lectura.").into()];
        }
        let mut lines = vec![match course.review_source {
            ReviewSource::Regular if review.correct == 0 && review.incorrect == 0 => {
                tr(mx,"This card is in your learning set and ready for its first review.","Esta tarjeta está lista para tu primer repaso.").into()
            }
            ReviewSource::Regular => tr(mx,"This card was due for spaced review.","Ya te tocaba repasar esta tarjeta.").into(),
            ReviewSource::ContinuedPractice => tr(mx,"Your active cards were scheduled for later or needed prerequisites. This card was ready to practice now.","Tus tarjetas activas estaban programadas para después o tenían requisitos pendientes. Esta ya estaba lista.").into(),
            ReviewSource::RepeatedCorrection => {
                tr(mx,"This exercise from an earlier writing correction was due for spaced review.","Ya te tocaba repasar esta corrección de un texto anterior.").into()
            }
            ReviewSource::WritingCorrection => {
                tr(mx,"This exercise practices a mistake from your writing before your next prompt.","Este ejercicio te ayuda a corregir un error de tu texto antes de volver a escribir.")
                    .into()
            }
            ReviewSource::CorrectionPrerequisite { correction_id } => ui_format!(mx,"You need to get this card right to unlock writing correction #{correction_id}.","Acierta en esta tarjeta para desbloquear la corrección #{correction_id} de tu texto."
            ),
            ReviewSource::AdaptivePractice => tr(mx,"This practice draws on your writing, past reviews and upcoming trip scenes.","Esta práctica se basa en tus textos, tus repasos y las próximas escenas del viaje.").into(),
            ReviewSource::AdaptivePrerequisite => tr(mx,"This word or verb form unlocks personalized practice.","Esta palabra o forma verbal desbloquea tu práctica personalizada.").into(),
            ReviewSource::CustomPractice => tr(mx,"You requested practice on this topic. Future reviews follow the usual schedule.","Pediste practicar este tema. Los siguientes repasos se programarán como siempre.").into(),
            ReviewSource::CustomPrerequisite => tr(mx,"This card teaches a prerequisite for your custom practice.","Esta tarjeta te prepara para la práctica que pediste.").into(),
            ReviewSource::ScenePrerequisite => {
                tr(mx,"This card practices vocabulary or a verb form needed for your next trip scene.","Aquí practicas vocabulario o una forma verbal que necesitas para la siguiente escena del viaje.")
                    .into()
            }
        }];
        lines.push(String::new());
        lines.push(ui_format!(mx,"The next correct answer on this card earns {} km. A miss resets this card to 1 km and keeps the distance already earned.","Tu próximo acierto en esta tarjeta vale {} km. Si fallas, la tarjeta vuelve a valer 1 km y conservas la distancia recorrida.",
            entry.review.next_km()
        ));
        let damage = course.points.next_miss_damage(&entry.review);
        lines.push(String::new());
        lines.push(ui_format!(
            mx,
            "Health · {} points. The next miss on this card costs {damage} points.",
            "Salud · {} puntos. Si fallas esta tarjeta, perderás {damage} puntos.",
            point_label(course.points.balance())
        ));
        let gain = course.points.next_correct_gain(&entry.review);
        let bonus = if entry.review.was_missed() {
            tr(mx, " (5× bonus)", " (bono de 5×)")
        } else {
            ""
        };
        let healing = if gain == 0.0 {
            tr(
                mx,
                "Health is full. Extra health cannot be saved.",
                "Tu salud está al máximo. No puedes guardar puntos de salud adicionales.",
            )
            .into()
        } else {
            ui_format!(
                mx,
                "A correct answer earns {} health points{bonus}.",
                "Si aciertas, ganas {} puntos de salud{bonus}.",
                point_label(gain)
            )
        };
        lines.push(ui_format!(
            mx,
            "Correct in a row across all cards · {}. {healing}",
            "Racha de aciertos en todas las tarjetas · {}. {healing}",
            course.points.correct_run
        ));
        lines.push(tr(mx,"Each correct answer grows the base reward by 20%, starting at 1.2 points. A miss resets the run. The first correct answer on a missed card earns 5×.","Cada acierto aumenta el premio base un 20%, a partir de 1.2 puntos. Un error termina la racha. El primer acierto en una tarjeta que fallaste vale cinco veces más.").into());
        lines.push(ui_format!(
            mx,
            "Consecutive misses · {} overall · {} on this card.",
            "Errores seguidos · {} en total · {} en esta tarjeta.",
            course.points.miss_run,
            entry.review.miss_run()
        ));
        lines.push(ui_format!(mx,"Wrong answers and giving up cost {} points to start. Each prior miss in either streak doubles the cost. Both doublings count. A correct answer clears the overall streak and this card’s streak.","Equivocarte o rendirte cuesta {} puntos al principio. Cada error previo de cualquiera de las dos rachas duplica el costo. Se cuentan ambas. Un acierto termina la racha general y la de esta tarjeta.",
            Points::FIRST_MISS_DAMAGE
        ));
        if damage as f64 >= course.points.balance() {
            lines.push(ui_format!(
                mx,
                "That miss would erase progress since {} and restore full health.",
                "Si fallas, perderás el avance desde {} y recuperarás toda tu salud.",
                level_up::banner(course.level()).0
            ));
        }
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
            lines.push(tr(mx, "From your writing", "De tu texto").into());
            lines.push(format!("{} → {}", mistake.excerpt, mistake.correction));
            lines.push(course.direction(&mistake.explanation));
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
            lines.push(ui_format!(
                mx,
                "{progress}{remaining} correction cards remaining before your next writing prompt.",
                "{progress}{remaining} correcciones pendientes antes de volver a escribir."
            ));
        }
        if remaining == 0
            && course.trip_requested
            && let Some(step) = course.trip_step()
        {
            lines.push(ui_format!(
                mx,
                "Upcoming trip scene {} of {}.",
                "Próxima escena del viaje · {} de {}.",
                step + 1,
                crate::course::trip::scenes().len()
            ));
        }
        lines
    }

    fn open_custom(&mut self) {
        self.screen = Screen::Custom {
            previous: Box::new(std::mem::replace(&mut self.screen, Screen::Review)),
            saved_answer: std::mem::take(&mut self.input),
            saved_cursor: std::mem::take(&mut self.cursor),
            saved_digraph: std::mem::take(&mut self.digraph),
            saved_scroll: std::mem::take(&mut self.scroll),
        };
        self.error.clear();
        self.follow_cursor = true;
    }

    fn close_custom(&mut self) {
        if let Screen::Custom {
            previous,
            saved_answer,
            saved_cursor,
            saved_digraph,
            saved_scroll,
        } = std::mem::replace(&mut self.screen, Screen::Review)
        {
            self.screen = *previous;
            self.input = saved_answer;
            self.cursor = saved_cursor;
            self.digraph = saved_digraph;
            self.scroll = saved_scroll;
            self.error.clear();
            self.follow_cursor = false;
        }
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
            history: vec![],
            reply: None,
        };
        self.error.clear();
        self.scroll = 0;
    }

    fn close_card_feedback(&mut self) {
        if let Screen::CardFeedback {
            saved_answer,
            saved_cursor,
            saved_digraph,
            ..
        } = std::mem::replace(&mut self.screen, Screen::Review)
        {
            self.input = saved_answer;
            self.cursor = saved_cursor;
            self.digraph = saved_digraph;
            self.error.clear();
            self.scroll = 0;
        }
    }

    fn card_feedback_key(&mut self, key: KeyEvent) -> Result<()> {
        let Screen::CardFeedback {
            kind,
            card,
            reply,
            history,
            ..
        } = &mut self.screen
        else {
            return Ok(());
        };
        let mx = self.store.course.in_mexico();
        let kind = *kind;
        let dispute = kind == CardInquiry::Dispute;
        let accept = |letter| {
            if dispute {
                KeyCode::Enter
            } else {
                KeyCode::Char(letter)
            }
        };
        match (key.code, reply.as_deref().map(|r| &r.proposal)) {
            (KeyCode::F(6), Some(_)) if dispute => {
                history.push(DisputeTurn {
                    learner: std::mem::take(&mut self.input),
                    tutor: reply.take().unwrap(),
                });
                self.cursor = 0;
                self.digraph = Digraph::Inactive;
                self.error.clear();
                self.follow_cursor = true;
            }
            (KeyCode::Esc, None) if !history.is_empty() => {
                let turn = history.pop().unwrap();
                self.input = turn.learner;
                self.cursor = self.input.len();
                self.digraph = Digraph::Inactive;
                *reply = Some(turn.tutor);
                self.error.clear();
                self.follow_cursor = true;
            }
            (KeyCode::Esc, _) => self.close_card_feedback(),
            (KeyCode::Enter, Some(Proposal::Keep)) => {
                if dispute {
                    self.debug_action = Some("card_kept");
                }
                self.close_card_feedback();
            }
            (KeyCode::PageUp, _) => self.scroll = self.scroll.saturating_sub(5),
            (KeyCode::PageDown, _) => self.scroll = self.scroll.saturating_add(5),
            (KeyCode::Enter, None) if !self.input.trim().is_empty() => {
                let card = card.as_ref().clone();
                let feedback = self.input.trim().to_owned();
                let history = history.clone();
                let status = match kind {
                    CardInquiry::Clarify => "Asking Codex…",
                    CardInquiry::Dispute => "Reviewing disputed card…",
                };
                self.background(status, move |stop| {
                    tutor::review_card(kind, card, feedback, history, mx, stop)
                        .map(Box::new)
                        .map(Reply::Clarified)
                });
            }
            (code, Some(Proposal::Correct(card))) if code == accept('a') => {
                let card = card.as_ref().clone();
                self.apply_card_correction(card)?;
            }
            (code, Some(Proposal::Retire)) if code == accept('r') => {
                let index = self.current.unwrap();
                let previous_level = self.store.course.level();
                self.store.course.revise(index, None)?;
                self.debug_action = Some("card_retired");
                self.store.save()?;
                if self.store.course.level() > previous_level {
                    self.current = None;
                    self.attempt = None;
                    self.screen = Screen::LevelUp(previous_level + 1);
                } else {
                    self.next()?;
                }
            }
            (KeyCode::Enter, Some(_)) => self.close_card_feedback(),
            (_, None) => self.edit(key),
            _ => {}
        }
        Ok(())
    }

    fn apply_card_correction(&mut self, card: Exercise) -> Result<()> {
        let index = self.current.unwrap();
        if let Err(error) = self.store.course.revise(index, Some(card)) {
            self.error = if self.store.course.in_mexico() {
                "No se pudo aplicar la corrección. Ya existe otra tarjeta con ese contenido.".into()
            } else {
                error.to_string()
            };
            return Ok(());
        }
        self.store.save()?;
        self.debug_action = Some("card_revised");
        self.close_card_feedback();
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
        let mx = self.store.course.in_mexico();
        let Some(result) = Pending::poll(&mut self.pending) else {
            return Ok(());
        };
        match result {
            Err(e) => {
                self.error = if mx {
                    "No se pudo completar la solicitud. Conservamos tu respuesta. Vuelve a intentarlo.".into()
                } else {
                    format!("{e:#}")
                };
                self.scroll = 0;
                self.follow_cursor = false;
            }
            Ok(Reply::Custom(cards)) => {
                let count = self.store.course.queue_custom(cards);
                self.store.save()?;
                self.close_custom();
                if matches!(self.screen, Screen::Review)
                    && self.input.is_empty()
                    && self.attempt.is_none()
                {
                    self.review()?;
                }
                self.custom_notice = Some(if count == 0 {
                    tr(
                        mx,
                        "No new cards to schedule for this request.",
                        "No hay tarjetas nuevas para esta solicitud.",
                    )
                    .into()
                } else {
                    let noun = if count == 1 { "card" } else { "cards" };
                    ui_format!(
                        mx,
                        "Custom practice · {count} {noun} prioritized",
                        "Práctica personalizada · Tarjetas con prioridad: {count}"
                    )
                });
                self.debug_action = Some("custom_practice_queued");
            }
            Ok(Reply::Clarified(result)) => {
                if let Screen::CardFeedback { reply, kind, .. } = &mut self.screen {
                    // Keep the original review intact throughout the discussion.
                    *reply = Some(result);
                    self.scroll = 0;
                    self.follow_cursor = *kind == CardInquiry::Dispute;
                }
            }
            Ok(Reply::Graded(s)) => {
                self.store.course.finish_writing(*s);
                self.practice_error = None;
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
                    self.store.course.points = attempt.points_before;
                    attempt.right = true;
                    let previous_level = self.store.course.level();
                    self.store.course.replace_disputed_miss(
                        self.current.unwrap(),
                        &self.input,
                        attempt.when,
                    );
                    self.store.save()?;
                    self.show_result(previous_level);
                }
            }
        }
        Ok(())
    }

    fn restart(&mut self) -> Result<()> {
        self.store.save()?;
        // Drop outstanding work from the discarded part of the trip.
        self.directions_job = None;
        self.checked_directions = None;
        self.directions_error = None;
        self.practice_job = None;
        self.practice_error = None;
        self.vocabulary_job = None;
        self.sense_job = None;
        self.cue_job = None;
        self.expansion = None;
        self.vocabulary_error = None;
        self.sense_error = None;
        self.cue_error = None;
        self.expansion_error = None;
        self.missing_cues = self.store.course.missing_sentence_cues();
        self.reading = None;
        self.prompt.clear();
        self.trip_step = None;

        self.custom_notice = None;
        self.bar = shortcuts::ShortcutBar::default();
        self.badges = badges::Badges::default();
        self.next()?;
        self.debug_action = Some("course_restarted");
        self.score_emoji = Some("🔄");
        let city = level_up::banner(self.store.course.level()).0;
        self.prompt_notice(if self.store.course.in_mexico() {
            format!("Se te acabó la salud. Regresas a {city} con el 100% de salud.")
        } else {
            format!("Health reached zero. Back in {city} with 100% health.")
        });
        Ok(())
    }

    fn answer(&mut self, action: ReviewAction) -> Result<()> {
        let Some(i) = self.current else { return Ok(()) };
        if self.attempt.is_some() {
            return Ok(());
        }
        let before = self.store.course.active[i].review.clone();
        let points_before = self.store.course.points;
        let previous_level = self.store.course.level();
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
        if self.store.course.points.depleted() {
            return self.restart();
        }
        self.store.save()?;
        self.follow_cursor = true;
        let diff = if !right && action == ReviewAction::Submit {
            sentence_diff::Diff::new(&self.store.course.active[i].exercise, &self.input)
        } else {
            None
        };
        self.attempt = Some(Attempt {
            diff,
            action,
            corrections_before,
            before,
            points_before,
            when,
            right,
            verdict: None,
        });
        self.show_result(previous_level);
        Ok(())
    }

    fn show_result(&mut self, previous_level: usize) {
        let course = &self.store.course;
        let attempt = self.attempt.as_ref().expect("graded answer");
        // Use the award even at full health or when the level resets the balance.
        let change = if attempt.right {
            attempt.points_before.streak_reward(&attempt.before)
        } else {
            -(attempt.points_before.next_miss_damage(&attempt.before) as f64)
        };
        self.score_emoji = score_emoji(
            change,
            course.points.health_percent() == 100.0,
            attempt.earned_bonus(),
        );
        if course.level() > previous_level {
            // One answer can cross both Laredo and Frontera.
            self.screen = Screen::LevelUp(previous_level + 1);
            // Discard the previous card's shortcut flash and mouse targets.
            self.bar = shortcuts::ShortcutBar::default();
            self.badges = badges::Badges::default();
        }
    }

    fn key(&mut self, key: KeyEvent) -> Result<bool> {
        let mx = self.store.course.in_mexico();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.kind == KeyEventKind::Release {
            return Ok(true);
        }
        if key.code == KeyCode::Char('c') && ctrl {
            if matches!(self.screen, Screen::Writing) {
                self.save_draft()?;
            }
            return Ok(false);
        }
        if let Screen::LevelUp(level) = self.screen {
            if key.code == KeyCode::Enter && key.kind == KeyEventKind::Press {
                if level < self.store.course.level() {
                    self.screen = Screen::LevelUp(level + 1);
                } else {
                    self.next()?;
                }
            }
            return Ok(true);
        }
        if self.store.course.mode == StudyMode::Drills
            && (matches!(key.code, KeyCode::F(1..=6 | 8))
                || (key.code == KeyCode::Char('d') && self.attempt.is_some()))
        {
            return Ok(true);
        }
        self.flash_shortcut(key);
        if matches!(self.screen, Screen::Puzzle(_)) {
            self.puzzle_key(key)?;
            return Ok(true);
        }
        if let Some(pending) = &self.pending {
            if key.code == KeyCode::Esc {
                let _ = pending.cancel.send(());
                if matches!(self.screen, Screen::Custom { .. }) {
                    self.pending = None;
                    self.follow_cursor = true;
                    return Ok(true);
                }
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
        if key.code == KeyCode::F(8)
            && matches!(
                self.screen,
                Screen::Review | Screen::Feedback | Screen::Writing
            )
        {
            self.open_custom();
            return Ok(true);
        }
        if matches!(self.screen, Screen::Custom { .. }) {
            match key.code {
                KeyCode::Esc => self.close_custom(),
                KeyCode::Enter if self.input.trim().is_empty() => {
                    self.error = tr(
                        mx,
                        "Describe a situation, theme, or grammar question first.",
                        "Primero describe una situación, un tema o una duda de gramática.",
                    )
                    .into();
                }
                KeyCode::Enter => {
                    let request = self.input.trim().to_owned();
                    self.background("Preparing custom practice…", move |cancel| {
                        tutor::custom_practice(request, mx, cancel).map(Reply::Custom)
                    });
                }
                KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
                KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
                _ => self.edit(key),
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
            KeyCode::F(7)
                if matches!(self.screen, Screen::Review)
                    && (self.current.is_some() || self.vocabulary_errors().next().is_some()) =>
            {
                self.screen = Screen::Explanation {
                    lines: self
                        .current
                        .map(|i| self.review_explanation(i))
                        .unwrap_or_default(),
                    review_scroll: std::mem::take(&mut self.scroll),
                };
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
            KeyCode::F(5) if self.vocabulary_errors().next().is_some() => {
                self.practice_error = None;
                self.directions_error = None;
                self.checked_directions = None;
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
                    if matches!(self.screen, Screen::Writing) {
                        self.store.course.draft = None;
                        self.store.course.trip_requested = false;
                        self.store.save()?;
                    }
                    self.reset_input();
                    self.attempt = None;
                    self.current = self.store.next_review(now())?;
                    self.screen = Screen::Review;
                }
            },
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
                    tutor::dispute(exercise, answer, mx, stop).map(Reply::Disputed)
                });
            }
            KeyCode::Enter
                if matches!(self.screen, Screen::Writing) && !self.input.trim().is_empty() =>
            {
                self.save_draft()?;
                let original = self.input.clone();
                let job = WritingJob::new(
                    &self.store.course,
                    self.prompt.clone(),
                    original,
                    self.reading.clone(),
                    self.trip_step,
                );
                self.background("Reviewing your writing…", move |stop| {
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
                | Screen::Custom { .. }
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
                Screen::Writing | Screen::Custom { .. } | Screen::CardFeedback { reply: None, .. }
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
            KeyCode::Char('n') if key.modifiers == KeyModifiers::CONTROL && self.multiline() => {
                self.insert("\n")
            }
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
            Screen::Puzzle(_) => "reading_puzzle",
            Screen::Custom { .. } => "custom_practice",
            Screen::LevelUp(_) => "level_up",
            Screen::Explanation { .. } => "explanation",
            Screen::Writing if self.reading.is_some() => "story_writing",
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
        let card = if let Screen::Puzzle(board) = &self.screen {
            Some(board.debug_state())
        } else {
            card
        };
        let attempt = self.attempt.as_ref().filter(|_| card.is_some()).map(|a| {
            let submitted = match &self.screen {
                Screen::CardFeedback { saved_answer, .. } => saved_answer,
                _ => &self.input,
            };
            json!({"correct":a.right,"submitted":(a.action == ReviewAction::Submit).then_some(submitted),"gave_up":a.action == ReviewAction::GiveUp,"time":a.when})
        });
        let km = course.progress_km();
        json!({"screen":screen,"points":course.points.balance(),"correct_run":course.points.correct_run,"miss_run":course.points.miss_run,"health_percent":course.points.health_percent(),
            "progress":km,"progress_km":km,
            "card":card,"attempt":attempt,"corrections_remaining":course.corrections_remaining(),
            "pending_ids":course.pending_correction_ids(),"active":course.active.len(),
            "waiting":course.waiting.len(),"postponed":course.postponed.len(),"submissions":course.writing.len(),
            "next_scene":course.trip_step().map(|step|step+1),"jobs":{"personalized_practice":self.practice_job.as_ref().map(|j|&j.label),"directions":self.directions_job.as_ref().map(|j|&j.label),"sentence_translations":self.cue_job.as_ref().map(|j| &j.label),
               "vocabulary":self.vocabulary_job.as_ref().map(|j| &j.label),"senses":self.sense_job.as_ref().map(|j| &j.label),
               "tutor":self.pending.as_ref().map(|j| &j.label),"expansion":self.expansion.as_ref().map(|j| &j.label)},
            "errors":[&self.directions_error,&self.vocabulary_error,&self.sense_error,&self.expansion_error,&self.cue_error,&self.practice_error],"message":self.error})
    }

    fn draw(&mut self, frame: &mut Frame) {
        let mx = self.store.course.in_mexico();
        if let Screen::LevelUp(level) = self.screen {
            return level_up::draw(
                frame,
                level,
                self.attempt.as_ref().is_some_and(Attempt::earned_bonus),
            );
        }
        let footer_height = self.draw_shortcuts(frame);
        let [study_area, background, _footer] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(footer_height),
        ])
        .areas(frame.area());
        frame.render_widget(
            Paragraph::new(self.background_status()).style(direction_style()),
            background,
        );
        let course = &self.store.course;
        let content = self.badges.draw(frame, study_area, course.level());
        let banner_height = if course.mode == StudyMode::Route && content.height >= 17 {
            (content.height / 5).min(8)
        } else {
            0
        };
        let [banner_area, heading, score, body] = Layout::vertical([
            Constraint::Length(banner_height),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(content);
        masthead::draw(frame, banner_area, course.level());
        if course.mode == StudyMode::Route {
            let stop = level_up::banner(course.level()).0;
            frame.render_widget(
                Line::from(format!("{stop} · {}", course.route_goal())).bold(),
                heading,
            );
        } else if mx {
            frame.render_widget(
                Line::from(vec!["Españ".green(), "ol de ".white(), "México".red()]).bold(),
                heading,
            );
        } else {
            frame.render_widget(card::heading(), heading);
        }
        let tenths = |value: f64| (value * 10.0).trunc() / 10.0;
        let (health_label, progress_label) = if mx {
            ("Salud", "Avance")
        } else {
            ("Health", "Progress")
        };
        let health = format!(
            "{health_label} {:.1}%",
            tenths(course.points.health_percent())
        );
        let km = course.progress_km();
        frame.render_widget(
            Line::from(vec![
                health.bold(),
                format!(" {} ", self.score_emoji.unwrap_or("·")).into(),
                format!("{progress_label} {km:.1} km").into(),
            ]),
            score,
        );
        let following = std::mem::take(&mut self.follow_cursor);
        let mut scroll = self.scroll;
        self.card_view(body.width, following, false)
            .draw(frame, body, &mut scroll);
        self.scroll = scroll;
    }

    fn background_status(&self) -> String {
        let mx = self.store.course.in_mexico();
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
        let vocabulary_status = self
            .cue_job
            .as_ref()
            .map(|j| j.label.as_str())
            .or_else(|| self.vocabulary_job.as_ref().map(|j| j.label.as_str()))
            .or_else(|| self.sense_job.as_ref().map(|j| j.label.as_str()));
        let background_status = self
            .pending
            .as_ref()
            .map(|job| job.label.as_str())
            .into_iter()
            .chain(vocabulary_status)
            .chain(self.directions_job.as_ref().map(|j| j.label.as_str()))
            .chain(self.practice_job.as_ref().map(|j| j.label.as_str()))
            .chain(expansion_status.as_deref())
            .collect::<Vec<_>>()
            .join(" · ");
        if mx && !background_status.is_empty() {
            if self.pending.is_some() {
                match &self.screen {
                    Screen::Writing => "Revisando tu texto…",
                    Screen::CardFeedback {
                        kind: CardInquiry::Clarify,
                        ..
                    } => "Consultando al tutor…",
                    Screen::CardFeedback { .. } => "Revisando la tarjeta…",
                    Screen::Review => "Revisando tu respuesta…",
                    _ => "Preparando tu práctica…",
                }
            } else if self.expansion_error.is_some() {
                "No se pudieron preparar las correcciones. Presiona F4 para reintentar."
            } else if self.cue_job.is_some() {
                "Traduciendo oraciones…"
            } else if self.vocabulary_job.is_some() {
                "Preparando vocabulario…"
            } else if self.sense_job.is_some() {
                "Preparando significados en contexto…"
            } else if self.practice_job.is_some() {
                "Preparando tu práctica personalizada…"
            } else {
                "Preparando ejercicios…"
            }
            .to_owned()
        } else {
            background_status
        }
    }

    fn card_view(&self, width: u16, following: bool, native_input: bool) -> card::CardView<'_> {
        let course = &self.store.course;
        let mx = course.in_mexico();
        let mut response = Vec::new();
        let mut answer_row = None;
        let mut focus = None;
        let mut color = card::NEUTRAL;
        let (title, mut lines) = match &self.screen {
            Screen::LevelUp(_) => unreachable!("level-up screens have no card"),
            Screen::Puzzle(board) => {
                color = card::READING;
                let (face, grid, row) = board.lines(self.attempt.as_ref(), width, mx);
                response = grid;
                if following {
                    focus = Some((row, String::new()));
                }
                (
                    tr(mx, "Reading comprehension", "Comprensión de lectura"),
                    face,
                )
            }
            Screen::Explanation { lines, .. } => {
                let mut details: Vec<_> = lines
                    .iter()
                    .flat_map(|line| line.split('\n'))
                    .map(Line::from)
                    .collect();
                if !details.is_empty() && self.vocabulary_errors().next().is_some() {
                    details.push(Line::default());
                }
                if mx && self.vocabulary_errors().next().is_some() {
                    details.push(Line::from("No se pudieron preparar los ejercicios. Presiona F5 para volver a intentarlo."));
                } else {
                    details.extend(
                        self.vocabulary_errors()
                            .flat_map(str::lines)
                            .map(|line| Line::from(line.to_owned())),
                    );
                }
                (
                    if self.current.is_some() {
                        tr(mx, "Why this card?", "¿Por qué me salió esta tarjeta?")
                    } else {
                        tr(mx, "Vocabulary preparation", "Preparación de vocabulario")
                    },
                    details,
                )
            }
            Screen::Review => {
                if let Some(i) = self.current {
                    let e = &course.active[i];
                    color = card::exercise_color(&e.exercise);
                    let title = match &e.exercise.kind {
                        Kind::Conjugation(c) if c.requires_sentence() => tr(
                            mx,
                            "Write the complete sentence",
                            "Escribe la oración completa",
                        ),
                        Kind::Conjugation(_) => {
                            tr(mx, "Supply the verb form", "Escribe la forma verbal")
                        }
                        Kind::Translation => tr(
                            mx,
                            "Give the Mexican Spanish word or phrase",
                            "Escribe la palabra o expresión en español de México",
                        ),
                        Kind::Meaning | Kind::Introduction => tr(
                            mx,
                            "Give an English meaning",
                            "Escribe un significado en inglés",
                        ),
                        Kind::Sense if e.exercise.comprehension_question() => {
                            tr(mx, "Choose an answer", "Elige una respuesta")
                        }
                        Kind::Sense => tr(
                            mx,
                            "What does the underlined text mean here? Answer in English",
                            "¿Qué significa aquí el texto subrayado? Contesta en inglés",
                        ),
                        Kind::Blank => tr(mx, "Fill in the blank", "Completa el espacio en blanco"),
                        Kind::MultipleChoice if course.is_route_quiz(&e.exercise) => {
                            color = card::READING;
                            tr(mx, "Reading comprehension", "Comprensión de lectura")
                        }
                        Kind::MultipleChoice => tr(mx, "Choose an answer", "Elige una respuesta"),
                    };
                    let mut lines = exercise_lines(&e.exercise, course);
                    if let Some(card) = e.exercise.conjugation() {
                        for (n, slot) in card.slots.iter().enumerate() {
                            lines.push(Line::styled(
                                format!("{}. {}", n + 1, slot.cue(mx)),
                                direction_style(),
                            ));
                        }
                    }
                    let diff = self
                        .attempt
                        .as_ref()
                        .filter(|a| !a.right)
                        .and_then(|a| a.diff.as_ref());
                    if native_input && e.exercise.choices.is_empty() {
                        answer_row = Some(response.len());
                    }
                    if !native_input {
                        if e.exercise.choices.is_empty() && diff.is_none() {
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
                                response.push(Line::styled(
                                    format!("{marker} {}. {choice}", n + 1),
                                    style,
                                ));
                            }
                        }
                    }
                    if let Some(a) = &self.attempt {
                        if !response.is_empty() {
                            response.push(Line::default());
                        }
                        if following {
                            focus = Some((response.len(), String::new()));
                        }
                        response.push(Line::styled(
                            match (a.action, a.right) {
                                (ReviewAction::GiveUp, _) => tr(mx, "Gave up", "Te rendiste"),
                                (_, true) => tr(mx, "Correct", "Correcto"),
                                (_, false) => tr(mx, "Incorrect", "Incorrecto"),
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
                                    ui_format!(
                                        mx,
                                        "Accepted: {}",
                                        "Se acepta · {}",
                                        slot.answers.join(" / ")
                                    ),
                                    Style::new().yellow(),
                                ));
                            }
                            if let Some(diff) = diff {
                                response.push(diff.typed.clone());
                                if following {
                                    focus = Some((response.len(), diff.correct.to_string()));
                                }
                                response.push(diff.correct.clone());
                            } else if let Some(sentence) = &card.sentence {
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
                        response.push(Line::from(ui_format!(
                            mx,
                            "Next review in {} · {} correct / {} incorrect",
                            "Próximo repaso en {} · {} aciertos / {} errores",
                            wait_label(e.review.due.saturating_sub(now())),
                            e.review.correct,
                            e.review.incorrect
                        )));
                    }
                    (title, lines)
                } else {
                    let mut lines = vec![Line::from(if self.vocabulary_job.is_some() {
                        tr(
                            mx,
                            "Preparing vocabulary for upcoming exercises.",
                            "Preparando el vocabulario de los próximos ejercicios.",
                        )
                    } else if self.sense_job.is_some() {
                        tr(
                            mx,
                            "Preparing contextual meaning cards.",
                            "Preparando tarjetas de significado en contexto.",
                        )
                    } else if course.mode == StudyMode::Route && course.route_complete() {
                        "Terminaste las lecturas del viaje. Aquí podrás repasar cuando te toque."
                    } else {
                        tr(mx, "No cards due.", "No hay tarjetas pendientes.")
                    })];
                    if let Some(due) = course
                        .active
                        .iter()
                        .map(|e| e.review.due)
                        .filter(|&due| due > now())
                        .min()
                    {
                        lines.push(Line::from(ui_format!(
                            mx,
                            "Next review in {}",
                            "Próximo repaso en {}",
                            wait_label(due.saturating_sub(now()))
                        )));
                    }
                    (tr(mx, "Review", "Repaso"), lines)
                }
            }
            Screen::Custom { .. } => {
                color = card::WRITING;
                if following {
                    let before = &self.input[..self.cursor];
                    focus = Some((
                        before.matches('\n').count(),
                        format!("{}▏", before.rsplit('\n').next().unwrap_or("")),
                    ));
                }
                if native_input {
                    answer_row = Some(response.len());
                } else {
                    response.extend(
                        self.input_line()
                            .split('\n')
                            .map(|s| Line::from(s.to_owned())),
                    );
                }
                (
                    tr(mx, "Custom practice", "Práctica personalizada"),
                    vec![
                        Line::from(tr(
                            mx,
                            "What would you like to practice?",
                            "¿Qué te gustaría practicar?",
                        ))
                        .bold(),
                        Line::from(tr(
                            mx,
                            "Describe a situation or ask a grammar question.",
                            "Describe una situación o plantea una duda de gramática.",
                        )),
                        Line::default(),
                        Line::from(tr(
                            mx,
                            "Ordering at a restaurant where the servers are my friends.",
                            "Pedir comida en un restaurante donde los meseros son mis amigos.",
                        )),
                        Line::from(tr(
                            mx,
                            "When should I use para instead of para que?",
                            "¿Cuándo uso «para» y cuándo «para que»?",
                        )),
                        Line::default(),
                        Line::from(tr(
                            mx,
                            "New cards join your reviews after their prerequisites.",
                            "Verás las tarjetas nuevas cuando cumplas sus requisitos.",
                        )),
                    ],
                )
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
                        ui_format!(
                            mx,
                            "Trip journal · {} of {}",
                            "Diario de viaje · {} de {}",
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
                        tr(
                            mx,
                            "Write one response in Spanish that answers these questions",
                            "Contesta estas preguntas en un solo texto en español",
                        ),
                        direction_style(),
                    ));
                    for question in &r.questions {
                        lines.push(Line::styled(question.as_str(), Style::new().bold()));
                    }
                    lines.push(Line::default());
                }
                response.push(Line::styled(
                    tr(mx, "Your response", "Tu respuesta"),
                    direction_style(),
                ));
                if following {
                    let before = &self.input[..self.cursor];
                    focus = Some((
                        response.len() + before.bytes().filter(|&b| b == b'\n').count(),
                        format!("{}▏", before.rsplit('\n').next().unwrap_or("")),
                    ));
                }
                if native_input {
                    answer_row = Some(response.len());
                } else {
                    response.extend(
                        self.input_line()
                            .split('\n')
                            .map(|s| Line::from(s.to_owned())),
                    );
                }
                (
                    if self.reading.is_some() {
                        tr(
                            mx,
                            "Writing · Reading comprehension",
                            "Escritura · Comprensión de lectura",
                        )
                    } else {
                        tr(mx, "Writing", "Escritura")
                    },
                    lines,
                )
            }
            Screen::CardFeedback {
                kind,
                card,
                reply,
                history,
                ..
            } => {
                let dispute = *kind == CardInquiry::Dispute;
                color = card::exercise_color(card);
                let lines = clarification_card_lines(card, dispute, course);
                for turn in history {
                    response.push(Line::styled(tr(mx, "You", "Tú"), direction_style()));
                    response.extend(turn.learner.lines().map(Line::from));
                    response.extend(tutor_reply_lines(&turn.tutor, true, course));
                    response.push(Line::default());
                }
                response.push(Line::styled(
                    if !history.is_empty() {
                        tr(mx, "Your follow-up", "Tu respuesta al tutor")
                    } else if dispute {
                        tr(
                            mx,
                            "What should change on this card, and why?",
                            "¿Qué cambiarías en esta tarjeta y por qué?",
                        )
                    } else {
                        tr(mx, "Your question", "Tu pregunta")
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
                if native_input {
                    answer_row = Some(response.len());
                } else {
                    response.extend(
                        self.input_line()
                            .split('\n')
                            .map(|s| Line::from(s.to_owned())),
                    );
                }
                if let Some(result) = reply {
                    response.push(Line::default());
                    if dispute && following {
                        // Bring the start of the newest reply into view on long threads.
                        let intro = result.explanation.lines().next().unwrap_or_default();
                        focus = Some((response.len() + 1, intro.chars().take(120).collect()));
                    }
                    response.extend(tutor_reply_lines(result, dispute, course));
                }
                (
                    tr(
                        mx,
                        kind.title(),
                        if dispute {
                            "Cuestionar tarjeta"
                        } else {
                            "Aclarar pregunta"
                        },
                    ),
                    lines,
                )
            }
            Screen::Feedback => {
                color = card::WRITING;
                let s = course.writing.last().unwrap();
                let mut lines = Vec::new();
                for (heading, body) in [
                    (tr(mx, "Your writing", "Tu texto"), &s.original),
                    (tr(mx, "Corrected", "Texto corregido"), &s.corrected),
                    (tr(mx, "Feedback", "Comentarios"), &s.feedback),
                ] {
                    lines.push(Line::styled(heading, direction_style()));
                    lines.extend(body.lines().map(Line::from));
                    lines.push(Line::default());
                }
                if let Some(r) = &s.reading {
                    lines.push(Line::styled(r.title.as_str(), Style::new().bold()));
                    lines.push(Line::from(r.passage.as_str()));
                    for (i, (q, f)) in r.questions.iter().zip(&r.feedback).enumerate() {
                        lines.push(Line::default());
                        lines.push(Line::styled(q.as_str(), Style::new().bold()));
                        if let Some(a) = r.answers.get(i) {
                            lines.push(Line::from(a.as_str()));
                        }
                        lines.push(Line::from(f.as_str()));
                    }
                    lines.push(Line::default());
                }
                for m in &s.mistakes {
                    lines.push(Line::from(format!("{} → {}", m.excerpt, m.correction)));
                    lines.push(Line::from(m.explanation.as_str()));
                    lines.push(Line::styled(
                        ui_format!(
                            mx,
                            "{} practice exercises",
                            "{} ejercicios de práctica",
                            m.exercises().count()
                        ),
                        direction_style(),
                    ));
                    for (i, e) in m.exercises().enumerate() {
                        let mut preview = exercise_lines(e, course);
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
                    lines.push(Line::from(ui_format!(
                        mx,
                        "#{} · Topic vocabulary: {}",
                        "#{} · Vocabulario del tema · {}",
                        course.card_id(v),
                        v.prompt
                    )));
                }
                (
                    tr(mx, "Writing feedback", "Comentarios sobre tu texto"),
                    lines,
                )
            }
        };
        if matches!(self.screen, Screen::Feedback) && course.corrections_remaining() > 0 {
            lines.insert(
                0,
                Line::styled(
                    ui_format!(
                        mx,
                        "Try each correction once before writing again · {} remaining",
                        "Intenta cada corrección una vez antes de volver a escribir · Quedan {}",
                        course.corrections_remaining()
                    ),
                    direction_style(),
                ),
            );
        }
        if let Some(message) = &self.custom_notice
            && !matches!(self.screen, Screen::Custom { .. })
        {
            lines.insert(0, Line::styled(message.as_str(), direction_style()));
        }
        if let Some(message) = &self.debug_error {
            lines.insert(
                0,
                Line::styled(
                    if mx {
                        "No se pudo iniciar la depuración."
                    } else {
                        message.as_str()
                    },
                    Style::new().fg(card::DEBUG_NOTICE),
                ),
            );
        }
        if !self.error.is_empty() {
            lines.insert(
                0,
                Line::styled(self.error.as_str(), Style::new().fg(card::ERROR)),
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
                line.style.fg = Some(card::DIRECTION);
            }
        }
        while lines.last().is_some_and(|line| line.width() == 0) {
            lines.pop();
        }
        card::CardView {
            title,
            face: lines,
            response,
            answer_row,
            color,
            focus,
        }
    }
}

pub fn run(terminal: &mut DefaultTerminal, store: Store) -> Result<()> {
    let mut app = Study::new(store);
    #[cfg(unix)]
    let mut debug = crate::debug::Server::open()
        .map_err(|e| {
            app.debug_error = Some(format!("Debug socket unavailable · {e:#}"));
        })
        .ok();
    app.begin()?;
    app.expand_saved();
    loop {
        app.tick()?;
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
    use ratatui::{backend::TestBackend, widgets::Wrap};

    fn score_line(app: &mut Study) -> String {
        let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        // A wide emoji occupies two terminal cells but appears only once.
        let mut line = String::new();
        let mut x = 0;
        while x < 70 {
            let symbol = buffer[(x, 1)].symbol();
            line.push_str(symbol);
            x += Span::raw(symbol).width().max(1) as u16;
        }
        line.trim().to_owned()
    }

    #[test]
    fn route_resumes_drafts_and_offers_tutor_actions_at_the_saved_stop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Study::new(Store::open_mode(&path, &[], &[], &[], StudyMode::Route).unwrap());
        let mut app = open();
        app.store.course.earned_km = 974;
        app.store.course.draft = Some(crate::course::WritingDraft {
            prompt: "Tu viaje".into(),
            original: "Mi borrador".into(),
            trip_step: None,
            reading: None,
        });
        app.store.save().unwrap();
        drop(app);
        let mut app = open();
        app.begin().unwrap();
        assert!(matches!(app.screen, Screen::Writing));
        assert_eq!(app.input, "Mi borrador");
        let press = |app: &mut Study, key| app.key(KeyEvent::new(key, KeyModifiers::NONE)).unwrap();
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.store.course.level(), 3);
        let i = app.current.unwrap();
        assert!(
            app.store
                .course
                .is_route_card(&app.store.course.active[i].exercise)
        );
        for key in [1, 2, 3, 6, 8] {
            assert!(
                app.shortcuts()
                    .iter()
                    .any(|s| s.event.code == KeyCode::F(key) && s.available)
            );
        }
        press(&mut app, KeyCode::F(1));
        assert!(matches!(
            app.screen,
            Screen::CardFeedback {
                kind: CardInquiry::Clarify,
                ..
            }
        ));
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::F(8));
        assert!(matches!(app.screen, Screen::Custom { .. }));
    }

    #[test]
    fn frontera_shows_only_spanish_on_complete_sentence_cards() {
        let mut course = Course::default();
        let prompt = "¿Cómo le ____ el precio de la mudanza a tu amigo si todo ____ en el coche?";
        let answer =
            "¿Cómo le explicas el precio de la mudanza a tu amigo si todo cabe en el coche?";
        let cue = "How do you explain the price of the move to your friend if everything fits in the car?";
        let hint = "Your friend wants to understand the moving company's high bill, even though the car has room for all the belongings.";
        let mut card: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"conjugation", "conjugation":{
                "id":"custom/sentence/mudanza", "sentence":answer,
                "slots":[
                    {"verb":"explicar","form":"present","subject":"tú","answers":["explicas"]},
                    {"verb":"caber","form":"present","subject":"él","answers":["cabe"]}
                ]
            },
            "prompt":prompt, "english_cue":cue, "answers":[],
            "reading":{"keys":[], "hint":hint}
        }))
        .unwrap();
        let lines = |card: &Exercise, course: &Course| {
            exercise_lines(card, course)
                .into_iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
        };
        course.earned_km = 2098;
        assert_eq!(lines(&card, &course), [hint, cue, prompt]);
        course.earned_km = 2099;
        assert_eq!(
            lines(&card, &course),
            [
                "Tu amigo quiere saber por qué la empresa de mudanzas cobra tanto si hay espacio en el coche para todas sus cosas.",
                prompt
            ]
        );
        assert!(card.grade(answer));
        card.reading.as_mut().unwrap().hint = "The move is expensive.".into();
        card.prompt.push_str("\nSubject: tú\nto explain");
        assert_eq!(lines(&card, &course), [prompt, "Sujeto: tú"]);
        course.spanish_directions.insert(
            "The move is expensive.".into(),
            "La mudanza sale cara.".into(),
        );
        assert_eq!(
            lines(&card, &course),
            ["La mudanza sale cara.", prompt, "Sujeto: tú"]
        );
    }

    #[test]
    fn frontera_localizes_both_choice_directions_without_changing_the_key() {
        let mut course = Course::default();
        let mut card: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"multiple_choice",
            "instructions":"Which sentence uses standard Spanish punctuation for an exclamation?",
            "prompt":"Choose the exclamation about the date.",
            "reading":{"keys":[], "hint":"You're surprised at how quickly the year has gone by."},
            "choices":["!Ya es diciembre¡","Ya es diciembre!","¡Ya es diciembre!","¡Ya es diciembre."],
            "answers":["¡Ya es diciembre!"]
        })).unwrap();
        let lines = |card: &Exercise, course: &Course| {
            exercise_lines(card, course)
                .into_iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
        };
        course.earned_km = 2098;
        assert_eq!(
            lines(&card, &course),
            [
                "You're surprised at how quickly the year has gone by.",
                card.instructions.as_ref().unwrap().as_str(),
                card.prompt.as_str()
            ]
        );
        course.earned_km = 2099;
        assert_eq!(
            lines(&card, &course),
            [
                "Te sorprende lo rápido que se ha pasado el año.",
                "¿Qué oración usa correctamente los signos de exclamación en español?",
                "Elige la exclamación que habla de la fecha."
            ]
        );
        assert!(card.grade("¡Ya es diciembre!"));
        card.reading = None;
        card.prompt = "Choose the greeting.".into();
        course
            .spanish_directions
            .insert(card.prompt.clone(), "Elige el saludo.".into());
        assert_eq!(lines(&card, &course)[1], "Elige el saludo.");
        card.prompt = "Hoy ____ al cine.".into();
        course
            .spanish_directions
            .insert(card.prompt.clone(), "Should be ignored".into());
        assert_eq!(lines(&card, &course)[1], "Hoy ____ al cine.");
    }

    #[test]
    fn frontera_switches_the_ui_and_preserves_translation_cues_and_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let mut app = open();
        let render = |app: &mut Study| {
            let mut terminal = Terminal::new(TestBackend::new(110, 34)).unwrap();
            terminal.draw(|frame| app.draw(frame)).unwrap();
            terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        app.store.course.earned_km = 2098;
        app.current = Some(0);
        let before = render(&mut app);
        assert!(
            before.contains("Health")
                && before.contains("Give an English meaning")
                && before.contains("F2 Write")
        );
        app.insert(&app.store.course.active[0].exercise.answers[0].clone());
        app.answer(ReviewAction::Submit).unwrap();
        assert!(matches!(app.screen, Screen::LevelUp(6)));
        let banner = render(&mut app);
        assert!(banner.contains("Nivel 6") && banner.contains("Presiona Enter para continuar"));
        drop(app);
        let mut app = open();
        app.begin().unwrap();
        let after = render(&mut app);
        for label in [
            "Español de México",
            "Salud 100.0%",
            "Avance 2099.0 km",
            "Escribe un significado en inglés",
            "F2 Escribir",
            "F3 Leer",
            "F6 Cuestionar tarjeta",
            "F8 Práctica personalizada",
            "Ctrl+C Salir",
        ] {
            assert!(after.contains(label), "{label}");
        }
        assert!(!after.contains("Health"));
        let i = app.current.unwrap();
        assert!(
            app.review_explanation(i)
                .join(" ")
                .contains("Tu próximo acierto")
        );
        let card:Exercise=serde_json::from_value(serde_json::json!({
            "kind":"blank","prompt":"Hoy ____ al cine.","english_cue":"Today I'm going to the movies.",
            "instructions":"Use the present.","answers":["voy"]
        })).unwrap();
        app.store
            .course
            .spanish_directions
            .insert("Use the present.".into(), "Usa el presente.".into());
        let lines = exercise_lines(&card, &app.store.course)
            .into_iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            lines,
            [
                "Today I'm going to the movies.",
                "Usa el presente.",
                "Hoy ____ al cine."
            ]
        );
        assert!(card.grade("voy"));
        let verb:Exercise=serde_json::from_value(serde_json::json!({
            "kind":"conjugation","prompt":"presentar + yo + present = ____","answers":[],
            "conjugation":{"id":"presentar/present/conjugation/yo","slots":[{"verb":"presentar","form":"present","subject":"yo","answers":["presento"]}]}
        })).unwrap();
        assert_eq!(
            exercise_lines(&verb, &app.store.course)[0].to_string(),
            "presentar + yo + presente = ____"
        );
        assert!(verb.grade("presento"));
        app.open_custom();
        let custom = render(&mut app);
        assert!(
            custom.contains("¿Qué te gustaría practicar?") && custom.contains("Pedir ejercicios")
        );
    }

    #[test]
    fn one_story_response_is_saved_once_and_never_scheduled_as_a_review() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let mut app = open();
        let words = "dos manzanas caminé para comprar una manzana compré o cuántas";
        app.store.course.active[0].exercise =
            Exercise::meaning(words.into(), vec!["test".into()]).unwrap();
        app.store.course.active[0].review.grade(true, 1);
        app.store.save().unwrap();
        app.write(PromptRequest::Read).unwrap();
        assert!(matches!(app.screen, Screen::Writing));
        let mut terminal = Terminal::new(TestBackend::new(110, 32)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let display = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        for question in &app.reading.as_ref().unwrap().questions {
            assert!(display.contains(question));
        }
        let response = "Caminaste dos manzanas y compraste dos.";
        app.insert(response);
        app.save_draft().unwrap();
        drop(app);
        let mut app = open();
        app.begin().unwrap();
        assert!(matches!(app.screen, Screen::Writing));
        assert_eq!(app.input, response);
        app.background("Test grading", |_| anyhow::bail!("Interrupted"));
        app.pending
            .as_mut()
            .unwrap()
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap();
        app.poll_reply().unwrap();
        assert_eq!(app.input, response);
        let mut story = app.reading.clone().unwrap();
        story.feedback = vec!["Correct distance.".into(), "Correct quantity.".into()];
        let submission = crate::course::Submission {
            prompt: story.title.clone(),
            original: app.input.clone(),
            corrected: app.input.clone(),
            feedback: "Correct.".into(),
            follow_up: "¿Qué compraste?".into(),
            reading: Some(story),
            trip_step: None,
            mistakes: vec![],
            vocabulary: vec![],
        };
        app.background("Test grading", move |_| {
            Ok(Reply::Graded(Box::new(submission)))
        });
        app.pending
            .as_mut()
            .unwrap()
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap();
        app.poll_reply().unwrap();
        assert!(matches!(app.screen, Screen::Feedback));
        let context = app.store.course.practice_request().unwrap().context;
        assert_eq!(context["recent_writing"][0]["original"], response);
        assert_eq!(
            context["recent_writing"][0]["reading"]["questions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        drop(app);
        let course = open().store.course;
        assert!(course.draft.is_none());
        assert!(course.next_story().is_err());
        assert_eq!(course.writing.len(), 1);
        assert_eq!(course.trip_step(), Some(0));
        assert_eq!(course.progress_km(), 1.); // Only the first vocabulary card earned distance.
        assert!(course.puzzle_reviews.is_empty());
    }

    #[test]
    fn dispute_followups_keep_prior_proposals_unapplied_until_the_final_decision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let i = app
            .store
            .course
            .active
            .iter()
            .position(|e| e.exercise.prompt == "adquirir")
            .unwrap();
        app.current = Some(i);
        let original = app.store.course.active[i].exercise.clone();
        let mut correction = original.clone();
        correction.answers.push("to get".into());
        let press = |app: &mut Study, code| {
            app.key(KeyEvent::new(code, KeyModifiers::NONE)).unwrap();
        };
        let respond = |app: &mut Study, proposal, explanation: &'static str| {
            app.background("test", move |_| {
                Ok(Reply::Clarified(Box::new(Clarification {
                    explanation: explanation.into(),
                    proposal,
                })))
            });
            app.pending
                .as_mut()
                .unwrap()
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap();
            app.poll_reply().unwrap();
        };

        app.insert("my answer");
        press(&mut app, KeyCode::F(6));
        app.insert("Should these verbs be taught separately?");
        respond(&mut app, Proposal::Retire, "I would retire this card.");
        assert_eq!(app.store.course.active[i].exercise.prompt, "adquirir");
        press(&mut app, KeyCode::F(6));
        assert!(app.editable() && app.input.is_empty());
        app.insert("What about adueñarse de?");
        respond(
            &mut app,
            Proposal::Correct(Box::new(correction.clone())),
            "I would revise the gloss.",
        );
        assert_eq!(
            app.store.course.active[i].exercise.answers,
            original.answers
        );
        press(&mut app, KeyCode::F(6));
        let Screen::CardFeedback { history, .. } = &app.screen else {
            panic!()
        };
        let prior = serde_json::to_value(history).unwrap();
        assert_eq!(prior[0]["tutor"]["proposal"]["action"], "retire");
        assert_eq!(prior[1]["learner"], "What about adueñarse de?");
        assert_eq!(
            prior[1]["tutor"]["explanation"],
            "I would revise the gloss."
        );
        assert_eq!(
            prior[1]["tutor"]["proposal"]["correction"]["prompt"],
            "adquirir"
        );
        app.insert("Why keep them together?");
        respond(&mut app, Proposal::Keep, "The original cue is accurate.");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.input, "my answer");
        assert_eq!(
            app.store.course.active[i].exercise.answers,
            original.answers
        );

        press(&mut app, KeyCode::F(6));
        app.insert("Please reconsider this gloss.");
        respond(
            &mut app,
            Proposal::Correct(Box::new(correction.clone())),
            "Add the gloss.",
        );
        press(&mut app, KeyCode::F(6));
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.input, "Please reconsider this gloss.");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.store.course.active[i].exercise.answers,
            correction.answers
        );
        assert!(app.input.is_empty());
        press(&mut app, KeyCode::F(6));
        app.insert("Is this still useful?");
        respond(&mut app, Proposal::Retire, "Retire it.");
        press(&mut app, KeyCode::Esc);
        assert!(matches!(app.screen, Screen::Review));
        assert_eq!(
            app.store.course.active[i].exercise.answers,
            correction.answers
        );
        drop(app);
        let store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert!(
            store
                .course
                .active
                .iter()
                .any(|e| e.exercise.prompt == "adquirir" && e.exercise.accepts("to get"))
        );
    }

    #[test]
    fn custom_practice_preserves_the_review_and_can_cancel_a_finished_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.current = Some(0);
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.insert("mi respuesta");
        app.key(press(KeyCode::Left)).unwrap();
        let cursor = app.cursor;
        app.key(press(KeyCode::F(8))).unwrap();
        assert!(app.editable() && app.input.is_empty());
        app.key(press(KeyCode::Enter)).unwrap();
        assert!(app.pending.is_none());
        app.insert("para y para que");
        app.key(press(KeyCode::Esc)).unwrap();
        assert!(matches!(app.screen, Screen::Review));
        assert_eq!(app.input, "mi respuesta");
        assert_eq!(app.cursor, cursor);
        assert_eq!(app.current, Some(0));
        assert!(app.attempt.is_none());

        let request = |app: &mut Study| {
            app.background("test", |_| {
                Ok(Reply::Custom(vec![Exercise::new_topic_word(
                    "taquería".into(),
                    vec!["taco shop".into()],
                )?]))
            });
            app.pending
                .as_mut()
                .unwrap()
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap();
        };
        app.key(press(KeyCode::F(8))).unwrap();
        app.insert("Taquerías");
        request(&mut app);
        app.key(press(KeyCode::Esc)).unwrap();
        app.poll_reply().unwrap();
        assert_eq!(app.input, "Taquerías");
        assert!(app.custom_notice.is_none());
        request(&mut app);
        app.poll_reply().unwrap();
        assert_eq!(app.input, "mi respuesta");
        assert_eq!(app.current, Some(0));
        assert!(app.custom_notice.is_some());
        app.next().unwrap();
        assert_eq!(
            app.store.course.active[app.current.unwrap()]
                .exercise
                .prompt,
            "taquería"
        );
    }

    #[test]
    fn sentence_misses_show_two_stacked_sentences_with_inline_highlights() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.store.course.active[0].exercise = serde_json::from_value(serde_json::json!({
            "kind":"conjugation", "conjugation":{
                "id":"context/tener/present",
                "slots":[{"verb":"tener","form":"present","subject":"yo","answers":["tengo"]}],
                "sentence":"Tengo una duda."
            },
            "prompt":"____ una duda.", "english_cue":"I have a question.", "answers":[]
        }))
        .unwrap();
        app.current = Some(0);
        app.insert("Tengo una dude.");
        app.answer(ReviewAction::Submit).unwrap();
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|frame| app.draw(frame)).unwrap();
        let buf = term.backend().buffer();
        let rows: Vec<String> = (0..24)
            .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect())
            .collect();
        let top = rows
            .iter()
            .position(|s| s.contains("Yours    Tengo una dude."))
            .unwrap();
        assert!(rows[top + 1].contains("Correct  Tengo una duda."));
        assert_eq!(rows.iter().filter(|s| s.contains("Tengo una")).count(), 2);
        let x = (rows[top].find("dude.").unwrap() + 3) as u16;
        for (y, letter, color) in [
            (top as u16, "e", sentence_diff::MISTAKE),
            (top as u16 + 1, "a", sentence_diff::CORRECTION),
        ] {
            assert_eq!(buf[(x, y)].symbol(), letter);
            assert_eq!(buf[(x, y)].bg, color);
            assert_eq!(buf[(x - 1, y)].bg, Color::Reset);
            assert_eq!(buf[(x + 1, y)].bg, Color::Reset);
        }
        for (answer, action) in [
            ("Tengo una duda.", ReviewAction::Submit),
            ("", ReviewAction::GiveUp),
        ] {
            app.attempt = None;
            app.reset_input();
            app.insert(answer);
            app.answer(action).unwrap();
            assert!(app.attempt.as_ref().unwrap().diff.is_none());
        }
    }

    #[test]
    fn header_truncates_health_and_shows_earned_distance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.store.course.points = Points::new(995);
        app.store.course.record(0, true, 100);
        app.store.course.record(1, true, 101);
        assert_eq!(score_line(&mut app), "Health 99.7% · Progress 2.0 km");
        assert_eq!(app.store.course.points.balance(), 997.64);
    }

    #[test]
    fn score_emojis_follow_the_gain_or_loss_even_at_full_health() {
        for (before, after, emoji) in [
            (500, 501, "💚"),
            (500, 510, "💗"),
            (500, 600, "💪"),
            (999, 1_000, "🚶"),
            (1_000, 1_010, "🚲"),
            (1_000, 1_100, "🚗"),
            (1_000, 2_000, "🏎️"),
            (1_000, 11_000, "🚀"),
            (1_000, 101_000, "🚀"),
            (1_000, 994, "😬"),
            (994, 982, "🤕"),
            (982, 958, "🤕"),
            (958, 910, "💔"),
            (814, 622, "💥"),
        ] {
            assert_eq!(
                score_emoji(f64::from(after - before), after >= 1000, false),
                Some(emoji)
            );
        }
        assert_eq!(score_emoji(0.0, false, false), None);
        for full in [true, false] {
            assert_eq!(score_emoji(7.2, full, true), Some("🔥"));
            assert_eq!(score_emoji(12_000.0, full, true), Some("🔥"));
        }
    }

    #[test]
    fn ordinary_streak_emoji_boundaries() {
        let mut points = Points::default();
        let mut card = Review::default();
        for n in 1..=55 {
            let gain = points.streak_reward(&card);
            let full = match n {
                1..=12 => "🚶",
                13..=25 => "🚲",
                26..=37 => "🚗",
                38..=50 => "🏎️",
                _ => "🚀",
            };
            let healing = match n {
                1..=12 => "💚",
                13..=25 => "💗",
                _ => "💪",
            };
            assert_eq!(score_emoji(gain, true, false), Some(full));
            assert_eq!(score_emoji(gain, false, false), Some(healing));
            card.grade_with_points(true, 100, &mut points);
        }
    }

    #[test]
    fn missed_card_gets_fire_once_even_when_the_reward_reaches_full_health() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.store.course.record(1, false, 100);
        app.store.course.points = Points::new(994);
        for (i, emoji) in [(0, "💚"), (1, "🔥"), (1, "🚶")] {
            app.current = Some(i);
            app.attempt = None;
            app.reset_input();
            let answer = app.store.course.active[i].exercise.answers[0].clone();
            app.insert(&answer);
            app.answer(ReviewAction::Submit).unwrap();
            assert!(score_line(&mut app).contains(emoji));
        }
        assert_eq!(app.store.course.points.balance(), 1_000.0);
    }

    #[test]
    fn explanation_shows_the_next_miss_and_warns_before_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let explanation = |app: &Study| app.review_explanation(0).join("\n");
        assert!(explanation(&app).contains("costs 12 points"));
        assert!(explanation(&app).contains("0 overall · 0 on this card"));
        assert!(explanation(&app).contains("Health is full"));
        assert!(explanation(&app).contains("earns 1 km"));
        app.store.course.record(0, false, 0);
        assert!(explanation(&app).contains("1 overall · 1 on this card"));
        assert!(explanation(&app).contains("costs 48 points"));
        assert!(
            app.review_explanation(1)
                .join("\n")
                .contains("costs 24 points")
        );
        for i in 1..3 {
            app.store.course.record(0, false, i * 60);
        }
        assert!(explanation(&app).contains("costs 768 points"));
        assert!(explanation(&app).contains("earns 6 health points (5× bonus)"));
        assert!(explanation(&app).contains("erase progress since Knoxville"));
        app.store.course.record(0, true, 420);
        assert!(explanation(&app).contains("earns 1.44 health points"));
        assert!(explanation(&app).contains("earns 2 km"));
        assert!(explanation(&app).contains("costs 12 points"));
        assert!(!explanation(&app).contains("erase progress since Knoxville"));
    }

    #[test]
    fn clearing_starts_with_full_health_and_only_knoxville() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let open = || Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let mut app = open();
        app.store.course.earned_km = 505;
        app.store.course.points = Points::new(1);
        app.store.save().unwrap();
        let mut terminal = Terminal::new(TestBackend::new(90, 24)).unwrap();
        let mut badge_row = |app: &mut Study, y| {
            terminal.draw(|frame| app.draw(frame)).unwrap();
            let buf = terminal.backend().buffer();
            (80..90).map(|x| buf[(x, y)].symbol()).collect::<String>()
        };
        assert_eq!(badge_row(&mut app, 3), "│ US-TCL │");
        assert!(score_line(&mut app).starts_with("Health 0.1% · Progress "));
        drop(app);
        crate::review::clear_progress(&path).unwrap();
        let mut fresh = open();
        assert_eq!(badge_row(&mut fresh, 1), "│ US-TYS │");
        assert_eq!(badge_row(&mut fresh, 3), "          ");
        assert_eq!(score_line(&mut fresh), "Health 100.0% · Progress 0.0 km");
        fresh.store.course.points = Points::new(u64::MAX);
        assert_eq!(badge_row(&mut fresh, 3), "          ");
        assert_eq!(score_line(&mut fresh), "Health 100.0% · Progress 0.0 km");
    }

    #[test]
    fn new_level_replaces_the_card_until_enter_without_grading_twice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.store.course.earned_km = 504;
        app.current = Some(15);
        let answer = app.store.course.active[15].exercise.answers[0].clone();
        app.insert(&answer);
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.key(press(KeyCode::Enter)).unwrap();
        assert!(matches!(app.screen, Screen::LevelUp(2)));
        assert!(!app.editable());
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|frame| app.draw(frame)).unwrap();
        let buf = term.backend().buffer();
        let text = (0..24)
            .flat_map(|y| (0..80).map(move |x| buf[(x, y)].symbol()))
            .collect::<String>();
        assert!(text.contains("|__   __|"));
        assert!(text.contains("Press Enter to Continue"));
        assert!(!text.contains("US-TCL") && !text.contains("Progress"));
        for code in [
            KeyCode::Esc,
            KeyCode::F(2),
            KeyCode::F(7),
            KeyCode::Char('a'),
        ] {
            app.key(press(code)).unwrap();
            assert!(matches!(app.screen, Screen::LevelUp(2)));
        }
        app.key(press(KeyCode::Enter)).unwrap();
        assert!(matches!(app.screen, Screen::Review));
        assert_ne!(app.current, Some(15));
        assert!(app.attempt.is_none() && app.input.is_empty());
        assert_eq!(app.store.course.active[15].review.correct, 1);
        assert_eq!(app.store.course.points.balance(), 1_000.0);
        drop(app);
        let mut reopened = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        reopened.next().unwrap();
        assert_eq!(reopened.store.course.level(), 2);
        assert!(matches!(reopened.screen, Screen::Review));
    }

    #[test]
    fn one_answer_can_unlock_both_laredo_and_frontera() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.store.course.record(0, true, 100);
        app.store.course.earned_km = 2097;
        app.current = Some(0);
        let answer = app.store.course.active[0].exercise.answers[0].clone();
        app.insert(&answer);
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        app.key(enter).unwrap();
        assert!(matches!(app.screen, Screen::LevelUp(5)));
        app.key(enter).unwrap();
        assert!(matches!(app.screen, Screen::LevelUp(6)));
        app.key(enter).unwrap();
        assert!(matches!(app.screen, Screen::Review));
        assert_eq!(app.store.course.earned_km, 2099);
        assert_eq!(app.store.course.active[0].review.correct, 2);
    }

    #[test]
    fn accepted_dispute_replaces_the_penalty_with_the_correct_streak_bonus() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        assert_eq!(score_line(&mut app), "Health 100.0% · Progress 0.0 km");
        app.current = Some(0);
        app.store.course.record(0, true, 100);
        app.insert("another valid meaning");
        app.answer(ReviewAction::Submit).unwrap();
        assert_eq!(score_line(&mut app), "Health 98.8% 🤕 Progress 1.0 km");
        app.background("Dispute", |_| {
            Ok(Reply::Disputed(Verdict {
                accepted: true,
                explanation: String::new(),
            }))
        });
        app.pending
            .as_mut()
            .unwrap()
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap();
        app.poll_reply().unwrap();
        assert_eq!(score_line(&mut app), "Health 100.0% 🚶 Progress 3.0 km");
        app.next().unwrap();
        assert_eq!(score_line(&mut app), "Health 100.0% · Progress 3.0 km");
        drop(app);
        let store = Store::open_at(&path, &[], &[], &[]).unwrap();
        assert_eq!(store.course.points.balance(), 1_000.0);
        assert_eq!(store.course.active[0].review.incorrect, 0);
    }

    #[test]
    fn giving_up_at_zero_starts_a_playable_session_without_old_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        app.current = Some(0);
        app.store.course.points = Points::new(12);
        app.insert("unfinished answer");
        app.cue_job = Some(Pending::start("Old job", |cancel| {
            cancel.recv().unwrap();
            Ok(vec![])
        }));
        app.answer(ReviewAction::GiveUp).unwrap();
        assert!(app.cue_job.is_none() && app.attempt.is_none() && app.input.is_empty());
        assert!(app.error.contains("Back in Knoxville"));
        assert_eq!(app.store.course.level(), 1);
        assert_eq!(score_line(&mut app), "Health 100.0% 🔄 Progress 0.0 km");
        let i = app.current.unwrap();
        let answer = app.store.course.active[i].exercise.answers[0].clone();
        app.insert(&answer);
        app.answer(ReviewAction::Submit).unwrap();
        assert_eq!(score_line(&mut app), "Health 100.0% 🚶 Progress 1.0 km");
    }

    #[test]
    fn meaning_cards_underline_only_the_target_and_keep_quoted_speech() {
        let mut card: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"sense", "prompt":"Ana dijo: «Voy a «abrir» la puerta».",
            "answers":["to open"]
        }))
        .unwrap();
        let original = card.prompt.clone();
        for lines in [
            exercise_lines(&card, &Course::default()),
            clarification_card_lines(&card, true, &Course::default()),
        ] {
            assert_eq!(lines[0].to_string(), "Ana dijo: «Voy a abrir la puerta».");
            let area = Rect::new(0, 0, 16, 5);
            let mut buffer = Buffer::empty(area);
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .render(area, &mut buffer);
            let underlined: String = buffer
                .content
                .iter()
                .filter(|cell| cell.modifier.contains(Modifier::UNDERLINED))
                .map(|cell| cell.symbol())
                .collect();
            assert_eq!(underlined, "abrir");
        }
        assert_eq!(card.prompt, original);
        card.prompt = "No puedo «dar abasto».".into();
        let lines = exercise_lines(&card, &Course::default());
        assert_eq!(lines[0].to_string(), "No puedo dar abasto.");
        assert_eq!(lines[0].spans[1].content, "dar abasto");
        assert!(
            lines[0].spans[1]
                .style
                .add_modifier
                .contains(Modifier::UNDERLINED)
        );
    }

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
            let lines = exercise_lines(&card, &Course::default());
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
