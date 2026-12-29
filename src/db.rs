mod breakdown;
use anyhow::{Result, bail, ensure};
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

pub const KINDS: &[&str] = &[
    "document",
    "sentence",
    "expression",
    "word",
    "verb",
    "form",
    "grammar",
];

pub fn open(path: &str) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(15))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    Ok(db)
}

pub fn init(path: &str) -> Result<()> {
    let mut db = open(path)?;
    db.execute_batch(include_str!("schema.sql"))?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? == 0 {
        tx.execute_batch(include_str!("mexican_spanish.sql"))?;
    }
    if tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? < 2 {
        crate::english::backfill(&tx)?;
        tx.pragma_update(None, "user_version", 2)?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('imports') WHERE name='split'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE imports ADD COLUMN split INTEGER NOT NULL DEFAULT 0")?;
    }
    if !tx
        .prepare("SELECT 1 FROM pragma_table_info('imports') WHERE name='route'")?
        .exists([])?
    {
        tx.execute_batch("ALTER TABLE imports ADD COLUMN route TEXT")?;
    }
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 3 {
        crate::verbs::backfill(&tx)?;
    }
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 4 {
        let mut stmt = tx
            .prepare("SELECT id,text FROM entries WHERE kind='grammar' AND sense='' ORDER BY id")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            save_aliases(&tx, row.get(0)?, row.get_ref(1)?.as_str()?)?;
        }
        tx.pragma_update(None, "user_version", 4)?;
    }
    if tx.query_row("SELECT count(*) FROM entries", [], |r| r.get::<_, i64>(0))? == 0 {
        let examples: Vec<Entry> = serde_json::from_str(include_str!("examples.json"))?;
        for entry in examples {
            add(&tx, &entry)?;
        }
    }
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 5 {
        crate::learning::refresh(&tx)?;
        tx.pragma_update(None, "user_version", 5)?;
    }
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 6 {
        if tx
            .prepare("SELECT 1 FROM pragma_table_info('learning') WHERE name='status'")?
            .exists([])?
        {
            tx.execute_batch("DROP VIEW IF EXISTS learning_values;
                ALTER TABLE learning DROP COLUMN status;
                UPDATE reviews SET previous=json_remove(previous,'$.status'), current=json_remove(current,'$.status');")?;
            tx.execute_batch(include_str!("schema.sql"))?;
        }
        // Discard only category defaults. Preserve estimates based on the
        // actual phrase or quantity, model results and manual ratings.
        tx.execute(
            "UPDATE learning SET local='{}' WHERE class='' AND id IN
            (SELECT id FROM entries WHERE kind IN ('word','verb','grammar'))",
            [],
        )?;
        tx.execute("DELETE FROM assessments WHERE task='vocabulary-value' AND state IN ('queued','running')",[])?;
        tx.pragma_update(None, "user_version", 6)?;
    }
    if tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? < 7 {
        // Keep historical assessment payloads. The view reads only the relevant
        // dimension for expressions, including estimates from older batches.
        tx.execute_batch("DROP VIEW IF EXISTS learning_values;")?;
        tx.execute_batch(include_str!("schema.sql"))?;
        crate::learning::refresh_expressions(&tx)?;
        tx.pragma_update(None, "user_version", 7)?;
    }
    tx.commit()?;
    Ok(())
}

pub fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect::<String>()
        .to_lowercase()
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Entry {
    /// Reuse an existing entry by id instead of specifying kind and text.
    pub id: Option<i64>,
    /// sentence, expression (including idioms), word, verb (infinitive), form (conjugated verb), or grammar.
    pub kind: String,
    pub text: String,
    /// Optional disambiguator for a separate meaning. For form, supply the infinitive here.
    pub sense: String,
    /// Part of speech or short type, e.g. Noun.
    pub label: String,
    /// English definition or translation.
    pub meaning: String,
    /// Optional exact American English prompts instead of parsing the meaning. Add alternatives by ID.
    pub english: Vec<String>,
    /// Explanation of usage or morphology.
    pub note: String,
    /// Ordered constituents. Can nest, or reference existing entries by id.
    pub parts: Vec<Entry>,
    /// Related grammatical rules and constructions.
    pub grammar: Vec<Entry>,
    /// Dictionary form of an inflected word.
    pub base: Vec<Entry>,
    // Set only by the local dictionary, never by callers.
    #[serde(skip)]
    pub wiktionary: bool,
}

