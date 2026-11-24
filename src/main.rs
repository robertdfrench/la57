mod deck;
mod digraph;
mod review;

use std::{
    io::{self, IsTerminal},
    time::Duration,
};

use anyhow::{Result, ensure};
use clap::Parser;
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::{
        event::{
            self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
            KeyModifiers,
        },
        execute,
    },
    prelude::*,
    widgets::{Block, Paragraph, Wrap},
};
use unicode_normalization::UnicodeNormalization;

use deck::{Card, Exercise, Form};
use digraph::Digraph;
use review::{Progress, now, wait_label};

#[derive(Parser)]
#[command(about = "Practice Mexican Spanish verbs with spaced repetition")]
struct Options {
    /// Practice only these infinitives (comma-separated or repeatable)
    #[arg(long = "verb", value_delimiter = ',')]
    verbs: Vec<String>,

    /// Practice only these tenses or nonfinite forms
    #[arg(long = "tense", value_delimiter = ',')]
    forms: Vec<Form>,

    /// Practice only these exercise types
    #[arg(long = "exercise", value_delimiter = ',')]
    exercises: Vec<Exercise>,
}

struct App {
    deck: Vec<Card>,
    progress: Progress,
    current: Option<usize>,
    input: String,
    digraph: Digraph,
    result: Option<(bool, u64)>,
}

impl App {
    fn next(&mut self) {
        self.current = self.progress.next(&self.deck, now());
        self.input.clear();
        self.digraph = Digraph::Inactive;
        self.result = None;
    }

