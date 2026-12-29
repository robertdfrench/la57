//! Read-only inspection and explicit, transactional application of a reviewed plan.
use crate::{Store, codex, db, dictionary::Dictionary, import, trace};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    id: i64,
    kind: String,
    text: String,
    sense: String,
    label: String,
    meaning: String,
    source: String,
    #[serde(default)]
    context: Vec<String>,
    #[serde(default)]
    candidates: Vec<String>,
}

fn pos(label: &str, kind: &str) -> &'static str {
    match (kind, label) {
        ("verb", _) => "VERB",
        ("expression", _) => "PHRASE",
        (_, "Noun") => "NOUN",
        (_, "Adjective") => "ADJ",
        (_, "Adverb") => "ADV",
        (_, "Interjection") => "INTJ",
        _ => "",
    }
}

fn exact_pos(word: &str) -> Result<BTreeSet<String>> {
    let d = import::dictionary()?;
    Ok(d.analyze(word)
        .iter()
        .filter(|a| a.source == esmorph::Source::Dictionary && a.word == word)
        .filter_map(|a| d.ud_tag(a.ud))
        .map(|tag| tag.pos().to_owned())
        .collect())
}

// Generated forms have no contextual translation until a source uses them.
const MISSING: &str = "SELECT id,kind,text,sense,label,normalized FROM entries e
    WHERE trim(meaning)='' AND kind!='document' AND
    (kind!='form' OR EXISTS(SELECT 1 FROM links WHERE child=e.id AND role='part'))
    ORDER BY id";

