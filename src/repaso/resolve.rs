// One pass over the current library, shared by the maintenance script and
// release startup. No access to the separate student progress database.
use super::{
    dispute,
    human::{self, Item},
};
use crate::{Store, codex, db, trace::Batch};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{fs::File, path::Path};

const MODEL: &str = "gpt-6-luna";
const BATCH_SIZE: usize = 24;

pub(super) struct Review {
    pub input: String,
    pub prompt: Option<i64>,
    pub answer: String,
}

// Persist just the linguistic input. Wording changes to the inbox labels
// must not invalidate answers or trigger a second paid pass.
#[derive(Serialize)]
struct Input<'a> {
    term: &'a str,
    front: &'a str,
    translation: &'a str,
    before: &'a str,
    target: &'a str,
    choices: &'a [String],
}

fn input(item: &Item) -> Input<'_> {
    Input {
        term: &item.term,
        front: &item.front,
        translation: &item.translation,
        before: &item.before,
        target: &item.target,
        choices: &item.choices,
    }
}

pub(super) fn snapshot(item: &Item) -> Result<String> {
    Ok(serde_json::to_string(&input(item))?)
}

fn eligible(item: &Item, reviews: &dispute::Reviews) -> Result<bool> {
    // Never reinterpret a disputed example or guess a missing Spanish span.
    if item.escalation.is_some()
        || item.target.is_empty()
        || reviews
            .held
            .iter()
            .any(|(k, s)| *s == item.sentence && k.entry == item.entry)
    {
        return Ok(false);
    }
    if let Some(previous) = reviews.human.model.get(&(item.sentence, item.entry)) {
        return Ok(previous.input != snapshot(item)?);
    }
    Ok(true)
}

pub(super) fn backlog(db: &Connection, limit: usize) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    human::visit(db, None, |item, reviews| {
        if items.len() < limit && eligible(&item, reviews)? {
            items.push(item);
        }
        Ok(())
    })?;
    Ok(items)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    results: Vec<Verdict>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Resolve,
    Ambiguous,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Verdict {
    index: usize,
    target: String,
    decision: Decision,
    answer: String,
    explanation: String,
}

fn parse(items: &[Item], output: &str) -> Result<Vec<Verdict>> {
    let Output { mut results } = serde_json::from_str(output)?;
    ensure!(results.len() == items.len(), "Incomplete model batch");
    results.sort_by_key(|v| v.index);
    for (i, v) in results.iter_mut().enumerate() {
        ensure!(
            v.index == i && v.target == items[i].target,
            "Mismatched model result"
        );
        ensure!(
            !v.explanation.trim().is_empty() && v.explanation.len() <= 1000,
            "Invalid reason"
        );
        let answer = v.answer.trim();
        match v.decision {
            // Luna sometimes suggests a gloss even when deferring. Discard
            // that guess without losing the other decisions in this batch.
            Decision::Ambiguous => v.answer.clear(),
            Decision::Resolve => ensure!(
                !super::normalize(answer).is_empty()
                    && !db::normalize(answer).is_empty()
                    && !answer.contains(['\n', '\r', ';'])
                    && answer.len() <= 240,
                "Invalid answer"
            ),
        }
    }
    Ok(results)
}

async fn ask(store: &Store, items: &[Item], number: usize) -> Result<Vec<Verdict>> {
    let cards: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(index, item)| json!({"index": index, "card": input(item)}))
        .collect();
    let lines: Vec<_> = items.iter().map(|i| i.front.clone()).collect();
    let output = codex::execute(
        &store.0,
        &lines,
        &Batch::new(0, number, 0).stage(" · ambiguous cards"),
        Some(MODEL),
        serde_json::from_str(include_str!(
            "../../functions/resolve-ambiguities.schema.json"
        ))?,
        format!(
            "{}Cards: {}",
            include_str!("../../functions/resolve-ambiguities.prompt.txt"),
            serde_json::to_string(&cards)?
        ),
        false,
    )
    .await?;
    parse(items, &output)
}

