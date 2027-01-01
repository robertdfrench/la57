mod context;
pub(crate) mod dispute;
mod progress;
mod source;

use crate::Store;
use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header::CACHE_CONTROL},
    routing::{get, post},
};
use progress::{Direction, Grade, History, Key, now};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::{Arc, Mutex},
};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone)]
struct Repaso {
    library: Store,
    progress: Store,
    pending: Arc<Mutex<VecDeque<Card>>>,
}

impl Repaso {
    fn new(library: Store) -> Self {
        Self {
            progress: Store(format!("{}.repaso.sqlite3", library.0)),
            library,
            pending: Arc::default(),
        }
    }

    fn history(&self) -> Result<History> {
        if !Path::new(&self.progress.0).try_exists()? {
            return Ok(History::new());
        }
        self.progress.read(progress::history)
    }
}

pub fn routes(library: Store) -> Router<Store> {
    Router::new()
        .route("/api/repaso/session", get(session))
        .route("/api/repaso/source", get(source::read))
        .route("/api/repaso/documents", get(source::list))
        .route("/api/repaso/dispute", post(dispute::submit))
        .route("/api/repaso/dispute/retry", post(dispute::retry))
        .route("/api/repaso/review", post(review))
        .route("/api/repaso/stats", get(stats))
        .layer(axum::middleware::map_response(
            |mut response: axum::response::Response| async {
                response
                    .headers_mut()
                    .insert(CACHE_CONTROL, "no-store".parse().unwrap());
                response
            },
        ))
        .with_state(Repaso::new(library))
}

