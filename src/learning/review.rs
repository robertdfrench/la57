use super::{forms, numbers, pos};
use crate::{db, english};
use anyhow::{Context, Result, ensure};
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub id: i64,
    /// The current learning.revision from get_entry.
    pub revision: i64,
    pub reviewer: Option<String>,
    pub notes: Option<String>,
    pub meaning: Option<String>,
    /// Expressions accept only nonobvious (0 literal, 100 opaque). Grammar accepts all five ratings. Omit to retain. Empty object restores automatic values.
    pub overrides: Option<BTreeMap<String, u8>>,
    /// Word headword ID. Zero separates the sense, -1 restores esMorph.
    pub canonical: Option<i64>,
    /// Non-destructive duplicate redirect to a same-kind headword. Zero undoes it.
    pub merge_into: Option<i64>,
    /// A reusable expression pattern. Empty restores automatic suggestions.
    pub pattern: Option<String>,
}

fn snapshot(db: &Connection, id: i64) -> Result<Value> {
    Ok(db.query_row(
        "SELECT revision, notes, overrides, canonical, merged, pattern, meaning
         FROM learning JOIN entries USING(id) WHERE id=?", [id], |r| Ok(json!({
            "revision":r.get::<_,i64>(0)?, "notes":r.get::<_,String>(1)?,
            "overrides":serde_json::from_str::<Value>(&r.get::<_,String>(2)?).unwrap_or_default(),
            "canonical":r.get::<_,Option<i64>>(3)?, "merged":r.get::<_,Option<i64>>(4)?,
            "pattern":r.get::<_,Option<String>>(5)?, "meaning":r.get::<_,String>(6)?
        })))?)
}

pub fn edit(db: &Connection, change: Review) -> Result<Value> {
    let id = change.id;
    let before = snapshot(db, id).context("Review the headword or a learning entry")?;
    ensure!(
        before["revision"] == change.revision,
        "This entry changed. Reload before saving."
    );
    let kind: String = db.query_row("SELECT kind FROM entries WHERE id=?", [id], |r| r.get(0))?;
    let mut after = before.clone();
    if let Some(notes) = change.notes {
        after["notes"] = json!(notes.trim());
    }
    if let Some(ratings) = change.overrides {
        ensure!(
            matches!(kind.as_str(), "expression" | "grammar") || ratings.is_empty(),
            "Learning ratings apply only to expressions and grammar"
        );
        for (k, v) in &ratings {
            ensure!(
                (k == "nonobvious"
                    || (kind == "grammar"
                        && matches!(k.as_str(), "reuse" | "production" | "frequency" | "grammar")))
                    && *v <= 100,
                "Invalid dimension or rating"
            );
        }
        after["overrides"] = json!(ratings);
    }
    if let Some(p) = change.pattern {
        ensure!(
            kind == "expression" && p.len() <= 300,
            "Patterns require an expression and up to 300 bytes"
        );
        after["pattern"] = if p.trim().is_empty() {
            Value::Null
        } else {
            json!(p.trim())
        };
    }
    for (field, target) in [
        ("canonical", change.canonical),
        ("merged", change.merge_into),
    ] {
        let Some(target) = target else { continue };
        if field == "canonical" {
            ensure!(
                kind == "word" && target >= -1,
                "Only words can be assigned a headword"
            )
        } else {
            ensure!(target >= 0, "Invalid merge target")
        }
        if target > 0 {
            ensure!(id!=target && db.prepare("SELECT 1 FROM learning JOIN entries USING(id) WHERE id=? AND kind=? AND family IS NULL")?.exists(params![target,kind])?,"Choose a distinct, independent entry of the same type");
            ensure!(
                !db.prepare("SELECT 1 FROM learning WHERE family=?")?
                    .exists([id])?,
                "Reassign dependent forms or aliases first"
            );
            ensure!(!db.prepare("WITH RECURSIVE sub(i) AS (SELECT ?1 UNION SELECT child FROM links JOIN sub ON parent=i) SELECT 1 FROM sub WHERE i=?2")?.exists([target,id])?,"The requested headword depends on this entry");
        }
        after[field] = if target < 0 || (target == 0 && field == "merged") {
            Value::Null
        } else {
            json!(target)
        };
    }
    if let Some(meaning) = change.meaning {
        let meaning = meaning.trim();
        ensure!(!meaning.is_empty(), "Enter a nonempty meaning");
        if meaning != before["meaning"] {
            db.execute(
                "UPDATE entries SET meaning=? WHERE id=?",
                params![meaning, id],
            )?;
            english::replace(db, id, meaning)?;
        }
    }
    db.execute("UPDATE learning SET notes=?,overrides=?,canonical=?,merged=?,pattern=?,revision=revision+1 WHERE id=?",
        params![after["notes"].as_str(),after["overrides"].to_string(),after["canonical"].as_i64(),after["merged"].as_i64(),after["pattern"].as_str(),id])?;
    let reviewer = change.reviewer.as_deref().unwrap_or("").trim();
    db.execute(
        "INSERT INTO reviews(entry,reviewer,previous,current) VALUES(?,?,?,?)",
        params![
            id,
            reviewer,
            before.to_string(),
            snapshot(db, id)?.to_string()
        ],
    )?;
    if change.canonical.is_some() || change.merge_into.is_some() {
        super::stats::rebuild(db)?;
    }
    db::detail(db, id)
}

