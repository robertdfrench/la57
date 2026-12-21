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

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Points {
    // Keep the old whole-point field readable by earlier releases.
    #[serde(rename = "points")]
    whole: u64,
    point_billionths: u32,
    pub correct_run: u32,
    pub miss_run: u32,
}

impl Default for Points {
    fn default() -> Self {
        Self::new(Self::FULL)
    }
}

impl Points {
    const FULL: u64 = 1_000;
    pub const FIRST_MISS_DAMAGE: u64 = 12;
    const SCALE: u128 = 1_000_000_000;
    const MAX_BALANCE: u128 = Self::FULL as u128 * Self::SCALE;

    pub fn new(whole: u64) -> Self {
        Self {
            whole: whole.min(Self::FULL),
            point_billionths: 0,
            correct_run: 0,
            miss_run: 0,
        }
    }

    pub fn refill(&mut self) {
        self.whole = Self::FULL;
        self.point_billionths = 0;
    }

    fn units(self) -> u128 {
        u128::from(self.whole) * Self::SCALE + u128::from(self.point_billionths)
    }

    // Older saves could bank health above 100%, including fractional points.
    pub fn remove_excess(&mut self) -> bool {
        if self.units() <= Self::MAX_BALANCE {
            return false;
        }
        self.refill();
        true
    }

    pub fn balance(self) -> f64 {
        self.units().min(Self::MAX_BALANCE) as f64 / Self::SCALE as f64
    }

    pub fn depleted(self) -> bool {
        self.whole == 0 && self.point_billionths == 0
    }

    pub fn health_percent(self) -> f64 {
        self.balance() * 100.0 / Self::FULL as f64
    }

    // Full-health emojis still reflect the streak even when no healing is possible.
    pub fn streak_reward(self, review: &Review) -> f64 {
        // The highest emoji tier starts at 10,000 points on answer 51.
        let n = self.correct_run.min(50) as i32 + 1;
        let multiplier = if review.was_missed() { 5.0 } else { 1.0 };
        1.2_f64.powi(n) * multiplier
    }

    pub fn next_correct_gain(self, review: &Review) -> f64 {
        self.streak_reward(review)
            .min(Self::FULL as f64 - self.balance())
    }

    pub fn next_miss_damage(self, review: &Review) -> u64 {
        // Each prior miss in either unbroken run contributes one doubling.
        let doubles = u64::from(self.miss_run) + review.miss_run();
        Self::FIRST_MISS_DAMAGE.saturating_mul(2_u64.saturating_pow(doubles.min(64) as u32))
    }

    fn apply(&mut self, review: &Review, right: bool) {
        let balance = self.units().min(Self::MAX_BALANCE);
        let updated = if right {
            let gain = (self.next_correct_gain(review) * Self::SCALE as f64).round() as u128;
            self.correct_run = self.correct_run.saturating_add(1);
            self.miss_run = 0;
            (balance + gain).min(Self::MAX_BALANCE)
        } else {
            let damage = self.next_miss_damage(review);
            self.correct_run = 0;
            self.miss_run = self.miss_run.saturating_add(1);
            balance.saturating_sub(u128::from(damage) * Self::SCALE)
        };
        self.whole = (updated / Self::SCALE) as u64;
        self.point_billionths = (updated % Self::SCALE) as u32;
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Review {
    pub correct: u64,
    pub incorrect: u64,
    pub due: u64,
    interval: u64,
    // Positive for consecutive correct answers, negative for consecutive misses.
    #[serde(default)]
    answer_streak: i64,
    #[serde(default, rename = "streak", skip_serializing)]
    legacy_streak: u8,
}

impl Review {
    // Old saves kept totals and the current run, but no record of earlier
    // runs broken by a miss. Credit at least 1 km for every earlier success.
    pub fn restore_distance(&mut self) -> u64 {
        if self.incorrect == 0 {
            self.answer_streak = self.correct.min(i64::MAX as u64) as i64;
        } else if self.answer_streak == 0 {
            self.answer_streak = self.legacy_streak.into();
        }
        let run = self.answer_streak.max(0) as u64;
        self.correct
            .saturating_add(run.saturating_mul(run.saturating_sub(1)) / 2)
    }

    pub fn next_km(&self) -> u64 {
        self.answer_streak.max(0) as u64 + 1
    }

    pub fn miss_run(&self) -> u64 {
        self.answer_streak.min(0).unsigned_abs()
    }

    pub fn was_missed(&self) -> bool {
        self.answer_streak < 0
    }

    pub fn grade_with_points(&mut self, right: bool, now: u64, points: &mut Points) {
        points.apply(self, right);
        self.grade(right, now);
    }

    pub fn grade(&mut self, right: bool, now: u64) {
        if right {
            self.answer_streak = self.answer_streak.max(0).saturating_add(1);
            self.correct += 1;
            self.interval = match self.interval {
                0 => DAY,
                DAY => 3 * DAY,
                interval => interval.saturating_mul(5) / 2,
            }
            .min(365 * DAY);
            self.due = now + self.interval;
        } else {
            self.answer_streak = self.answer_streak.min(0).saturating_sub(1);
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
    remove_progress_file(legacy)?;
    remove_progress_file(&course)
}

pub(crate) fn remove_progress_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("removing {}", path.display())),
    }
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
