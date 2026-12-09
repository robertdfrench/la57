mod course;
mod deck;
mod digraph;
mod reading;
mod review;
mod study_ui;
mod tutor;
mod tutor_mcp;

use std::io::{self, IsTerminal};

use anyhow::{Result, ensure};
use clap::Parser;
use deck::{Exercise, Form};
use ratatui::crossterm::{
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
};

#[derive(Parser)]
#[command(about = "Practice Mexican Spanish verbs with spaced repetition")]
struct Options {
    #[command(subcommand)]
    command: Option<Command>,
    /// Limit new conjugation admissions to these infinitives (comma-separated or repeatable)
    #[arg(long = "verb", value_delimiter = ',', global = true)]
    verbs: Vec<String>,

    /// Limit new conjugation admissions to these tenses or nonfinite forms
    #[arg(long = "tense", value_delimiter = ',', global = true)]
    forms: Vec<Form>,

    /// Limit new conjugation admissions to these exercise types
    #[arg(long = "exercise", value_delimiter = ',', global = true)]
    exercises: Vec<Exercise>,
}

#[derive(clap::Subcommand)]
enum Command {
    #[command(hide = true)]
    TutorMcp { directory: std::path::PathBuf },
    /// Compatibility alias for the main course
    #[command(hide = true)]
    Drills,
}

fn main() -> Result<()> {
    let options = Options::parse();
    if let Some(Command::TutorMcp { directory }) = &options.command {
        return tutor_mcp::serve(directory);
    }
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "practice requires an interactive terminal"
    );
    let mut terminal = ratatui::try_init()?;
    let result = (|| -> Result<()> {
        execute!(io::stdout(), EnableBracketedPaste, EnableMouseCapture)?;
        let store = course::Store::open(&options.verbs, &options.forms, &options.exercises)?;
        study_ui::run(&mut terminal, store)
    })();
    let paste_result = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result?;
    paste_result?;
    Ok(())
}
