// Editorial annotations belong to the shared sentence. They never change its
// text, the linked dictionary entries, or a learner's review history.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ops::Range;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Edit {
    Save { replace: Option<i64>, issue: Issue },
    Remove { remove: i64 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    before: String,
    text: String,
    reason: String,
    #[serde(default)]
    correction: String,
}

pub fn list(db: &Connection, sentence: i64, source: &str) -> Result<Value> {
    let mut query = db.prepare_cached(
        "SELECT id,start_byte,end_byte,reason,correction,automatic FROM source_issues
         WHERE sentence=? ORDER BY start_byte",
    )?;
    let mut rows = query.query([sentence])?;
    let mut issues = Vec::new();
    while let Some(row) = rows.next()? {
        let start = row.get::<_, usize>(1)?;
        let end = row.get::<_, usize>(2)?;
        let Some(text) = source.get(start..end) else {
            anyhow::bail!("Invalid source range for sentence #{sentence}");
        };
        issues.push(json!({
            "id":row.get::<_,i64>(0)?, "before": &source[..start], "text":text,
            "reason":row.get::<_,String>(3)?, "correction":row.get::<_,String>(4)?,
            "automatic":row.get::<_,bool>(5)?
        }));
    }
    Ok(json!(issues))
}

pub fn overlaps(db: &Connection, sentence: i64, span: Range<usize>) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM source_issues WHERE sentence=? AND start_byte<? AND end_byte>?",
        )?
        .exists(params![sentence, span.end, span.start])?)
}

// Called inside a write transaction. Every replacement gets a fresh ID so
// stale editors cannot overwrite a teammate's correction.
pub fn edit(db: &Connection, sentence: i64, edit: Edit) -> Result<Value> {
    let source: String = db
        .query_row(
            "SELECT text FROM entries WHERE id=? AND kind='sentence'",
            [sentence],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| anyhow::anyhow!("Choose a sentence in Base."))?;
    let (replace, issue) = match edit {
        Edit::Save { replace, issue } => (replace, Some(issue)),
        Edit::Remove { remove } => (Some(remove), None),
    };
    if let Some(id) = replace {
        ensure!(
            db.execute(
                "DELETE FROM source_issues WHERE sentence=? AND id=?",
                [sentence, id]
            )? == 1,
            "This issue has changed. Reload the sentence."
        );
    }
    if let Some(issue) = issue {
        let start = issue.before.len();
        let end = start + issue.text.len();
        ensure!(
            !issue.text.trim().is_empty()
                && source.starts_with(&issue.before)
                && source.get(start..end) == Some(issue.text.as_str()),
            "Select the affected text in this sentence."
        );
        ensure!(!issue.reason.trim().is_empty(), "Describe the problem.");
        ensure!(
            !overlaps(db, sentence, start..end)?,
            "This overlaps a saved issue. Edit it on the sentence page in Base."
        );
        db.execute(
            "INSERT INTO source_issues(sentence,start_byte,end_byte,reason,correction) VALUES(?,?,?,?,?)",
            params![sentence,start,end,issue.reason.trim(),issue.correction.trim()],
        )?;
    }
    list(db, sentence, &source)
}

// Only an explicit source-error annotation with a unique verbatim anchor
// qualifies. Ordinary omissions and grammatical ellipsis are valid Spanish.
pub fn detected(
    db: &Connection,
    sentence: i64,
    source: &str,
    text: &str,
    reason: &str,
) -> Result<()> {
    let text = text.trim();
    let reason = reason.trim();
    if text.is_empty() || reason.is_empty() {
        return Ok(());
    }
    let Some(start) = source.find(text) else {
        return Ok(());
    };
    let end = start + text.len();
    if source.rfind(text) == Some(start) && !overlaps(db, sentence, start..end)? {
        db.execute(
            "INSERT INTO source_issues(sentence,start_byte,end_byte,reason,automatic) VALUES(?,?,?,?,1)",
            params![sentence,start,end,reason],
        )?;
    }
    Ok(())
}
