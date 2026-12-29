mod compact;
use crate::{
    import::{self, Annotations},
    mcp,
    trace::{self, Batch},
};
use anyhow::{Context, Result, ensure};
pub(crate) use compact::Question;
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};

pub fn binary() -> Option<PathBuf> {
    if let Some(path) = env::var_os("BASE_CODEX_BIN") {
        return std::path::absolute(path).ok().filter(|p| p.is_file());
    }
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join("codex"))
        .find(|path| path.is_file())
        .and_then(|path| std::path::absolute(path).ok())
}

fn schema() -> Value {
    serde_json::from_str(include_str!("../functions/full.schema.json"))
        .expect("invalid full schema")
}

fn review_schema() -> Value {
    serde_json::from_str(include_str!("../functions/review.schema.json"))
        .expect("invalid review schema")
}

fn command(binary: &Path, db: &str, dir: &Path, lookups: bool) -> Result<Command> {
    let mut cmd = Command::new(binary);
    // Use the signed-in CLI without inheriting the parent session or Base's API secrets.
    cmd.env_clear();
    for name in [
        "HOME",
        "PATH",
        "CODEX_HOME",
        "USER",
        "LANG",
        "TMPDIR",
        "LC_ALL",
    ] {
        if let Some(value) = env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.current_dir(dir)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args([
            "--no-daemon",
            "exec",
            "--json",
            "--ignore-user-config",
            "--no-subagents",
            "--no-read-memories",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--web-search",
            if lookups { "live" } else { "disabled" },
            "--effort",
            "low",
            "-c",
            "project_doc_max_bytes=0",
        ]);
    for feature in [
        "apps",
        "plugins",
        "hooks",
        "shell_tool",
        "view_image",
        "image_generation",
        "computer_use",
        "browser_use",
        "multi_agent",
        "mcp_connection_sharing",
        "goals",
        "sleep_tool",
    ] {
        cmd.args(["--disable", feature]);
    }
    // Quote paths as TOML basic strings. No imported text is passed as an argument.
    let server = if lookups {
        format!(
            r#"mcp_servers={{base={{command={}, args=["mcp-read"], env={{BASE_DB={}}}, enabled_tools={}, required=true}}}}"#,
            serde_json::to_string(&env::current_exe()?)?,
            serde_json::to_string(&std::path::absolute(db)?)?,
            serde_json::to_string(&mcp::LOOKUPS)?,
        )
    } else {
        "mcp_servers={}".into()
    };
    cmd.arg("-c").arg(server).args([
        "--output-schema",
        "schema.json",
        "--output-last-message",
        "result.json",
    ]);
    Ok(cmd)
}

fn full_prompt(targets: &[Value], batch: &Batch) -> Result<String> {
    let prompt = format!(
        "{}Input sentences: {}",
        include_str!("../functions/full.prompt.txt")
            .replace("{first}", &batch.first_sentence().to_string()),
        serde_json::to_string(targets)?
    );
    Ok(prompt)
}

pub(crate) async fn execute(
    db: &str,
    lines: &[String],
    batch: &Batch,
    model: Option<&str>,
    schema: Value,
    prompt: String,
    lookups: bool,
) -> Result<String> {
    let turn = batch.turn(model);
    let batch = &turn;
    let binary = binary().context("Install Codex or set BASE_CODEX_BIN and restart Base")?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("schema.json"), serde_json::to_vec(&schema)?)?;
    let run = async {
        activity!(
            "{batch} · LLM · starting codex exec · sentence count {}",
            lines.len()
        );
        let mut cmd = command(&binary, db, dir.path(), lookups)?;
        if let Some(model) = model {
            cmd.args(["--model", model]);
        }
        let collector = trace::Collector::start(batch.clone()).await;
        if let Ok(listener) = &collector {
            cmd.arg("-c").arg(&listener.config);
        } else {
            activity!("{batch} · model request telemetry unavailable");
        }
        let mut child = cmd
            .arg("-")
            .spawn()
            .context("Could not start the Codex CLI")?;
        batch.content("LLM request · Base prompt to Codex", &prompt);
        let mut stdin = child.stdin.take().context("Could not open Codex input")?;
        stdin.write_all(prompt.as_bytes()).await?;
        drop(stdin);
        let stdout = child.stdout.take().context("Could not read Codex events")?;
        let mut stream = BufReader::new(stdout).lines();
        let mut events = trace::Events::new(batch, lines);
        while let Some(line) = stream.next_line().await? {
            if let Ok(event) = serde_json::from_str(&line)
                && let Some(summary) = events.event(&event)
            {
                activity!("{batch} · {summary}");
            }
        }
        ensure!(
            child.wait().await?.success(),
            "Codex could not analyze this text. Check codex login status and your CLI version."
        );
        let output = std::fs::read_to_string(dir.path().join("result.json"))
            .context("Codex returned no analysis")?;
        batch.content("LLM response · Codex final answer", &output);
        Ok(output)
    };
    timeout(Duration::from_secs(420), run)
        .await
        .context("Codex timed out.")?
}

