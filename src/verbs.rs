use crate::db::{self, Entry};
use ablaut::spa::{Number::*, Person::*, SimpleTense, Table, Verb};
use anyhow::{Result, anyhow};
use rusqlite::{Connection, params};

fn check(
    db: &Connection,
    id: i64,
    lemma: &str,
    word: &str,
    tense: &str,
    person: &str,
) -> Result<()> {
    if !crate::verification::verified(crate::import::dictionary()?, word, lemma, tense, person) {
        db.execute(
            "INSERT OR IGNORE INTO conjugation_review VALUES (?,?,?)",
            params![id, tense, person],
        )?;
    }
    Ok(())
}

pub fn backfill(db: &Connection) -> Result<()> {
    let mut stmt = db.prepare("SELECT c.verb,v.normalized,f.normalized,c.tense,c.person FROM conjugations c JOIN entries v ON v.id=c.verb JOIN entries f ON f.id=c.form")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        check(
            db,
            row.get(0)?,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
            row.get_ref(3)?.as_str()?,
            row.get_ref(4)?.as_str()?,
        )?;
    }
    Ok(())
}

pub fn generate(db: &Connection, id: i64, lemma: &str) -> Result<()> {
    let v = Verb::from_infinitive(lemma)
        .map_err(|_| anyhow!("Expected a Mexican Spanish infinitive, got '{lemma}'"))?;
    let t = Table::build(&v);
    // ablaut returns six slots. Mexican ustedes uses the third-person plural.
    let people = [
        (0, "yo", First, Singular),
        (1, "tú", Second, Singular),
        (2, "él / ella / usted", Third, Singular),
        (3, "nosotros", First, Plural),
        (5, "ellos / ellas / ustedes", Third, Plural),
    ];
    let mut insert = db.prepare_cached("INSERT INTO conjugations VALUES(?,?,?,?)")?;
    let mut put = |tense: &str, person: &str, form: &str| -> Result<()> {
        let mut e = Entry::new("form", form);
        e.sense = lemma.into();
        let fid = db::ensure_entry(db, &e, "")?;
        db::link(db, fid, id, "base", 0)?;
        insert.execute(params![id, fid, tense, person])?;
        check(db, id, lemma, form, tense, person)
    };
    for (tense, forms) in [
        ("Present indicative", &t.present),
        ("Preterite", &t.preterite),
        ("Imperfect indicative", &t.imperfect),
        ("Conditional", &t.conditional),
        ("Future indicative", &t.future),
        ("Present subjunctive", &t.subjunctive_present),
        ("Imperfect subjunctive (ra)", &t.subjunctive_imperfect),
        ("Future subjunctive", &t.subjunctive_future),
    ] {
        for (i, name, _, _) in people {
            put(tense, name, &forms[i])?;
        }
    }
    for (_, name, person, number) in people {
        let variants = v.variants(SimpleTense::SubjunctiveImperfect, person, number);
        put("Imperfect subjunctive (se)", name, &variants[1])?;
    }
    for (i, person) in [(0, "tú"), (1, "usted"), (2, "nosotros"), (4, "ustedes")] {
        if let Some(f) = &t.imperative[i] {
            put("Affirmative imperative", person, f)?;
            put(
                "Negative imperative",
                person,
                &format!("no {}", t.subjunctive_present[i + 1]),
            )?;
        }
    }
    put("Nonfinite", "Gerund", &t.gerund)?;
    put("Nonfinite", "Past participle", &t.past_participle)?;
    Ok(())
}
