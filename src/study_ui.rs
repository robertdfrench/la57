use crate::{
    course::{Exercise, Kind, Store},
    digraph::Digraph,
    reading::Reading,
    review::{Review, now, wait_label},
    tutor::{self, Clarification, Proposal, Verdict, WritingJob},
};
use anyhow::Result;
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::event::{
        self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
    },
    prelude::*,
    widgets::{Block, Paragraph, Wrap},
};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

fn scroll_for_input(lines: &[Line<'_>], before_cursor: &str, area: Rect, scroll: u16) -> u16 {
    let prefix = before_cursor.split('\n').map(Line::from);
    let rows: Vec<_> = lines.iter().cloned().chain(prefix).collect();
    let row = Paragraph::new(rows)
        .wrap(Wrap { trim: false })
        .line_count(area.width.saturating_sub(2))
        .saturating_sub(1) as u16;
    scroll
        .min(row)
        .max(row.saturating_sub(area.height.saturating_sub(3)))
}

fn direction_style() -> Style {
    Style::new().cyan()
}

fn mastery_level(mastered: usize) -> Option<char> {
    let mut level = None;
    let (mut threshold, mut next) = (1, 2);
    for letter in "ABCDEFGHIJKLMNÑOPQRSTUVWXYZ".chars() {
        if mastered < threshold {
            break;
        }
        level = Some(letter);
        (threshold, next) = (next, threshold + next);
    }
    level
}

fn level_badge(mastered: usize) -> Line<'static> {
    let (green, white, red) = match mastery_level(mastered) {
        Some(letter) => ("Ni", "vel ", letter.to_string()),
        None => ("Sin ", "ni", "vel".into()),
    };
    Line::from(vec![green.green(), white.white(), red.red()])
        .bold()
        .right_aligned()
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
    let parts = match (&exercise.kind, &exercise.instructions) {
        (_, Some(instructions)) => (instructions.as_str(), exercise.prompt.as_str(), ""),
        (Kind::Conjugation(_), _) => {
            let (sentence, cues) = exercise
                .prompt
                .split_once('\n')
                .unwrap_or((&exercise.prompt, ""));
            ("", sentence, cues)
        }
        (Kind::Meaning | Kind::Sense, _) => ("", exercise.prompt.as_str(), ""),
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

enum Screen {
    Review,
    Writing,
    Feedback,
    Clarifying {
        saved_answer: String,
        saved_cursor: usize,
        saved_digraph: Digraph,
        reply: Option<Box<Clarification>>,
    },
}

struct Attempt {
    before: Review,
    when: u64,
    right: bool,
    verdict: Option<String>,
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

struct Study {
    vocabulary_job: Option<Pending<Vec<crate::course::vocabulary::PreparedVocabulary>>>,
    vocabulary_error: Option<String>,
    sense_job: Option<Pending<Vec<crate::course::senses::WordSenses>>>,
    sense_error: Option<String>,
    store: Store,
    screen: Screen,
    current: Option<usize>,
    button: Option<(Rect, KeyCode)>,
    attempt: Option<Attempt>,
    input: String,
    cursor: usize,
    digraph: Digraph,
    prompt: String,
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
    fn next(&mut self) -> Result<()> {
        self.screen = Screen::Review;
        self.current = self.store.next_review(now())?;
        self.attempt = None;
        self.reset_input();
        if self.store.course.needed() > 0 {
            self.write(false);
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

    fn write(&mut self, request_reading: bool) {
        let course = &self.store.course;
        let reading = request_reading || course.writing.len() % 3 == 2;
        self.reading = reading.then(|| {
            Reading::select(
                course
                    .writing
                    .iter()
                    .filter(|s| s.reading.is_some())
                    .count(),
            )
        });
        self.question = 0;
        self.prompt = self
            .reading
            .as_ref()
            .map_or_else(|| course.writing_prompt(), |r| r.title.clone());
        self.screen = Screen::Writing;
        self.reset_input();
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
                Err(e) => self.vocabulary_error = Some(format!("F5  Retry vocabulary · {e:#}")),
            }
        }
        if self.vocabulary_job.is_none() && self.vocabulary_error.is_none() {
            let batch = self.store.course.vocabulary_batch(now());
            if !batch.is_empty() {
                self.vocabulary_job = Some(Pending::start(
                    format!("Preparing vocabulary for {} item(s)", batch.len()),
                    move |cancel| tutor::prepare_vocabulary(batch, cancel),
                ));
            }
        }
        Ok(())
    }

    fn poll_senses(&mut self) -> Result<()> {
        if let Some(result) = Pending::poll(&mut self.sense_job) {
            match result {
                Ok(batch) => {
                    for item in batch {
                        self.store.course.queue_senses(item);
                    }
                    self.store.course.admit();
                    self.store.save()?;
                }
                Err(e) => self.sense_error = Some(format!("F5  Retry word meanings · {e:#}")),
            }
        }
        if self.sense_job.is_none() && self.sense_error.is_none() && self.vocabulary_job.is_none() {
            let batch = self.store.course.sense_batch();
            if !batch.is_empty() {
                self.sense_job = Some(Pending::start("Preparing word meanings", move |cancel| {
                    tutor::prepare_senses(batch, cancel)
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
                Err(error) => {
                    self.expansion_error = Some(format!("F4  Retry saved corrections · {error:#}"))
                }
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

    fn open_clarification(&mut self) {
        self.screen = Screen::Clarifying {
            saved_answer: std::mem::take(&mut self.input),
            saved_cursor: std::mem::take(&mut self.cursor),
            saved_digraph: std::mem::take(&mut self.digraph),
            reply: None,
        };
        self.error.clear();
        self.scroll = 0;
    }

    fn close_clarification(&mut self) {
        if let Screen::Clarifying {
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

    fn clarification_key(&mut self, key: KeyEvent) -> Result<()> {
        let Screen::Clarifying { reply, .. } = &self.screen else {
            return Ok(());
        };
        let index = self.current.expect("clarifying current card");
        match (key.code, reply.as_deref().map(|r| &r.proposal)) {
            (KeyCode::Esc, _) | (KeyCode::Enter, Some(_)) => self.close_clarification(),
            (KeyCode::PageUp, _) => self.scroll = self.scroll.saturating_sub(5),
            (KeyCode::PageDown, _) => self.scroll = self.scroll.saturating_add(5),
            (KeyCode::Enter, None) if !self.input.trim().is_empty() => {
                let card = self.store.course.active[index].exercise.clone();
                let question = self.input.trim().to_string();
                self.background("Asking Codex…    Esc  Cancel", move |stop| {
                    tutor::clarify(card, question, stop)
                        .map(Box::new)
                        .map(Reply::Clarified)
                });
            }
            (KeyCode::Char('a'), Some(Proposal::Correct(card))) => {
                if let Err(error) = self.store.course.revise(index, Some(card.as_ref().clone())) {
                    self.error = error.to_string();
                    return Ok(());
                }
                self.store.save()?;
                self.close_clarification();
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
            (KeyCode::Char('r'), Some(Proposal::Retire)) => {
                self.store.course.revise(index, None)?;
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
                if let Screen::Clarifying { reply, .. } = &mut self.screen {
                    *reply = Some(result);
                    self.scroll = 0;
                }
            }
            Ok(Reply::Graded(s)) => {
                self.store.course.finish_writing(*s);
                self.store.save()?;
                self.screen = Screen::Feedback;
                self.reset_input();
            }
            Ok(Reply::Disputed(v)) => {
                let attempt = self.attempt.as_mut().expect("pending dispute");
                attempt.verdict = Some(v.explanation);
                if v.accepted {
                    let entry = &mut self.store.course.active[self.current.unwrap()];
                    entry.exercise.accept_dispute(&self.input);
                    entry.review = attempt.before.clone();
                    attempt.right = true;
                    self.store
                        .course
                        .record(self.current.unwrap(), true, attempt.when);
                    self.store.save()?;
                }
            }
        }
        Ok(())
    }

    fn answer(&mut self) -> Result<()> {
        if self.attempt.is_some() {
            self.next()?;
        } else if let Some(i) = self.current {
            if self.input.trim().is_empty() {
                return Ok(());
            }
            let entry = &mut self.store.course.active[i];
            let when = now();
            let right = entry.exercise.grade(&self.input);
            self.attempt = Some(Attempt {
                before: entry.review.clone(),
                when,
                right,
                verdict: None,
            });
            self.store.course.record(i, right, when);
            self.store.save()?;
        }
        Ok(())
    }

    fn key(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.kind == KeyEventKind::Release {
            return Ok(true);
        }
        if let Some(pending) = &self.pending {
            if key.code == KeyCode::Esc || (key.code == KeyCode::Char('c') && ctrl) {
                let _ = pending.cancel.send(());
            }
            return Ok(true);
        }
        if key.code == KeyCode::Char('c') && ctrl {
            return Ok(false);
        }
        if matches!(self.screen, Screen::Clarifying { .. }) {
            self.clarification_key(key)?;
            return Ok(true);
        }
        match key.code {
            KeyCode::F(1) if matches!(self.screen, Screen::Review) && self.current.is_some() => {
                self.open_clarification()
            }
            KeyCode::F(5) if self.vocabulary_error.is_some() || self.sense_error.is_some() => {
                self.vocabulary_error = None;
                self.sense_error = None;
            }
            KeyCode::F(4) if self.expansion_error.is_some() => self.expand_saved(),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            KeyCode::Esc => match self.screen {
                Screen::Review => return Ok(false),
                _ => {
                    self.reset_input();
                    self.attempt = None;
                    self.current = self.store.next_review(now())?;
                    self.screen = Screen::Review;
                }
            },
            KeyCode::F(2) if !matches!(self.screen, Screen::Writing) => self.write(false),
            KeyCode::F(3) if !matches!(self.screen, Screen::Writing) => self.write(true),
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
                    self.cursor = self.input.len();
                }
            }
            KeyCode::Enter if matches!(self.screen, Screen::Feedback) => self.next()?,
            KeyCode::Enter if matches!(self.screen, Screen::Review) => self.answer()?,
            KeyCode::Char('d')
                if matches!(self.screen, Screen::Review)
                    && self
                        .attempt
                        .as_ref()
                        .is_some_and(|a| !a.right && a.verdict.is_none()) =>
            {
                let exercise = self.store.course.active[self.current.unwrap()]
                    .exercise
                    .clone();
                let answer = self.input.clone();
                self.background("Reviewing disputed answer…    Esc  Cancel", move |stop| {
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
                );
                self.background("Grading your answers…    Esc  Cancel", move |stop| {
                    job.grade(stop).map(Box::new).map(Reply::Graded)
                });
            }
            _ if self.editable() => self.edit(key),
            _ => {}
        }
        Ok(true)
    }

    fn editable(&self) -> bool {
        self.pending.is_none()
            && (matches!(
                self.screen,
                Screen::Writing | Screen::Clarifying { reply: None, .. }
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
            KeyCode::Enter if matches!(self.screen, Screen::Writing) => self.insert("\n"),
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
        let action = match &self.screen {
            _ if self.pending.is_some() => None,
            Screen::Review if self.current.is_some() => {
                Some(("[ F1  Clarify question ]", KeyCode::F(1)))
            }
            Screen::Clarifying { reply, .. } => Some(match reply.as_deref().map(|r| &r.proposal) {
                None => ("[ Enter  Ask Codex ]", KeyCode::Enter),
                Some(Proposal::Keep) => ("[ Enter  Return to card ]", KeyCode::Enter),
                Some(Proposal::Correct(_)) => ("[ A  Apply correction ]", KeyCode::Char('a')),
                Some(Proposal::Retire) => ("[ R  Retire card ]", KeyCode::Char('r')),
            }),
            _ => None,
        };
        let vocabulary_status = self
            .vocabulary_error
            .as_deref()
            .or(self.sense_error.as_deref())
            .or_else(|| self.vocabulary_job.as_ref().map(|j| j.label.as_str()))
            .or_else(|| self.sense_job.as_ref().map(|j| j.label.as_str()));
        let [header, status, vocab_status, body, action_row, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(u16::from(expansion_status.is_some())),
            Constraint::Length(u16::from(vocabulary_status.is_some())),
            Constraint::Min(3),
            Constraint::Length(u16::from(action.is_some())),
            Constraint::Length(3),
        ])
        .areas(frame.area());
        self.button = action.map(|(label, key)| {
            let rect = Rect {
                width: action_row.width.min(label.len() as u16),
                ..action_row
            };
            frame.render_widget(
                Paragraph::new(label).style(direction_style().reversed()),
                rect,
            );
            (rect, key)
        });
        if let Some(message) = expansion_status {
            frame.render_widget(Paragraph::new(message), status);
        }
        if let Some(status) = vocabulary_status {
            frame.render_widget(Paragraph::new(status), vocab_status);
        }
        let course = &self.store.course;
        let mastered = course
            .active
            .iter()
            .filter(|e| e.review.streak >= 3)
            .count();
        let total = course.active.len();
        let associated = course.associated();
        let badge = level_badge(mastered);
        let [heading, counts] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(header);
        let [title_area, level_area] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(badge.width() as u16)])
                .areas(heading);
        frame.render_widget(
            Line::styled("Mexican Spanish", Style::new().bold().cyan()),
            title_area,
        );
        frame.render_widget(badge, level_area);
        frame.render_widget(
            Line::from(format!(
                "{associated}/{total} associated · {mastered} mastered · {} waiting",
                course.waiting.len() + course.postponed.len()
            )),
            counts,
        );
        let (title, mut lines, controls) = match &self.screen {
            Screen::Review => {
                if let Some(i) = self.current {
                    let e = &course.active[i];
                    let title = match &e.exercise.kind {
                        Kind::Conjugation(c) if c.requires_sentence() => {
                            "Write the complete sentence"
                        }
                        Kind::Conjugation(_) => "Supply the verb form",
                        Kind::Meaning => "Give an English meaning",
                        Kind::Sense => "What does the marked word mean here? Answer in English",
                        Kind::Blank => "Fill in the blank",
                        Kind::MultipleChoice => "Choose an answer",
                    };
                    let mut lines = exercise_lines(&e.exercise);
                    lines.push(Line::default());
                    if let Some(card) = e.exercise.conjugation() {
                        if card.requires_sentence() {
                            for (n, slot) in card.slots.iter().enumerate() {
                                lines.push(Line::styled(
                                    format!("{}. {}", n + 1, slot.cue()),
                                    direction_style(),
                                ));
                            }
                            lines.push(Line::default());
                            if self.follow_cursor {
                                self.scroll = scroll_for_input(
                                    &lines,
                                    &self.input[..self.cursor],
                                    body,
                                    self.scroll,
                                );
                                self.follow_cursor = false;
                            }
                            lines.push(Line::from(self.input_line()));
                        } else if let Some(slot) = card.slots.first() {
                            lines.push(Line::from(vec![
                                Span::styled(format!("1. {}   ", slot.cue()), direction_style()),
                                Span::raw(self.input_line()),
                            ]));
                            if self.attempt.as_ref().is_some_and(|a| !a.right) {
                                lines.push(Line::styled(
                                    format!("   Accepted: {}", slot.answers.join(" · ")),
                                    Style::new().yellow(),
                                ));
                            }
                        }
                    } else if e.exercise.kind == Kind::MultipleChoice {
                        for (n, choice) in e.exercise.choices.iter().enumerate() {
                            let marker = if self.input == *choice { "›" } else { " " };
                            lines.push(Line::styled(
                                format!("{marker} {}. {choice}", n + 1),
                                Style::new().bold(),
                            ));
                        }
                    } else {
                        lines.push(Line::from(self.input_line()));
                    }
                    let controls = if let Some(a) = &self.attempt {
                        lines.push(Line::default());
                        lines.push(Line::styled(
                            if a.right { "Correct" } else { "Incorrect" },
                            if a.right {
                                Style::new().green()
                            } else {
                                Style::new().red()
                            },
                        ));
                        if let Some(card) = e.exercise.conjugation() {
                            if let Some(sentence) = &card.sentence {
                                lines.push(Line::from(sentence.as_str()));
                            }
                        } else {
                            lines.push(Line::from(e.exercise.answers.join(" · ")));
                        }
                        if let Some(v) = &a.verdict {
                            lines.push(Line::from(v.as_str()));
                        }
                        lines.push(Line::from(format!(
                            "Next review in {} · {} correct / {} incorrect",
                            wait_label(e.review.due.saturating_sub(now())),
                            e.review.correct,
                            e.review.incorrect
                        )));
                        if !a.right && a.verdict.is_none() {
                            "Enter  Next    D  dispute result    F2  Write    F3  Read    Esc  Quit"
                        } else {
                            "Enter  Next    F2  Write    F3  Read    Esc  Quit"
                        }
                    } else if e.exercise.kind == Kind::MultipleChoice {
                        "1–4  Choose    Enter  Check    F2  Write    F3  Read    Esc  Quit"
                    } else {
                        "Enter  Check    F2  Write    F3  Read    Ctrl+K  Digraph    Esc  Quit"
                    };
                    (title, lines, controls)
                } else {
                    let mut lines = vec![Line::from(if self.vocabulary_job.is_some() {
                        "Sentence reviews are waiting for vocabulary. Press F2 for a writing prompt."
                    } else {
                        "No cards due. Press F2 for a writing prompt."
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
                    ("Review", lines, "F2  Write    F3  Read    Esc  Quit")
                }
            }
            Screen::Writing => {
                let mut lines = vec![
                    Line::styled(self.prompt.as_str(), Style::new().bold()),
                    Line::default(),
                ];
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
                if self.follow_cursor {
                    self.scroll =
                        scroll_for_input(&lines, &self.input[..self.cursor], body, self.scroll);
                    self.follow_cursor = false;
                }
                lines.extend(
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
                    if self.reading.is_some() {
                        "Tab / Shift+Tab  Question    Ctrl+S  Submit all    PgUp/PgDn  Scroll    Esc  Reviews"
                    } else {
                        "Ctrl+S  Submit    Enter  New line    PgUp/PgDn  Scroll    Esc  Reviews"
                    },
                )
            }
            Screen::Clarifying { reply, .. } => {
                let card = &course.active[self.current.unwrap()].exercise;
                let mut lines = vec![
                    Line::styled("Your question", direction_style()),
                    Line::from(self.input_line()),
                ];
                if let Some(result) = reply {
                    lines.push(Line::default());
                    lines.extend(result.explanation.lines().map(Line::from));
                    match &result.proposal {
                        Proposal::Keep => {}
                        Proposal::Retire => {
                            lines.push(Line::default());
                            lines.push(Line::styled(
                                "Suggested change: retire this card from review.",
                                direction_style(),
                            ));
                        }
                        Proposal::Correct(card) => {
                            lines.push(Line::default());
                            lines.push(Line::styled("Suggested correction", direction_style()));
                            lines.extend(clarification_card_lines(card, true));
                        }
                    }
                } else {
                    lines.push(Line::default());
                    lines.extend(clarification_card_lines(card, false));
                }
                (
                    "Clarify question",
                    lines,
                    "Esc  Return to card    PgUp/PgDn  Scroll",
                )
            }
            Screen::Feedback => {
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
                            first.spans.insert(0, Span::raw(format!("{}. ", i + 1)));
                        }
                        lines.extend(preview);
                    }
                    lines.push(Line::default());
                }
                for v in &s.vocabulary {
                    lines.push(Line::from(format!("Topic vocabulary: {}", v.prompt)));
                }
                (
                    "Writing feedback",
                    lines,
                    "Enter  Continue    F2  Write    PgUp/PgDn  Scroll    Esc  Reviews",
                )
            }
        };
        if !self.error.is_empty() {
            lines.insert(0, Line::styled(self.error.as_str(), Style::new().red()));
        }
        let paragraph = Paragraph::new(lines)
            .block(Block::bordered().title(Line::styled(format!(" {title} "), direction_style())))
            .wrap(Wrap { trim: false });
        let max_scroll = paragraph
            .line_count(body.width.saturating_sub(2))
            .saturating_sub(body.height as usize) as u16;
        self.scroll = self.scroll.min(max_scroll);
        frame.render_widget(paragraph.scroll((self.scroll, 0)), body);
        frame.render_widget(
            Paragraph::new(self.pending.as_ref().map_or(controls, |p| p.label.as_str()))
                .style(direction_style())
                .wrap(Wrap { trim: true }),
            footer,
        );
    }
}

pub fn run(terminal: &mut DefaultTerminal, store: Store) -> Result<()> {
    let mut app = Study {
        store,
        vocabulary_job: None,
        vocabulary_error: None,
        sense_job: None,
        sense_error: None,
        screen: Screen::Review,
        current: None,
        button: None,
        attempt: None,
        input: String::new(),
        cursor: 0,
        digraph: Digraph::Inactive,
        prompt: String::new(),
        reading: None,
        question: 0,
        pending: None,
        expansion: None,
        expansion_error: None,
        error: String::new(),
        scroll: 0,
        follow_cursor: false,
    };
    app.next()?;
    app.expand_saved();
    loop {
        app.poll_vocabulary()?;
        app.poll_senses()?;
        app.poll_expansion()?;
        app.poll_reply()?;
        if matches!(app.screen, Screen::Review) && app.current.is_none() {
            app.current = app.store.next_review(now())?;
        }
        terminal.draw(|f| app.draw(f))?;
        if !event::poll(Duration::from_millis(if app.pending.is_some() {
            150
        } else {
            900
        }))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if !app.key(key)? => break,
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::Down(MouseButton::Left) => {
                if let Some((area, key)) = app.button
                    && area.contains(Position::new(mouse.column, mouse.row))
                {
                    app.key(KeyEvent::new(key, KeyModifiers::NONE))?;
                }
            }
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::ScrollDown => {
                app.scroll = app.scroll.saturating_add(3)
            }
            Event::Mouse(mouse) if mouse.kind == MouseEventKind::ScrollUp => {
                app.scroll = app.scroll.saturating_sub(3)
            }
            Event::Paste(s) if app.editable() => {
                let writing = matches!(app.screen, Screen::Writing);
                let clean: String = s
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
                    .chars()
                    .filter(|c| !c.is_control() || (writing && *c == '\n'))
                    .collect();
                app.insert(&clean);
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_fibonacci_through_the_spanish_alphabet() {
        for (mastered, expected) in [
            (0, None),
            (1, Some('A')),
            (2, Some('B')),
            (3, Some('C')),
            (88, Some('I')),
            (89, Some('J')),
            (986, Some('N')),
            (987, Some('Ñ')),
            (1597, Some('O')),
            (317810, Some('Y')),
            (317811, Some('Z')),
            (usize::MAX, Some('Z')),
        ] {
            assert_eq!(mastery_level(mastered), expected, "{mastered} mastered");
        }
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
