// American English prompts share the original Mexican Spanish entry IDs.
use crate::db::{self, normalize};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

fn link(db: &Connection, id: i64, english: &str) -> Result<()> {
    let text = english.trim();
    if text.is_empty() {
        return Ok(());
    }
    let key = normalize(text);
    db.prepare_cached(
        "INSERT INTO english_terms(text,normalized) VALUES(?,?)
        ON CONFLICT(normalized) DO NOTHING",
    )?
    .execute(params![text, key])?;
    db.prepare_cached(
        "INSERT OR IGNORE INTO translations(english_id,entry_id)
        SELECT id,? FROM english_terms WHERE normalized=?",
    )?
    .execute(params![id, key])?;
    Ok(())
}

fn index(db: &Connection, id: i64, kind: &str, meaning: &str, terms: &[String]) -> Result<()> {
    if !matches!(kind, "word" | "verb" | "expression" | "form" | "sentence") {
        return Ok(());
    }
    if !terms.is_empty() {
        for term in terms {
            link(db, id, term)?;
        }
    } else if kind == "sentence" {
        link(db, id, meaning)?;
    } else {
        // Keep multiword glosses intact and leave usage labels in the source definition.
        let mut depth = 0usize;
        let gloss = meaning
            .chars()
            .filter(|ch| match ch {
                '(' => {
                    depth += 1;
                    false
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    false
                }
                _ => depth == 0,
            })
            .collect::<String>();
        for term in gloss.split([',', ';']) {
            link(db, id, term)?;
        }
    }
    Ok(())
}

pub fn backfill(db: &Connection) -> Result<()> {
    let mut stmt =
        db.prepare("SELECT id,kind,meaning FROM entries WHERE meaning<>'' ORDER BY id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        index(
            db,
            row.get(0)?,
            &row.get::<_, String>(1)?,
            &row.get::<_, String>(2)?,
            &[],
        )?;
    }
    Ok(())
}

pub fn update(db: &Connection, id: i64, e: &db::Entry) -> Result<()> {
    if e.english.is_empty() && e.meaning.is_empty() {
        return Ok(());
    }
    // A repeated insertion may have supplied a different gloss. Only index the
    // stored definition unless the caller explicitly adds English alternatives.
    let (kind, meaning): (String, String) = db
        .prepare_cached("SELECT kind,meaning FROM entries WHERE id=?")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if e.english.is_empty()
        && (meaning != e.meaning
            || db
                .prepare_cached("SELECT 1 FROM translations WHERE entry_id=?")?
                .exists([id])?)
    {
        return Ok(());
    }
    index(db, id, &kind, &meaning, &e.english)
}

pub fn for_entry(db: &Connection, id: i64) -> Result<Value> {
    let mut stmt = db.prepare_cached(
        "SELECT t.id,t.text FROM english_terms t
        JOIN translations l ON t.id=l.english_id WHERE l.entry_id=? ORDER BY t.id",
    )?;
    let terms = stmt
        .query_map([id], |r| {
            Ok(json!({"id":r.get::<_,i64>(0)?,"text":r.get::<_,String>(1)?}))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(terms))
}

pub fn detail(db: &Connection, id: i64) -> Result<Value> {
    let text: String = db.query_row("SELECT text FROM english_terms WHERE id=?", [id], |r| {
        r.get(0)
    })?;
    let mut stmt = db.prepare_cached(
        "SELECT e.* FROM translations l JOIN entries e ON e.id=l.entry_id
        WHERE l.english_id=? ORDER BY e.normalized,e.id",
    )?;
    let entries = stmt
        .query_map([id], db::summary)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"id":id,"kind":"english","text":text,"translations":entries}))
}

pub fn search(db: &Connection, query: db::Search) -> Result<Value> {
    let q = normalize(query.q.as_deref().unwrap_or(""));
    let limit = query.limit.unwrap_or(40).clamp(1, 200);
    let offset = query.offset.unwrap_or(0);
    let min = query.min_value.unwrap_or_default();
    let forms = query.show_forms.unwrap_or(true);
    let instances = query.show_instances.unwrap_or(true);
    let binds = params![q, min, forms, instances, limit, offset];
    // Apply the score threshold to both prompts and individual translations.
    let filter = "FROM english_terms t JOIN translations l ON t.id=l.english_id
      JOIN entries e ON e.id=l.entry_id LEFT JOIN learning_values v ON v.id=e.id
      WHERE (?1='' OR t.normalized=?1) AND (?2=0 OR v.score>=?2)
        AND (?3 OR ?1<>'' OR (v.family IS NULL AND e.kind<>'form'))
        AND (?4 OR coalesce(v.class,'')='') AND (v.merged IS NULL OR ?3)";
    let total: i64 = db.query_row(
        &format!("SELECT count(DISTINCT t.id) {filter}"),
        &binds[..4],
        |r| r.get(0),
    )?;
    let mut page = db.prepare(&format!(
        "SELECT DISTINCT t.id,t.text,t.normalized {filter} ORDER BY t.normalized LIMIT ?5 OFFSET ?6"
    ))?;
    let mut links = db.prepare(&format!(
        "SELECT e.* {filter} AND t.id=?5 ORDER BY e.normalized,e.id"
    ))?;
    let mut items = vec![];
    let mut rows = page.query(binds)?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let translations = links
            .query_map(params![q, min, forms, instances, id], db::summary)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        items.push(json!({"id":id,"kind":"english","text":r.get::<_,String>(1)?,"translations":translations}));
    }
    Ok(json!({"items":items,"counts":{"english":total}}))
}

pub fn replace(db: &Connection, id: i64, meaning: &str) -> Result<()> {
    let kind: String = db.query_row("SELECT kind FROM entries WHERE id=?", [id], |r| r.get(0))?;
    db.execute("DELETE FROM translations WHERE entry_id=?", [id])?;
    index(db, id, &kind, meaning, &[])?;
    db.execute(
        "DELETE FROM english_terms WHERE NOT EXISTS(SELECT 1 FROM translations WHERE english_id=english_terms.id)
         AND NOT EXISTS(SELECT 1 FROM repaso_human_reviews WHERE prompt=english_terms.id)
         AND NOT EXISTS(SELECT 1 FROM repaso_model_reviews WHERE prompt=english_terms.id)",[]) ?;
    Ok(())
}
