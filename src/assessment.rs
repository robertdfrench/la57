use crate::{codex, trace::Batch};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub type Input = (i64, String, String);

pub fn contract(task: &str) -> Result<(&'static str, Value)> {
    let (prompt, schema) = match task {
        "expression-value" => (
            include_str!("../functions/expression-value.prompt.txt"),
            include_str!("../functions/expression-value.schema.json"),
        ),
        "expression-pattern" => (
            include_str!("../functions/expression-pattern.prompt.txt"),
            include_str!("../functions/expression-pattern.schema.json"),
        ),
        "grammar-value" => (
            include_str!("../functions/grammar-value.prompt.txt"),
            include_str!("../functions/grammar-value.schema.json"),
        ),
        _ => anyhow::bail!("Unknown assessment function"),
    };
    Ok((prompt, serde_json::from_str(schema)?))
}

pub fn scores([r, n, p, f, g]: [u8; 5]) -> Value {
    json!({"reuse":r,"nonobvious":n,"production":p,"frequency":f,"grammar":g})
}

fn validate(task: &str, input: &[Input], result: Value) -> Result<BTreeMap<i64, Value>> {
    let mut map = BTreeMap::new();
    if task == "expression-pattern" {
        let rows = result["patterns"].as_array().context("Missing patterns")?;
        for row in rows {
            let id = row["id"].as_i64().context("Missing ID")?;
            let pattern = row["pattern"].as_str().context("Missing pattern")?.trim();
            ensure!(
                pattern.len() <= 300 && map.insert(id, json!(pattern)).is_none(),
                "Invalid pattern or duplicate ID"
            );
        }
    } else if task == "expression-value" {
        let rows: Vec<[i64; 2]> = serde_json::from_value(result["scores"].clone())?;
        for [id, n] in rows {
            ensure!((0..=100).contains(&n), "Score out of range");
            ensure!(
                map.insert(id, json!({"nonobvious":n})).is_none(),
                "Duplicate ID"
            );
        }
    } else {
        let rows: Vec<[i64; 6]> = serde_json::from_value(result["scores"].clone())?;
        for [id, r, n, p, f, g] in rows {
            let values = [r, n, p, f, g];
            ensure!(
                values.iter().all(|x| (0..=100).contains(x)),
                "Score out of range"
            );
            ensure!(
                map.insert(id, scores(values.map(|x| x as u8))).is_none(),
                "Duplicate ID"
            );
        }
    }
    ensure!(
        map.len() == input.len() && input.iter().all(|(id, _, _)| map.contains_key(id)),
        "Assessment IDs do not match request"
    );
    Ok(map)
}

pub async fn call(
    path: &str,
    task: &str,
    input: &[Input],
    model: &str,
) -> Result<(BTreeMap<i64, Value>, Value)> {
    let (prompt, schema) = contract(task)?;
    let stage = match task {
        "expression-pattern" => " · expression pattern",
        "expression-value" => " · expression value",
        "grammar-value" => " · grammar value",
        _ => anyhow::bail!("Unknown assessment function"),
    };
    let batch = Batch::new(0, 1, 0).stage(stage);
    let text = input
        .iter()
        .map(|(_, name, _)| name.clone())
        .collect::<Vec<_>>();
    let raw = codex::execute(
        path,
        &text,
        &batch,
        Some(model),
        schema,
        format!("{prompt}Input: {}", json!(input)),
        false,
    )
    .await?;
    let usage = batch.usage();
    activity!("Assessment · {model} · {usage}");
    Ok((validate(task, input, serde_json::from_str(&raw)?)?, usage))
}

pub async fn cli(path: &str) -> Result<()> {
    let mut args = std::env::args().skip(2);
    let task = args
        .next()
        .context("Usage: base rate FUNCTION [luna|terra|sol|astra] < input.json")?;
    let route = args.next().unwrap_or_else(|| "luna".into());
    let model = match route.as_str() {
        "luna" => "gpt-6-luna",
        "terra" => "gpt-6.1-terra",
        "sol" => "gpt-6.2-sol",
        "astra" => "gpt-6.3-astra",
        _ => anyhow::bail!("Unknown model"),
    };
    let rows: Vec<Input> = serde_json::from_reader(std::io::stdin().lock())?;
    ensure!(
        !rows.is_empty()
            && rows.len() <= 200
            && rows
                .iter()
                .map(|r| r.0)
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                == rows.len(),
        "Supply 1–200 distinct IDs"
    );
    let (values, usage) = call(path, &task, &rows, model).await?;
    println!("{}", json!({"values":values,"usage":usage}));
    Ok(())
}

// One worker per web daemon, protected by the same database lock as imports.
// No model request holds a write transaction.
use crate::Store;
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
const MODEL: &str = "gpt-6.2-sol";
fn version(task: &str) -> &'static str {
    if task == "expression-value" {
        "sol-v2"
    } else {
        "sol-v1"
    }
}
static WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// expression-value, grammar-value or expression-pattern
    pub task: String,
    /// Up to 200 existing entry IDs. Already assessed items are cached.
    pub ids: Vec<i64>,
}

