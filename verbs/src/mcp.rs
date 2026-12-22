use crate::{Stage, State, load, review, save, table};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, Write},
    path::Path,
};

// Serialize a tool write with changes of editing session. An orphaned Codex
// process cannot modify a new session, a frozen review, or the database.
pub fn guard(path: &Path) -> Result<File> {
    let lock = File::create(path.with_extension("edit-lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn tool(name: &str, description: &str, properties: Value) -> Value {
    json!({"name":name, "description":description,
        "inputSchema":{"type":"object","additionalProperties":false,
            "required":properties.as_object().unwrap().keys().collect::<Vec<_>>(),
            "properties":properties}})
}

fn tools(state: &State) -> Value {
    let mut available = vec![tool("read_draft", "Read the current draft.", json!({}))];
    if state.stage == Stage::Review {
        available.push(tool("correct_example",
            "Replace one pending exercise row. Give a complete Spanish sentence with the exact target form, its grammatical subject, and its complete English translation. Blanking is automatic.",
            json!({"row":{"type":"integer","enum":state.pending_rows},
                "full":{"type":"string"},"subject":{"type":"string","enum":["yo","tú","él","ella","Ud","nosotros","Uds.","ellos","ellas"]},"english":{"type":"string"}})));
    } else {
        if !state.forms_approved {
            let mut tenses = table::FINITE.to_vec();
            tenses.extend(["gerund", "participle"]);
            if state.draft["kind"] == "pronominal" {
                tenses.push("pronominal_gerunds");
            }
            let mut subjects = table::SUBJECTS.to_vec();
            subjects.push("");
            available.push(tool("correct","Set one cell. Include the pronoun for pronominal finite forms. Use an empty subject only for gerund and participle.",
                json!({"tense":{"type":"string","enum":tenses},"subject":{"type":"string","enum":subjects},"spelling":{"type":"string"}})));
        }
        if !state.glosses_approved {
            let gloss = json!({"english":{"type":"string"}});
            available.push(tool(
                "add_gloss",
                "Add one English meaning, including register if needed.",
                gloss.clone(),
            ));
            available.push(tool(
                "remove_gloss",
                "Remove one exact English meaning.",
                gloss,
            ));
        }
    }
    json!({"tools":available})
}

fn call(path: &Path, session: &str, params: &Value) -> Result<Value> {
    let _lock = guard(path)?;
    let mut state: State = load(path)?;
    ensure!(
        state.session.as_deref() == Some(session) && state.stage != Stage::Approved,
        "editing session closed"
    );
    let name = params["name"].as_str().unwrap_or_default();
    ensure!(
        tools(&state)["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == name),
        "tool is unavailable for this stage or section"
    );
    let args = &params["arguments"];
    let arg = |k: &str| args[k].as_str().with_context(|| format!("missing {k}"));
    let draft = &mut state.draft;
    match name {
        "read_draft" => return Ok(draft.clone()),
        "correct_example" => {
            let row: usize = serde_json::from_value(args["row"].clone())?;
            ensure!(
                state.pending_rows.contains(&row) && (1..=5).contains(&row),
                "row is locked or out of range"
            );
            let replacement =
                json!({"subject":arg("subject")?,"full":arg("full")?,"english":arg("english")?});
            let checked = review::validate_row(&replacement, &state.context["forms"])?;
            draft["examples"][row - 1] = replacement;
            save(path, &state)?;
            return Ok(json!({"saved":true,"row":row,"checked":checked}));
        }
        "correct" => table::correct(draft, arg("tense")?, arg("subject")?, arg("spelling")?)?,
        action @ ("add_gloss" | "remove_gloss") => {
            let english = arg("english")?.trim();
            ensure!(
                !english.is_empty() && !english.contains(['\n', '\r']),
                "expected one gloss"
            );
            let glosses = draft["english"].as_array_mut().context("missing glosses")?;
            if action == "remove_gloss" {
                glosses.retain(|g| g != english);
            } else if !glosses.iter().any(|g| g == english) {
                glosses.push(json!(english));
            }
        }
        _ => bail!("unknown tool"),
    }
    save(path, &state)?;
    Ok(json!({"saved":true}))
}

pub fn serve(path: &Path, session: &str) -> Result<()> {
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let result = match request["method"].as_str() {
            Some("initialize") => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"verbgen","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") => tools(&load(path)?),
            Some("tools/call") => match call(path, session, &request["params"]) {
                Ok(data) => json!({"content":[{"type":"text","text":data.to_string()}]}),
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
            },
            _ => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":result})
        )?;
        stdout.flush()?;
    }
    Ok(())
}