impl Entry {
    pub fn new(kind: &str, text: &str) -> Self {
        Self {
            kind: kind.into(),
            text: text.into(),
            ..Default::default()
        }
    }
    pub fn existing(id: i64) -> Self {
        Self {
            id: Some(id),
            ..Default::default()
        }
    }
}

fn save_aliases(db: &Connection, id: i64, text: &str) -> Result<()> {
    for name in crate::import::grammar::aliases(text) {
        db.execute(
            "INSERT OR IGNORE INTO grammar_aliases VALUES (?,?)",
            params![normalize(&name), id],
        )?;
    }
    Ok(())
}

pub fn find(db: &Connection, kind: &str, text: &str, sense: &str) -> Result<Option<i64>> {
    if kind == "grammar"
        && sense.trim().is_empty()
        && let Some(id) = db
            .query_row(
                "SELECT entry_id FROM grammar_aliases WHERE alias=?",
                [normalize(text)],
                |r| r.get(0),
            )
            .optional()?
    {
        return Ok(Some(id));
    }
    Ok(db
        .query_row(
            "SELECT id FROM entries WHERE kind=? AND normalized=? AND sense=?",
            params![kind, normalize(text), normalize(sense)],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn excluded_pronoun(word: &str) -> bool {
    matches!(
        word,
        "vos" | "vosotros" | "vosotras" | "os" | "vuestro" | "vuestra" | "vuestros" | "vuestras"
    )
}

const WIKTIONARY: &str = "English Wiktionary contributors via Kaikki.org (CC BY-SA 4.0)";

pub fn ensure_entry(db: &Connection, e: &Entry, source: &str) -> Result<i64> {
    ensure!(
        KINDS.contains(&e.kind.as_str()),
        "Unknown entry type '{}'",
        e.kind
    );
    let text = e.text.trim();
    ensure!(!text.is_empty(), "An entry needs text");
    let names;
    let generic_rule = e.kind == "grammar" && e.sense.trim().is_empty();
    let text = if generic_rule {
        if let Some(id) = find(db, "grammar", text, "")? {
            fill(db, id, e)?;
            return Ok(id);
        }
        names = crate::import::grammar::aliases(text);
        names[0].as_str()
    } else {
        text
    };
    let mut normalized = normalize(text);
    if matches!(e.kind.as_str(), "word" | "form" | "expression") {
        ensure!(
            !normalized.split_whitespace().any(excluded_pronoun),
            "Use tú, usted or ustedes for Mexican Spanish entries"
        );
    }
    if e.kind == "document" {
        normalized = source.to_string();
    }
    if e.kind == "sentence" {
        normalized = normalized.trim_end_matches('.').to_string();
    }
    let sense = normalize(&e.sense);
    let mut insert = db.prepare_cached(
        "INSERT INTO entries(kind,text,normalized,sense,label,meaning,note,source)
        VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(kind,normalized,sense) DO NOTHING",
    )?;
    if insert.execute(params![
        e.kind, text, normalized, sense, e.label, e.meaning, e.note, source
    ])? == 1
    {
        let id = db.last_insert_rowid();
        if generic_rule {
            save_aliases(db, id, text)?;
        }
        if e.kind == "verb" {
            crate::verbs::generate(db, id, &normalized)?;
        }
        crate::english::update(db, id, e)?;
        return Ok(id);
    }
    let id = db.query_row(
        "SELECT id FROM entries WHERE kind=? AND normalized=? AND sense=?",
        params![e.kind, normalized, sense],
        |r| r.get::<_, i64>(0),
    )?;
    fill(db, id, e)?;
    Ok(id)
}

fn fill(db: &Connection, id: i64, e: &Entry) -> Result<()> {
    if !e.meaning.is_empty() || !e.note.is_empty() || !e.label.is_empty() {
        db.execute(
            "UPDATE entries SET
            source=CASE WHEN meaning='' AND ?1 THEN ?2 ELSE source END,
            meaning=coalesce(nullif(meaning,''),?3),note=coalesce(nullif(note,''),?4),
            label=coalesce(nullif(label,''),?5) WHERE id=?6",
            params![e.wiktionary, WIKTIONARY, e.meaning, e.note, e.label, id],
        )?;
    }
    crate::english::update(db, id, e)
}

pub fn link(db: &Connection, parent: i64, child: i64, role: &str, position: usize) -> Result<()> {
    let mut stmt = db.prepare_cached("INSERT OR IGNORE INTO links VALUES(?,?,?,?)")?;
    stmt.execute(params![parent, child, role, position])?;
    Ok(())
}

fn exists(db: &Connection, sql: &str, args: impl rusqlite::Params) -> Result<bool> {
    Ok(db.prepare_cached(sql)?.exists(args)?)
}

pub fn add(db: &Connection, e: &Entry) -> Result<i64> {
    let id = if let Some(id) = e.id {
        ensure!(
            exists(db, "SELECT 1 FROM entries WHERE id=?", [id])?,
            "Entry {id} does not exist"
        );
        fill(db, id, e)?;
        id
    } else {
        ensure!(e.kind != "document", "Use import_text to insert documents");
        if e.kind == "form" {
            ensure!(
                !e.sense.is_empty(),
                "For a conjugation, set sense to its infinitive"
            );
            ensure_entry(db, &Entry::new("verb", &e.sense), "")?;
        }
        let id = ensure_entry(db, e, if e.wiktionary { WIKTIONARY } else { "" })?;
        if e.kind == "form" {
            ensure!(
                exists(db, "SELECT 1 FROM conjugations WHERE form=?", [id])?,
                "Unrecognized conjugation '{}' of '{}'",
                e.text,
                e.sense
            );
        }
        id
    };
    for (role, children) in [
        ("part", &e.parts),
        ("grammar", &e.grammar),
        ("base", &e.base),
    ] {
        let mut seen = std::collections::HashMap::<i64, usize>::new();
        for (i, child) in children.iter().enumerate() {
            let cid = if role == "grammar" && !child.note.is_empty() {
                let mut general = child.clone();
                general.note.clear();
                let rule = add(db, &general)?;
                db.execute(
                    "INSERT OR IGNORE INTO grammar_usage VALUES(?,?,?)",
                    params![id, rule, child.note],
                )?;
                rule
            } else {
                add(db, child)?
            };
            let mut pos = i;
            // Additional analyses can add links to an existing automatic breakdown.
            let existing: usize = db.query_row(
                "SELECT count(*) FROM links WHERE parent=? AND role=? AND child=?",
                params![id, role, cid],
                |r| r.get(0),
            )?;
            let occurrences = seen.entry(cid).or_default();
            *occurrences += 1;
            if existing >= *occurrences || (role != "part" && existing > 0) {
                continue;
            }
            let cycle = "WITH RECURSIVE down(id) AS (
                SELECT ?1 UNION SELECT child FROM links JOIN down ON parent=down.id
            ) SELECT 1 FROM down WHERE id=?2";
            if exists(db, cycle, params![cid, id])? {
                bail!("Circular link at entry {id}")
            }
            if exists(
                db,
                "SELECT 1 FROM links WHERE parent=? AND role=? AND position=?",
                params![id, role, pos],
            )? {
                pos = db.query_row(
                    "SELECT max(position)+1 FROM links WHERE parent=? AND role=?",
                    params![id, role],
                    |r| r.get(0),
                )?;
            }
            link(db, id, cid, role, pos)?;
        }
    }
    Ok(id)
}

pub(crate) fn summary(row: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": row.get::<_,i64>("id")?,
        "kind": row.get::<_,String>("kind")?,
        "text": row.get::<_,String>("text")?,
        "sense": row.get::<_,String>("sense")?,
        "label": row.get::<_,String>("label")?,
        "meaning": row.get::<_,String>("meaning")?,
        "note": row.get::<_,String>("note")?
    }))
}

