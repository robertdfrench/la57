pub mod numbers;
mod review;
mod stats;
use crate::{assessment::scores, import};
use anyhow::Result;
pub use review::{Review, describe, edit, prerequisites};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

fn pos(label: &str) -> Option<&'static str> {
    match label {
        "Noun" => Some("NOUN"),
        "Adjective" => Some("ADJ"),
        _ => None,
    }
}

// Only group attested dictionary forms. Diminutives, proper names, unrelated
// senses and ambiguous links are not interchangeable with an inflection.
fn lemma(word: &str, label: &str, linked: Option<&str>) -> Result<Option<String>> {
    let Some(pos) = pos(label) else {
        return Ok(None);
    };
    let dict = import::dictionary()?;
    let mut keys = HashSet::new();
    for a in dict
        .analyze(word)
        .iter()
        .filter(|a| a.source == esmorph::Source::Dictionary && a.word == word)
    {
        if let Some(t) = dict.ud_tag(a.ud)
            && t.pos() == pos
        {
            if a.lemma == word && linked.is_none() {
                return Ok(None);
            }
            if a.lemma != word
                && linked.is_none_or(|key| key == a.lemma)
                && (t.feat("Number") == Some("Plur")
                    || (pos == "ADJ" && t.feat("Gender") == Some("Fem")))
            {
                keys.insert(a.lemma.to_string());
            }
        }
    }
    Ok(if keys.len() == 1 {
        keys.into_iter().next()
    } else {
        None
    })
}

fn forms(db: &Connection, id: i64, word: &str, label: &str) -> Result<Vec<Value>> {
    let mut stored = HashMap::new();
    let mut stmt=db.prepare("SELECT e.id,e.normalized,e.meaning FROM entries e JOIN learning l ON e.id=l.id WHERE l.family=? AND l.merged IS NULL ORDER BY e.id")?;
    for row in stmt.query_map([id], |r| {
        Ok((
            r.get::<_, String>(1)?,
            (r.get::<_, i64>(0)?, r.get::<_, String>(2)?),
        ))
    })? {
        let (k, v) = row?;
        stored.insert(k, v);
    }
    let mut out = vec![];
    let dict = import::dictionary()?;
    let mut seen = HashSet::new();
    if let Some(pos) = pos(label) {
        for a in dict.analyze(word).iter().filter(|a| {
            a.source == esmorph::Source::Dictionary
                && a.word == word
                && a.lemma == word
                && dict.ud_tag(a.ud).is_some_and(|t| t.pos() == pos)
        }) {
            for f in dict.forms(a) {
                let Some(tag) = dict.ud_tag(f.ud) else {
                    continue;
                };
                if tag.pos() != pos || f.lemma != word {
                    continue;
                }
                let number = match tag.feat("Number") {
                    Some("Sing") => "Singular",
                    Some("Plur") => "Plural",
                    _ => continue,
                };
                let gender = match tag.feat("Gender") {
                    Some("Masc") => "Masculine",
                    Some("Fem") => "Feminine",
                    _ => "Common",
                };
                if !seen.insert((f.word.to_string(), gender, number)) {
                    continue;
                }
                let target = stored.get(f.word.as_str());
                let fid = if f.word == word {
                    Some(id)
                } else {
                    target.map(|v| v.0)
                };
                out.push(json!({"id":fid,"text":f.word,"number":number,"gender":gender,"meaning":target.map(|v|&v.1)}));
            }
        }
    }
    for (name, (fid, meaning)) in stored {
        if !out.iter().any(|f| f["id"] == fid) {
            out.push(
                json!({"id":fid,"text":name,"meaning":meaning,"number":"Other","gender":"Other"}),
            )
        }
    }
    Ok(out)
}