fn vocabulary_schema() -> Value {
    serde_json::from_str(include_str!("../functions/split-vocabulary.schema.json"))
        .expect("invalid split vocabulary schema")
}

fn vocabulary(output: &str, targets: &[Value]) -> Result<Vec<Annotations>> {
    #[derive(serde::Deserialize)]
    struct Row {
        id: String,
        meaning: String,
        terms: Vec<[String; 2]>,
    }
    #[derive(serde::Deserialize)]
    struct Words {
        sentences: Vec<Row>,
    }
    let rows: Words = serde_json::from_str(output)?;
    let ordered = compact::ordered(
        rows.sentences
            .into_iter()
            .map(|row| (row.id, (row.meaning, row.terms))),
        targets.len(),
    )?;
    let mut result = Vec::new();
    for ((meaning, pairs), target) in ordered.into_iter().zip(targets) {
        ensure!(!meaning.trim().is_empty(), "Luna omitted a translation");
        let required = target["needs_meaning"]
            .as_array()
            .context("Expected a list of terms")?;
        ensure!(
            pairs.len() == required.len(),
            "Luna returned the wrong term count"
        );
        let mut terms = pairs
            .into_iter()
            .map(|[k, v]| (k, v))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut sentence = Annotations {
            meaning: meaning.trim().into(),
            ..Default::default()
        };
        for key in required {
            let text = key.as_str().context("Expected a term")?;
            let gloss = terms.remove(text).context("Luna omitted a required term")?;
            ensure!(!gloss.trim().is_empty(), "Luna omitted a required meaning");
            sentence.terms.push(import::Term {
                text: text.into(),
                meaning: gloss.trim().into(),
                note: String::new(),
            });
        }
        result.push(sentence);
    }
    Ok(result)
}

fn merge_review(sentences: &mut [Annotations], output: &str) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Review {
        terms: Vec<import::Term>,
        grammar: Vec<import::Term>,
    }
    #[derive(serde::Deserialize)]
    struct Reviews {
        sentences: Vec<Review>,
    }
    let review: Reviews = serde_json::from_str(output)?;
    ensure!(
        review.sentences.len() == sentences.len(),
        "Astra returned the wrong sentence count"
    );
    for (sentence, row) in sentences.iter_mut().zip(review.sentences) {
        for item in row.grammar.iter().chain(&row.terms) {
            ensure!(
                !item.text.trim().is_empty() && !item.meaning.trim().is_empty(),
                "Astra returned an empty entry"
            );
        }
        // Last entry wins in the importer, so explicit contextual corrections
        // from Astra take precedence over Luna's general gloss.
        sentence.terms.extend(row.terms);
        sentence.grammar.extend(row.grammar);
    }
    Ok(())
}

