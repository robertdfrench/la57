use crate::{
    Response, Store, codex, db,
    import::{self, Import},
    respond,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    time::{Duration, Instant},
};
use tokio::{sync::Notify, task::spawn_blocking};

static WAKE: Notify = Notify::const_new();

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Provider {
    Local,
    Codex,
    Split,
    Luna,
    Terra,
    Sol,
    Astra,
    Selective,
    Model,
}

#[derive(Deserialize)]
pub struct Options {
    provider: Option<Provider>,
    #[serde(default)]
    analyze: bool,
}

fn enqueue(db: &Connection, input: &Import, provider: &str) -> Result<i64> {
    import::validate(&input.text)?;
    let title = input.title.as_deref().unwrap_or("").trim();
    let label = if title.is_empty() {
        input.text.trim()
    } else {
        title
    };
    db.execute(
        "INSERT INTO imports(provider,title,body,label,split,route) VALUES(?,?,?,?,?,?)",
        params![
            if !matches!(provider, "local" | "model") {
                "codex"
            } else {
                provider
            },
            input.title,
            input.text,
            label.chars().take(100).collect::<String>(),
            provider == "split",
            (!matches!(provider, "local" | "codex" | "model" | "split")).then_some(provider)
        ],
    )?;
    Ok(db.last_insert_rowid())
}

type Accepted = Result<(StatusCode, Json<Value>), (StatusCode, String)>;

async fn schedule(
    store: Store,
    write: impl FnOnce(&Connection) -> Result<i64> + Send + 'static,
) -> Accepted {
    // Wake the worker even if the browser disconnects while SQLite is saving.
    let id = spawn_blocking(move || {
        let id = store.write(write)?;
        activity!("Import #{id} queued");
        WAKE.notify_one();
        Ok::<_, anyhow::Error>(id)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(json!({"job_id":id}))))
}

pub async fn submit(
    State(store): State<Store>,
    Query(opts): Query<Options>,
    Json(input): Json<Import>,
) -> Accepted {
    let provider = match opts.provider {
        Some(Provider::Codex) => "codex",
        Some(Provider::Split) => "split",
        Some(Provider::Luna) => "luna",
        Some(Provider::Terra) => "terra",
        Some(Provider::Sol) => "sol",
        Some(Provider::Astra) => "astra",
        Some(Provider::Selective) => "selective",

        Some(Provider::Model) => "model",
        None if opts.analyze => "model",
        _ => "local",
    };
    schedule(store, move |db| enqueue(db, &input, provider)).await
}

fn requeue(db: &Connection, id: i64) -> Result<i64> {
    ensure!(
        db.execute(
            "UPDATE imports SET status='queued',error=NULL
        WHERE id=? AND status='failed'",
            [id]
        )? == 1,
        "Only failed imports can be retried"
    );
    Ok(id)
}

pub async fn retry(State(store): State<Store>, Path(id): Path<i64>) -> Accepted {
    schedule(store, move |db| requeue(db, id)).await
}