fn plan(db: &Connection, dictionary: Option<&Dictionary>) -> Result<Vec<Proposal>> {
    let mut stmt = db.prepare(MISSING)?;
    let mut rows = stmt.query([])?;
    let mut evidence = db.prepare(
        "SELECT p.text,p.meaning,p.note FROM links l JOIN entries p ON p.id=l.parent
        WHERE l.child=? AND l.role='base' AND p.meaning<>'' ORDER BY p.id LIMIT 3",
    )?;
    let mut examples = db.prepare(
        "WITH RECURSIVE up(id) AS (SELECT ?1 UNION
        SELECT parent FROM links JOIN up ON child=up.id WHERE role IN ('part','base'))
        SELECT text FROM entries JOIN up USING(id) WHERE kind='sentence' ORDER BY id LIMIT 1",
    )?;
    let mut result = Vec::new();
    while let Some(r) = rows.next()? {
        let id = r.get(0)?;
        let kind: String = r.get(1)?;
        let label: String = r.get(4)?;
        let sense: String = r.get(3)?;
        let word: String = r.get(5)?;
        let tag = pos(&label, &kind);
        let mut context = evidence
            .query_map([id], |r| {
                Ok(format!(
                    "{} = {} {}",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut hit = if let Some(dict) = dictionary {
            dict.lookup(&word, tag)?
        } else {
            Default::default()
        };
        let tags = exact_pos(&word)?;
        // Definitions for specific senses and inflected expressions require
        // review. Never infer a form translation from an infinitive alone.
        let conflicts = context.iter().any(|v| note_conflict(&label, v));
        let direct = matches!(kind.as_str(), "word" | "verb")
            && sense.is_empty()
            && !conflicts
            && (tags.is_empty() || tags.contains(tag) || tag == "VERB" && tags.contains("AUX"));
        let (source, meaning) = if direct && let Some(gloss) = hit.automatic.take() {
            ("dictionary", gloss)
        } else {
            if context.is_empty()
                && let Some(sentence) = examples.query([id])?.next()?
            {
                context.push(sentence.get(0)?);
            }
            ("unresolved", String::new())
        };
        result.push(Proposal {
            id,
            kind,
            text: r.get(2)?,
            sense,
            label,
            meaning,
            source: source.into(),
            context,
            candidates: hit.choices,
        });
    }
    Ok(result)
}

fn note_conflict(label: &str, note: &str) -> bool {
    let note = note.to_lowercase();
    match label {
        "Noun" => note.contains(" adjective") || note.starts_with("adjective"),
        "Adjective" => {
            note.contains("as a noun") || note.contains("weather noun") || note.starts_with("noun")
        }
        _ => false,
    }
}

fn inspect(db: &Connection) -> Result<Value> {
    let dictionary = Dictionary::configured()?;
    let proposals = plan(db, dictionary.as_ref())?;
    let mut findings: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
    let mut check = |name, condition: &str| -> Result<()> {
        let mut stmt = db.prepare(&format!(
            "SELECT id,kind,text,label FROM entries e WHERE {condition} ORDER BY id"
        ))?;
        let items = stmt
            .query_map([], |row| {
                Ok(
                    json!({"id":row.get::<_,i64>(0)?,"kind":row.get::<_,String>(1)?,
            "text":row.get::<_,String>(2)?,"label":row.get::<_,String>(3)?}),
                )
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        findings.insert(name, items);
        Ok(())
    };
    check(
        "isolated",
        "NOT EXISTS(SELECT 1 FROM links WHERE parent=e.id) AND NOT EXISTS(SELECT 1 FROM links WHERE child=e.id)",
    )?;
    check(
        "missing_parts",
        "kind IN ('sentence','document') AND NOT EXISTS(SELECT 1 FROM links WHERE parent=e.id AND role='part')",
    )?;
    check(
        "broken_form",
        "kind='form' AND NOT EXISTS(SELECT 1 FROM conjugations c JOIN entries v ON v.id=c.verb
        JOIN links l ON l.parent=e.id AND l.child=v.id AND l.role='base'
        WHERE c.form=e.id AND v.normalized=e.sense)",
    )?;
    check(
        "missing_slots",
        "kind='verb' AND (SELECT count(*) FROM conjugations WHERE verb=e.id)<>55",
    )?;
    check(
        "missing_reverse",
        "kind IN ('word','verb','form','sentence','expression') AND trim(meaning)<>'' AND NOT EXISTS(SELECT 1 FROM translations WHERE entry_id=e.id)",
    )?;
    check(
        "unconfirmed_forms",
        "id IN (SELECT form FROM conjugations JOIN conjugation_review USING(verb,tense,person))",
    )?;
    check("unverified", "label='Unverified word'")?;
    check(
        "ambiguous",
        "kind IN ('word','form') AND EXISTS(SELECT 1 FROM entries o WHERE o.kind=e.kind AND o.normalized=e.normalized AND o.id<>e.id)",
    )?;
    let mut stmt =
        db.prepare("SELECT id,normalized,label,note FROM entries WHERE kind='word' ORDER BY id")?;
    let mut rows = stmt.query([])?;
    let mut suspect = Vec::new();
    while let Some(r) = rows.next()? {
        let label: String = r.get(2)?;
        let tag = pos(&label, "word");
        if tag.is_empty() {
            continue;
        }
        let word: String = r.get(1)?;
        let tags = exact_pos(&word)?;
        if (!tags.is_empty() && !tags.contains(tag))
            || note_conflict(&label, r.get_ref(3)?.as_str()?)
        {
            suspect
                .push(json!({"id":r.get::<_,i64>(0)?,"text":word,"label":label,"attested":tags}));
        }
    }
    findings.insert("possible_pos_conflicts", suspect);
    // Match the direct components so a missing middle word is visible even
    // when both ends of an expression already have links.
    let mut stmt = db.prepare(
        "SELECT e.id,e.normalized,coalesce(group_concat(c.normalized,' ' ORDER BY l.position),'')
        FROM entries e LEFT JOIN links l ON l.parent=e.id AND l.role='part'
        LEFT JOIN entries c ON c.id=l.child WHERE e.kind='expression' GROUP BY e.id",
    )?;
    let mut rows = stmt.query([])?;
    let mut incomplete = Vec::new();
    let mut overlapping = Vec::new();
    let mut resolved = Vec::new();
    while let Some(r) = rows.next()? {
        let text: String = r.get(1)?;
        let parts: String = r.get(2)?;
        if parts != text || !parts.contains(' ') {
            let item = json!({"id":r.get::<_,i64>(0)?,"text":text,"parts":parts});
            if db::detail(db, r.get(0)?)?["resolved_overlap"] == true {
                resolved.push(item);
            } else if parts
                .strip_prefix(&text)
                .is_some_and(|rest| rest.starts_with(' '))
            {
                overlapping.push(item);
            } else {
                incomplete.push(item);
            }
        }
    }
    findings.insert("incomplete_expressions", incomplete);
    findings.insert("overlapping_expressions", overlapping);
    findings.insert("resolved_overlaps", resolved);
    let mut stmt=db.prepare("SELECT e.id,e.text,g.id,g.text FROM entries e JOIN grammar_aliases a ON e.normalized=a.alias
        JOIN entries g ON g.id=a.entry_id WHERE e.kind='grammar' AND e.sense='' AND g.id<>e.id ORDER BY e.id")?;
    findings.insert(
        "grammar_aliases",
        stmt.query_map([], |r| {
            Ok(json!({"id":r.get::<_,i64>(0)?,"text":r.get::<_,String>(1)?,
        "canonical_id":r.get::<_,i64>(2)?,"canonical":r.get::<_,String>(3)?}))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    let counts = findings
        .iter()
        .map(|(k, v)| (*k, v.len()))
        .collect::<BTreeMap<_, _>>();
    let unused:i64=db.query_row("SELECT count(*) FROM entries e WHERE kind='form' AND trim(meaning)='' AND NOT EXISTS(SELECT 1 FROM links WHERE child=e.id AND role='part')",[],|r|r.get(0))?;
    let broken: i64 = db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
        r.get(0)
    })?;
    Ok(
        json!({"counts":counts,"missing_meanings":proposals.len(),"unused_forms_without_gloss":unused,
        "foreign_key_errors":broken,"dictionary":dictionary.is_some(),"findings":findings,"proposals":proposals}),
    )
}

fn suggestions(output: &str, expected: usize) -> Result<BTreeMap<i64, String>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Definition {
        id: i64,
        meaning: String,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Suggestions {
        definitions: Vec<Definition>,
    }
    let rows: Suggestions = serde_json::from_str(output)?;
    ensure!(rows.definitions.len() == expected, "Wrong answer count");
    let mut answers = BTreeMap::new();
    for row in rows.definitions {
        ensure!(
            answers.insert(row.id, row.meaning).is_none(),
            "Duplicate ID"
        );
    }
    Ok(answers)
}

async fn suggest(path: &str, report: &mut Value) -> Result<()> {
    let mut items: Vec<Proposal> = serde_json::from_value(report["proposals"].take())?;
    let mut missing = items
        .iter_mut()
        .filter(|p| {
            p.meaning.is_empty()
                && matches!(p.kind.as_str(), "word" | "verb" | "form" | "expression")
        })
        .collect::<Vec<_>>();
    for (index, group) in missing.chunks_mut(80).enumerate() {
        let input = group
            .iter()
            .map(|p| {
                json!([
                    p.id,
                    p.text,
                    p.kind,
                    p.label,
                    p.sense,
                    p.context,
                    p.candidates
                ])
            })
            .collect::<Vec<_>>();
        let spec = serde_json::from_str(include_str!("../functions/audit.schema.json"))?;
        let prompt = format!(
            "{}Input: {}",
            include_str!("../functions/audit.prompt.txt"),
            json!(input)
        );
        let batch = trace::Batch::new(0, index + 1, 0).stage(" · audit suggestions");
        let output =
            codex::execute(path, &[], &batch, Some("gpt-6-luna"), spec, prompt, false).await?;
        let answers = suggestions(&output, group.len())?;
        for p in group {
            let gloss = answers.get(&p.id).context("Missing ID")?.trim();
            if !gloss.is_empty() {
                p.meaning = gloss.into();
                p.source = "luna".into();
            }
        }
    }
    report["proposals"] = json!(items);
    Ok(())
}

// Explicit corrections are supplied by the reviewer only. Model responses
// can populate glosses but cannot change labels or select entries to rename.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    id: i64,
    text: String,
    label: String,
    new_label: String,
    lemma: Option<String>,
}

fn apply(
    db: &Connection,
    mut proposals: Vec<Proposal>,
    corrections: Vec<Correction>,
) -> Result<Value> {
    let mut corrected = 0;
    for c in corrections {
        ensure!(
            matches!(c.new_label.as_str(), "Noun" | "Adjective"),
            "Unsupported label"
        );
        let name = c.lemma.as_ref().unwrap_or(&c.text);
        let key = db::normalize(name);
        let (text, label, meaning): (String, String, String) = db.query_row(
            "SELECT text,label,meaning FROM entries WHERE id=? AND kind='word' AND sense=''",
            [c.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if text != *name || label != c.new_label {
            ensure!(
                text == c.text && label == c.label,
                "Stale correction for {}",
                c.id
            );
            if c.lemma.is_some() {
                ensure!(
                    meaning.is_empty()
                        && !key.is_empty()
                        && !key.contains(' ')
                        && !db::excluded_pronoun(&key)
                        && db.query_row(
                            "SELECT count(*)=1 AND min(role='base') FROM links WHERE child=?",
                            [c.id],
                            |r| r.get::<_, bool>(0)
                        )?
                        && !db
                            .prepare("SELECT 1 FROM links WHERE parent=?")?
                            .exists([c.id])?
                        && !db
                            .prepare("SELECT 1 FROM translations WHERE entry_id=?")?
                            .exists([c.id])?,
                    "Only an empty, single-use inferred lemma can be corrected"
                );
            }
            db.execute(
                "UPDATE entries SET text=?,normalized=?,label=? WHERE id=?",
                params![name, key, c.new_label, c.id],
            )?;
            corrected += 1;
        }
        if let Some(p) = proposals.iter_mut().find(|p| p.id == c.id) {
            ensure!(
                p.text == c.text && p.label == c.label && p.source == "reviewed",
                "Review the corrected meaning for {}",
                c.id
            );
            p.text = name.clone();
            p.label = c.new_label;
        }
    }
    let mut changed = 0;
    let mut seen = BTreeSet::new();
    for p in proposals {
        let meaning = p.meaning.trim();
        if meaning.is_empty() {
            continue;
        }
        ensure!(seen.insert(p.id), "Repeated entry {}", p.id);
        ensure!(
            matches!(
                p.kind.as_str(),
                "word" | "verb" | "form" | "expression" | "sentence" | "grammar"
            ),
            "Unexpected kind"
        );
        ensure!(
            matches!(p.source.as_str(), "dictionary" | "luna" | "reviewed"),
            "Unexpected source"
        );
        let current:String=db.query_row("SELECT meaning FROM entries WHERE id=? AND kind=? AND text=? AND sense=? AND label=?",
            params![p.id,p.kind,p.text,p.sense,p.label],|row|row.get(0)).with_context(||format!("Stale proposal for entry {}",p.id))?;
        if current == meaning {
            continue;
        }
        ensure!(
            current.trim().is_empty(),
            "Entry {} already has a different meaning",
            p.id
        );
        if !current.is_empty() {
            db.execute("UPDATE entries SET meaning='' WHERE id=?", [p.id])?;
        }
        let mut entry = db::Entry::existing(p.id);
        entry.meaning = meaning.into();
        entry.wiktionary = p.source == "dictionary";
        db::add(db, &entry)?;
        changed += 1;
    }
    crate::learning::refresh(db)?;
    Ok(json!({"filled":changed,"corrected":corrected}))
}

pub async fn run(store: Store, mode: &str, args: Vec<String>) -> Result<()> {
    let output = match (mode, args.as_slice()) {
        ("audit", []) => store.read(inspect)?,
        ("audit", [flag]) if flag == "--luna" => {
            let mut report = store.read(inspect)?;
            suggest(&store.0, &mut report).await?;
            report
        }
        ("repair", [file]) => {
            let mut report: Value = serde_json::from_slice(&std::fs::read(file)?)?;
            let proposals = serde_json::from_value(report["proposals"].take())?;
            let corrections = if let Some(list) = report.get_mut("corrections") {
                serde_json::from_value(list.take())?
            } else {
                vec![]
            };
            store.write(|db| apply(db, proposals, corrections))?
        }
        _ => anyhow::bail!("Use base audit [--luna] or base repair <reviewed-report.json>"),
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn audit_answers_allow_uncertainty_and_reject_duplicate_ids() {
        let input = r#"{"definitions":[{"id":9,"meaning":""},{"id":2,"meaning":"to eat"}]}"#;
        let answers = super::suggestions(input, 2).unwrap();
        assert_eq!(answers[&2], "to eat");
        assert_eq!(answers[&9], "");
        assert!(super::suggestions(input, 1).is_err());
        assert!(super::suggestions(&input.replace('9', "2"), 2).is_err());
    }

    use super::*;

    fn fixture() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join("audit.sqlite")
            .to_string_lossy()
            .into_owned();
        db::init(&path).unwrap();
        (dir, Store(path))
    }

    #[test]
    fn inspection_excludes_unused_forms_and_identifies_a_missing_component() {
        let (_dir, store) = fixture();
        store
            .insert(&[
                db::Entry::new("verb", "saludar"),
                db::Entry::new("word", "saludo"),
                db::Entry {
                    parts: vec![db::Entry::new("word", "de"), db::Entry::new("word", "en")],
                    ..db::Entry::new("expression", "de vez en cuando")
                },
            ])
            .unwrap();
        let report = store.read(inspect).unwrap();
        assert!(report["unused_forms_without_gloss"].as_u64().unwrap() > 40);
        assert!(
            report["proposals"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["kind"] != "form")
        );
        assert_eq!(
            report["findings"]["incomplete_expressions"][0]["parts"],
            "de en"
        );
        assert!(
            report["findings"]["isolated"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["text"] == "saludo")
        );
        assert_eq!(store.read(inspect).unwrap(), report);
    }

    #[test]
    fn stale_batch_rolls_back_and_reviewed_repair_indexes_once() {
        let (_dir, store) = fixture();
        store
            .insert(&[
                db::Entry::new("word", "almendra"),
                db::Entry::new("word", "aguacate"),
            ])
            .unwrap();
        let mut report = store.read(inspect).unwrap();
        let mut selected = report["proposals"]
            .as_array_mut()
            .unwrap()
            .iter()
            .filter(|r| r["text"] == "almendra" || r["text"] == "aguacate")
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 2);
        for p in &mut selected {
            p["meaning"] = if p["text"] == "almendra" {
                json!("almond")
            } else {
                json!("avocado")
            };
            p["source"] = json!("reviewed");
        }
        let mut changed = selected.clone();
        changed[1]["text"] = json!("otro");
        let repair = |items: Vec<Value>| {
            store.write(|db| apply(db, serde_json::from_value(json!(items))?, vec![]))
        };
        assert!(repair(changed).is_err());
        assert_eq!(repair(selected.clone()).unwrap()["filled"], 2);
        assert_eq!(repair(selected.clone()).unwrap()["filled"], 0);
        selected[0]["meaning"] = json!("wrong");
        assert!(repair(selected).is_err());
        let db = db::open(&store.0).unwrap();
        assert!(db.prepare("SELECT 1 FROM english_terms t JOIN translations x ON t.id=x.english_id JOIN entries e ON e.id=x.entry_id WHERE t.text='almond' AND e.text='almendra'").unwrap().exists([]).unwrap());
    }

    #[test]
    fn cannot_rename_an_independent_word() {
        let (_dir, store) = fixture();
        let ids = store.insert(&[db::Entry::new("word", "helado")]).unwrap();
        let correction = Correction {
            id: ids["ids"][0].as_i64().unwrap(),
            text: "helado".into(),
            label: "".into(),
            new_label: "Noun".into(),
            lemma: Some("helada".into()),
        };
        assert!(
            store
                .write(|db| apply(db, vec![], vec![correction]))
                .is_err()
        );
    }
}
