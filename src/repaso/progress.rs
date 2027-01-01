use anyhow::Result;
use num_bigint::{BigInt, Sign};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Context,
}

// Field order and the "from" tag are part of the persisted key. Keep them
// identical so existing vocabulary schedules and corrections still match.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct Key {
    pub entry: i64,
    from: Kind,
    pub prompt: i64,
}

impl Key {
    pub fn new(entry: i64, prompt: i64) -> Self {
        Self {
            entry,
            from: Kind::Context,
            prompt,
        }
    }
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
    );
    CREATE TABLE IF NOT EXISTS score (
        id INTEGER PRIMARY KEY CHECK(id=1), total TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS score_steps (
        key TEXT PRIMARY KEY, delta TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS activity (day TEXT PRIMARY KEY);",
    )?;
    Ok(())
}

pub fn history(db: &Connection) -> Result<History> {
    let mut query = db.prepare("SELECT key, correct, missed, streak, due FROM cards WHERE json_extract(key,'$.from')='context'")?;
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

#[derive(Default, Serialize)]
pub struct Statistics {
    #[serde(serialize_with = "as_decimal")]
    pub score: BigInt,
    pub available: usize,
    pub mastered: usize,
    pub active_days: usize,
    pub window_days: usize,
}

fn as_decimal<S: serde::Serializer>(value: &BigInt, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

fn total(db: &Connection) -> Result<BigInt> {
    let value: Option<String> = db
        .query_row("SELECT total FROM score WHERE id=1", [], |r| r.get(0))
        .optional()?;
    Ok(value.as_deref().unwrap_or("0").parse()?)
}

pub fn statistics(db: &Connection, at: u64) -> Result<Statistics> {
    // Read one consistent snapshot even if another tab grades a card.
    let db = db.unchecked_transaction()?;
    let mut stats = Statistics::default();
    (stats.available, stats.mastered) = db.query_row(
        "SELECT count(*) FILTER (WHERE correct>0), count(*) FILTER (WHERE streak>=3)
         FROM cards WHERE json_extract(key,'$.from')='context'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // An older database remains read-only until the first new grade.
    if db.table_exists(None, "score")? {
        stats.score = total(&db)?;
        (stats.active_days, stats.window_days) = db.query_row(
            "WITH clock AS (SELECT date(?1,'unixepoch','localtime') AS today)
             SELECT count(*) FILTER (WHERE day>=date(today,'-29 days')),
                    coalesce(min(30,cast(julianday(today)-julianday(min(day)) AS INTEGER)+1),0)
             FROM activity, clock WHERE day<=today",
            [at],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
    }
    db.commit()?;
    Ok(stats)
}

// Scoring begins independently of older scheduling streaks. Store signed
// powers as decimal strings so neither SQLite nor JS rounds a long streak.
fn score_answer(db: &Connection, key: &str, correct: bool, at: u64) -> Result<String> {
    let previous: Option<String> = db
        .query_row("SELECT delta FROM score_steps WHERE key=?", [key], |row| {
            row.get(0)
        })
        .optional()?;
    let previous: BigInt = previous.as_deref().unwrap_or("0").parse()?;
    let delta = match (correct, previous.sign()) {
        (true, Sign::Plus) => previous * 2,
        (false, Sign::Minus) => previous * 3,
        (true, _) => BigInt::from(2),
        (false, _) => BigInt::from(-3),
    };
    let score = (total(db)? + &delta).to_string();
    db.execute(
        "INSERT OR REPLACE INTO score_steps(key,delta) VALUES(?,?)",
        params![key, delta.to_string()],
    )?;
    db.execute(
        "INSERT OR REPLACE INTO score(id,total) VALUES(1,?)",
        [&score],
    )?;
    db.execute(
        "INSERT OR IGNORE INTO activity(day) VALUES(date(?,'unixepoch','localtime'))",
        [at],
    )?;
    Ok(score)
}

// Check the review count inside the transaction so two tabs can't grade the same review twice.
pub fn record(db: &mut Connection, grade: Grade, at: u64) -> Result<Option<String>> {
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
        return Ok(None);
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
    let score = score_answer(&tx, &key, grade.correct, at)?;
    tx.commit()?;
    Ok(Some(score))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_and_duplicate_grades() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&db)?;
        let key = Key::new(42, 9);
        let grade = |reviews, correct| Grade {
            key,
            reviews,
            correct,
        };
        assert_eq!(record(&mut db, grade(0, true), 0)?.as_deref(), Some("2"));
        assert!(record(&mut db, grade(0, true), 1)?.is_none());
        assert!(record(&mut db, grade(1, true), 86399)?.is_none());
        assert_eq!(
            record(&mut db, grade(1, true), 86400)?.as_deref(),
            Some("6")
        );
        assert_eq!(history(&db)?[&key].due, 4 * 86400);
        assert_eq!(
            record(&mut db, grade(2, false), 4 * 86400)?.as_deref(),
            Some("3")
        );
        let cards = history(&db)?;
        let p = &cards[&key];
        assert_eq!(
            (p.correct, p.missed, p.next_days(), p.due),
            (2, 1, 1, 4 * 86400 + 60)
        );
        Ok(())
    }

    #[test]
    fn scores_are_cumulative_and_streaks_are_per_meaning() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&db)?;
        let first = Key::new(42, 9);
        let second = Key::new(42, 10);
        let mut at = 1_700_000_000;
        for (key, correct, expected) in [
            (first, true, 2),
            (first, true, 6),
            (first, true, 14),
            (first, true, 30),
            (first, true, 62),
            (first, false, 59),
            (first, false, 50),
            (first, false, 23),
            (first, false, -58),
            (second, true, -56),
            (first, true, -54),
            (second, false, -57),
            (first, true, -53),
            (first, true, -45),
        ] {
            let existing = history(&db)?;
            let reviews = existing.get(&key).map_or(0, Progress::reviews);
            at = at.max(existing.get(&key).map_or(0, |p| p.due));
            let grade = Grade {
                key,
                correct,
                reviews,
            };
            assert_eq!(record(&mut db, grade, at)?, Some(expected.to_string()));
            let stats = statistics(&db, at)?;
            assert_eq!(stats.score, BigInt::from(expected));
            assert_eq!(
                stats.mastered,
                usize::from(matches!(expected, 14 | 30 | 62 | -45))
            );
            assert_eq!(
                stats.available,
                if existing.contains_key(&second) || key == second {
                    2
                } else {
                    1
                }
            );
        }
        Ok(())
    }

    #[test]
    fn activity_counts_distinct_local_dates_and_rolls_off_after_thirty_days() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&db)?;
        let start = 1_700_000_000;
        let activity = |db: &Connection, day| -> Result<_> {
            let stats = statistics(db, start + day * 86400u64)?;
            Ok((stats.active_days, stats.window_days))
        };
        assert_eq!(activity(&db, 0u64)?, (0, 0));
        for (key, day) in [(1, 0u64), (2, 0), (3, 9)] {
            record(
                &mut db,
                Grade {
                    key: Key::new(key, 1),
                    reviews: 0,
                    correct: false,
                },
                start + day * 86400,
            )?;
        }
        assert_eq!(activity(&db, 9u64)?, (2, 10));
        assert_eq!(activity(&db, 29u64)?, (2, 30));
        assert_eq!(activity(&db, 30u64)?, (1, 30));
        assert_eq!(activity(&db, 39u64)?, (0, 30));
        Ok(())
    }

    #[test]
    fn legacy_vocabulary_and_schedule_survive_without_retroactive_points() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(r#"CREATE TABLE cards (key TEXT PRIMARY KEY,correct INTEGER,missed INTEGER,streak INTEGER,due INTEGER);
            INSERT INTO cards VALUES ('{"entry":5,"from":"english"}',10,0,10,1),
                ('{"entry":5,"from":"spanish"}',5,0,5,1),
                ('{"entry":5,"from":"context","prompt":6}',4,1,3,200);
        "#)?;
        let stats = statistics(&db, 1)?;
        assert_eq!(
            (stats.available, stats.mastered, stats.window_days),
            (1, 1, 0)
        );
        assert_eq!(stats.score, BigInt::from(0));
        assert_eq!(history(&db)?.len(), 1);
        init(&db)?;
        let key = Key::new(5, 6);
        assert_eq!(
            record(
                &mut db,
                Grade {
                    key,
                    reviews: 5,
                    correct: true
                },
                200
            )?
            .as_deref(),
            Some("2")
        );
        let due = history(&db)?[&key].due;
        assert_eq!(due, 200 + 14 * 86400);
        init(&db)?;
        assert_eq!(
            record(
                &mut db,
                Grade {
                    key,
                    reviews: 6,
                    correct: false
                },
                due
            )?
            .as_deref(),
            Some("-1")
        );
        let stats = statistics(&db, due)?;
        assert_eq!((stats.available, stats.mastered), (1, 0));
        assert_eq!(
            db.query_row("SELECT count(*) FROM cards", [], |r| r.get::<_, usize>(0))?,
            3
        );
        Ok(())
    }

    #[test]
    fn long_losing_streaks_remain_exact() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        init(&db)?;
        for reviews in 0..50 {
            record(
                &mut db,
                Grade {
                    key: Key::new(1, 1),
                    reviews,
                    correct: false,
                },
                u64::from(reviews) * 60,
            )?;
        }
        let stats = statistics(&db, 3000)?;
        let expected = (3i128 - 3i128.pow(51)) / 2;
        assert_eq!(serde_json::to_value(stats)?["score"], expected.to_string());
        Ok(())
    }
}