fn enqueue(db: &Connection, request: &Request) -> Result<usize> {
    contract(&request.task)?;
    ensure!((1..=200).contains(&request.ids.len()), "Supply 1–200 IDs");
    let version = version(&request.task);
    let mut queued = 0;
    for id in &request.ids {
        let (kind, input, class, alias, rated): (String, String, String, Option<i64>, bool) = db
            .query_row(
                "SELECT kind,json_array(text,meaning),class,family,
                    json_extract(machine,'$.nonobvious') IS NOT NULL
             FROM entries JOIN learning USING(id) WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
        ensure!(
            match request.task.as_str() {
                "grammar-value" => kind == "grammar",
                _ => kind == "expression",
            },
            "Wrong entry type for {}",
            request.task
        );
        if !class.is_empty() || alias.is_some() {
            continue;
        }
        // A previous five-dimensional assessment already answers this question.
        if request.task == "expression-value" && rated {
            continue;
        }
        queued+=db.execute("INSERT INTO assessments(entry,task,version,input) VALUES(?,?,?,?)
            ON CONFLICT(entry,task,version,input) DO UPDATE SET state='queued',error=NULL,updated=CURRENT_TIMESTAMP WHERE state='failed'",
            params![id,request.task,version,input])?;
        if request.task != "expression-pattern" {
            db.execute("UPDATE learning SET machine=(SELECT answer FROM assessments WHERE entry=?1 AND task=?2 AND version=?3 AND input=?4 AND state='done') WHERE id=?1",params![id,request.task,version,input])?;
        }
    }
    Ok(queued)
}
pub fn schedule(store: &Store, request: Request) -> Result<Value> {
    ensure!(codex::binary().is_some(), "Codex is unavailable");
    let count = store.write(|db| enqueue(db, &request))?;
    wake();
    Ok(json!({"queued":count}))
}
// Automatic assessments are opt-in. Local imports and old entries never
// enqueue a paid request. Polling also picks up requests from MCP processes.
pub fn queue_new(db: &Connection, previous: i64) -> Result<usize> {
    Ok(db.execute(
        "INSERT OR IGNORE INTO assessments(entry,task,version,input)
      SELECT e.id,'expression-value',?1,json_array(e.text,e.meaning)
      FROM entries e JOIN learning l USING(id)
      WHERE e.id>?2 AND e.kind='expression' AND l.family IS NULL AND l.class=''
        AND l.machine IS NULL AND json_extract(l.local,'$.nonobvious') IS NULL AND json_extract(l.overrides,'$.nonobvious') IS NULL",
        params![version("expression-value"), previous],
    )?)
}
fn claim(db: &Connection) -> Result<Option<(String, Vec<Input>)>> {
    db.execute("UPDATE assessments SET state='failed',error='Entry changed' WHERE state='queued' AND (version<>CASE WHEN task='expression-value' THEN ? ELSE ? END OR input<>(SELECT json_array(text,meaning) FROM entries WHERE id=entry))",[version("expression-value"),version("grammar-value")])?;
    let Some(task) = db
        .query_row(
            "SELECT task FROM assessments WHERE state='queued' ORDER BY rowid LIMIT 1",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut stmt=db.prepare("UPDATE assessments SET state='running',updated=CURRENT_TIMESTAMP
      WHERE rowid IN (SELECT rowid FROM assessments WHERE task=? AND state='queued' ORDER BY rowid LIMIT 100)
      RETURNING entry,json_extract(input,'$[0]'),json_extract(input,'$[1]')")?;
    let rows = stmt
        .query_map([&task], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some((task, rows)))
}
fn finish(
    db: &Connection,
    task: &str,
    inputs: &[Input],
    result: &Result<(BTreeMap<i64, Value>, Value)>,
) -> Result<()> {
    for (index, (id, text, meaning)) in inputs.iter().enumerate() {
        let (state, answer, error, usage) = match result {
            Ok((map, usage)) => (
                "done",
                Some(map[id].to_string()),
                None,
                (index == 0).then(|| usage.to_string()),
            ),
            Err(e) => ("failed", None, Some(e.to_string()), None),
        };
        db.execute("UPDATE assessments SET state=?,answer=?,error=?,model=?,usage=?,updated=CURRENT_TIMESTAMP WHERE entry=? AND task=? AND version=? AND input=json_array(?,?)",
            params![state,answer,error,MODEL,usage,id,task,version(task),text,meaning])?;
        if answer.is_some() && task != "expression-pattern" {
            db.execute("UPDATE learning SET machine=? WHERE id=? AND EXISTS(SELECT 1 FROM entries e WHERE e.id=learning.id AND meaning=? AND text=?)",
                params![answer,id,meaning,text])?;
        }
    }
    Ok(())
}

pub(crate) fn wake() {
    WAKE.notify_one();
}

async fn drain(store: &Store) -> Result<()> {
    crate::repaso::dispute::drain(store).await?;
    store.write(|db| {
        Ok(db.execute(
            "UPDATE assessments SET state='queued' WHERE state='running'",
            [],
        )?)
    })?;
    while let Some((task, rows)) = store.write(claim)? {
        activity!("Assessment · {task} · {} entries · {MODEL}", rows.len());
        let result = call(&store.0, &task, &rows, MODEL).await;
        if let Err(e) = &result {
            activity!("Assessment · {task} failed · {e}");
        }
        store.write(|db| finish(db, &task, &rows, &result))?;
    }
    Ok(())
}

pub fn start(store: Store) {
    tokio::spawn(async move {
        loop {
            if let Err(e) = drain(&store).await {
                activity!("Assessment queue unavailable · {e}");
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            } else {
                tokio::select! {_=WAKE.notified()=>{},_=tokio::time::sleep(std::time::Duration::from_secs(20))=>{}}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_and_exact_id_sets() {
        let input = vec![(9, "así que".into(), "so".into())];
        assert_eq!(
            validate("expression-value", &input, json!({"scores":[[9,95]]})).unwrap()[&9],
            json!({"nonobvious":95})
        );
        for v in [
            json!([[8, 5]]),
            json!([[9, 101]]),
            json!([[9, 4], [9, 8]]),
            json!([]),
            json!([[9, 0, 0, 0, 0, 101]]),
            json!([[8, 10, 0, 2, 3, 4]]),
            json!([[9, 1, 2, 3, 4, 5], [9, 0, 1, 2, 3, 4]]),
        ] {
            assert!(validate("expression-value", &input, json!({"scores":v})).is_err());
        }
        assert!(
            validate(
                "expression-pattern",
                &input,
                json!({"patterns":[{"id":10,"pattern":"foo"}]})
            )
            .is_err()
        );
        assert!(
            validate(
                "expression-pattern",
                &input,
                json!({"patterns":[{"id":9,"pattern":""}]})
            )
            .is_ok()
        );
    }
    #[test]
    fn assessments_accept_grammar_and_skip_vocabulary() {
        let db = crate::db::open(":memory:").unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        let mut ids = vec![];
        for (kind, name) in [
            ("word", "pan"),
            ("verb", "comer"),
            ("grammar", "Uso del pretérito"),
        ] {
            let mut entry = crate::db::Entry::new(kind, name);
            if kind == "word" {
                entry.label = "Word".into();
            }
            ids.push(crate::db::add(&db, &entry).unwrap());
        }
        crate::learning::refresh(&db).unwrap();
        assert_eq!(queue_new(&db, 0).unwrap(), 0);
        for id in &ids[..2] {
            for task in ["grammar-value", "expression-value", "vocabulary-value"] {
                assert!(
                    enqueue(
                        &db,
                        &Request {
                            task: task.into(),
                            ids: vec![*id]
                        }
                    )
                    .is_err()
                );
            }
        }
        let id = ids[2];
        assert_eq!(
            enqueue(
                &db,
                &Request {
                    task: "grammar-value".into(),
                    ids: vec![id]
                }
            )
            .unwrap(),
            1
        );
        let (task, items) = claim(&db).unwrap().unwrap();
        finish(
            &db,
            &task,
            &items,
            &Ok((BTreeMap::from([(id, scores([82; 5]))]), json!({}))),
        )
        .unwrap();
        assert_eq!(crate::db::detail(&db, id).unwrap()["learning"]["score"], 82);
    }
    #[test]
    fn queue_caches_results_without_displacing_reviewers() {
        let db = crate::db::open(":memory:").unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        let id = crate::db::add(&db, &crate::db::Entry::new("expression", "así que")).unwrap();
        crate::learning::refresh(&db).unwrap();
        let req = Request {
            task: "expression-value".into(),
            ids: vec![id],
        };
        assert_eq!(enqueue(&db, &req).unwrap(), 1);
        assert_eq!(enqueue(&db, &req).unwrap(), 0);
        let (task, items) = claim(&db).unwrap().unwrap();
        assert_eq!(items[0].1, "así que");
        let change =
            serde_json::from_value(json!({"id":id,"revision":0,"overrides":{"nonobvious":93}}))
                .unwrap();
        crate::learning::edit(&db, change).unwrap();
        let answer = Ok((BTreeMap::from([(id, scores([10; 5]))]), json!({})));
        finish(&db, &task, &items, &answer).unwrap();
        assert_eq!(enqueue(&db, &req).unwrap(), 0);
        assert!(claim(&db).unwrap().is_none());
        let entry = crate::db::detail(&db, id).unwrap();
        assert_eq!(entry["learning"]["ratings"]["nonobvious"], 93);
        assert_eq!(entry["learning"]["machine"]["nonobvious"], 10);
        assert_eq!(entry["learning"]["score"], 93);
    }
}