pub fn describe(db: &Connection, id: i64, item: &mut Value) -> Result<()> {
    let statistics = db.query_row(
        "SELECT occurrences,sentences,documents,expressions,constituents,words FROM corpus WHERE id=?",
        [id], |r|Ok([r.get::<_,i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?])
    ).optional()?.unwrap_or_default();
    let [
        occurrences,
        sentences,
        documents,
        expressions,
        constituents,
        words,
    ] = statistics;
    item["statistics"] = json!({
        "occurrences":occurrences, "sentences":sentences, "documents":documents,
        "expressions":expressions, "constituents":constituents,"words":words,
        "per_million":if words==0{0.0}else{occurrences as f64*1e6/words as f64}
    });
    let Some(mut info)=db.query_row(
        "SELECT l.class,l.family,l.construction,l.local,l.machine,v.ratings,v.score,l.inferred,v.included
         FROM learning l JOIN learning_values v USING(id) WHERE l.id=?",
        [id],|r|{
            let parsed=|i|r.get::<_,Option<String>>(i).map(|s|s.and_then(|x|serde_json::from_str::<Value>(&x).ok()));
            Ok(json!({
                "class":r.get::<_,String>(0)?, "family":r.get::<_,Option<i64>>(1)?,
                "construction":r.get::<_,String>(2)?, "local":parsed(3)?, "machine":parsed(4)?,
                "ratings":parsed(5)?, "score":r.get::<_,Option<i64>>(6)?, "inferred":r.get::<_,Option<i64>>(7)?, "included":r.get::<_,bool>(8)?
            }))
        }
    ).optional()? else{return Ok(())};
    info.as_object_mut()
        .unwrap()
        .extend(snapshot(db, id)?.as_object().unwrap().clone());
    let word = db::normalize(item["text"].as_str().unwrap_or_default());
    if info["class"] != "" {
        info["components"] = json!(numbers::decomposition(&word));
    }
    if let Some(root) = info["family"].as_i64() {
        info["headword"] = db.query_row("SELECT * FROM entries WHERE id=?", [root], db::summary)?;
    } else if item["kind"] == "word"
        && (pos(item["label"].as_str().unwrap_or("")).is_some()
            || db
                .prepare("SELECT 1 FROM learning WHERE family=?")?
                .exists([id])?)
    {
        item["inflections"] = json!(forms(db, id, &word, item["label"].as_str().unwrap_or(""))?);
    }
    let mut history = db.prepare(
        "SELECT reviewer,changed,previous,current FROM reviews WHERE entry=? ORDER BY id DESC",
    )?;
    info["history"] = Value::Array(
        history
            .query_map([id], |r| {
                Ok(
                    json!({"reviewer":r.get::<_,String>(0)?,"changed":r.get::<_,String>(1)?,
        "previous":serde_json::from_str::<Value>(&r.get::<_,String>(2)?).unwrap_or_default(),
        "current":serde_json::from_str::<Value>(&r.get::<_,String>(3)?).unwrap_or_default()}),
                )
            })?
            .collect::<rusqlite::Result<_>>()?,
    );
    let mut assessments = db.prepare(
        "SELECT task,state,model,version,answer,error FROM assessments
         WHERE entry=? AND input=json_array(?,?) ORDER BY updated DESC",
    )?;
    let args = params![
        id,
        item["text"].as_str(),
        item["meaning"].as_str().unwrap_or_default()
    ];
    info["assessments"] = Value::Array(
        assessments
            .query_map(args, |r| {
                let answer = r
                    .get::<_, Option<String>>(4)?
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok());
                Ok(json!({
                    "task":r.get::<_,String>(0)?, "state":r.get::<_,String>(1)?,
                    "model":r.get::<_,Option<String>>(2)?, "version":r.get::<_,String>(3)?,
                    "answer":answer, "error":r.get::<_,Option<String>>(5)?
                }))
            })?
            .collect::<rusqlite::Result<_>>()?,
    );
    if item["kind"] == "expression"
        && let Some(pattern) = info["pattern"]
            .as_str()
            .or(info["construction"].as_str())
            .filter(|s| !s.is_empty())
    {
        let mut examples = db.prepare(
            "SELECT e.* FROM entries e JOIN learning l USING(id)
             WHERE e.id<>? AND e.kind='expression' AND coalesce(l.pattern,l.construction)=?
             AND l.family IS NULL ORDER BY e.id",
        )?;
        item["examples"] = Value::Array(
            examples
                .query_map(params![id, pattern], db::summary)?
                .collect::<rusqlite::Result<_>>()?,
        );
    }
    if !info["canonical"].is_null()
        && let Some(children) = item["children"].as_array_mut()
    {
        children.retain(|x| x["role"] != "base");
        if info["canonical"].as_i64().is_some_and(|n| n > 0) && info["merged"].is_null() {
            let mut base = info["headword"].clone();
            base["role"] = json!("base");
            children.push(base);
        }
    }
    item["learning"] = info;
    Ok(())
}

pub fn prerequisites(db: &Connection, id: i64) -> Result<Value> {
    let mut stmt=db.prepare("WITH RECURSIVE down(i) AS (SELECT ?1 UNION SELECT child FROM links JOIN down ON parent=i WHERE role!='base' OR NOT EXISTS(SELECT 1 FROM learning WHERE id=parent AND canonical IS NOT NULL) UNION SELECT family FROM learning JOIN down ON id=i WHERE family IS NOT NULL)
    SELECT e.* FROM down JOIN entries e ON e.id=i WHERE i<>?1 ORDER BY e.id")?;
    let items = stmt
        .query_map([id], db::summary)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"id":id,"items":items}))
}
