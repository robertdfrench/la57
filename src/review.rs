use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const DAY: u64 = 86_400;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Review {
    pub correct: u64,
    pub incorrect: u64,
    pub due: u64,
    interval: u64,
    #[serde(default)]
    pub streak: u8,
    #[serde(default)]
    last_day: Option<i32>,
}

impl Review {
    pub fn grade(&mut self, right: bool, now: u64) {
        if right {
            let instant =
                time::OffsetDateTime::from_unix_timestamp(now as i64).expect("valid review time");
            let offset = time::UtcOffset::local_offset_at(instant).unwrap_or(time::UtcOffset::UTC);
            let day = instant.to_offset(offset).date().to_julian_day();
            if self.last_day != Some(day) {
                self.streak = self.streak.saturating_add(1).min(3);
                self.last_day = Some(day);
            }
            self.correct += 1;
            self.interval = match self.interval {
                0 => DAY,
                DAY => 3 * DAY,
                interval => interval.saturating_mul(5) / 2,
            }
            .min(365 * DAY);
            self.due = now + self.interval;
        } else {
            self.streak = 0;
            self.last_day = None;
            self.incorrect += 1;
            self.interval = 0;
            self.due = now + 60;
        }
    }
}

pub fn lock_state(path: &Path) -> Result<File> {
    let directory = parent(path);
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
    Ok(lock)
}

pub fn save_state(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut temporary = NamedTempFile::new_in(parent(path))?;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
    }
    temporary.as_file().sync_all()?;
    temporary
        .persist(path)
        .with_context(|| format!("saving progress to {}", path.display()))?;
    Ok(())
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub fn state_path() -> Result<PathBuf> {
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

pub fn course_path(legacy: &Path) -> PathBuf {
    legacy.with_file_name("course.json")
}

pub fn clear_progress(legacy: &Path) -> Result<()> {
    let course = course_path(legacy);
    let _course_lock =
        lock_state(&course).context("Close any running study session before clearing progress")?;
    let _legacy_lock = lock_state(legacy).context("Could not lock legacy progress for reset")?;
    // Remove the migration source first so an interrupted reset cannot revive old reviews.
    for path in [legacy, &course] {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err).with_context(|| format!("removing {}", path.display())),
        }
    }
    Ok(())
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