fn snapshot(db: &Connection) -> Result<Value> {
    let mut stmt = db.prepare("SELECT id,label,coalesce(route,CASE WHEN split THEN 'split' ELSE provider END),status,processed,total,entry_id,created,error FROM imports
        ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'queued' THEN 1 WHEN 'failed' THEN 2 ELSE 3 END,
        CASE WHEN status IN ('queued','running') THEN id ELSE -id END")?;
    let jobs = stmt
        .query_map([], |row| {
            Ok(json!({
                "id":row.get::<_,i64>(0)?, "label":row.get::<_,String>(1)?,
                "provider":row.get::<_,String>(2)?, "status":row.get::<_,String>(3)?,
                "processed":row.get::<_,i64>(4)?, "total":row.get::<_,i64>(5)?,
                "entry_id":row.get::<_,Option<i64>>(6)?, "created":row.get::<_,Option<i64>>(7)?,
                "error":row.get::<_,Option<String>>(8)?
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(jobs))
}

pub async fn list(State(store): State<Store>) -> Response {
    respond(store.read(snapshot))
}

struct Job {
    id: i64,
    provider: String,
    input: Import,
}

fn claim(db: &Connection) -> Result<Option<Job>> {
    Ok(db
        .query_row(
            "UPDATE imports SET status='running'
        WHERE id=(SELECT id FROM imports WHERE status='queued' ORDER BY id LIMIT 1)
        RETURNING id,coalesce(route,CASE WHEN split THEN 'split' ELSE provider END),title,body",
            [],
            |row| {
                Ok(Job {
                    id: row.get(0)?,
                    provider: row.get(1)?,
                    input: Import {
                        title: row.get(2)?,
                        text: row.get(3)?,
                    },
                })
            },
        )
        .optional()?)
}

// Keep model work durable across a restart, without exposing partially saved entries.
fn saved_batch(
    store: &Store,
    id: i64,
    start: usize,
    lines: &[String],
) -> Result<Option<Vec<import::Annotations>>> {
    let saved: Option<String> = db::open(&store.0)?
        .query_row(
            "SELECT analysis FROM import_batches WHERE job_id=? AND first_sentence=?",
            params![id, start],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(saved) = saved
        && let Ok((source, annotations)) =
            serde_json::from_str::<(Vec<String>, Vec<import::Annotations>)>(&saved)
        && source == lines
        && annotations.len() == lines.len()
    {
        return Ok(Some(annotations));
    }
    Ok(None)
}

fn batches<'a>(lines: &'a [String], targets: &[Value], compact: bool) -> Vec<&'a [String]> {
    if !compact {
        return lines.chunks(5).collect();
    }
    let mut batches = Vec::new();
    let (mut start, mut bytes, mut keys) = (0, 0, 0);
    for (i, line) in lines.iter().enumerate() {
        let count = targets[i]["needs_meaning"].as_array().map_or(0, Vec::len);
        if i > start && (i - start >= 32 || bytes + line.len() > 8500 || keys + count > 450) {
            batches.push(&lines[start..i]);
            (start, bytes, keys) = (i, 0, 0);
        }
        bytes += line.len();
        keys += count;
    }
    if start < lines.len() {
        batches.push(&lines[start..]);
    }
    batches
}

/// Run a single question without enqueuing an import or writing entries.
pub(crate) async fn ask(store: Store, mut args: impl Iterator<Item = String>) -> Result<()> {
    const USAGE: &str = "Usage: base ask FUNCTION FILE|- [--batch N] [--preview] [--term WORD]";
    let q = codex::Question::named(&args.next().context(USAGE)?)?;
    let file = args.next().context(USAGE)?;
    let mut preview = false;
    let mut number = None;
    let mut terms = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--batch" => {
                number = Some(
                    args.next()
                        .context(USAGE)?
                        .parse::<usize>()
                        .context(USAGE)?,
                )
            }
            "--preview" => preview = true,
            "--term" if q == codex::Question::Vocabulary => {
                let term = db::normalize(&args.next().context(USAGE)?);
                ensure!(!term.is_empty(), USAGE);
                terms.push(term);
            }
            _ => anyhow::bail!(USAGE),
        }
    }
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin().lock())?
    } else {
        std::fs::read_to_string(file)?
    };
    let (lines, targets) = if matches!(q, codex::Question::Translation | codex::Question::Grammar)
        || !terms.is_empty()
    {
        let lines = import::prepare(&text)?.lines;
        ensure!(
            terms.is_empty() || lines.len() == 1,
            "Explicit terms require one context sentence"
        );
        let targets = lines
            .iter()
            .map(|line| json!({"text":line,"needs_meaning":terms}))
            .collect();
        (lines, targets)
    } else {
        let prepared = import::prepare_import(&text)?;
        let db = Connection::open_with_flags(&store.0, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .context("Open the Base library for local vocabulary and expression lookup")?;
        let targets = import::lookup_targets(&db, &prepared, true)?;
        (prepared.lines, targets)
    };
    let groups = batches(&lines, &targets, true);
    ensure!(
        groups.len() == 1 || number.is_some(),
        "Input has {} batches. Select one using --batch N.",
        groups.len()
    );
    let number = number.unwrap_or(1);
    ensure!(
        (1..=groups.len()).contains(&number),
        "Choose a batch between 1 and {}",
        groups.len()
    );
    let start = groups[..number - 1].iter().map(|g| g.len()).sum::<usize>();
    let lines = groups[number - 1];
    let answer = codex::ask(
        &store.0,
        lines,
        &targets[start..start + lines.len()],
        &crate::trace::Batch::new(0, number, start),
        q,
        preview,
    )
    .await?;
    println!("{}", serde_json::to_string_pretty(&answer)?);
    Ok(())
}

