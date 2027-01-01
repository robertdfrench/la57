// Human decisions belong to the shared library, never to a learner's grades.
// Automatic ambiguities are derived from the current sentence and its links.
// Explicit LLM escalations stay open until a person resolves them.
use super::{ApiError, Repaso, context, dispute, storage_error};
use crate::db::normalize;
use anyhow::Result;
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Escalation {
    pub attempt: String,
    pub explanation: String,
    pub reason: String,
    pub target: String,
    pub answer: String,
}

pub(super) struct Decision {
    pub front: String,
    pub translation: String,
    pub target: String,
    pub start: usize,
    pub prompt: Option<i64>,
    pub answer: String,
}

#[derive(Default)]
pub(super) struct Decisions {
    pub model: HashMap<(i64, i64), super::resolve::Review>,
    pub decided: HashMap<(i64, i64), Decision>,
    pub escalated: HashMap<(i64, i64), Escalation>,
}

pub(super) fn decisions(db: &Connection) -> Result<Decisions> {
    let mut decisions = Decisions::default();
    let mut model =
        db.prepare("SELECT sentence,entry,input,prompt,answer FROM repaso_model_reviews")?;
    let mut rows = model.query([])?;
    while let Some(row) = rows.next()? {
        decisions.model.insert(
            (row.get(0)?, row.get(1)?),
            super::resolve::Review {
                input: row.get(2)?,
                prompt: row.get(3)?,
                answer: row.get(4)?,
            },
        );
    }
    let mut q = db.prepare(
        "SELECT sentence,entry,front,translation,target,start_byte,prompt,answer
        FROM repaso_human_reviews",
    )?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        decisions.decided.insert(
            (row.get(0)?, row.get(1)?),
            Decision {
                front: row.get(2)?,
                translation: row.get(3)?,
                target: row.get(4)?,
                start: row.get(5)?,
                prompt: row.get(6)?,
                answer: row.get(7)?,
            },
        );
    }
    let mut q = db.prepare(
        "SELECT json_extract(input,'$.sentence'),entry,attempt,judgment,
        json_extract(input,'$.target'),json_extract(input,'$.answer'),json_extract(input,'$.reason')
        FROM repaso_escalations JOIN answer_disputes USING(attempt) WHERE resolved IS NULL",
    )?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        decisions.escalated.insert(
            (row.get(0)?, row.get(1)?),
            Escalation {
                attempt: row.get(2)?,
                explanation: row.get(3)?,
                reason: if row.get::<_, Option<String>>(6)?.as_deref() == Some("ill_posed") {
                    "Question is ill-posed"
                } else {
                    "Answer is incorrect"
                }
                .into(),
                target: row.get(4)?,
                answer: row.get(5)?,
            },
        );
    }
    Ok(decisions)
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Item {
    pub sentence: i64,
    pub entry: i64,
    pub front: String,
    pub translation: String,
    pub before: String,
    pub target: String,
    pub term: String,
    pub choices: Vec<String>,
    pub reason: String,
    pub escalation: Option<Escalation>,
}

#[derive(Deserialize, Default)]
pub(super) struct Filter {
    sentence: Option<i64>,
    #[serde(default)]
    q: String,
    #[serde(default)]
    offset: usize,
}

pub(super) fn visit(
    db: &Connection,
    sentence: Option<i64>,
    mut visit_item: impl FnMut(Item, &dispute::Reviews) -> Result<()>,
) -> Result<()> {
    let reviews = dispute::reviews(db)?;
    let mut terms = db.prepare(context::TERMS)?;
    let mut sentences = db.prepare(
        "SELECT id,text,meaning FROM entries WHERE kind='sentence'
         AND trim(meaning)<>'' AND (?1 IS NULL OR id=?1) ORDER BY id DESC",
    )?;
    let mut rows = sentences.query([sentence])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        for item in context::ambiguous(
            &mut terms,
            &reviews,
            id,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
        )? {
            visit_item(item, &reviews)?;
        }
    }
    Ok(())
}

fn pending(db: &Connection, filter: &Filter) -> Result<Value> {
    let search = filter.q.trim().to_lowercase();
    let mut items = vec![];
    let mut count = 0;
    // Show model escalations first. Keep the response bounded even for
    // libraries with thousands of missing contextual glosses.
    let mut escalations = vec![];
    visit(db, filter.sentence, |item, _| {
        if !search.is_empty()
            && !item.term.to_lowercase().contains(&search)
            && !item.front.to_lowercase().contains(&search)
            && !item.translation.to_lowercase().contains(&search)
            && search != item.sentence.to_string()
            && search != item.entry.to_string()
        {
            return Ok(());
        }
        if item.escalation.is_some() {
            escalations.push(item);
        } else {
            if count < filter.offset.saturating_add(30) {
                items.push(item);
            }
            count += 1;
        }
        Ok(())
    })?;
    count += escalations.len();
    let page: Vec<_> = escalations
        .into_iter()
        .chain(items)
        .skip(filter.offset)
        .take(30)
        .collect();
    Ok(json!({"total":count,"items":page}))
}