async fn split_analysis(
    db: &str,
    lines: &[String],
    targets: &[Value],
    batch: &Batch,
) -> Result<Vec<Annotations>> {
    let tasks = targets
        .iter()
        .enumerate()
        .map(|(i, target)| {
            let mut row = target.clone();
            let obj = row.as_object_mut().unwrap();
            obj.insert("id".into(), json!(compact::id(i)));
            obj.remove("local_grammar");
            obj.remove("known_expressions");
            row
        })
        .collect::<Vec<_>>();
    let review = targets
        .iter()
        .map(|target| {
            let mut row = target.clone();
            let obj = row.as_object_mut().unwrap();
            obj.remove("needs_meaning");
            obj.remove("dictionary_candidates");
            row
        })
        .collect::<Vec<_>>();
    let vocabulary_prompt = format!(
        "{}Input sentences: {}",
        include_str!("../functions/split-vocabulary.prompt.txt"),
        serde_json::to_string(&tasks)?
    );
    let review_prompt = format!(
        "{}Input sentences: {}",
        include_str!("../functions/review.prompt.txt"),
        serde_json::to_string(&review)?
    );
    let luna = batch.stage(" · Luna vocabulary");
    let astra = batch.stage(" · Astra grammar");
    let (words, rules) = tokio::join!(
        execute(
            db,
            lines,
            &luna,
            Some("gpt-6-luna"),
            vocabulary_schema(),
            vocabulary_prompt,
            false
        ),
        execute(
            db,
            lines,
            &astra,
            Some("gpt-6.3-astra"),
            review_schema(),
            review_prompt,
            true
        )
    );
    let mut sentences = vocabulary(&words?, targets)?;
    merge_review(&mut sentences, &rules?)?;
    Ok(sentences)
}

// Both dry runs and real requests skip reused sentences and share one
// model result for each distinct source string in a batch.
struct UniqueBatch {
    texts: Vec<String>,
    rows: Vec<Value>,
    positions: Vec<Option<usize>>,
}

fn unique_batch(lines: &[String], targets: &[Value]) -> UniqueBatch {
    let mut unique = std::collections::HashMap::new();
    let mut texts = Vec::new();
    let mut rows = Vec::new();
    let mut positions = Vec::new();
    for (line, target) in lines.iter().zip(targets) {
        if target.is_null() {
            positions.push(None);
            continue;
        }
        let slot = *unique.entry(line).or_insert_with(|| {
            texts.push(line.clone());
            rows.push(target.clone());
            texts.len() - 1
        });
        positions.push(Some(slot));
    }
    UniqueBatch {
        texts,
        rows,
        positions,
    }
}

pub(crate) async fn ask(
    db: &str,
    lines: &[String],
    targets: &[Value],
    trace: &Batch,
    q: Question,
    preview: bool,
) -> Result<Value> {
    compact::ask(db, unique_batch(lines, targets), trace, q, preview).await
}

pub async fn translate(
    db: &str,
    lines: &[String],
    targets: &[Value],
    batch: &Batch,
    route: &str,
) -> Result<Vec<Annotations>> {
    let UniqueBatch {
        texts,
        rows,
        positions,
    } = unique_batch(lines, targets);
    if texts.is_empty() {
        return Ok(vec![Annotations::default(); lines.len()]);
    }
    let result = match route {
        "split" | "codex" => full(db, &texts, &rows, batch, route == "split").await?,
        _ => compact::analyze(db, &texts, &rows, batch, route).await?,
    };
    Ok(positions
        .into_iter()
        .map(|i| i.map(|idx| result[idx].clone()).unwrap_or_default())
        .collect())
}

