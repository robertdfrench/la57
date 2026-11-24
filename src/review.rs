use std::{
    collections::HashMap,
    env,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use rand::seq::IteratorRandom;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::deck::Card;

const DAY: u64 = 86_400;

#[derive(Default, Deserialize, Serialize)]
pub struct Review {
    pub correct: u64,
    pub incorrect: u64,
    pub due: u64,
    interval: u64,
}

pub struct Progress {
    reviews: HashMap<String, Review>,
    path: PathBuf,
    _lock: File,
}

impl Progress {
    pub fn open() -> Result<Self> {
        let path = state_path()?;
        let directory = parent(&path);
        fs::create_dir_all(directory)
            .with_context(|| format!("creating state directory {}", directory.display()))?;
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.try_lock()
            .with_context(|| format!("locking progress file {}", path.display()))?;
        let reviews = match File::open(&path) {
            Ok(file) => serde_json::from_reader(file)
                .with_context(|| format!("reading progress from {}", path.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(error) => return Err(error).with_context(|| format!("opening {}", path.display())),
        };
        Ok(Self {
            reviews,
            path,
            _lock: lock,
        })
    }

    pub fn get(&self, card: &Card) -> Option<&Review> {
        self.reviews.get(&card.id)
    }

    pub fn next(&self, deck: &[Card], now: u64) -> Option<usize> {
        deck.iter()
            .enumerate()
            .filter(|(_, card)| self.get(card).is_none_or(|review| review.due <= now))
            .choose(&mut rand::thread_rng())
            .map(|(index, _)| index)
    }

    pub fn record(&mut self, card: &Card, right: bool, now: u64) -> Result<u64> {
        let review = self.reviews.entry(card.id.clone()).or_default();
        review.grade(right, now);
        let due = review.due;
        let mut temporary = NamedTempFile::new_in(parent(&self.path))?;
        serde_json::to_writer(temporary.as_file_mut(), &self.reviews)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist(&self.path)
            .with_context(|| format!("saving progress to {}", self.path.display()))?;
        Ok(due)
    }
}

impl Review {
    fn grade(&mut self, right: bool, now: u64) {
        if right {
            self.correct += 1;
            self.interval = match self.interval {
                0 => DAY,
                DAY => 3 * DAY,
                interval => interval.saturating_mul(5) / 2,
            }
            .min(365 * DAY);
            self.due = now + self.interval;
        } else {
            self.incorrect += 1;
            self.interval = 0;
            self.due = now + 60;
        }
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn state_path() -> Result<PathBuf> {
    let state_home = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::home_dir()
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local/state"))
        })
        .context("cannot locate a state directory; set XDG_STATE_HOME to an absolute path")?;
    Ok(state_home.join("srmeeseeks/progress.json"))
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn wait_label(seconds: u64) -> String {
    if seconds >= DAY {
        format!("{}d {}h", seconds / DAY, seconds % DAY / 3_600)
    } else if seconds >= 3_600 {
        format!("{}h {}m", seconds / 3_600, seconds % 3_600 / 60)
    } else if seconds >= 60 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}
