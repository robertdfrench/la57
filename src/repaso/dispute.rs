use super::{ApiError, Card, Key, Repaso, context, human, storage_error};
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
    pub target: String,
    pub translation: String,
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
            target: card.context.text.clone(),
            translation: card.context.translation.clone(),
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
    let accepted = app
        .library
        .write(|db| {
            let reviews = reviews(db)?;
            if !reviews.held.contains(&(card.key, card.sentence())) {
                if !context::current(db, card, &reviews)? {
                    return Ok(false);
                }
                enqueue(db, card, dispute.reason)?;
            }
            Ok(true)
        })
        .map_err(storage_error)?;
    if !accepted {
        return Err((
            StatusCode::CONFLICT,
            "This card changed in Base. Reload the round.",
        ));
    }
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

// Pending calls, failures and explicit escalations all pause this example.
// The worker commits a decision and any correction in one transaction.
pub(super) fn holds(db: &Connection) -> Result<HashSet<CardId>> {
    let mut query = db.prepare(
        "SELECT input FROM answer_disputes WHERE json_extract(input,'$.from')='context'
         AND (judgment IS NULL OR attempt IN (SELECT attempt FROM repaso_escalations WHERE resolved IS NULL))"
    )?;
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
    pub human: human::Decisions,
}

pub(super) fn reviews(db: &Connection) -> Result<Reviews> {
    let held = holds(db)?;
    let mut edits = HashMap::new();
    let mut query = db.prepare(
        "SELECT original,updated FROM repaso_edits WHERE json_extract(key,'$.from')='context'",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let original: Snapshot = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        let updated = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        edits.insert(
            (original.key, original.sentence),
            Edit { original, updated },
        );
    }
    Ok(Reviews {
        held,
        edits,
        human: human::decisions(db)?,
    })
}

const FAILED: &str =
    "judgment IS NULL AND error IS NOT NULL AND json_extract(input,'$.from')='context'";

pub(super) fn failed(db: &Connection) -> Result<usize> {
    Ok(db.query_row(
        &format!("SELECT count(*) FROM answer_disputes WHERE {FAILED}"),
        [],
        |row| row.get(0),
    )?)
}