// Local judgements about literal meaning. Length and frequency alone say
// nothing about whether a learner could work out a phrase word by word.
fn local(kind: &str, text: &str, class: &str) -> Value {
    if kind != "expression" {
        return if class.is_empty() {
            json!({})
        } else {
            scores([10, 5, 10, 10, 10])
        };
    }
    let value = match text {
        _ if !class.is_empty() => 0,
        "me caes bien" | "me cae bien" | "caer bien" | "me caes mal" | "caer mal"
        | "no manches" | "qué onda" | "echar de menos" => 95,
        "sin embargo" | "de vez en cuando" | "por supuesto" | "órale pues" => 90,
        "así que" | "o sea" | "de repente" | "por favor" | "a pesar de" => 80,
        "a veces" | "me queda bien" | "es decir" | "tener hambre" => 60,
        "por la noche" | "papas fritas" | "buenos días" | "buenas noches" => 35,
        "por ejemplo" | "antes de que" | "después de que" | "como resultado de" => 10,
        _ => return json!({}),
    };
    json!({"nonobvious":value})
}

pub fn refresh_expressions(db: &Connection) -> Result<()> {
    let mut rows = db.prepare(
        "SELECT id, normalized, class FROM entries JOIN learning USING(id) WHERE kind='expression'",
    )?;
    let mut update = db.prepare("UPDATE learning SET local=? WHERE id=?")?;
    let mut items = rows.query([])?;
    while let Some(row) = items.next()? {
        let value = local(
            "expression",
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
        );
        update.execute(params![value.to_string(), row.get::<_, i64>(0)?])?;
    }
    Ok(())
}

pub fn refresh(db: &Connection) -> Result<()> {
    let mut stmt=db.prepare("SELECT id,kind,normalized,label,sense FROM entries WHERE kind NOT IN ('form','document','sentence')")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let words = rows
        .iter()
        .filter(|(_, k, _, _, _)| k == "word")
        .map(|(i, _, w, l, s)| ((w.as_str(), l.as_str(), s.as_str()), *i))
        .collect::<HashMap<_, _>>();
    let mut prior = HashMap::new();
    let mut bases=db.prepare("SELECT parent,normalized FROM links JOIN entries e ON child=e.id WHERE role='base' AND e.kind='word'")?;
    for row in bases.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (id, key) = row?;
        prior
            .entry(id)
            .and_modify(|v: &mut String| v.clear())
            .or_insert(key);
    }
    let mut put=db.prepare("INSERT INTO learning(id,inferred,class,construction,local) VALUES(?,?,?,?,?)
        ON CONFLICT(id) DO UPDATE SET inferred=excluded.inferred,class=excluded.class,construction=excluded.construction,local=excluded.local
        WHERE inferred IS NOT excluded.inferred OR class<>excluded.class OR local<>excluded.local OR construction<>excluded.construction")?;
    for (id, kind, text, label, sense) in &rows {
        let base = if kind == "word" && !matches!(text.as_str(), "papás" | "esposas") {
            lemma(text, label, prior.get(id).map(String::as_str))?.and_then(|key| {
                let lookup = |s: &str| words.get(&(key.as_str(), label.as_str(), s)).copied();
                lookup(sense).or_else(|| {
                    // Imports sometimes disambiguate a common noun from an
                    // identically spelled proper name on just one side.
                    let tag = if label == "Noun" { "noun" } else { "adjective" };
                    if prior.contains_key(id) && (sense.is_empty() || sense == tag) {
                        lookup(if sense.is_empty() { tag } else { "" })
                    } else {
                        None
                    }
                })
            })
        } else {
            None
        };
        let (class, pattern) = if matches!(kind.as_str(), "word" | "expression") {
            numbers::classify(text)
        } else {
            ("", "")
        };
        let ratings = local(kind, text, class);
        put.execute(params![id, base, class, pattern, ratings.to_string()])?;
    }
    // Never infer chains through another form or a merged headword.
    db.execute("UPDATE learning SET inferred=NULL WHERE inferred IN (SELECT id FROM learning WHERE family IS NOT NULL)",[])?;
    stats::rebuild(db)
}