#[derive(Default, Deserialize, schemars::JsonSchema)]
pub struct Search {
    /// Optional source sentence number and containing phrase for the import log.
    #[serde(rename = "parent")]
    pub _parent: Option<String>,
    /// Partial Mexican Spanish text or English meaning. Omit to browse.
    pub q: Option<String>,
    /// document, sentence, expression, word, verb, form, grammar, or english for exact reverse lookup.
    pub kind: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
    /// Minimum effective learning value, 0 to 100.
    pub min_value: Option<u8>,
    pub show_forms: Option<bool>,
    pub show_instances: Option<bool>,
    /// Restrict Spanish results to sentences with a flagged source error.
    pub flagged: Option<bool>,
}

pub fn search(db: &Connection, s: Search) -> Result<Value> {
    if s.kind.as_deref() == Some("english") {
        return crate::english::search(db, s);
    }
    query(db, s, false)
}
pub fn library(db: &Connection, s: Search) -> Result<Value> {
    query(db, s, true)
}

fn query(db: &Connection, s: Search, library: bool) -> Result<Value> {
    let q = normalize(s.q.as_deref().unwrap_or_default());
    let min = s.min_value.unwrap_or_default();
    ensure!(min <= 100, "Expected a learning value between 0 and 100");
    let show_forms = s.show_forms.unwrap_or(!library);
    let show_instances = s.show_instances.unwrap_or(!library);
    let kind = s.kind.as_deref().unwrap_or_default();
    let limit = s.limit.unwrap_or(40).clamp(1, 200);
    let offset = s.offset.unwrap_or_default();
    let matches="WITH forms AS (
        SELECT l.child AS root,l.parent AS fid FROM links l JOIN entries f ON f.id=l.parent WHERE l.role='base' AND f.kind='form' AND ?3
        UNION ALL SELECT family,id FROM learning WHERE family IS NOT NULL AND (?3 OR merged IS NOT NULL)
    ),ranked AS (
        SELECT root,f.id AS form_id,f.text AS form_text,f.normalized=?1 AS exact,
        row_number() OVER (PARTITION BY root ORDER BY f.normalized=?1 DESC,instr(f.normalized,?1)=1 DESC,length(f.text),f.id) AS rank
        FROM forms JOIN entries f ON f.id=fid
        WHERE ?1<>'' AND (instr(f.normalized,?1)>0 OR instr(lower(f.meaning),?1)>0)
    )";
    let filter=" FROM entries e LEFT JOIN learning_values v ON v.id=e.id LEFT JOIN ranked r ON r.root=e.id AND r.rank=1
        WHERE (?2='' OR e.kind=?2) AND (NOT ?3 OR (e.kind<>'form' AND v.family IS NULL))
        AND (?4 OR coalesce(v.class,'')='') AND (?5=0 OR v.score>=?5)
        AND (?6 OR v.merged IS NULL)
        AND (NOT ?7 OR e.id IN (SELECT sentence FROM source_issues))
        AND (?1='' OR instr(lower(e.normalized),?1)>0 OR instr(lower(e.meaning),?1)>0 OR instr(lower(e.text),?1)>0 OR r.form_id IS NOT NULL
             OR (e.kind='grammar' AND e.id IN (SELECT entry_id FROM grammar_aliases WHERE instr(alias,?1)>0)))";
    let include_merged = !library && min == 0;
    let binds = params![
        q,
        kind,
        !show_forms,
        show_instances,
        min,
        include_merged,
        s.flagged.unwrap_or(false),
        limit,
        offset
    ];
    let mut counts = serde_json::Map::new();
    let mut stmt = db.prepare(&format!(
        "{matches} SELECT e.kind,count(*){filter} GROUP BY e.kind"
    ))?;
    let mut rows = stmt.query(&binds[..7])?;
    while let Some(row) = rows.next()? {
        counts.insert(row.get(0)?, json!(row.get::<_, i64>(1)?));
    }
    let mut stmt=db.prepare(&format!("{matches}
        SELECT e.*,r.form_id,r.form_text,(r.exact OR instr(e.normalized,?1)=0) AND e.normalized<>?1 AS show_match,
        v.id AS learning_id,v.score,v.family,v.class {filter}
        ORDER BY e.normalized=?1 DESC,coalesce(r.exact,0) DESC,instr(e.normalized,?1)=1 DESC,e.kind='form',e.id DESC LIMIT ?8 OFFSET ?9"))?;
    let items = stmt
        .query_map(binds, |row| {
            let mut item = summary(row)?;
            if let Some(form_id) = row.get::<_, Option<i64>>("form_id")?
                && row.get::<_, bool>("show_match")?
            {
                item["match"] = json!({"id":form_id,"text":row.get::<_,String>("form_text")?});
            }
            if row.get::<_, Option<i64>>("learning_id")?.is_some() {
                item["score"] = json!(row.get::<_, Option<i64>>("score")?);
                item["family"] = json!(row.get::<_, Option<i64>>("family")?);
                item["class"] = json!(row.get::<_, String>("class")?);
            }
            Ok(item)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"items":items,"counts":counts}))
}
// Later insertions can supply an expression after the article's words were
// indexed. Present the expression in place of its exact constituent sequence.
// The original word links remain in the database for reverse lookups.
fn group_expressions(db: &Connection, children: &mut Vec<Value>) -> Result<()> {
    let mut stmt = db.prepare_cached(
        "SELECT l.child,e.kind='expression' FROM links l JOIN entries e ON e.id=l.child
         WHERE l.parent=? AND l.role='part' ORDER BY l.position DESC",
    )?;
    // Load in reverse order so the next expected constituent is on top of the stack.
    let mut parts = |id: i64| -> Result<Vec<(i64, bool)>> {
        Ok(stmt
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    };
    let mut position = 0;
    'phrases: while position < children.len() {
        let current = &children[position];
        if current["kind"] == "expression" && current["role"] == "part" {
            let ids = parts(current["id"].as_i64().unwrap())?;
            'starts: for start in 0..children.len() {
                if ids.len() < 2 || children[start]["role"] != "part" || start == position {
                    continue;
                }
                let mut expected = ids.clone();
                let mut end = start;
                // A later analysis can introduce several levels at once, e.g.
                // [en, [el, parque]] over the original [en, el, parque].
                while !expected.is_empty() && expected.len() <= children.len() - end {
                    let (id, expression) = expected.pop().unwrap();
                    if children[end]["role"] == "part" && children[end]["id"] == id {
                        end += 1;
                    } else if expression {
                        let nested = parts(id)?;
                        if nested.len() < 2 {
                            continue 'starts;
                        }
                        expected.extend(nested);
                    } else {
                        continue 'starts;
                    }
                }
                if expected.is_empty() && end - start >= 2 && !(start..end).contains(&position) {
                    let phrase = children.remove(position);
                    let offset = usize::from(position < start);
                    children.splice(start - offset..end - offset, [phrase]);
                    position = 0;
                    continue 'phrases;
                }
            }
        }
        position += 1;
    }
    Ok(())
}