pub(super) async fn retry(State(app): State<Repaso>) -> Result<Json<Value>, ApiError> {
    let count = app
        .library
        .write(|db| {
            Ok(db.execute(
                &format!("UPDATE answer_disputes SET error=NULL WHERE {FAILED}"),
                [],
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
    Ambiguous,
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
    ambiguous: bool,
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
        Decision::Ambiguous => "Ambiguous",
        Decision::Revise => {
            for text in [question, answer] {
                ensure!(
                    !super::normalize(text).is_empty() && text.len() <= 16000,
                    "Invalid replacement"
                );
            }
            let mut updated = card.clone();
            ensure!(
                context::valid_target(&card.front, &card.target, question),
                "Invalid target"
            );
            ensure!(
                !translation.is_empty() && translation.len() <= 16000,
                "Invalid translation"
            );
            updated.target = question.to_owned();
            updated.translation = translation.to_owned();
            updated.answer = answer.to_owned();
            ensure!(updated != *card, "Revision contains no changes");
            replacement = Some(updated);
            "Revise"
        }
    };
    Ok(Judgment {
        ambiguous: matches!(review.decision, Decision::Ambiguous),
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
    if matches!(result, Ok(review) if review.ambiguous) {
        db.execute("INSERT INTO repaso_escalations(attempt) VALUES(?)", [id])?;
    }
    let Input { reason, card } = serde_json::from_str(&input)?;
    let reason = match reason {
        Reason::AnswerIncorrect => "Answer is incorrect",
        Reason::IllPosed => "Question is ill-posed",
    };
    let outcome = judgment
        .map(String::as_str)
        .unwrap_or("Review failed. Card paused. Retry in Repaso stats.");
    let mut note = format!(
        "Repaso · {created} UTC · Student dispute “{reason}”\nSentence #{} · context · {} [{}] → {}\nLLM review ({MODEL}) · {outcome}",
        card.sentence, card.front, card.target, card.answer
    );
    if let Ok(Judgment {
        replacement: Some(updated),
        ..
    }) = result
    {
        if revise(db, &card, updated)? {
            note.push_str(&format!(
                "\nRevised card: {} → {}\n{}",
                updated.target, updated.answer, updated.translation
            ));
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
                 WHERE judgment IS NULL AND error IS NULL AND json_extract(input,'$.from')='context' ORDER BY rowid LIMIT 1",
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
        repaso::{self, Round, context::prepare},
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
            queue: vec![],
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
        let target = &corrected.context;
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
    async fn ambiguous_model_judgment_stays_on_hold_until_a_person_resolves_it() -> Result<()> {
        let (_dir, app) = repaso::tests::library()?;
        let db = db::open(&app.library.0)?;
        let load = || repaso::session(State(app.clone()), Query(repaso::tests::round()));
        let card = load().await.unwrap().0.cards.remove(0);
        enqueue(&db, &card, Reason::IllPosed)?;
        let output = json!({"decision":"ambiguous","explanation":"Cannot verify the sense.","question":"","answer":"","translation":""});
        resolve(&db, &card, &output.to_string())?;
        assert!(load().await.unwrap().cards.is_empty());
        let totals = repaso::stats(State(app.clone())).await.unwrap();
        assert_eq!((totals.awaiting_review, totals.failed_reviews), (1, 0));
        assert_eq!(retry(State(app.clone())).await.unwrap()["queued"], 0);
        let list = human::list(State(app.clone()), Query(Default::default()))
            .await
            .unwrap();
        assert_eq!(list["total"], 1);
        let item: human::Item = serde_json::from_value(list["items"][0].clone())?;
        assert!(item.reason.contains("Cannot verify"));
        assert!(super::super::resolve::backlog(&db, usize::MAX)?.is_empty());
        let _ = human::resolve(
            State(app.clone()),
            Json(human::Resolution::Approve {
                before: item.before.clone(),
                target: item.target.clone(),
                answer: "blue".into(),
                item,
            }),
        )
        .await
        .unwrap();
        assert_eq!(load().await.unwrap().cards[0].key, card.key);
        assert!(holds(&db)?.is_empty());
        let note: String = db.query_row(
            "SELECT note FROM entries WHERE id=?",
            [card.key.entry],
            |r| r.get(0),
        )?;
        assert!(note.contains("Ambiguous") && note.contains("Human review"));
        assert!(app.history()?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn dispute_after_grading_preserves_score_and_due_review() -> Result<()> {
        let (_dir, app) = repaso::tests::library()?;
        let card = repaso::session(State(app.clone()), Query(repaso::tests::round()))
            .await
            .unwrap()
            .0
            .cards
            .remove(0);
        let grade = repaso::review(
            State(app.clone()),
            Json(repaso::Attempt {
                id: card.id.clone(),
                answer: card.answer.clone(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(grade.score, "2");
        let history = app.history()?;
        let due = history[&card.key].due;
        let db = db::open(&app.library.0)?;
        enqueue(&db, &card, Reason::IllPosed)?;
        assert!(
            prepare(&db, repaso::tests::round(), &history, due)?
                .cards
                .is_empty()
        );
        let keep = json!({"decision":"keep","explanation":"Correct in context.","question":"","answer":"","translation":""});
        resolve(&db, &card, &keep.to_string())?;
        let resumed = prepare(&db, repaso::tests::round(), &app.history()?, due)?;
        assert_eq!(resumed.cards[0].key, card.key);
        assert_eq!(resumed.cards[0].reviews, 1);
        let stats = repaso::stats(State(app)).await.unwrap();
        assert_eq!(stats.awaiting_review, 0);
        assert_eq!(stats.progress.available, 1);
        assert_eq!(stats.progress.score.to_string(), "2");
        Ok(())
    }

    #[tokio::test]
    async fn failed_review_stays_paused_until_retry_and_revision() -> Result<()> {
        let (_dir, app) = repaso::tests::library()?;
        let db = db::open(&app.library.0)?;
        let load = || repaso::session(State(app.clone()), Query(repaso::tests::round()));
        let old = load().await.unwrap().0.cards.remove(0);
        enqueue(&db, &old, Reason::AnswerIncorrect)?;
        enqueue(&db, &old, Reason::AnswerIncorrect)?;
        assert!(load().await.unwrap().0.cards.is_empty());
        finish(&db, &old.id, &Err(anyhow::anyhow!("offline")))?;
        let totals = repaso::stats(State(app.clone())).await.unwrap();
        assert_eq!((totals.awaiting_review, totals.failed_reviews), (1, 1));
        assert!(load().await.unwrap().0.cards.is_empty());
        assert_eq!(retry(State(app.clone())).await.unwrap().0["queued"], 1);
        assert!(load().await.unwrap().0.cards.is_empty());
        resolve(&db, &old, &revision("azul", "azure", "The azure house."))?;
        let note: String = db.query_row(
            "SELECT note FROM entries WHERE id=?",
            [old.key.entry],
            |row| row.get(0),
        )?;
        assert!(note.contains("Review failed"));
        assert_eq!(note.matches("Revised card").count(), 1);
        let card = load().await.unwrap().0.cards.remove(0);
        assert_eq!(card.key, old.key);
        let feedback = repaso::review(
            State(app),
            Json(repaso::Attempt {
                id: card.id,
                answer: "azure".into(),
            }),
        )
        .await
        .unwrap();
        assert!(feedback.correct);
        assert_eq!(feedback.score, "2");
        assert_eq!(feedback.next_days, 1);
        Ok(())
    }
}