async fn process(store: Store, job: Job) -> Result<Value> {
    let Job {
        id,
        provider,
        input,
    } = job;
    activity!(
        "Import #{id} started · {provider} · {} bytes",
        input.text.len()
    );
    let lookup = (!matches!(provider.as_str(), "local" | "model")).then(|| store.0.clone());
    let compact = !matches!(provider.as_str(), "local" | "model" | "codex" | "split");
    let route = provider.clone();
    let (input, prepared, targets) = spawn_blocking(move || {
        let mut prepared = import::prepare_import(&input.text)?;
        let targets = if let Some(path) = lookup {
            let db = db::open(&path)?;
            if compact {
                let count = prepared.reuse(&db, &route)?;
                if count > 0 {
                    activity!("Import #{id} · reusing {count} sentences from prior {route} imports");
                }
            }
            let targets = if compact {
                import::lookup_targets(&db, &prepared, true)?
            } else {
                import::targets(&db, &prepared)?
            };
            let needed: usize = targets.iter()
                .filter_map(|row| row["needs_meaning"].as_array())
                .map(Vec::len).sum();
            let hints: usize = targets.iter()
                .filter_map(|row| row["dictionary_candidates"].as_object())
                .map(|candidates| candidates.len()).sum();
            activity!(
                "Import #{id} · local morphology and dictionary lookup complete · {} sentences · {needed} meanings requested · {hints} terms or phrases with dictionary hints",
                targets.len()
            );
            targets
        } else {
            Vec::new()
        };
        Ok::<_, anyhow::Error>((input, prepared, targets))
    })
    .await??;
    let lines = &prepared.lines;
    let mut annotations = vec![];
    if provider != "local" {
        db::open(&store.0)?.execute(
            "UPDATE imports SET total=? WHERE id=?",
            params![lines.len(), id],
        )?;
        let batches = batches(lines, &targets, compact);
        for (index, &batch) in batches.iter().enumerate() {
            let offset = annotations.len();
            if compact
                && targets[offset..offset + batch.len()]
                    .iter()
                    .all(Value::is_null)
            {
                annotations.resize_with(offset + batch.len(), Default::default);
                activity!(
                    "Import #{id} · batch {} · all sentences reused · model requests 0",
                    index + 1
                );
                continue;
            }
            if let Some(saved) = saved_batch(&store, id, offset, batch)? {
                annotations.extend(saved);
                activity!("Import #{id} · reused completed batch {}", index + 1);
                continue;
            }
            activity!(
                "Import #{id} · {provider} batch {}/{} · {}/{} sentences analyzed",
                index + 1,
                batches.len(),
                annotations.len(),
                lines.len()
            );
            let start = Instant::now();
            let trace = crate::trace::Batch::new(id, index + 1, offset);
            for (i, line) in batch.iter().enumerate() {
                let excerpt = crate::trace::term(line);
                if !excerpt.is_empty() {
                    activity!("{trace} · sentence {}{excerpt}", offset + i + 1);
                }
            }
            let analysis = async {
                match provider.as_str() {
                    "codex" | "split" | "luna" | "terra" | "sol" | "astra" | "selective" => {
                        codex::translate(
                            &store.0,
                            batch,
                            &targets[offset..offset + batch.len()],
                            &trace,
                            &provider,
                        )
                        .await
                    }
                    "model" => import::translate(batch, &trace).await,
                    _ => anyhow::bail!("Unknown import provider"),
                }
            };
            tokio::pin!(analysis);
            loop {
                tokio::select! {
                    result = &mut analysis => {
                        let db=db::open(&store.0)?;
                        if let Err(error) = trace.record(&db, start.elapsed().as_secs_f64())
                            .and_then(|_| crate::trace::totals(&db, id)) {
                            activity!("{trace} · could not save metrics · {error}");
                        }
                        if result.is_err() {
                            activity!("{trace} · {provider} analysis failed");
                        }
                        annotations.extend(result?);
                        break;
                    }
                    _ = tokio::time::sleep(Duration::from_secs(30)) => {
                        let active = trace.latest_model().filter(|_| compact);
                        activity!("{trace} · waiting for {} · {}s elapsed", active.as_deref().unwrap_or(&provider), start.elapsed().as_secs());
                    }
                }
            }
            let saved = serde_json::to_string(&(batch, &annotations[offset..]))?;
            store.write(|db| {
                db.execute(
                    "INSERT OR REPLACE INTO import_batches VALUES(?,?,?)",
                    params![id, offset, saved],
                )?;
                db.execute(
                    "UPDATE imports SET processed=? WHERE id=?",
                    params![annotations.len(), id],
                )?;
                Ok(())
            })?;
        }
    }
    if provider == "local" {
        activity!("Import #{id} · local only · model requests 0 · MCP calls 0");
    }
    activity!(
        "Import #{id} · indexing Spanish and English · sentence count {}",
        lines.len()
    );
    let count = lines.len();
    // Commit both the entries and their queue receipt, or neither.
    spawn_blocking(move || {
        store.write(|db| {
            let prior = if compact && std::env::var("BASE_ASSESS_NEW").as_deref() == Ok("1") {
                Some(
                    db.query_row("SELECT coalesce(max(id),0) FROM entries", [], |r| {
                        r.get::<_, i64>(0)
                    })?,
                )
            } else {
                None
            };
            let result = import::run(db, &input, &prepared, &annotations, Some(id))?;
            if let Some(previous) = prior {
                match crate::assessment::queue_new(db, previous) {
                    Ok(n) => activity!("Import #{id} · queued {n} optional learning assessments"),
                    Err(e) => activity!("Import #{id} · unable to queue assessments · {e}"),
                }
            }
            if compact {
                let mut stmt =
                    db.prepare("INSERT OR IGNORE INTO analyzed_sentences VALUES(?,?)")?;
                for sentence in result["sentences"]
                    .as_array()
                    .context("Missing sentence IDs")?
                {
                    stmt.execute(params![sentence.as_i64(), provider])?;
                }
            }
            db.execute(
                "UPDATE imports SET status='completed',entry_id=?,created=?,body=NULL,title=NULL,
            processed=?3,total=?3 WHERE id=?4",
                params![result["id"].as_i64(), result["created"].as_i64(), count, id],
            )?;
            if provider != "local"
                && let Err(error) = crate::trace::totals(db, id)
            {
                activity!("Import #{id} · totals unavailable · {error}");
            }
            db.execute("DELETE FROM import_batches WHERE job_id=?", [id])?;
            db.execute(
                "DELETE FROM imports WHERE id IN (SELECT id FROM imports WHERE status='completed'
            ORDER BY id DESC LIMIT -1 OFFSET 20)",
                [],
            )?;
            Ok(result)
        })
    })
    .await?
}