pub fn detail(db: &Connection, id: i64) -> Result<Value> {
    let (mut item, source) = db
        .query_row("SELECT * FROM entries WHERE id=?", [id], |r| {
            Ok((summary(r)?, r.get::<_, String>("source")?))
        })
        .optional()?
        .ok_or_else(|| anyhow::anyhow!("Entry {id} not found"))?;
    item["english"] = crate::english::for_entry(db, id)?;
    if item["kind"] == "document" {
        item["source"] = json!(source);
    } else if item["kind"] == "sentence" {
        item["issues"] = crate::issues::list(db, id, item["text"].as_str().unwrap())?;
    } else if source == WIKTIONARY {
        item["attribution"] = json!(WIKTIONARY);
    }
    for (key, sql) in [
        (
            "children",
            "SELECT e.*,l.role,u.note AS usage_note FROM links l JOIN entries e ON e.id=l.child LEFT JOIN grammar_usage u ON u.rule=l.child AND u.parent=l.parent AND l.role='grammar' WHERE l.parent=? ORDER BY l.role,l.position",
        ),
        (
            "parents",
            "SELECT DISTINCT e.*,l.role FROM links l JOIN entries e ON e.id=l.parent WHERE l.child=? AND e.kind!='form' ORDER BY e.id",
        ),
    ] {
        let mut stmt = db.prepare(sql)?;
        let mut values = stmt
            .query_map([id], |r| {
                let mut v = summary(r)?;
                v["role"] = json!(r.get::<_, String>("role")?);
                if key == "children"
                    && let Some(note) = r.get::<_, Option<String>>("usage_note")?
                {
                    v["note"] = json!(note);
                }
                Ok(v)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if key == "children" {
            if item["kind"] == "expression"
                && breakdown::resolve(item["text"].as_str().unwrap_or_default(), &mut values)
            {
                item["resolved_overlap"] = json!(true);
            } else if item["kind"] == "sentence" || item["kind"] == "expression" {
                group_expressions(db, &mut values)?;
            }
        }
        item[key] = Value::Array(values);
    }
    if item["kind"] == "verb" || item["kind"] == "form" {
        let mut stmt=db.prepare("SELECT e.id,e.text,c.tense,c.person,r.verb IS NOT NULL FROM conjugations c LEFT JOIN conjugation_review r USING(verb,tense,person) JOIN entries e ON e.id=c.form WHERE c.verb=?1 OR c.form=?1 ORDER BY c.rowid")?;
        let rows=stmt.query_map([id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"text":r.get::<_,String>(1)?,"tense":r.get::<_,String>(2)?,"person":r.get::<_,String>(3)?,"review":r.get::<_,bool>(4)?})))?.collect::<Result<Vec<_>,_>>()?;
        item["slots"] = json!(rows);
    }
    crate::learning::describe(db, id, &mut item)?;
    Ok(item)
}
