use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Context,
    Spanish,
    English,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Key {
    pub entry: i64,
    pub from: Direction,
    // Keep the original serialized sentence keys byte-for-byte stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<i64>,
}

#[derive(Default, Debug)]
pub struct Progress {
    pub correct: u32,
    pub missed: u32,
    pub streak: u32,
    pub due: u64,
}

impl Progress {
    pub fn reviews(&self) -> u32 {
        self.correct + self.missed
    }

    pub fn next_days(&self) -> u32 {
        [1, 3, 7, 14, 30, 60, 120][self.streak.min(6) as usize]
    }
}

pub type History = HashMap<Key, Progress>;

// The review count identifies the scheduled attempt across tabs.
pub struct Grade {
    pub key: Key,
    pub reviews: u32,
    pub correct: bool,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS cards (
        key TEXT PRIMARY KEY, correct INTEGER NOT NULL, missed INTEGER NOT NULL,
        streak INTEGER NOT NULL, due INTEGER NOT NULL
    )",
    )?;
    Ok(())
}

pub fn history(db: &Connection) -> Result<History> {
    let mut query = db.prepare("SELECT key, correct, missed, streak, due FROM cards")?;
    let mut rows = query.query([])?;
    let mut cards = History::new();
    while let Some(row) = rows.next()? {
        cards.insert(
            serde_json::from_str(row.get_ref(0)?.as_str()?)?,
            Progress {
                correct: row.get(1)?,
                missed: row.get(2)?,
                streak: row.get(3)?,
                due: row.get(4)?,
            },
        );
    }
    Ok(cards)
}

// Check the review count inside the transaction so two tabs can't grade the same review twice.
pub fn record(db: &mut Connection, grade: Grade, at: u64) -> Result<bool> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let key = serde_json::to_string(&grade.key)?;
    tx.execute(
        "INSERT OR IGNORE INTO cards VALUES (?1, 0, 0, 0, 0)",
        [&key],
    )?;
    let mut p = tx.query_row(
        "SELECT correct, missed, streak, due FROM cards WHERE key=?1",
        [&key],
        |row| {
            Ok(Progress {
                correct: row.get(0)?,
                missed: row.get(1)?,
                streak: row.get(2)?,
                due: row.get(3)?,
            })
        },
    )?;
    if p.reviews() != grade.reviews || at < p.due {
        return Ok(false);
    }
    if grade.correct {
        p.due = at + u64::from(p.next_days()) * 86400;
        p.correct += 1;
        p.streak += 1;
    } else {
        p.due = at + 60;
        p.missed += 1;
        p.streak = 0;
    }
    tx.execute(
        "UPDATE cards SET correct=?2, missed=?3, streak=?4, due=?5 WHERE key=?1",
        params![key, p.correct, p.missed, p.streak, p.due],
    )?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_and_duplicate_grades() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&db)?;
        let key = Key {
            entry: 42,
            from: Direction::Spanish,
            prompt: None,
        };
        let grade = |reviews, correct| Grade {
            key,
            reviews,
            correct,
        };
        assert!(record(&mut db, grade(0, true), 0)?);
        assert!(!record(&mut db, grade(0, true), 1)?);
        assert!(!record(&mut db, grade(1, true), 86399)?);
        assert!(record(&mut db, grade(1, true), 86400)?);
        assert_eq!(history(&db)?[&key].due, 4 * 86400);
        assert!(record(&mut db, grade(2, false), 4 * 86400)?);
        let cards = history(&db)?;
        let p = &cards[&key];
        assert_eq!(
            (p.correct, p.missed, p.next_days(), p.due),
            (2, 1, 1, 4 * 86400 + 60)
        );
        Ok(())
    }
}
