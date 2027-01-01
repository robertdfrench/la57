// Keep document bodies out of the round and English answers out of the reader.
use super::{ApiError, Repaso, context, dispute, storage_error};
use crate::db::normalize;
use anyhow::Result;
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Serialize)]
pub(super) struct Document {
    pub(super) id: i64,
    title: String,
}

#[derive(Serialize)]
pub(super) struct DocumentProgress {
    #[serde(flatten)]
    document: Document,
    #[serde(flatten)]
    progress: context::Completion,
}

pub(super) async fn list(
    State(app): State<Repaso>,
) -> Result<Json<Vec<DocumentProgress>>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let history = app.history()?;
        app.library.read(|db| {
            let reviews = dispute::reviews(db)?;
            let mut stmt = db.prepare(
                "SELECT id,text FROM entries WHERE kind='document' ORDER BY normalized,id",
            )?;
            let mut docs = Vec::new();
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let id = row.get(0)?;
                docs.push(DocumentProgress {
                    document: Document {
                        id,
                        title: row.get(1)?,
                    },
                    progress: context::completion(db, id, &history, &reviews)?,
                });
            }
            Ok(docs)
        })
    })
    .await
    .map_err(|e| storage_error(e.into()))?
    .map(Json)
    .map_err(storage_error)
}

pub(super) fn documents(db: &Connection, sentence: i64) -> Result<Vec<Document>> {
    let mut stmt = db.prepare_cached(
        "SELECT DISTINCT d.id,d.text FROM links l JOIN entries d ON d.id=l.parent
         WHERE l.child=? AND l.role='part' AND d.kind='document' ORDER BY d.id DESC",
    )?;
    Ok(stmt
        .query_map([sentence], |r| {
            Ok(Document {
                id: r.get(0)?,
                title: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

#[derive(Deserialize)]
pub(super) struct Selection {
    sentence: i64,
    document: i64,
}

#[derive(Serialize)]
pub(super) struct Passage {
    before: String,
    text: String,
    after: String,
}

// A reused sentence can have different line breaks, casing or a final period.
// Match complete words and keep the document's original spelling and spacing.
fn locate(body: &str, sentence: &str) -> Option<Range<usize>> {
    let needle = normalize(sentence);
    let needle = needle.trim_end_matches('.');
    let count = sentence.split_whitespace().count();
    if needle.is_empty() {
        return None;
    }
    let mut offset = 0;
    let words: Vec<_> = body
        .split_inclusive(char::is_whitespace)
        .filter_map(|part| {
            let start = offset;
            offset += part.len();
            let word = part.trim_end();
            (!word.is_empty()).then_some(start..start + word.len())
        })
        .collect();
    let first = needle.split_whitespace().next()?;
    for group in words.windows(count) {
        let start = group[0].start;
        let end = group[count - 1].end;
        if normalize(&body[group[0].clone()]).trim_end_matches('.') == first.trim_end_matches('.')
            && normalize(&body[start..end]).trim_end_matches('.') == needle
        {
            return Some(start..end);
        }
    }
    // A sentence boundary need not have a space after it.
    body.find(sentence)
        .map(|start| start..start + sentence.len())
}

fn passage(db: &Connection, selection: Selection) -> Result<Option<Passage>> {
    let Some((mut body, sentence)) = db
        .query_row(
            "SELECT d.source,s.text FROM links l JOIN entries d ON d.id=l.parent
         JOIN entries s ON s.id=l.child WHERE l.parent=? AND l.child=? AND l.role='part'
         AND d.kind='document' AND s.kind='sentence'",
            [selection.document, selection.sentence],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    if body.trim().is_empty() {
        // Manually assembled documents may only have ordered constituent links.
        body = db
            .prepare(
                "SELECT text FROM links JOIN entries ON id=child
              WHERE parent=? AND role='part' AND kind='sentence' ORDER BY position",
            )?
            .query_map([selection.document], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .join(" ");
    }
    let span = locate(&body, &sentence).unwrap_or(0..0);
    let after = body.split_off(span.end);
    let text = body.split_off(span.start);
    Ok(Some(Passage {
        before: body,
        text,
        after,
    }))
}

pub(super) async fn read(
    State(app): State<Repaso>,
    Query(selection): Query<Selection>,
) -> Result<Json<Passage>, ApiError> {
    app.library
        .read(|db| passage(db, selection))
        .map_err(storage_error)?
        .map(Json)
        .ok_or((
            StatusCode::NOT_FOUND,
            "This sentence has no such source document.",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Entry};

    #[test]
    fn reader_preserves_text_and_only_returns_linked_sources() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let mut entry = Entry::new("sentence", "Me caes bien.");
        entry.meaning = "I like you".into();
        let sentence = db::add(&db, &entry)?;
        assert!(documents(&db, sentence)?.is_empty());
        let doc = Entry::new("document", "La fiesta");
        let body = "No me caes bienvenido.\n\n—¡Ah! ME caes\r\nbien. Luego me caes bien.";
        let document = db::ensure_entry(&db, &doc, body)?;
        let selection = || Selection { sentence, document };
        assert!(passage(&db, selection())?.is_none());
        db::link(&db, document, sentence, "part", 1)?;
        db::link(&db, document, sentence, "part", 2)?;
        let other = db::ensure_entry(&db, &doc, "Me caes bien")?;
        db::link(&db, other, sentence, "part", 0)?;
        let docs = documents(&db, sentence)?;
        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].id, other);
        let p = passage(&db, selection())?.unwrap();
        assert_eq!(p.text, "ME caes\r\nbien.");
        assert_eq!(format!("{}{}{}", p.before, p.text, p.after), body);
        assert!(!serde_json::to_string(&p)?.contains("I like you"));
        assert_eq!(
            passage(
                &db,
                Selection {
                    sentence,
                    document: other
                }
            )?
            .unwrap()
            .text,
            "Me caes bien"
        );
        Ok(())
    }
}