pub(super) async fn list(
    State(app): State<Repaso>,
    Query(filter): Query<Filter>,
) -> Result<Json<Value>, ApiError> {
    tokio::task::spawn_blocking(move || app.library.read(|db| pending(db, &filter)))
        .await
        .map_err(|e| storage_error(e.into()))?
        .map(Json)
        .map_err(storage_error)
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Resolution {
    Approve {
        item: Item,
        before: String,
        target: String,
        answer: String,
    },
    Exclude {
        item: Item,
    },
}

pub(super) fn current(db: &Connection, reviews: &dispute::Reviews, item: &Item) -> Result<bool> {
    let mut query = db.prepare(
        "SELECT text,meaning FROM entries WHERE id=? AND kind='sentence' AND trim(meaning)<>''",
    )?;
    let mut rows = query.query([item.sentence])?;
    let Some(row) = rows.next()? else {
        return Ok(false);
    };
    let current = context::ambiguous(
        &mut db.prepare(context::TERMS)?,
        reviews,
        item.sentence,
        row.get_ref(0)?.as_str()?,
        row.get_ref(1)?.as_str()?,
    )?;
    Ok(current.contains(item))
}

pub(super) fn prompt(db: &Connection, answer: &str) -> Result<i64> {
    let normalized = normalize(answer);
    // Allocate a stable meaning ID without adding a translation link
    // that could teach this definition in an unrelated sentence.
    db.execute(
        "INSERT OR IGNORE INTO english_terms(text,normalized) VALUES(?,?)",
        params![answer, normalized],
    )?;
    let id: i64 = db.query_row(
        "SELECT id FROM english_terms WHERE normalized=?",
        [normalized],
        |r| r.get(0),
    )?;
    Ok(id)
}

fn save(db: &Connection, resolution: Resolution) -> Result<bool> {
    let (item, selection) = match resolution {
        Resolution::Approve {
            item,
            before,
            target,
            answer,
        } => (item, Some((before, target, answer))),
        Resolution::Exclude { item } => (item, None),
    };
    // Rebuild on the write transaction. Never accept a client-supplied
    // sentence/entry pairing, or overwrite another reviewer's decision.
    let reviews = dispute::reviews(db)?;
    if !current(db, &reviews, &item)? {
        return Ok(false);
    }
    let (start, target, answer, prompt) = if let Some((before, target, answer)) = selection {
        let answer = answer.trim().to_owned();
        let id = prompt(db, &answer)?;
        (before.len(), target, answer, Some(id))
    } else {
        (item.before.len(), item.target, String::new(), None)
    };
    db.execute(
        "INSERT INTO repaso_human_reviews(sentence,entry,front,translation,target,start_byte,prompt,answer)
         VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(sentence,entry) DO UPDATE SET
         front=excluded.front,translation=excluded.translation,target=excluded.target,
         start_byte=excluded.start_byte,prompt=excluded.prompt,answer=excluded.answer,reviewed=CURRENT_TIMESTAMP",
        params![item.sentence,item.entry,item.front,item.translation,target,start,prompt,answer])?;
    db.execute(
        "DELETE FROM repaso_edits WHERE sentence=? AND json_extract(key,'$.entry')=?",
        params![item.sentence, item.entry],
    )?;
    if let Some(flag) = item.escalation {
        db.execute(
            "UPDATE repaso_escalations SET resolved=CURRENT_TIMESTAMP WHERE attempt=?",
            [flag.attempt],
        )?;
        let outcome = if prompt.is_some() {
            format!("{target} → {answer}")
        } else {
            "Excluded this example".into()
        };
        db.execute("UPDATE entries SET note=note||char(10)||'Human review · '||CURRENT_TIMESTAMP||' UTC · '||? WHERE id=?",
            params![format!("Sentence #{} · {outcome}",item.sentence),item.entry])?;
    }
    Ok(true)
}

pub(super) async fn resolve(
    State(app): State<Repaso>,
    Json(resolution): Json<Resolution>,
) -> Result<Json<Value>, ApiError> {
    if let Resolution::Approve {
        item,
        before,
        target,
        answer,
    } = &resolution
    {
        if answer.len() > 16000
            || super::normalize(answer).is_empty()
            || normalize(answer).is_empty()
        {
            return Err((StatusCode::BAD_REQUEST, "Enter an English meaning."));
        }
        if !context::valid_selection(&item.front, &item.term, before, target) {
            return Err((
                StatusCode::BAD_REQUEST,
                "Select whole words that include the term in the Spanish sentence.",
            ));
        }
    }
    // Serialize resolutions with grading and new disputes from other tabs.
    let _attempts = app.pending.lock().unwrap();
    if !app
        .library
        .write(|db| save(db, resolution))
        .map_err(storage_error)?
    {
        return Err((
            StatusCode::CONFLICT,
            "This card has changed or was already reviewed. Refresh the list.",
        ));
    }
    Ok(Json(json!({"resolved":true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::{self, Entry},
        repaso::{
            self,
            tests::{library, round},
        },
    };

    #[tokio::test]
    async fn contextual_answer_is_scoped_and_a_stale_review_cannot_overwrite_it() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        let add = |source: &str, translation: &str| {
            let mut sentence = Entry::new("sentence", source);
            sentence.meaning = translation.into();
            let mut verb = Entry::new("verb", "hacer");
            verb.meaning = "to do; to make".into();
            sentence.parts.push(verb);
            db::add(&db, &sentence)
        };
        let task = add(
            "Quiero hacer la tarea y preparar café.",
            "I want to do the homework and to make coffee.",
        )?;
        let cake = add("Quiero hacer un pastel.", "I want to make a cake.")?;
        let load = || context::prepare(&db, round(), &Default::default(), 0);
        assert!(!load()?.cards.iter().any(|c| c.sentence() == task));
        let result = pending(
            &db,
            &Filter {
                q: "hacer".into(),
                ..Default::default()
            },
        )?;
        assert_eq!(result["total"], 1);
        let item = &result["items"][0];
        assert_eq!(item["choices"], json!(["to do", "to make"]));
        let approve = |target: &str, answer: &str| {
            resolve(
                State(app.clone()),
                Json(Resolution::Approve {
                    item: serde_json::from_value(item.clone()).unwrap(),
                    before: "Quiero ".into(),
                    target: target.into(),
                    answer: answer.into(),
                }),
            )
        };
        assert_eq!(
            approve("hac", "to do").await.unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            approve("hacer", " ").await.unwrap_err().0,
            StatusCode::BAD_REQUEST
        );
        let _ = approve("hacer", "to do").await.unwrap();
        assert_eq!(
            approve("hacer", "to make").await.unwrap_err().0,
            StatusCode::CONFLICT
        );
        let batch = load()?;
        let approved = batch.cards.iter().find(|c| c.sentence() == task).unwrap();
        let other = batch.cards.iter().find(|c| c.sentence() == cake).unwrap();
        assert_eq!(approved.answer, "to do");
        assert_eq!(other.answer, "to make");
        assert_ne!(approved.key, other.key);
        assert!(app.history()?.is_empty());
        assert_eq!(pending(&db, &Filter::default())?["total"], 0);
        let session = repaso::session(State(app.clone()), Query(round()))
            .await
            .unwrap();
        let attempt = session.cards.iter().find(|c| c.sentence() == task).unwrap();
        let result = repaso::review(
            State(app),
            Json(repaso::Attempt {
                id: attempt.id.clone(),
                answer: "to make".into(),
            }),
        )
        .await
        .unwrap();
        assert!(!result.correct);
        assert_eq!(result.answer, "to do");
        Ok(())
    }

    #[tokio::test]
    async fn changing_a_gloss_blocks_old_attempts_and_custom_answers_stay_local() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        let old = repaso::session(State(app.clone()), Query(round()))
            .await
            .unwrap()
            .0
            .cards
            .remove(0);
        db.execute(
            "UPDATE entries SET meaning='The azure house.' WHERE id=?",
            [old.sentence()],
        )?;
        let attempt = repaso::Attempt {
            id: old.id.clone(),
            answer: "blue".into(),
        };
        assert_eq!(
            repaso::review(State(app.clone()), Json(attempt))
                .await
                .err()
                .unwrap()
                .0,
            StatusCode::CONFLICT
        );
        assert!(app.history()?.is_empty());
        let data = pending(&db, &Filter::default())?;
        let item: Item = serde_json::from_value(data["items"][0].clone())?;
        let _ = resolve(
            State(app.clone()),
            Json(Resolution::Approve {
                item,
                before: "La ".into(),
                target: "casa azul".into(),
                answer: "azure house".into(),
            }),
        )
        .await
        .unwrap();
        let reopened = Repaso::new(app.library.clone());
        let next = repaso::session(State(reopened), Query(round()))
            .await
            .unwrap()
            .0
            .cards
            .remove(0);
        assert_eq!(next.answer, "azure house");
        assert_eq!(next.context.text, "casa azul");
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM translations WHERE entry_id=? AND english_id=?",
                params![old.key.entry, next.key.prompt],
                |row| row.get::<_, i64>(0)
            )?,
            0
        );
        db.execute(
            "UPDATE entries SET meaning='The sky-blue house.' WHERE id=?",
            [old.sentence()],
        )?;
        assert_eq!(pending(&db, &Filter::default())?["total"], 1);
        Ok(())
    }
}
