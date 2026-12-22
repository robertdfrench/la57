use crate::{Stage, State, TABLE, check, jq, load, mcp, model, save, verify};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
use tempfile::NamedTempFile;

const INSTRUCTIONS: &str = include_str!("../review.md");

fn verdict_schema() -> Value {
    serde_json::from_str(include_str!("../review-schema.json")).unwrap()
}

fn verdict(value: &Value) -> Result<(bool, &str)> {
    let approved = value["approved"].as_bool().context("missing verdict")?;
    let reason = value["reason"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("missing reason")?;
    Ok((approved, reason))
}

// Only the current editor (table) or reviewer (examples) can change the draft.
// Close the session and recover every persisted change even if Codex failed.
fn with_tools(path: &Path, state: &mut State, prompt: &str, schema: &Value) -> Result<Value> {
    let token = NamedTempFile::new()?;
    let session = token.path().to_string_lossy().to_string();
    state.session = Some(session.clone());
    save(path, state)?;
    let review = state.stage == Stage::Review;
    let log = path.with_extension(if review { "review.log" } else { "edit.log" });
    let response = model::ask(&log, prompt, schema, review, Some((path, &session)));
    let _lock = mcp::guard(path)?;
    *state = load(path)?;
    state.session = None;
    save(path, state)?;
    response
}

pub fn table(verb: &str, path: &Path, state: &mut State, schema: &Value) -> Result<()> {
    let mut pending = Vec::new();
    if !state.forms_approved {
        pending.push("forms");
    }
    if !state.glosses_approved {
        pending.push("glosses");
    }
    if state.stage == Stage::Edit {
        let instructions = include_str!("../prompts/conjugations.md").replace("@VERB@", verb);
        let prompt = format!(
            "{instructions}\nPending sections: {pending:?}\nCandidate: {}\nPrevious issues to fix: {}",
            state.draft, state.feedback
        );
        let evidence = verify::problems(verb, &state.draft)?.join("\n");
        let prompt = format!(
            "{prompt}\nConsistency checks (resolve each conflict independently):\n{evidence}"
        );
        let response = with_tools(path, state, &prompt, &verdict_schema())?;
        let (ready, reason) = verdict(&response)?;
        if !ready {
            state.feedback = reason.to_owned();
            return Ok(());
        }
        state.stage = Stage::Review;
        save(path, state)?;
    }

    // Validate and assess the two sections independently in one model call.
    let mut issues = vec![];
    let mut properties = json!({});
    let mut candidate = json!({"infinitive":verb});
    for section in pending {
        let filter = if section == "forms" {
            r#"(.schema | del(.properties.english) | .required -= ["english"]) as $s
               | .draft | del(.english) | check($s; $s["$defs"]; "forms") | check_table($verb)"#
        } else {
            r#".schema as $s | .draft.english | check($s.properties.english; $s["$defs"]; "glosses")"#
        };
        match jq(
            verb,
            TABLE,
            filter,
            &json!({"schema":schema,"draft":state.draft}),
        ) {
            Ok(value) => {
                if section == "forms" {
                    let conflicts = verify::problems(verb, &state.draft)?;
                    if !conflicts.is_empty() {
                        issues.extend(conflicts);
                        continue;
                    }
                }
                candidate[section] = value;
                properties[section] = verdict_schema();
            }
            Err(err) => issues.push(format!("{section}: {err}")),
        }
    }
    let sections: Vec<_> = properties.as_object().unwrap().keys().collect();
    if !sections.is_empty() {
        let review_schema = json!({"type":"object","properties":properties,"additionalProperties":false,"required":sections});
        let instructions =
            include_str!("../prompts/review-conjugations.md").replace("@VERB@", verb);
        let prompt = format!("{INSTRUCTIONS}\n{instructions}\nCandidate: {candidate}");
        let response = model::ask(
            &path.with_extension("review.log"),
            &prompt,
            &review_schema,
            true,
            None,
        )?;
        for section in sections {
            let (approved, reason) = verdict(&response[section])?;
            if !approved {
                issues.push(format!("{section}: {reason}"));
            } else if section == "forms" {
                state.forms_approved = true;
            } else {
                state.glosses_approved = true;
            }
        }
    }
    if state.forms_approved && state.glosses_approved {
        state.draft = check(verb, TABLE, schema, state)?;
        state.stage = Stage::Approved;
        state.feedback = "Forms and glosses independently approved".into();
    } else {
        state.stage = Stage::Edit;
        state.feedback = issues.join("\n");
    }
    Ok(())
}

// A rejected row may coexist with other invalid rows. Validate the proposed
// replacement in isolation using the same subject aliases and blanking rules.
pub fn validate_row(row: &Value, forms: &Value) -> Result<Value> {
    jq(
        "",
        "examples",
        r#"
        (.schema | part_schema($verb; $part; $extension[0])) as $s
        | .forms as $forms | .row | check($s["$defs"].example; $s["$defs"]; "example")
        | {examples:[.]} | blank_examples($forms) | .[0]"#,
        &json!({"schema":serde_json::from_str::<Value>(include_str!("../schema.json"))?,
            "forms":forms,"row":row}),
    )
}

pub fn examples(
    verb: &str,
    part: &str,
    path: &Path,
    state: &mut State,
    schema: &Value,
) -> Result<()> {
    let instructions = |template: &str| template.replace("@VERB@", verb).replace("@PART@", part);
    // Older rejected checkpoints already have a usable group. Send it straight
    // to row review instead of regenerating the five translations.
    if state.draft.is_null() {
        let template = instructions(include_str!("../prompts/examples.md"));
        let prompt = format!(
            "{template}\nContext: {}\nPrevious issues: {}",
            state.context, state.feedback
        );
        state.draft = model::ask(
            &path.with_extension("edit.log"),
            &prompt,
            schema,
            false,
            None,
        )?;
    }
    if !state.draft["examples"]
        .as_array()
        .is_some_and(|rows| rows.len() == 5)
    {
        state.draft = Value::Null;
        state.stage = Stage::Edit;
        state.feedback = "Supply exactly five exercise rows".into();
        return Ok(());
    }
    state.stage = Stage::Review;
    save(path, state)?;
    let before = state.draft.clone();
    let checked = check(verb, part, schema, state);
    let validation = checked
        .as_ref()
        .err()
        .map(ToString::to_string)
        .unwrap_or_default();
    let candidate = checked.as_ref().unwrap_or(&before["examples"]);
    let template = instructions(include_str!("../prompts/review-examples.md"));
    let prompt = format!(
        "{INSTRUCTIONS}\n{template}\nContext: {}\nCandidate: {candidate}\nPending rows: {:?}\nValidation issues: {validation}\nPrevious issues: {}",
        state.context, state.pending_rows, state.feedback
    );
    let mut review_schema = verdict_schema();
    review_schema["properties"]["rows"] =
        json!({"type":"array","items":{"type":"integer","enum":state.pending_rows}});
    review_schema["required"]
        .as_array_mut()
        .unwrap()
        .push(json!("rows"));
    let response = with_tools(path, state, &prompt, &review_schema)?;
    let (approved, reason) = verdict(&response)?;
    let mut pending: BTreeSet<usize> = serde_json::from_value(response["rows"].clone())?;
    ensure!(
        pending.is_subset(&state.pending_rows),
        "review referenced a locked or invalid row"
    );
    if !approved && pending.is_empty() {
        pending.clone_from(&state.pending_rows);
    }
    // A reviewer cannot approve its own edits. Unchanged rows that passed
    // this review are locked even across a restart.
    for &row in &state.pending_rows {
        if state.draft["examples"][row - 1] != before["examples"][row - 1] {
            pending.insert(row);
        }
    }
    match check(verb, part, schema, state) {
        Ok(candidate) if pending.is_empty() && approved => {
            state.draft = candidate;
            state.stage = Stage::Approved;
            state.feedback = reason.to_owned();
        }
        Ok(_) => state.feedback = format!("Review rows {pending:?}. {reason}"),
        Err(err) => {
            for &row in &state.pending_rows {
                if validate_row(&state.draft["examples"][row - 1], &state.context["forms"]).is_err()
                {
                    pending.insert(row);
                }
            }
            ensure!(!pending.is_empty(), "invalid exercise group: {err}");
            state.feedback = format!("{err}. {reason}");
        }
    }
    state.pending_rows = pending;
    Ok(())
}
