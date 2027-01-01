use super::{ApiError, Card, Direction, Key, Repaso, context, storage_error};
use crate::{Store, codex, trace::Batch};
use anyhow::{Result, ensure};
use axum::{Json, extract::State, http::StatusCode};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "snake_case")]
enum Reason {
    #[default]
    AnswerIncorrect,
    IllPosed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Dispute {
    id: String,
    reason: Reason,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Snapshot {
    #[serde(flatten)]
    key: Key,
    sentence: i64,
    pub front: String,
    pub answer: String,
    pub target: Option<String>,
    pub translation: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Input {
    // Older queued requests were all answer disputes.
    #[serde(default)]
    reason: Reason,
    #[serde(flatten)]
    card: Snapshot,
}

fn enqueue(db: &Connection, card: &Card, reason: Reason) -> Result<()> {
    // Only the issued question and saved answer. No student text.
    let input = Input {
        reason,
        card: Snapshot {
            key: card.key,
            sentence: card.sentence(),
            front: card.front.clone(),
            answer: card.answer.clone(),
            target: card.context.as_ref().map(|t| t.text.clone()),
            translation: card.context.as_ref().map(|t| t.translation.clone()),
        },
    };
    db.execute(
        "INSERT INTO answer_disputes(attempt,entry,input) VALUES(?,?,?)
         ON CONFLICT(attempt) DO NOTHING",
        params![card.id, card.key.entry, serde_json::to_string(&input)?],
    )?;
    Ok(())
}

pub(super) async fn submit(
    State(app): State<Repaso>,
    Json(dispute): Json<Dispute>,
) -> Result<Json<Value>, ApiError> {
    // Serialize the hold with grading of attempts issued in other tabs.
    let attempts = app.pending.lock().unwrap();
    let card = attempts
        .iter()
        .find(|card| card.id == dispute.id)
        .ok_or((StatusCode::CONFLICT, "This card has expired."))?;
    app.library
        .write(|db| {
            if !holds(db)?.contains(&(card.key, card.sentence())) {
                enqueue(db, card, dispute.reason)?;
            }
            Ok(())
        })
        .map_err(storage_error)?;
    crate::assessment::wake();
    Ok(Json(
        json!({"queued":true, "available":codex::binary().is_some()}),
    ))
}

pub(super) struct Edit {
    pub original: Snapshot,
    pub updated: Snapshot,
}

type CardId = (Key, i64);

// A missing judgment is the hold, including while offline or after a failed
// call. The worker commits a decision and any correction in one transaction.
pub(super) fn holds(db: &Connection) -> Result<HashSet<CardId>> {
    let mut query = db.prepare("SELECT input FROM answer_disputes WHERE judgment IS NULL")?;
    let mut rows = query.query([])?;
    let mut holds = HashSet::new();
    while let Some(row) = rows.next()? {
        let input: Input = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        holds.insert((input.card.key, input.card.sentence));
    }
    Ok(holds)
}

pub(super) struct Reviews {
    pub held: HashSet<CardId>,
    pub edits: HashMap<CardId, Edit>,
}

pub(super) fn reviews(db: &Connection) -> Result<Reviews> {
    let held = holds(db)?;
    let mut edits = HashMap::new();
    let mut query = db.prepare("SELECT original,updated FROM repaso_edits")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let original: Snapshot = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        let updated = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        edits.insert(
            (original.key, original.sentence),
            Edit { original, updated },
        );
    }
    Ok(Reviews { held, edits })
}

const FAILED: &str =
    "judgment IS NULL AND error IS NOT NULL AND (json_extract(input,'$.from')='context')=?";

pub(super) fn failed(db: &Connection, context: bool) -> Result<usize> {
    Ok(db.query_row(
        &format!("SELECT count(*) FROM answer_disputes WHERE {FAILED}"),
        [context],
        |row| row.get(0),
    )?)
}

pub(super) async fn retry(
    State(app): State<Repaso>,
    Json(scope): Json<super::Scope>,
) -> Result<Json<Value>, ApiError> {
    let count = app
        .library
        .write(|db| {
            Ok(db.execute(
                &format!("UPDATE answer_disputes SET error=NULL WHERE {FAILED}"),
                [scope.context],
            )?)
        })
        .map_err(storage_error)?;
    crate::assessment::wake();
    Ok(Json(json!({"queued":count})))
}

const MODEL: &str = "gpt-6.2-sol";

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Keep,
    Revise,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    decision: Decision,
    explanation: String,
    question: String,
    answer: String,
    translation: String,
}

struct Judgment {
    summary: String,
    replacement: Option<Snapshot>,
}

fn judgment(card: &Snapshot, output: &str) -> Result<Judgment> {
    let review: Review = serde_json::from_str(output)?;
    let explanation = review.explanation.trim();
    ensure!(
        !explanation.is_empty() && explanation.len() <= 2000,
        "Invalid explanation"
    );
    let question = review.question.trim();
    let answer = review.answer.trim();
    let translation = review.translation.trim();
    let mut replacement = None;
    let action = match review.decision {
        Decision::Keep => "Keep",
        Decision::Revise => {
            for text in [question, answer] {
                ensure!(
                    !super::normalize(text).is_empty() && text.len() <= 16000,
                    "Invalid replacement"
                );
            }
            let mut updated = card.clone();
            if let Some(target) = &card.target {
                ensure!(
                    context::valid_target(&card.front, target, question),
                    "Invalid target"
                );
                ensure!(
                    !translation.is_empty() && translation.len() <= 16000,
                    "Invalid translation"
                );
                updated.target = Some(question.to_owned());
                updated.translation = Some(translation.to_owned());
            } else {
                ensure!(translation.is_empty(), "Unexpected translation");
                updated.front = question.to_owned();
            }
            updated.answer = answer.to_owned();
            ensure!(updated != *card, "Revision contains no changes");
            replacement = Some(updated);
            "Revise"
        }
    };
    Ok(Judgment {
        summary: format!("{action} — {explanation}"),
        replacement,
    })
}

async fn review(store: &Store, input: &Input) -> Result<Judgment> {
    let batch = Batch::new(0, 1, 0).stage(" · card dispute");
    let output = codex::execute(
        &store.0,
        std::slice::from_ref(&input.card.front),
        &batch,
        Some(MODEL),
        serde_json::from_str(include_str!("../../functions/dispute.schema.json"))?,
        format!(
            "{}Card: {}",
            include_str!("../../functions/dispute.prompt.txt"),
            serde_json::to_string(input)?
        ),
        false,
    )
    .await?;
    judgment(&input.card, &output)
}

// Preserve the original library wording across repeated corrections. A late
// judgment from another tab must not overwrite a newer version of the card.
fn revise(db: &Connection, card: &Snapshot, replacement: &Snapshot) -> Result<bool> {
    Ok(db.execute(
        "INSERT INTO repaso_edits(key,sentence,original,updated) VALUES(?,?,?,?)
         ON CONFLICT(key,sentence) DO UPDATE SET updated=excluded.updated
         WHERE repaso_edits.updated=excluded.original",
        params![
            serde_json::to_string(&card.key)?,
            card.sentence,
            serde_json::to_string(card)?,
            serde_json::to_string(replacement)?
        ],
    )? == 1)
}

fn finish(db: &Connection, id: &str, result: &Result<Judgment>) -> Result<()> {
    let (judgment, error) = match result {
        Ok(review) => (Some(&review.summary), None),
        Err(err) => (None, Some(err.to_string())),
    };
    let saved: Option<(String, String)> = db
        .query_row(
            "UPDATE answer_disputes SET judgment=?,error=?
         WHERE attempt=? AND judgment IS NULL AND error IS NULL RETURNING created,input",
            params![judgment, error, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((created, input)) = saved else {
        return Ok(());
    };
    let Input { reason, card } = serde_json::from_str(&input)?;
    let reason = match reason {
        Reason::AnswerIncorrect => "Answer is incorrect",
        Reason::IllPosed => "Question is ill-posed",
    };
    let direction = match card.key.from {
        Direction::Spanish => "Spanish to English",
        Direction::English => "English to Spanish",
        Direction::Context => "context",
    };
    let target = card
        .target
        .as_ref()
        .map(|t| format!(" [{t}]"))
        .unwrap_or_default();
    let outcome = judgment
        .map(String::as_str)
        .unwrap_or("Review failed. Card paused. Retry in Repaso stats.");
    let mut note = format!(
        "Repaso · {created} UTC · Student dispute “{reason}”\nSentence #{} · {direction} · {}{target} → {}\nLLM review ({MODEL}) · {outcome}",
        card.sentence, card.front, card.answer
    );
    if let Ok(Judgment {
        replacement: Some(updated),
        ..
    }) = result
    {
        if revise(db, &card, updated)? {
            let question = updated.target.as_ref().unwrap_or(&updated.front);
            note.push_str(&format!("\nRevised card: {question} → {}", updated.answer));
            if let Some(translation) = &updated.translation {
                note.push_str(&format!("\n{translation}"));
            }
        } else {
            note.push_str("\nSkipped because the card has since changed.");
        }
    }
    db.execute(
        "UPDATE entries SET note=note ||
         CASE WHEN note='' THEN '' ELSE char(10)||char(10) END || ? WHERE id=?",
        params![note, card.key.entry],
    )?;
    Ok(())
}

// A single worker commits the decision, wording and note together. An
// interrupted request stays queued. No write transaction spans the model call.
pub(crate) async fn drain(store: &Store) -> Result<()> {
    while codex::binary().is_some() {
        let job: Option<(String, String)> = store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT attempt,input FROM answer_disputes
                 WHERE judgment IS NULL AND error IS NULL ORDER BY rowid LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })?;
        let Some((id, input)) = job else { break };
        let result = review(store, &serde_json::from_str(&input)?).await;
        if let Err(error) = &result {
            activity!("Repaso · card dispute failed · {error:#}");
        }
        store.write(|db| finish(db, &id, &result))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::{self, Entry},
        repaso::{self, Round, prepare},
    };
    use axum::extract::Query;

    fn revision(question: &str, answer: &str, translation: &str) -> String {
        json!({"decision":"revise", "explanation":"Better match.", "question":question,
            "answer":answer, "translation":translation})
        .to_string()
    }

    fn resolve(db: &Connection, card: &Card, output: &str) -> Result<()> {
        let input: String = db.query_row(
            "SELECT input FROM answer_disputes WHERE attempt=?",
            [&card.id],
            |r| r.get(0),
        )?;
        let input: Input = serde_json::from_str(&input)?;
        let result = judgment(&input.card, output);
        finish(db, &card.id, &result)?;
        finish(db, &card.id, &result)
    }

    #[test]
    fn disputes_and_model_decisions_are_closed_sets() {
        for value in [
            json!({"id":"x","reason":"other"}),
            json!({"id":"x","reason":"answer_incorrect","comment":"My answer"}),
            json!({"id":"x","reason":"ill_posed","entry":1}),
        ] {
            assert!(serde_json::from_value::<Dispute>(value).is_err());
        }
        let card:Snapshot=serde_json::from_value(json!({
            "entry":1,"from":"context","prompt":3,"sentence":4,"target":"calculó",
            "front":"Calculó mal la distancia.","answer":"misjudged","translation":"He misjudged the distance."
        })).unwrap();
        for target in ["la distancia", "Calculó ma", "inventado", ""] {
            assert!(
                judgment(
                    &card,
                    &revision(target, "misjudged", "He misjudged the distance.")
                )
                .is_err()
            );
        }
        assert!(
            judgment(
                &card,
                &revision("Calculó mal", "", "He misjudged the distance.")
            )
            .is_err()
        );
        for decision in ["keep", "uncertain", "suspend"] {
            let output = json!({"decision":decision,"explanation":"Unclear.","question":"",
                "answer":"","translation":""});
            let result = judgment(&card, &output.to_string());
            if decision != "keep" {
                assert!(result.is_err());
            } else {
                assert!(result.unwrap().replacement.is_none());
            }
        }
    }

    #[test]
    fn context_revision_updates_only_the_disputed_example() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let add = |es: &str, en: &str| {
            let mut sentence = Entry::new("sentence", es);
            sentence.meaning = en.into();
            let mut word = Entry::new("word", "calculó");
            word.meaning = "misjudged".into();
            sentence.parts.push(word);
            db::add(&db, &sentence)
        };
        let first = add(
            "Ella calculó mal la distancia.",
            "She misjudged the distance.",
        )?;
        let round = |id| Round {
            size: 1,
            from: Some(Direction::Context),
            focus: vec![],
            first: Some(id),
        };
        let load = |id| -> Result<Card> {
            Ok(prepare(&db, round(id), &Default::default(), 0)?
                .cards
                .remove(0))
        };
        let initial = load(first)?;
        let stale = load(first)?;
        enqueue(&db, &initial, Reason::IllPosed)?;
        enqueue(&db, &stale, Reason::AnswerIncorrect)?;
        let history = repaso::History::from([(
            initial.key,
            repaso::progress::Progress {
                missed: 1,
                due: 50,
                ..Default::default()
            },
        )]);
        assert_eq!(prepare(&db, round(first), &history, 20)?.next_due, None);
        assert!(prepare(&db, round(first), &history, 50)?.cards.is_empty());
        let other = add("Él calculó mal el tiempo.", "He misjudged the time.")?;
        assert_eq!(prepare(&db, round(first), &history, 20)?.next_due, Some(50));
        assert_eq!(
            prepare(&db, round(first), &history, 50)?.cards[0].sentence(),
            other
        );
        let revised = revision(
            "calculó mal",
            "estimated incorrectly",
            "She estimated the distance incorrectly.",
        );
        resolve(&db, &initial, &revised)?;
        assert_eq!(load(first)?.sentence(), other);
        resolve(
            &db,
            &stale,
            &revision("calculó", "calculated", "She calculated the distance."),
        )?;
        let corrected = load(first)?;
        assert_eq!(corrected.key, initial.key);
        assert_eq!(corrected.answer, "estimated incorrectly");
        assert_eq!(corrected.front, initial.front);
        let target = corrected.context.as_ref().unwrap();
        assert_eq!(target.text, "calculó mal");
        assert_eq!(
            target.translation,
            "She estimated the distance incorrectly."
        );
        assert!(!serde_json::to_string(&corrected)?.contains("estimated"));
        assert_eq!(load(other)?.answer, "misjudged");
        enqueue(&db, &corrected, Reason::AnswerIncorrect)?;
        resolve(
            &db,
            &corrected,
            &revision(
                "calculó mal",
                "miscalculated",
                "She miscalculated the distance.",
            ),
        )?;
        assert_eq!(load(first)?.answer, "miscalculated");
        crate::issues::detected(&db, first, &initial.front, "mal", "Test source flag")?;
        assert_eq!(load(first)?.sentence(), other);
        Ok(())
    }