fn apply(db: &Connection, items: &[Item], results: &[Verdict]) -> Result<(usize, usize)> {
    // Recheck inside the write transaction, after Codex exits. A concurrent
    // edit, exclusion, dispute or human approval wins over the model.
    let reviews = dispute::reviews(db)?;
    let (mut resolved, mut deferred) = (0, 0);
    for (item, verdict) in items.iter().zip(results) {
        if !eligible(item, &reviews)? || !human::current(db, &reviews, item)? {
            continue;
        }
        let answer = verdict.answer.trim();
        let prompt = match verdict.decision {
            Decision::Resolve => {
                resolved += 1;
                Some(human::prompt(db, answer)?)
            }
            Decision::Ambiguous => {
                deferred += 1;
                None
            }
        };
        db.execute(
            "INSERT INTO repaso_model_reviews(sentence,entry,input,model,explanation,prompt,answer)
             VALUES(?,?,?,?,?,?,?) ON CONFLICT(sentence,entry) DO UPDATE SET
             input=excluded.input,model=excluded.model,explanation=excluded.explanation,
             prompt=excluded.prompt,answer=excluded.answer,reviewed=CURRENT_TIMESTAMP",
            params![
                item.sentence,
                item.entry,
                snapshot(item)?,
                MODEL,
                verdict.explanation,
                prompt,
                answer
            ],
        )?;
    }
    Ok((resolved, deferred))
}

async fn run(store: Store, limit: usize) -> Result<()> {
    let lock = File::create(format!("{}.resolve.lock", store.0))?;
    lock.try_lock()
        .context("Another ambiguity resolver is running")?;
    let items = tokio::task::spawn_blocking({
        let store = store.clone();
        move || store.read(|db| backlog(db, limit))
    })
    .await??;
    activity!(
        "Repaso · {} ambiguous cards eligible for {MODEL}",
        items.len()
    );
    let mut failures = 0;
    let mut consecutive = 0;
    for (i, batch) in items.chunks(BATCH_SIZE).enumerate() {
        let number = i + 1;
        let results = match ask(&store, batch, number).await {
            Ok(results) => results,
            Err(e) => {
                activity!("Repaso · ambiguity batch {number} failed · {e:#}");
                failures += 1;
                consecutive += 1;
                if consecutive >= 3 {
                    break;
                }
                continue;
            }
        };
        consecutive = 0;
        let (resolved, deferred) = store.write(|db| apply(db, batch, &results))?;
        activity!(
            "Repaso · ambiguity batch {number} · {resolved} resolved · {deferred} for human review · {} stale",
            batch.len() - resolved - deferred
        );
    }
    ensure!(
        failures == 0,
        "{failures} failed batches remain eligible for a later pass"
    );
    activity!("Repaso · ambiguity pass complete");
    Ok(())
}

pub(crate) fn start(store: Store) {
    if std::env::var("BASE_RESOLVE_AMBIGUITIES").as_deref() == Ok("0") {
        return;
    }
    if codex::binary().is_none() {
        activity!("Repaso · Codex unavailable, skipping ambiguity pass");
        return;
    }
    tokio::spawn(async move {
        if let Err(e) = run(store, usize::MAX).await {
            activity!("Repaso · ambiguity pass stopped · {e:#}");
        }
    });
}