fn recover(db: &Connection) -> Result<()> {
    let count = db.execute(
        "UPDATE imports SET status='queued' WHERE status='running'",
        [],
    )?;
    if count > 0 {
        activity!("Requeued interrupted imports · {count}");
    }
    Ok(())
}

async fn drain(store: &Store) -> Result<()> {
    store.write(recover)?;
    while let Some(job) = store.write(claim)? {
        let id = job.id;
        let started = Instant::now();
        match process(store.clone(), job).await {
            Ok(result) => activity!(
                "Import #{id} completed · entry #{} · new Spanish entries {} · {:.1}s",
                result["id"],
                result["created"],
                started.elapsed().as_secs_f32()
            ),
            Err(error) => {
                activity!(
                    "Import #{id} failed after {:.1}s · see Imports for details and retry",
                    started.elapsed().as_secs_f32()
                );
                db::open(&store.0)?.execute(
                    "UPDATE imports SET status='failed',error=?
                WHERE id=? AND status='running'",
                    params![error.to_string(), id],
                )?;
            }
        }
    }
    Ok(())
}

pub fn start(store: Store) -> Result<()> {
    // Only a web worker holding this lock may recover interrupted jobs.
    let lock = File::options()
        .create(true)
        .append(true)
        .open(format!("{}.imports.lock", store.0))?;
    lock.try_lock()
        .context("Another web server is processing imports for this database")?;
    tokio::spawn(async move {
        let _lock = lock;
        loop {
            if let Err(error) = drain(&store).await {
                activity!("Import queue unavailable · {error}");
                tokio::time::sleep(Duration::from_secs(3)).await;
            } else {
                WAKE.notified().await;
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str) -> Import {
        Import {
            text: text.into(),
            title: None,
        }
    }

    #[tokio::test]
    async fn successful_compact_imports_reuse_exact_sentences_across_documents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("reuse.sqlite")
            .to_string_lossy()
            .into_owned();
        db::init(&path).unwrap();
        let store = Store(path);
        let line = "La comida está lista.";
        let db = db::open(&store.0).unwrap();
        let first = enqueue(&db, &input(line), "luna").unwrap();
        let batch = json!([[line],[{"meaning":"The food is ready."}]]);
        db.execute(
            "INSERT INTO import_batches VALUES(?,0,?)",
            params![first, batch.to_string()],
        )
        .unwrap();
        drain(&store).await.unwrap();
        assert_eq!(snapshot(&db).unwrap()[0]["status"], "completed");
        let second = enqueue(&db, &input(&format!("{line} {line}")), "luna").unwrap();
        drain(&store).await.unwrap();
        let jobs = snapshot(&db).unwrap();
        assert_eq!(jobs[0]["status"], "completed");
        assert_eq!(jobs[0]["created"], 1);
        let doc = jobs[0]["entry_id"].as_i64().unwrap();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM links WHERE parent=? AND role='part'",
                [doc],
                |r| r.get::<_, usize>(0)
            )
            .unwrap(),
            2
        );
        assert!(
            !db.prepare("SELECT 1 FROM import_turns WHERE job_id=?")
                .unwrap()
                .exists([second])
                .unwrap()
        );
        assert_eq!(
            import::prepare(line).unwrap().reuse(&db, "terra").unwrap(),
            0
        );
        assert_eq!(
            import::prepare("La comida está lista")
                .unwrap()
                .reuse(&db, "luna")
                .unwrap(),
            0
        );
    }

    #[test]
    fn compact_batches_bound_large_inputs_and_preserve_sentence_order() {
        let lines = vec!["hola".to_string(); 35];
        let mut rows = vec![json!({}); 35];
        assert_eq!(batches(&lines, &rows, true).len(), 2);
        assert_eq!(batches(&lines, &rows, false).len(), 7);
        rows[0]["needs_meaning"] = json!(vec!["a"; 400]);
        rows[1]["needs_meaning"] = json!(vec!["b"; 80]);
        assert_eq!(batches(&lines, &rows, true)[0].len(), 1);
        let lines = vec!["a".repeat(5000), "b".repeat(4000), "c".to_string()];
        assert_eq!(batches(&lines, &vec![json!({}); 3], true).concat(), lines);
    }

    #[test]
    fn split_selection_survives_migration_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("split.sqlite")
            .to_string_lossy()
            .into_owned();
        let db = db::open(&path).unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute_batch(
            "ALTER TABLE imports DROP COLUMN route; ALTER TABLE imports DROP COLUMN split;
            INSERT INTO imports(provider,body,label) VALUES('codex','Hola','Hola');",
        )
        .unwrap();
        db::init(&path).unwrap();
        let id = enqueue(&db, &input("Buenas tardes."), "split").unwrap();
        assert_eq!(claim(&db).unwrap().unwrap().provider, "codex");
        assert_eq!(claim(&db).unwrap().unwrap().provider, "split");
        db::init(&path).unwrap();
        recover(&db).unwrap();
        let jobs = snapshot(&db).unwrap();
        assert_eq!(jobs[0]["provider"], "codex");
        assert_eq!(jobs[1]["id"], id);
        assert_eq!(jobs[1]["provider"], "split");
    }

    #[tokio::test]
    async fn interrupted_job_runs_before_the_next_and_results_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("test.sqlite")
            .to_string_lossy()
            .into_owned();
        db::init(&path).unwrap();
        let store = Store(path);
        let first = store
            .write(|c| enqueue(c, &input("El gato duerme."), "local"))
            .unwrap();
        let second = store
            .write(|c| enqueue(c, &input("Hoy leo un libro."), "local"))
            .unwrap();
        assert_eq!(store.write(claim).unwrap().unwrap().id, first);
        let jobs = store.read(snapshot).unwrap();
        assert_eq!(jobs[0]["status"], "running");
        assert_eq!(jobs[1]["status"], "queued");
        assert!(jobs[0].get("body").is_none());
        store.write(recover).unwrap();
        assert_eq!(store.write(claim).unwrap().unwrap().id, first);
        drain(&store).await.unwrap();
        let jobs = store.read(snapshot).unwrap();
        assert_eq!(jobs[0]["id"], second);
        assert_eq!(jobs[1]["id"], first);
        for job in jobs.as_array().unwrap() {
            assert_eq!(job["status"], "completed");
            let entry = store
                .read(|c| db::detail(c, job["entry_id"].as_i64().unwrap()))
                .unwrap();
            assert_eq!(entry["text"], job["label"]);
        }
        assert!(store.write(|db| requeue(db, first)).is_err());
        assert!(store.write(claim).unwrap().is_none());
    }

    #[tokio::test]
    async fn completed_batches_survive_interruption_and_are_cleared_on_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("resume.sqlite")
            .to_string_lossy()
            .into_owned();
        db::init(&path).unwrap();
        let store = Store(path);
        let text = "La comida está lista.";
        let id = store
            .write(|db| enqueue(db, &input(text), "model"))
            .unwrap();
        store.write(claim).unwrap();
        let db = db::open(&store.0).unwrap();
        let batch = json!([[text],[{"meaning":"The food is ready."}]]);
        db.execute(
            "INSERT INTO import_batches VALUES(?,0,?)",
            params![id, batch.to_string()],
        )
        .unwrap();
        assert!(
            saved_batch(&store, id, 0, &["Other text".to_string()])
                .unwrap()
                .is_none()
        );
        drain(&store).await.unwrap();
        let jobs = store.read(snapshot).unwrap();
        assert_eq!(jobs[0]["status"], "completed");
        let entry = db::detail(&db, jobs[0]["entry_id"].as_i64().unwrap()).unwrap();
        assert_eq!(entry["meaning"], "The food is ready.");
        assert!(
            !db.prepare("SELECT 1 FROM import_batches")
                .unwrap()
                .exists([])
                .unwrap()
        );
    }

    #[tokio::test]
    async fn failure_does_not_block_later_imports_and_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("test.sqlite")
            .to_string_lossy()
            .into_owned();
        db::init(&path).unwrap();
        let store = Store(path);
        assert!(
            store
                .write(|db| enqueue(db, &input("   "), "local"))
                .is_err()
        );
        let first = store
            .write(|db| enqueue(db, &input("Fui a la tienda."), "local"))
            .unwrap();
        store
            .write(|db| enqueue(db, &input("Me gustan las papas fritas."), "local"))
            .unwrap();
        let db = db::open(&store.0).unwrap();
        db.execute_batch(
            "CREATE TRIGGER fail_first BEFORE UPDATE OF entry_id ON imports
            WHEN OLD.id=1 BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
        drain(&store).await.unwrap();
        let jobs = store.read(snapshot).unwrap();
        assert_eq!(jobs[0]["status"], "failed");
        assert_eq!(jobs[0]["error"], "test failure");
        assert_eq!(jobs[1]["status"], "completed");
        assert!(
            db::find(&db, "sentence", "fui a la tienda", "")
                .unwrap()
                .is_none()
        );
        db.execute_batch("DROP TRIGGER fail_first").unwrap();
        store.write(|c| requeue(c, first)).unwrap();
        assert!(store.write(|c| requeue(c, first)).is_err());
        drain(&store).await.unwrap();
        assert_eq!(store.read(snapshot).unwrap()[1]["status"], "completed");
        assert!(
            db::find(&db, "sentence", "fui a la tienda", "")
                .unwrap()
                .is_some()
        );
    }
}
