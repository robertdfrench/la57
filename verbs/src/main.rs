mod mcp;
mod model;
mod review;
mod table;
mod verify;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use tempfile::NamedTempFile;

const TABLE: &str = "conjugations";
const ATTEMPTS: usize = 3;

#[derive(Serialize, Deserialize, PartialEq, Debug)]
enum Stage {
    Edit,
    Review,
    Approved,
}

#[derive(Serialize, Deserialize)]
struct State {
    context: Value,
    draft: Value,
    stage: Stage,
    feedback: String,
    session: Option<String>,
    // Old checkpoints have no partial approvals.
    #[serde(default)]
    forms_approved: bool,
    #[serde(default)]
    glosses_approved: bool,
    #[serde(default = "all_rows")]
    pending_rows: BTreeSet<usize>,
}

fn all_rows() -> BTreeSet<usize> {
    (1..=5).collect()
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_reader(File::open(path)?)
        .with_context(|| format!("reading {}", path.display()))
}

fn write_atomic(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?, true)
}

fn jq(verb: &str, part: &str, filter: &str, input: &Value) -> Result<Value> {
    let mut child = Command::new("jq")
        // MCP starts in a temporary directory, outside the verb project.
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "-e",
            "-L",
            ".",
            "--slurpfile",
            "extension",
            "pronominal-extension.json",
            "--arg",
            "verb",
            verb,
            "--arg",
            "part",
            part,
        ])
        .arg(format!("include \"parts\"; {filter}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    serde_json::to_writer(child.stdin.take().unwrap(), input)?;
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn check(verb: &str, part: &str, schema: &Value, state: &State) -> Result<Value> {
    let finish = if part == TABLE {
        "check_table($verb)"
    } else {
        "blank_examples($forms)"
    };
    jq(
        verb,
        part,
        &format!(
            ".schema as $s | .forms as $forms | .draft | check($s; $s[\"$defs\"]; \"root\") | {finish}"
        ),
        &json!({"schema":schema,"forms":state.context["forms"],"draft":state.draft}),
    )
}

fn generate(verb: &str, part: &str, work: &Path, table: &Value) -> Result<Value> {
    let output = Path::new("database")
        .join(verb)
        .join(format!("{part}.json"));
    if output.try_exists()? {
        let installed = load(&output)?;
        if part == TABLE {
            verify::require_table(verb, &installed)?;
        } else {
            verify::exercise(table, part, &installed)?;
        }
        return Ok(installed);
    }
    eprintln!("{verb}/{part}");
    let path = work.join(format!("{part}.json"));
    let context = if part == TABLE {
        json!({"infinitive":verb})
    } else {
        jq(verb, part, "{english, forms: answers($part)}", table)?
    };
    let mut state = {
        let _lock = mcp::guard(&path)?;
        let previous = if path.try_exists()? {
            Some(load::<State>(&path)?)
        } else {
            None
        };
        let mut state = match previous {
            Some(s) if s.context == context => s,
            _ => State {
                context,
                draft: if part == TABLE {
                    table::regular(verb)?
                } else {
                    Value::Null
                },
                feedback: String::new(),
                stage: Stage::Edit,
                session: None,
                forms_approved: false,
                glosses_approved: false,
                pending_rows: all_rows(),
            },
        };
        state.session = None;
        // An old approval can predate a reference or an installed counterpart.
        if part == TABLE && (state.forms_approved || state.stage == Stage::Approved) {
            let issues = verify::problems(verb, &state.draft)?;
            if !issues.is_empty() {
                state.forms_approved = false;
                state.stage = Stage::Edit;
                state.feedback = issues.join("\n");
            }
        }
        save(&path, &state)?;
        state
    };
    if state.stage != Stage::Approved {
        let schema = jq(
            verb,
            part,
            "part_schema($verb; $part; $extension[0])",
            &load(Path::new("schema.json"))?,
        )?;
        for attempt in 1..=ATTEMPTS {
            if part == TABLE {
                review::table(verb, &path, &mut state, &schema)?;
            } else {
                review::examples(verb, part, &path, &mut state, &schema)?;
            }
            save(&path, &state)?;
            if state.stage == Stage::Approved {
                break;
            }
            eprintln!(
                "{verb}/{part} attempt {attempt}/{ATTEMPTS}: {}",
                state.feedback
            );
        }
        ensure!(
            state.stage == Stage::Approved,
            "{verb}/{part} still needs work after {ATTEMPTS} attempts"
        );
    }
    let mut bytes = serde_json::to_vec_pretty(&state.draft)?;
    bytes.push(b'\n');
    // Parallel builds can finish both sides of a pair at once. Serialize
    // the last comparison and publication so the second one sees the first.
    let pair_lock;
    if part == TABLE {
        let base = verb.strip_suffix("se").unwrap_or(verb);
        pair_lock = File::create(Path::new("work").join(format!("{base}.pair.lock")))?;
        pair_lock.lock()?;
        verify::require_table(verb, &state.draft)?;
    } else {
        verify::exercise(table, part, &state.draft)?;
    }
    write_atomic(&output, &bytes, false)?;
    Ok(state.draft)
}

fn build(target: &str) -> Result<()> {
    let (verb, part) = target
        .split_once('/')
        .map_or((target, None), |(v, p)| (v, Some(p)));
    let parts = ["gerundo", "participle"].into_iter().chain(table::FINITE);
    ensure!(
        part.is_none_or(|p| p == TABLE || parts.clone().any(|name| name == p)),
        "unknown part"
    );
    ensure!(
        !verb.is_empty() && verb.chars().all(|c| c.is_alphabetic() && c.is_lowercase()),
        "invalid verb"
    );
    let work = Path::new("work").join(verb);
    fs::create_dir_all(&work)?;
    let lock = File::create(work.join("build.lock"))?;
    lock.try_lock()
        .with_context(|| format!("{verb} is already being generated"))?;
    let table = generate(verb, TABLE, &work, &Value::Null)?;
    let mut failures = 0;
    for name in parts.filter(|name| part.is_none_or(|p| p == *name)) {
        if let Err(err) = generate(verb, name, &work, &table) {
            eprintln!("{verb}/{name}: {err:#}");
            failures += 1;
        }
    }
    ensure!(
        failures == 0,
        "{verb}: {failures} unfinished exercise groups"
    );
    Ok(())
}

// A batch name identifies one durable selection. If interrupted between
// saving the response and merging it, the next run only repeats the merge.
fn discover(batch: &str) -> Result<()> {
    use std::collections::BTreeSet;
    ensure!(
        !batch.is_empty()
            && batch
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')),
        "use a simple batch name"
    );
    fs::create_dir_all("work")?;
    let lock = File::create("work/discover.lock")?;
    lock.lock()?;
    let list = Path::new("manifest.txt");
    let text = fs::read_to_string(list)?;
    let mut verbs: BTreeSet<_> = text.split_whitespace().collect();
    let saved = Path::new("batches").join(format!("{batch}.json"));
    let selection: Vec<String> = if saved.try_exists()? {
        load(&saved)?
    } else {
        // The game needs authored clauses for both contextual drill directions.
        let clauses = fs::read_to_string("../data/verb-clauses.tsv")?;
        let available: Vec<_> = clauses
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(v, _)| v))
            .filter(|v| !verbs.contains(v))
            .collect();
        ensure!(
            !available.is_empty(),
            "all authored verbs are already listed"
        );
        let schema = json!({"type":"object","additionalProperties":false,"required":["verbs"],"properties":{
            "verbs":{"type":"array","minItems":1,"maxItems":10,"items":{"type":"string","enum":available}}}});
        let prompt = format!(
            "Choose up to ten useful everyday verbs for a learner of contemporary Mexican Spanish. Use only these exact infinitives, without duplicates: {}",
            available.join(", ")
        );
        let value = model::ask(
            Path::new("work/discover.log"),
            &prompt,
            &schema,
            false,
            None,
        )?;
        let selected: Vec<String> = serde_json::from_value(value["verbs"].clone())?;
        ensure!(
            (1..=10).contains(&selected.len())
                && selected.iter().all(|v| available.contains(&v.as_str())),
            "invalid verb selection"
        );
        write_atomic(&saved, &serde_json::to_vec_pretty(&selected)?, false)?;
        selected
    };
    let count = verbs.len();
    for v in &selection {
        table::regular(v)?;
        verbs.insert(v);
    }
    if verbs.len() != count {
        let content = verbs.into_iter().collect::<Vec<_>>().join("\n") + "\n";
        write_atomic(list, content.as_bytes(), true)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "audit" => verify::audit(),
        [cmd, target] if cmd == "build" => build(target),
        [cmd, batch] if cmd == "discover" => discover(batch),
        [cmd, path, session] if cmd == "mcp" => mcp::serve(Path::new(path), session),
        _ => bail!("expected audit, build VERB[/PART] or discover BATCH"),
    }
}