async fn full(
    db: &str,
    lines: &[String],
    targets: &[Value],
    batch: &Batch,
    split: bool,
) -> Result<Vec<Annotations>> {
    if split {
        match split_analysis(db, lines, targets, batch).await {
            Ok(result) => return Ok(result),
            Err(error) => {
                let reason = trace::term(&error.to_string());
                activity!("{batch} · split analysis failed{reason} · retrying batch with Astra")
            }
        }
    }
    let prompt = full_prompt(targets, batch)?;
    let schema = schema();
    let output = execute(
        db,
        lines,
        batch,
        split.then_some("gpt-6.3-astra"),
        schema,
        prompt,
        true,
    )
    .await?;
    import::parse_analysis(&output, lines.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_and_actual_requests_use_the_same_unique_texts() {
        let lines = ["Hola.", "Adiós.", "Hola.", "Sí."].map(String::from);
        let rows = [
            json!({"text":"Hola."}),
            Value::Null,
            json!({"text":"Hola."}),
            json!({"text":"Sí."}),
        ];
        let batch = unique_batch(&lines, &rows);
        assert_eq!(batch.positions, [Some(0), None, Some(0), Some(1)]);
        assert_eq!(batch.texts, ["Hola.", "Sí."]);
        assert_eq!(batch.rows, [rows[0].clone(), rows[3].clone()]);
    }

    #[test]
    fn split_requires_every_gloss_and_merges_context_in_source_order() {
        let rows = [
            json!({"needs_meaning":["turno","esperar"]}),
            json!({"needs_meaning":["turno"]}),
        ];
        assert_eq!(vocabulary_schema()["required"], json!(["sentences"]));
        assert_eq!(review_schema()["required"], json!(["sentences"]));
        let response = json!({"sentences":[
            {"id":"s02","meaning":"I have the night shift.","terms":[["turno","shift"]]},
            {"id":"s01","meaning":"I have to wait my turn.","terms":[["esperar","to wait"],["turno","turn"]]}
        ]});
        let mut merged = vocabulary(&response.to_string(), &rows).unwrap();
        assert_eq!(merged[0].terms[0].meaning, "turn");
        assert_eq!(merged[1].terms[0].meaning, "shift");
        let review = json!({"sentences":[
            {"grammar":[["Tener que + infinitivo","An obligation"]],"terms":[["esperar mi turno","wait my turn"]]},
            {"grammar":[],"terms":[["turno de noche","night shift"]]}
        ]});
        merge_review(&mut merged, &review.to_string()).unwrap();
        assert_eq!(merged[0].grammar[0].text, "Tener que + infinitivo");
        assert_eq!(merged[0].terms[2].meaning, "wait my turn");
        assert_eq!(merged[1].meaning, "I have the night shift.");
        assert!(merge_review(&mut merged, r#"{"sentences":[]}"#).is_err());
        for invalid in [
            json!([]),
            json!([["turno", " "]]),
            json!([["extra", "word"]]),
            json!([["turno", "shift"], ["extra", "word"]]),
        ] {
            let mut broken = response.clone();
            broken["sentences"][0]["terms"] = invalid;
            assert!(vocabulary(&broken.to_string(), &rows).is_err());
        }
    }

    #[test]
    fn luna_has_no_base_or_web_lookup_tools() {
        let cmd = command(Path::new("codex"), "test.db", Path::new("."), false).unwrap();
        let args: Vec<_> = cmd
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy())
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--web-search", "disabled"])
        );
        assert!(args.iter().any(|arg| arg == "mcp_servers={}"));
        assert!(!args.iter().any(|arg| arg.contains("mcp-read")));
    }

    #[test]
    fn compact_rows_preserve_meanings_and_notes_in_saved_batches() {
        let compact = json!({"sentences":[{
            "meaning":"Are you hiring servers?",
            "terms":[["meseros","servers; waiters"],["contratando","hiring","Gerund of contratar."]],
            "grammar":[["Estar + gerundio","An action in progress","están contratando"]]
        }]});
        let parsed = import::parse_analysis(&compact.to_string(), 1).unwrap();
        let saved = serde_json::to_value(parsed).unwrap();
        assert_eq!(
            saved,
            json!([{
                "meaning":"Are you hiring servers?",
                "terms":[
                    {"text":"meseros","meaning":"servers; waiters","note":""},
                    {"text":"contratando","meaning":"hiring","note":"Gerund of contratar."}
                ],
                "grammar":[{"text":"Estar + gerundio","meaning":"An action in progress","note":"están contratando"}]
            }])
        );
        let restored: Vec<Annotations> = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(serde_json::to_value(restored).unwrap(), saved);
    }

    #[test]
    fn compact_schema_and_decoder_reject_incomplete_or_extra_columns() {
        let spec = schema();
        let fields = &spec["properties"]["sentences"]["items"]["properties"];
        for key in ["terms", "grammar"] {
            assert_eq!(
                fields[key]["items"],
                json!({
                    "type":"array", "minItems":2, "maxItems":3, "items":{"type":"string"}
                })
            );
            for row in [
                json!([]),
                json!(["mesero"]),
                json!(["mesero", 2]),
                json!(["a", "b", "c", "d"]),
            ] {
                let invalid = json!({"sentences":[{"meaning":"A server.",(key):[row]}]});
                assert!(
                    import::parse_analysis(&invalid.to_string(), 1).is_err(),
                    "{invalid}"
                );
            }
        }
    }
}
