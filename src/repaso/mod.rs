mod context;
pub(crate) mod dispute;
mod human;
mod progress;
pub(crate) mod resolve;
mod source;

use crate::Store;
use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header::CACHE_CONTROL},
    routing::{get, post},
};
use progress::{Grade, History, Key, now};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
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
        .route(
            "/api/repaso/ambiguous",
            get(human::list).post(human::resolve),
        )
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
    first: Option<i64>,
    #[serde(default, deserialize_with = "document_ids")]
    queue: Vec<i64>,
}

fn document_ids<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<i64>, D::Error> {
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
    context: context::Target,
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
        self.context.sentence
    }
}

#[derive(Serialize)]
struct Session {
    cards: Vec<Card>,
    next_due: Option<u64>,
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
    let result = tokio::task::spawn_blocking(move || {
        library.read(|db| context::prepare(db, round, &history, now()))
    })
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
    score: String,
    translation: String,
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
            let reviews = dispute::reviews(db)?;
            if reviews.held.contains(&(card.key, card.sentence())) {
                return Ok(Some("This card is awaiting review. No grade was recorded."));
            }
            if !context::current(db, card, &reviews)? {
                return Ok(Some("This card changed in Base. No grade was recorded."));
            }
            let flagged = crate::issues::overlaps(db, card.sentence(), card.context.span())?;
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
    let Some(score) = saved else {
        return Err((
            StatusCode::CONFLICT,
            "This card was already answered in another round.",
        ));
    };
    Ok(Json(Feedback {
        score,
        correct,
        answer: card.answer.clone(),
        translation: card.context.translation.clone(),
        next_days: if correct { card.next_days } else { 0 },
    }))
}

#[derive(Serialize)]
struct Totals {
    #[serde(flatten)]
    progress: progress::Statistics,
    awaiting_review: usize,
    failed_reviews: usize,
}

async fn stats(State(app): State<Repaso>) -> Result<Json<Totals>, ApiError> {
    let progress = if Path::new(&app.progress.0)
        .try_exists()
        .map_err(|e| storage_error(e.into()))?
    {
        app.progress
            .read(|db| progress::statistics(db, now()))
            .map_err(storage_error)?
    } else {
        progress::Statistics::default()
    };
    let (awaiting_review, failed_reviews) = app
        .library
        .read(|db| Ok((dispute::holds(db)?.len(), dispute::failed(db)?)))
        .map_err(storage_error)?;
    Ok(Json(Totals {
        progress,
        awaiting_review,
        failed_reviews,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Entry};

    pub(super) fn library() -> Result<(tempfile::TempDir, Repaso)> {
        let dir = tempfile::tempdir()?;
        let store = Store(
            dir.path()
                .join("library.sqlite")
                .to_string_lossy()
                .into_owned(),
        );
        let conn = db::open(&store.0)?;
        conn.execute_batch(include_str!("../schema.sql"))?;
        let mut sentence = Entry::new("sentence", "La casa azul.");
        sentence.meaning = "The blue house.".into();
        let mut word = Entry::new("word", "azul");
        word.meaning = "blue".into();
        sentence.parts.push(word);
        db::add(&conn, &sentence)?;
        Ok((dir, Repaso::new(store)))
    }

    pub(super) fn round() -> Round {
        Round {
            size: 5,
            queue: vec![],
            first: None,
        }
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

    #[tokio::test]
    async fn pending_cards_are_checked_again_before_grading() -> Result<()> {
        for reason in ["answer_incorrect", "ill_posed", "source"] {
            let (_dir, app) = library()?;
            let card = session(State(app.clone()), Query(round()))
                .await
                .unwrap()
                .0
                .cards
                .remove(0);
            if reason == "source" {
                app.library.write(|db| {
                    crate::issues::detected(db, card.sentence(), &card.front, "azul", "Example")
                })?;
            } else {
                let _ = dispute::submit(
                    State(app.clone()),
                    Json(serde_json::from_value(
                        serde_json::json!({"id":card.id,"reason":reason}),
                    )?),
                )
                .await
                .unwrap();
                assert_eq!(stats(State(app.clone())).await.unwrap().awaiting_review, 1);
            }
            let reopened = Repaso::new(app.library.clone());
            assert!(
                session(State(reopened), Query(round()))
                    .await
                    .unwrap()
                    .0
                    .cards
                    .is_empty()
            );
            let attempt = Attempt {
                id: card.id,
                answer: "blue".into(),
            };
            assert_eq!(
                review(State(app.clone()), Json(attempt))
                    .await
                    .err()
                    .unwrap()
                    .0,
                StatusCode::CONFLICT
            );
            assert!(!Path::new(&app.progress.0).exists());
        }
        Ok(())
    }

    #[tokio::test]
    async fn only_first_answer_counts_and_only_in_repaso() -> Result<()> {
        let (_dir, app) = library()?;
        let before = std::fs::read(&app.library.0)?;
        let load = || session(State(app.clone()), Query(round()));
        let send = |id: &str, text: &str| {
            review(
                State(app.clone()),
                Json(Attempt {
                    id: id.to_owned(),
                    answer: text.to_owned(),
                }),
            )
        };
        let a = load().await.unwrap().0;
        let b = load().await.unwrap().0;
        let id = &a.cards[0].id;
        assert!(!serde_json::to_string(&a)?.contains("The blue house."));
        assert!(!Path::new(&app.progress.0).exists());
        assert_eq!(
            send(id, " ").await.err().unwrap().0,
            StatusCode::BAD_REQUEST
        );
        let feedback = send(id, "red").await.unwrap().0;
        assert!(!feedback.correct);
        assert_eq!(feedback.answer, "blue");
        assert_eq!(feedback.score, "-3");
        for stale in [id, &b.cards[0].id] {
            assert_eq!(
                send(stale, &feedback.answer).await.err().unwrap().0,
                StatusCode::CONFLICT
            );
        }
        assert!(load().await.unwrap().0.cards.is_empty());
        let reopened = Repaso::new(app.library.clone());
        let totals = stats(State(reopened)).await.unwrap();
        assert_eq!(totals.progress.score.to_string(), "-3");
        assert_eq!(totals.progress.active_days, 1);
        assert_eq!(std::fs::read(&app.library.0)?, before);
        Ok(())
    }
}