type ApiError = (StatusCode, &'static str);

fn storage_error(error: anyhow::Error) -> ApiError {
    activity!("Repaso · {error:#}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Couldn’t access Repaso. Check the server log.",
    )
}

#[derive(Deserialize)]
struct Round {
    size: usize,
    from: Option<Direction>,
    first: Option<i64>,
    #[serde(default, deserialize_with = "focus_ids")]
    focus: Vec<i64>,
}

fn focus_ids<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<i64>, D::Error> {
    let ids = String::deserialize(input)?;
    ids.split(',')
        .map(|s| s.parse().map_err(serde::de::Error::custom))
        .collect()
}

#[derive(Clone, Serialize)]
struct Card {
    id: String,
    key: Key,
    front: String,
    // Keep the original Spanish available for reading and flagging the source.
    #[serde(skip_serializing_if = "Option::is_none")]
    original_front: Option<String>,
    #[serde(skip)]
    original_answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<context::Target>,
    reviews: u32,
    #[serde(skip)]
    answer: String,
    #[serde(skip)]
    next_days: u32,
    // Retain graded attempts in the bounded queue for disputes after feedback.
    #[serde(skip)]
    answered: bool,
}

impl Card {
    fn sentence(&self) -> i64 {
        self.context
            .as_ref()
            .map_or(self.key.entry, |target| target.sentence)
    }
}

#[derive(Serialize)]
struct Session {
    cards: Vec<Card>,
    next_due: Option<u64>,
}

fn prepare(db: &Connection, round: Round, history: &History, current: u64) -> Result<Session> {
    if round.from == Some(Direction::Context) {
        return context::prepare(db, round, history, current);
    }
    let reviews = dispute::reviews(db)?;
    let eligible: HashMap<i64, bool> = db
        .prepare(&format!(
            "SELECT id,{} FROM entries WHERE kind='sentence' AND trim(text)<>'' AND trim(meaning)<>''
                AND id NOT IN (SELECT sentence FROM source_issues)",
            source::FOCUSED
        ))?
        .query_map([serde_json::to_string(&round.focus)?], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut due = vec![];
    let mut next_due = None;
    for (&key, p) in history {
        if key.from == Direction::Context
            || !eligible.contains_key(&key.entry)
            || reviews.held.contains(&(key, key.entry))
            || round.from.is_some_and(|from| from != key.from)
        {
            continue;
        }
        if p.due <= current {
            due.push((p.due, key));
        } else {
            next_due = Some(p.due.min(next_due.unwrap_or(p.due)));
        }
    }
    due.sort_by_key(|(at, key)| (*at, key.entry));
    let mut keys: Vec<_> = due
        .into_iter()
        .take(round.size)
        .map(|(_, key)| key)
        .collect();
    let seen: HashSet<_> = keys.iter().map(|k| k.entry).collect();

    // Alternate new directions without giving away the other side in the same round.
    let mut ids: Vec<_> = eligible.keys().copied().collect();
    fastrand::shuffle(&mut ids);
    if let Some(index) = ids.iter().position(|&id| Some(id) == round.first) {
        ids.swap(0, index);
    }
    if !round.focus.is_empty() {
        ids.sort_by_key(|id| !eligible[id]);
    }
    let mut directions = [Direction::Spanish, Direction::English];
    for entry in ids {
        if keys.len() == round.size {
            break;
        }
        if seen.contains(&entry) {
            continue;
        }
        for from in directions {
            let key = Key {
                entry,
                from,
                prompt: None,
            };
            if round.from.is_none_or(|d| d == from)
                && !history.contains_key(&key)
                && !reviews.held.contains(&(key, entry))
            {
                keys.push(key);
                directions = if from == Direction::Spanish {
                    [Direction::English, Direction::Spanish]
                } else {
                    [Direction::Spanish, Direction::English]
                };
                break;
            }
        }
    }
    let mut lookup =
        db.prepare("SELECT text,meaning FROM entries WHERE id=? AND kind='sentence'")?;
    let mut cards = vec![];
    for key in keys {
        let (es, en): (String, String) =
            lookup.query_row([key.entry], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let (front, answer) = match key.from {
            Direction::Spanish => (es, en),
            Direction::English => (en, es),
            Direction::Context => unreachable!(),
        };
        let edit = reviews
            .edits
            .get(&(key, key.entry))
            .filter(|edit| edit.original.front == front && edit.original.answer == answer);
        let original_front = edit
            .filter(|_| key.from == Direction::Spanish)
            .map(|_| front.clone());
        let original_answer = edit
            .filter(|_| key.from == Direction::English)
            .map(|_| answer.clone());
        let (front, answer) = match edit {
            Some(edit) => (edit.updated.front.clone(), edit.updated.answer.clone()),
            None => (front, answer),
        };
        let fresh = progress::Progress::default();
        let p = history.get(&key).unwrap_or(&fresh);
        cards.push(Card {
            id: format!("{:032x}", fastrand::u128(..)),
            key,
            front,
            original_front,
            original_answer,
            context: None,
            answer,
            reviews: p.reviews(),
            next_days: p.next_days(),
            answered: false,
        });
    }
    Ok(Session { cards, next_due })
}

async fn session(
    State(app): State<Repaso>,
    Query(round): Query<Round>,
) -> Result<Json<Session>, ApiError> {
    if !(1..=50).contains(&round.size) {
        return Err((StatusCode::BAD_REQUEST, "Choose between 1 and 50 cards."));
    }
    let history = app.history().map_err(storage_error)?;
    let library = app.library.clone();
    let result =
        tokio::task::spawn_blocking(move || library.read(|db| prepare(db, round, &history, now())))
            .await
            .map_err(|e| storage_error(e.into()))?
            .map_err(storage_error)?;
    let mut pending = app.pending.lock().unwrap();
    pending.extend(result.cards.iter().cloned());
    let expired = pending.len().saturating_sub(500);
    pending.drain(..expired);
    Ok(Json(result))
}

fn normalize(text: &str) -> String {
    // Imported dialogue can wrap the sentence in quotes and put its final
    // punctuation inside them. Strip the whole boundary, including spaces.
    let line = text
        .replace(['\u{200b}', '\u{feff}'], "")
        .nfc()
        .collect::<String>()
        .to_lowercase()
        .replace(['’', '‘'], "'")
        .replace(['‐', '‑'], "-")
        .replace(['“', '”', '«', '»'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let opening = [' ', '¿', '¡', '—', '–', '"', '\''];
    let line = line.trim_start_matches(opening);
    // A keyboard hyphen is also used for dialogue, but keep minus signs.
    let line = match line.strip_prefix('-') {
        Some(rest) if !rest.starts_with(char::is_numeric) => rest.trim_start_matches(opening),
        _ => line,
    };
    line.trim_end_matches([' ', '.', '!', '?', '…', '—', '–', '"', '\''])
        .to_owned()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    id: String,
    answer: String,
}

#[derive(Serialize)]
struct Feedback {
    #[serde(skip_serializing_if = "Option::is_none")]
    original_answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<String>,
    correct: bool,
    answer: String,
    next_days: u32,
}

async fn review(
    State(app): State<Repaso>,
    Json(attempt): Json<Attempt>,
) -> Result<Json<Feedback>, ApiError> {
    if attempt.answer.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Type an answer first."));
    }
    let mut pending = app.pending.lock().unwrap();
    let Some(index) = pending
        .iter()
        .position(|card| card.id == attempt.id && !card.answered)
    else {
        return Err((
            StatusCode::CONFLICT,
            "This card has expired or was already answered.",
        ));
    };
    let card = &pending[index];
    let blocked = app
        .library
        .read(|db| {
            if dispute::holds(db)?.contains(&(card.key, card.sentence())) {
                return Ok(Some("This card is awaiting review. No grade was recorded."));
            }
            let flagged = match &card.context {
                Some(target) => crate::issues::overlaps(db, target.sentence, target.span())?,
                None => db
                    .prepare("SELECT 1 FROM source_issues WHERE sentence=?")?
                    .exists([card.key.entry])?,
            };
            Ok(flagged.then_some("This example was flagged in Base. No grade was recorded."))
        })
        .map_err(storage_error)?;
    if let Some(message) = blocked {
        pending.remove(index);
        return Err((StatusCode::CONFLICT, message));
    }
    let typed = normalize(&attempt.answer);
    let correct = !typed.is_empty() && typed == normalize(&card.answer);
    let grade = Grade {
        key: card.key,
        reviews: card.reviews,
        correct,
    };
    let saved = (|| -> Result<_> {
        let mut db = Connection::open(&app.progress.0)?;
        progress::init(&db)?;
        progress::record(&mut db, grade, now())
    })()
    .map_err(storage_error)?;
    pending[index].answered = true;
    let card = &pending[index];
    if !saved {
        return Err((
            StatusCode::CONFLICT,
            "This card was already answered in another round.",
        ));
    }
    Ok(Json(Feedback {
        original_answer: card.original_answer.clone(),
        correct,
        answer: card.answer.clone(),
        translation: card
            .context
            .as_ref()
            .map(|target| target.translation.clone()),
        next_days: if correct { card.next_days } else { 0 },
    }))
}

#[derive(Serialize, Default)]
struct Totals {
    cards: usize,
    correct: u64,
    missed: u64,
    due: usize,
    awaiting_review: usize,
    failed_reviews: usize,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Scope {
    #[serde(default)]
    context: bool,
}

async fn stats(
    State(app): State<Repaso>,
    Query(scope): Query<Scope>,
) -> Result<Json<Totals>, ApiError> {
    let mut totals = Totals::default();
    let current = now();
    let history = app.history().map_err(storage_error)?;
    let blocked = app
        .library
        .read(|db| {
            let reviews = dispute::reviews(db)?;
            totals.awaiting_review = reviews
                .held
                .iter()
                .filter(|(key, _)| (key.from == Direction::Context) == scope.context)
                .count();
            totals.failed_reviews = dispute::failed(db, scope.context)?;
            if scope.context {
                context::unavailable(db, &history, &context::opaque_expressions(db)?, &reviews)
            } else {
                let mut flagged = db.prepare("SELECT DISTINCT sentence FROM source_issues")?;
                let ids = flagged
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<HashSet<i64>>>()?;
                Ok(history
                    .keys()
                    .filter(|key| {
                        ids.contains(&key.entry) || reviews.held.contains(&(**key, key.entry))
                    })
                    .copied()
                    .collect())
            }
        })
        .map_err(storage_error)?;
    for (key, p) in history {
        if (key.from == Direction::Context) != scope.context {
            continue;
        }
        totals.cards += 1;
        totals.correct += u64::from(p.correct);
        totals.missed += u64::from(p.missed);
        totals.due += usize::from(p.due <= current && !blocked.contains(&key));
    }
    Ok(Json(totals))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::{English, Spanish};

    fn library() -> Result<(tempfile::TempDir, Repaso)> {
        let dir = tempfile::tempdir()?;
        let store = Store(
            dir.path()
                .join("library.sqlite")
                .to_string_lossy()
                .into_owned(),
        );
        let conn = Connection::open(&store.0)?;
        conn.execute_batch(include_str!("../schema.sql"))?;
        conn.execute_batch(
            "INSERT INTO entries(id,kind,text,meaning,normalized) SELECT column1,column2,column3,column4,column3 FROM (VALUES
              (1,'sentence','Me gustan las papas fritas.','I like French fries.'),
              (2,'sentence','Cuando era niño.','When I was a kid.'),
              (3,'sentence','Sin traducción',''),
              (4,'word','pala','shovel'),
              (5,'sentence','¿Tienes hambre?','Are you hungry?'));",
        )?;
        Ok((dir, Repaso::new(store)))
    }

    #[test]
    fn matches_wording_including_accents() {
        assert_eq!(
            normalize("  ¿TIENES   hambre? "),
            normalize("Tienes hambre")
        );
        assert_eq!(normalize("She’s here."), normalize("She's here"));
        assert_eq!(normalize("café"), normalize("cafe\u{301}"));
        for (a, b) in [
            ("niño", "nino"),
            ("sí", "si"),
            ("I like fries", "I like French fries"),
            ("I enjoy French fries", "I like French fries"),
            ("tú y yo", "yo y tú"),
        ] {
            assert_ne!(normalize(a), normalize(b));
        }
    }

    #[test]
    fn dialogue_uses_the_same_wording_without_the_typesetting() {
        for answer in [
            "A lot of work",
            "A lot of work.",
            "\"A lot of work.\"",
            "«A lot of work!»",
        ] {
            assert_eq!(normalize("“A lot of work.”"), normalize(answer));
        }
        for answer in [
            "Mucho trabajo",
            "— Mucho trabajo.",
            "-Mucho trabajo",
            "- Mucho trabajo",
        ] {
            assert_eq!(normalize("—Mucho trabajo."), normalize(answer));
        }
        assert_eq!(normalize("\u{200b}— ¿Por qué?"), "por qué");
        assert_ne!(normalize("—¿Por qué?"), normalize("Por que"));
        assert_ne!(normalize("“A lot of work.”"), normalize("Lots of work"));
        assert_ne!(normalize("—Mucho trabajo."), normalize("Trabajo mucho"));
        assert_ne!(normalize("“Don’t.”"), normalize("Dont"));
        assert_ne!(normalize("-5 grados"), normalize("5 grados"));
    }

    #[test]
    fn whole_sentences_prioritize_due_and_keep_directions_separate() -> Result<()> {
        let (_dir, app) = library()?;
        let round = || Round {
            size: 10,
            from: None,
            focus: vec![],
            first: Some(1),
        };
        let fresh = app
            .library
            .read(|db| prepare(db, round(), &History::new(), 0))?;
        assert_eq!(fresh.cards.len(), 3);
        assert_eq!(fresh.cards[0].front, "Me gustan las papas fritas.");
        assert_eq!(fresh.cards[1].key.from, English);
        assert_eq!(fresh.cards[2].key.from, Spanish);
        assert_eq!(
            fresh
                .cards
                .iter()
                .map(|c| c.key.entry)
                .collect::<HashSet<_>>()
                .len(),
            3
        );
        let mut history = History::new();
        for (entry, from, due) in [(1, Spanish, 150), (5, Spanish, 40), (2, English, 12)] {
            history.insert(
                Key {
                    entry,
                    from,
                    prompt: None,
                },
                progress::Progress {
                    due,
                    correct: 1,
                    ..Default::default()
                },
            );
        }
        let result = app.library.read(|db| prepare(db, round(), &history, 50))?;
        assert_eq!(result.next_due, Some(150));
        assert_eq!(
            result.cards.iter().map(|c| c.key.entry).collect::<Vec<_>>(),
            [2, 5, 1]
        );
        assert_eq!(result.cards[2].front, "I like French fries.");
        assert_eq!(result.cards[2].reviews, 0);
        Ok(())
    }

    #[tokio::test]
    async fn focus_only_prioritizes_new_sentences_and_disputes_preserve_due_reviews() -> Result<()>
    {
        let (_dir, app) = library()?;
        app.library.write(|db| {
            db.execute_batch(
                "INSERT INTO entries(id,kind,text,normalized) VALUES
                (10,'document','Uno','uno'), (11,'document','Dos','dos');
                INSERT INTO links VALUES (10,2,'part',0),(10,2,'part',1),(11,5,'part',0);",
            )?;
            Ok(())
        })?;
        let round = || Round {
            size: 5,
            from: Some(Spanish),
            first: Some(1),
            focus: vec![10, 11],
        };
        let cards = session(State(app.clone()), Query(round()))
            .await
            .unwrap()
            .0
            .cards;
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[2].key.entry, 1);
        let mut history = History::new();
        history.insert(
            cards[2].key,
            progress::Progress {
                missed: 1,
                due: 10,
                ..Default::default()
            },
        );
        let mixed = app
            .library
            .read(|db| prepare(db, Round { size: 2, ..round() }, &history, 10))?;
        assert_eq!(mixed.cards[0].key.entry, 1);
        assert_eq!(mixed.cards[1].reviews, 0);
        assert!(matches!(mixed.cards[1].key.entry, 2 | 5));
        for card in &cards {
            let _ = review(
                State(app.clone()),
                Json(Attempt {
                    id: card.id.clone(),
                    answer: "wrong".into(),
                }),
            )
            .await
            .unwrap();
        }
        app.progress.write(|db| {
            db.execute("UPDATE cards SET due=json_extract(key,'$.entry')", [])?;
            Ok(())
        })?;
        let due = session(State(app.clone()), Query(round()))
            .await
            .unwrap()
            .0
            .cards;
        assert_eq!(
            due.iter().map(|c| c.key.entry).collect::<Vec<_>>(),
            [1, 2, 5]
        );
        let answered = cards.iter().find(|card| card.key.entry == 5).unwrap();
        for (card, reason) in [(answered, "answer_incorrect"), (&due[1], "ill_posed")] {
            let response = dispute::submit(
                State(app.clone()),
                Json(serde_json::from_value(
                    serde_json::json!({"id":card.id,"reason":reason}),
                )?),
            )
            .await
            .unwrap();
            assert_eq!(response.0["queued"], true);
        }
        let reopened = Repaso::new(app.library.clone());
        let totals = stats(State(reopened.clone()), Query(Scope::default()))
            .await
            .unwrap();
        assert_eq!((totals.due, totals.missed), (1, 3));
        assert_eq!((totals.awaiting_review, totals.failed_reviews), (2, 0));
        let active = session(State(reopened.clone()), Query(round()))
            .await
            .unwrap()
            .0;
        assert_eq!(active.cards.len(), 1);
        assert_eq!(active.cards[0].key.entry, 1);
        let stale = review(
            State(app.clone()),
            Json(Attempt {
                id: due[1].id.clone(),
                answer: due[1].answer.clone(),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(stale.0, StatusCode::CONFLICT);
        let reverse = session(
            State(reopened),
            Query(Round {
                from: Some(English),
                ..round()
            }),
        )
        .await
        .unwrap()
        .0;
        assert!(reverse.cards.iter().any(|card| card.key.entry == 2));
        app.library.write(|db| {
            db.execute("UPDATE answer_disputes SET judgment='Keep'", [])?;
            Ok(())
        })?;
        let resumed = session(State(app.clone()), Query(round())).await.unwrap().0;
        assert_eq!(
            resumed
                .cards
                .iter()
                .map(|c| (c.key.entry, c.reviews))
                .collect::<Vec<_>>(),
            [(1, 1), (2, 1), (5, 1)]
        );
        let totals = stats(State(app), Query(Scope::default())).await.unwrap();
        assert_eq!(
            (totals.due, totals.missed, totals.awaiting_review),
            (3, 3, 0)
        );
        Ok(())
    }

    #[tokio::test]
    async fn flagged_sentences_cannot_be_graded_in_either_direction() -> Result<()> {
        let (_dir, app) = library()?;
        let round = || Round {
            size: 5,
            from: None,
            focus: vec![],
            first: Some(1),
        };
        let pending = session(State(app.clone()), Query(round())).await.unwrap().0;
        app.library.write(|db| {
            crate::issues::detected(db, 1, &pending.cards[0].front, "papas", "Example")
        })?;
        let attempt = Attempt {
            id: pending.cards[0].id.clone(),
            answer: "A draft".into(),
        };
        let status = review(State(app.clone()), Json(attempt))
            .await
            .err()
            .unwrap()
            .0;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(!Path::new(&app.progress.0).exists());
        for from in [Spanish, English] {
            let cards = session(
                State(app.clone()),
                Query(Round {
                    from: Some(from),
                    ..round()
                }),
            )
            .await
            .unwrap()
            .0
            .cards;
            assert_eq!(cards.len(), 2);
            assert!(cards.iter().all(|c| c.key.entry != 1));
        }
        Ok(())
    }

    #[tokio::test]
    async fn only_first_answer_counts_and_only_in_repaso() -> Result<()> {
        let (_dir, app) = library()?;
        let before = std::fs::read(&app.library.0)?;
        let load = |from| {
            session(
                State(app.clone()),
                Query(Round {
                    size: 1,
                    from: Some(from),
                    focus: vec![],
                    first: Some(1),
                }),
            )
        };
        let send = |id: &str, text: &str| {
            review(
                State(app.clone()),
                Json(Attempt {
                    id: id.to_owned(),
                    answer: text.to_owned(),
                }),
            )
        };
        let a = load(Spanish).await.unwrap().0;
        let b = load(Spanish).await.unwrap().0;
        let id = &a.cards[0].id;
        assert!(!serde_json::to_string(&a)?.contains("I like French fries."));
        assert!(!Path::new(&app.progress.0).exists());
        assert_eq!(
            send(id, " ").await.err().unwrap().0,
            StatusCode::BAD_REQUEST
        );
        let feedback = send(id, "I enjoy French fries.").await.unwrap().0;
        assert!(!feedback.correct);
        assert_eq!(feedback.answer, "I like French fries.");
        for stale in [id, &b.cards[0].id] {
            assert_eq!(
                send(stale, &feedback.answer).await.err().unwrap().0,
                StatusCode::CONFLICT
            );
        }
        let back = load(English).await.unwrap().0;
        assert_eq!(back.cards[0].front, feedback.answer);
        assert!(
            send(&back.cards[0].id, "Me gustan las papas fritas.")
                .await
                .unwrap()
                .correct
        );
        let reopened = Repaso::new(app.library.clone());
        let totals = stats(State(reopened), Query(Scope::default()))
            .await
            .unwrap();
        assert_eq!((totals.cards, totals.correct, totals.missed), (2, 1, 1));
        assert_eq!(std::fs::read(&app.library.0)?, before);
        Ok(())
    }
}
