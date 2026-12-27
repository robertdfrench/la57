mod course;
#[cfg(unix)]
mod debug;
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
#[command(
    display_name = "La 57",
    version,
    about = "Learn Mexican Spanish through readings along the route"
)]
struct Options {
    #[command(subcommand)]
    command: Option<Command>,
    /// Start the open-ended tutor session instead of the reading route
    #[arg(long, global = true)]
    tutor: bool,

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
    /// Study in a web browser on this computer
    Web {
        /// Local HTTP port (0 selects an available port)
        #[arg(long, default_value_t = 5757)]
        port: u16,
    },
    /// Erase all saved study progress, writing submissions, and personalized cards
    Clear,
    /// Inspect the running study session over its local socket
    #[cfg(unix)]
    Debug {
        #[command(subcommand)]
        command: debug::Command,
    },
    #[command(hide = true)]
    TutorMcp { directory: std::path::PathBuf },
    /// Compatibility alias for the main course
    #[command(hide = true)]
    Drills,
}

fn main() -> Result<()> {
    let options = Options::parse();
    let mode = if options.tutor {
        course::StudyMode::Tutor
    } else if options.verbs.is_empty() && options.forms.is_empty() && options.exercises.is_empty() {
        course::StudyMode::Route
    } else {
        course::StudyMode::Drills
    };
    match &options.command {
        #[cfg(unix)]
        Some(Command::Debug { command }) => return debug::client(*command),
        Some(Command::Web { port }) => {
            let store =
                course::Store::open(&options.verbs, &options.forms, &options.exercises, mode)?;
            return study_ui::web::run(store, *port);
        }
        Some(Command::Clear) => {
            review::clear_progress(&review::state_path()?)?;
            println!("Progress cleared. Run la57 to start a fresh course.");
            return Ok(());
        }
        Some(Command::TutorMcp { directory }) => return tutor_mcp::serve(directory),
        Some(Command::Drills) | None => {}
    }
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "practice requires an interactive terminal"
    );
    let mut terminal = ratatui::try_init()?;
    let result = (|| -> Result<()> {
        execute!(io::stdout(), EnableBracketedPaste, EnableMouseCapture)?;
        let store = course::Store::open(&options.verbs, &options.forms, &options.exercises, mode)?;
        study_ui::run(&mut terminal, store)
    })();
    let paste_result = execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result?;
    paste_result?;
    Ok(())
}