    #[tokio::test]
    async fn new_round_grades_the_revised_answer_and_preserves_the_reverse_card() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store(
            dir.path()
                .join("library.sqlite")
                .to_string_lossy()
                .into_owned(),
        );
        let db = db::open(&store.0)?;
        db.execute_batch(include_str!("../schema.sql"))?;
        db.execute(
            "INSERT INTO entries(id,kind,text,normalized,meaning,note)
              VALUES(1,'sentence','¿Vienes?','vienes','Are you leaving?','Original note')",
            [],
        )?;
        let load = |from| {
            repaso::session(
                State(Repaso::new(store.clone())),
                Query(Round {
                    size: 1,
                    from: Some(from),
                    first: None,
                    focus: vec![],
                }),
            )
        };
        let old = load(Direction::Spanish).await.unwrap().0.cards.remove(0);
        enqueue(&db, &old, Reason::AnswerIncorrect)?;
        enqueue(&db, &old, Reason::AnswerIncorrect)?;
        assert!(load(Direction::Spanish).await.unwrap().0.cards.is_empty());
        assert_eq!(load(Direction::English).await.unwrap().0.cards.len(), 1);
        finish(&db, &old.id, &Err(anyhow::anyhow!("offline")))?;
        let state = State(Repaso::new(store.clone()));
        let totals = repaso::stats(state.clone(), Query(repaso::Scope::default()))
            .await
            .unwrap();
        assert_eq!((totals.awaiting_review, totals.failed_reviews), (1, 1));
        assert!(load(Direction::Spanish).await.unwrap().0.cards.is_empty());
        assert_eq!(
            retry(state.clone(), Json(repaso::Scope { context: true }))
                .await
                .unwrap()
                .0["queued"],
            0
        );
        assert_eq!(
            retry(state, Json(repaso::Scope::default()))
                .await
                .unwrap()
                .0["queued"],
            1
        );
        assert!(load(Direction::Spanish).await.unwrap().0.cards.is_empty());
        resolve(&db, &old, &revision("¿Vienes?", "Are you coming?", ""))?;
        let note: String = db.query_row("SELECT note FROM entries WHERE id=1", [], |r| r.get(0))?;
        assert!(note.starts_with("Original note"));
        assert!(note.contains("Are you leaving?"));
        assert_eq!(note.matches("Are you coming?").count(), 1);
        let reverse = load(Direction::English).await.unwrap().0.cards.remove(0);
        assert_eq!(reverse.front, "Are you leaving?");
        let app = Repaso::new(store.clone());
        let card = repaso::session(
            State(app.clone()),
            Query(Round {
                size: 1,
                from: Some(Direction::Spanish),
                first: None,
                focus: vec![],
            }),
        )
        .await
        .unwrap()
        .0
        .cards
        .remove(0);
        assert_eq!(card.key, old.key);
        let feedback = repaso::review(
            State(app),
            Json(repaso::Attempt {
                id: card.id,
                answer: "Are you coming?".into(),
            }),
        )
        .await
        .unwrap();
        assert!(feedback.correct);
        assert_eq!(feedback.next_days, 1);
        Ok(())
    }
}