    fn submit(&mut self) -> Result<()> {
        if self.result.is_some() {
            self.next();
        } else if let Some(index) = self.current.filter(|_| !self.input.trim().is_empty()) {
            let card = &self.deck[index];
            let correct = normalized(&self.input) == normalized(&card.answer);
            let due = self.progress.record(card, correct, now())?;
            self.result = Some((correct, due));
        }
        Ok(())
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        loop {
            if self.current.is_none() {
                self.next();
            }
            terminal.draw(|frame| self.draw(frame))?;
            if !event::poll(Duration::from_secs(1))? {
                continue;
            }
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => match key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Ok(());
                    }
                    KeyCode::Enter if key.kind == KeyEventKind::Press => {
                        self.digraph = Digraph::Inactive;
                        self.submit()?;
                    }
                    KeyCode::Backspace if self.can_type() => {
                        self.digraph = Digraph::Inactive;
                        self.input.pop();
                    }
                    KeyCode::Char('k')
                        if self.can_type()
                            && key.kind == KeyEventKind::Press
                            && key.modifiers == KeyModifiers::CONTROL =>
                    {
                        self.digraph = Digraph::First;
                    }
                    KeyCode::Char(character)
                        if self.can_type()
                            && !key
                                .modifiers
                                .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER) =>
                    {
                        self.digraph.push(character, &mut self.input);
                    }
                    _ => {}
                },
                Event::Paste(text) if self.can_type() => {
                    self.digraph = Digraph::Inactive;
                    self.input
                        .extend(text.chars().filter(|ch| !ch.is_control()));
                }
                _ => {}
            }
        }
    }

    fn can_type(&self) -> bool {
        self.current.is_some() && self.result.is_none()
    }

    fn draw(&self, frame: &mut Frame) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let practice_area = if let Some(index) = self.current {
            let columns = [Constraint::Percentage(60), Constraint::Percentage(40)];
            let [practice, english] = if body.width >= 60 {
                Layout::horizontal(columns).areas(body)
            } else {
                Layout::vertical(columns).areas(body)
            };
            let card = &self.deck[index];
            let mut lines: Vec<_> = card
                .english
                .iter()
                .map(|translation| Line::from(format!("• {translation}")))
                .collect();
            if let Some(sentence) = &card.english_sentence {
                lines.push(Line::default());
                lines.push(Line::from(sentence.as_str()));
            }
            frame.render_widget(
                Paragraph::new(lines)
                    .wrap(Wrap { trim: true })
                    .block(Block::bordered().title(" English ")),
                english,
            );
            practice
        } else {
            body
        };
        let time = now();
        let mut due = 0;
        let mut correct = 0;
        let mut incorrect = 0;
        let mut next = None;
        for card in &self.deck {
            if let Some(review) = self.progress.get(card) {
                correct += review.correct;
                incorrect += review.incorrect;
                if review.due <= time {
                    due += 1;
                } else {
                    next = Some(next.map_or(review.due, |other: u64| other.min(review.due)));
                }
            } else {
                due += 1;
            }
        }
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled("Spanish Verb Practice", Style::default().bold().cyan()),
                Line::from(format!(
                    "{due} ready / {} cards   ·   {correct} correct   ·   {incorrect} incorrect",
                    self.deck.len()
                )),
            ]),
            header,
        );

        let (title, lines, controls) = if let Some(index) = self.current {
            let card = &self.deck[index];
            let title = match card.exercise {
                Exercise::Conjugation => "Conjugation",
                Exercise::Nonfinite => "Gerund or participle",
                Exercise::Sentence => "Fill in the blank",
            };
            let mut letters = card.verb.chars();
            let infinitive: String = letters
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .chain(letters)
                .collect();
            let mut lines = vec![
                Line::styled(infinitive, Style::default().fg(Color::LightGreen).bold()),
                Line::from(card.prompt.as_str()).bold(),
                Line::default(),
            ];
            if card.exercise == Exercise::Sentence {
                let mut hint = format!("Expected form: {}", card.form.label().replace('-', " "));
                if let Some(subject) = &card.subject {
                    hint.push_str(&format!("   ·   Subject: {subject}"));
                }
                lines.push(Line::styled(hint, Style::default().dim()));
                lines.push(Line::default());
            }
            let mut answer = vec![
                Span::raw("Your answer: "),
                Span::styled(&self.input, Style::default().cyan()),
            ];
            if let Some(key) = self.digraph.pending() {
                answer.push(Span::styled(key.to_string(), Style::default().dim()));
            }
            lines.push(Line::from(answer));
            let controls = if let Some((right, due)) = self.result {
                lines.push(Line::default());
                let (label, color) = if right {
                    ("Correct", Color::Green)
                } else {
                    ("Incorrect", Color::Red)
                };
                lines.push(Line::from(vec![
                    Span::styled(label, Style::default().fg(color).bold()),
                    Span::raw(format!("  ·  Answer: {}", card.answer)),
                ]));
                if let Some(sentence) = &card.sentence {
                    lines.push(Line::from(sentence.as_str()));
                }
                lines.push(Line::styled(
                    format!("Next review in {}", wait_label(due.saturating_sub(time))),
                    Style::default().dim(),
                ));
                "Enter  Next     Esc  Quit"
            } else {
                "Enter  Check     Ctrl+K  Digraph     Esc  Quit"
            };
            (title, lines, controls)
        } else {
            let next =
                next.map(|due| format!("Next review in {}.", wait_label(due.saturating_sub(time))));
            let mut lines = vec![Line::from("You’re caught up.")];
            if let Some(next) = next {
                lines.push(Line::from(next));
            }
            ("Reviews", lines, "Esc  Quit")
        };
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(Block::bordered().title(format!(" {title} "))),
            practice_area,
        );
        frame.render_widget(Paragraph::new(controls).dim(), footer);
    }
}

fn normalized(answer: &str) -> String {
    answer
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .nfc()
        .collect()
}

fn main() -> Result<()> {
    let options = Options::parse();
    let deck = deck::load(&options.verbs, &options.forms, &options.exercises)?;
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "practice requires an interactive terminal"
    );
    let progress = Progress::open()?;
    let mut app = App {
        deck,
        progress,
        current: None,
        input: String::new(),
        digraph: Digraph::Inactive,
        result: None,
    };
    let mut terminal = ratatui::try_init()?;
    let result = (|| -> Result<()> {
        execute!(io::stdout(), EnableBracketedPaste)?;
        app.run(&mut terminal)
    })();
    let paste_result = execute!(io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    result?;
    paste_result?;
    Ok(())
}