pub(crate) async fn cli(store: Store, mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut dry_run = false;
    let mut limit = usize::MAX;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--limit" => limit = args.next().context("Expected a card limit")?.parse()?,
            _ => anyhow::bail!("Usage: base resolve-ambiguities [--dry-run] [--limit N]"),
        }
    }
    ensure!(
        Path::new(&store.0).is_file(),
        "Library not found at {}",
        store.0
    );
    if dry_run {
        // Preview upgrades on a disposable snapshot, even before the first
        // server start with the new schema.
        let dir = tempfile::tempdir()?;
        let path = dir
            .path()
            .join("preview.sqlite")
            .to_string_lossy()
            .into_owned();
        store.read(|db| Ok(db.execute("VACUUM INTO ?", [&path])?))?;
        db::init(&path)?;
        let count = Store(path).read(|db| Ok(backlog(db, limit)?.len()))?;
        let calls = count.div_ceil(BATCH_SIZE);
        let noun = if calls == 1 { "call" } else { "calls" };
        println!("{count} eligible cards, up to {calls} model {noun}. Dry run only.");
        return Ok(());
    }
    ensure!(codex::binary().is_some(), "Codex is unavailable");
    db::init(&store.0)?;
    run(store, limit).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::Entry,
        repaso::{
            context,
            tests::{library, round},
        },
    };

    fn sentence(db: &Connection) -> Result<i64> {
        let mut sentence = Entry::new("sentence", "Tomó café.");
        sentence.meaning = "He drank coffee.".into();
        let mut word = Entry::new("form", "tomó");
        word.sense = "tomar".into();
        word.meaning = "took".into();
        sentence.parts.push(word);
        db::add(db, &sentence)
    }

    fn verdict(items: &[Item]) -> Result<Vec<Verdict>> {
        parse(
            items,
            r#"{"results":[{"index":0,"target":"Tomó","decision":"resolve","answer":"drank","explanation":"Coffee is a drink."}]}"#,
        )
    }

    #[test]
    fn model_answer_is_local_and_invalidated_when_context_changes() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        let id = sentence(&db)?;
        let pending = backlog(&db, 10)?;
        let results = verdict(&pending)?;
        assert_eq!(apply(&db, &pending, &results)?, (1, 0));
        assert!(backlog(&db, 10)?.is_empty());
        let load = || context::prepare(&db, round(), &Default::default(), 0);
        let session = load()?;
        let card = session.cards.iter().find(|c| c.sentence() == id).unwrap();
        assert_eq!(card.answer, "drank");
        assert!(
            !db.prepare("SELECT 1 FROM translations WHERE english_id=?")?
                .exists([card.key.prompt])?
        );
        assert!(app.history()?.is_empty());
        db.execute(
            "UPDATE entries SET meaning='She had coffee.' WHERE id=?",
            [id],
        )?;
        assert!(load()?.cards.iter().all(|c| c.sentence() != id));
        assert_eq!(backlog(&db, 10)?.len(), 1);
        assert_eq!(apply(&db, &pending, &results)?, (0, 0));
        Ok(())
    }

    #[test]
    fn deferred_items_stay_in_inbox_without_repeating_calls() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        sentence(&db)?;
        let items = backlog(&db, 10)?;
        db.execute("UPDATE entries SET meaning='The azure house.' WHERE kind='sentence' AND text='La casa azul.'", [])?;
        let batch = backlog(&db, 10)?;
        let results = parse(
            &batch,
            r#"{"results":[
            {"index":0,"target":"Tomó","decision":"ambiguous","answer":"took","explanation":"Check the verb."},
            {"index":1,"target":"azul","decision":"resolve","answer":"azure","explanation":"The house color."}
        ]}"#,
        )?;
        assert!(results[0].answer.is_empty());
        assert_eq!(apply(&db, &batch, &results)?, (1, 1));
        assert!(backlog(&db, 10)?.is_empty());
        let mut inbox = vec![];
        human::visit(&db, None, |item, _| {
            inbox.push(item);
            Ok(())
        })?;
        assert_eq!(inbox, items);
        Ok(())
    }

    #[tokio::test]
    async fn human_exclusion_during_request_wins() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        sentence(&db)?;
        let items = backlog(&db, 10)?;
        let results = verdict(&items)?;
        let item = backlog(&db, 1)?.remove(0);
        let _ = human::resolve(
            axum::extract::State(app),
            axum::Json(human::Resolution::Exclude { item }),
        )
        .await
        .unwrap();
        assert_eq!(apply(&db, &items, &results)?, (0, 0));
        assert!(backlog(&db, 10)?.is_empty());
        assert!(
            !db.prepare("SELECT 1 FROM repaso_model_reviews")?
                .exists([])?
        );
        Ok(())
    }

    #[test]
    fn malformed_or_misassigned_batches_are_rejected() -> Result<()> {
        let (_dir, app) = library()?;
        let db = db::open(&app.library.0)?;
        sentence(&db)?;
        let items = backlog(&db, 10)?;
        let valid = r#"{"results":[{"index":0,"target":"Tomó","decision":"resolve","answer":"drank","explanation":"Beverage"}]}"#;
        for invalid in [
            valid.replace("Tomó", "café"),
            valid.replace("drank", ""),
            valid.replace("resolve", "exclude"),
            valid.replace(":0", ":2"),
            r#"{"results":[]}"#.into(),
        ] {
            assert!(parse(&items, &invalid).is_err());
        }
        Ok(())
    }
}
