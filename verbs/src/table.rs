use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

pub const SUBJECTS: [&str; 5] = ["yo", "tú", "él", "nosotros", "Uds."];
pub const CLITICS: [&str; 5] = ["me", "te", "se", "nos", "se"];
pub const FINITE: [&str; 7] = [
    "indicative.present",
    "indicative.preterite",
    "indicative.imperfect",
    "indicative.future",
    "indicative.conditional",
    "subjunctive.present",
    "subjunctive.imperfect",
];

// Deliberately mechanical. Every cell, including the nonfinite forms, is
// provisional until a separate reviewer approves the expanded table.
pub fn regular(verb: &str) -> Result<Value> {
    let base = verb.strip_suffix("se").unwrap_or(verb);
    let reflexive = verb != base;
    ensure!(
        verb.chars().all(|c| c.is_alphabetic() && c.is_lowercase()),
        "invalid infinitive"
    );
    let Some((stem, class)) = ["ar", "er", "ir", "ír"]
        .iter()
        .find_map(|e| base.strip_suffix(e).map(|s| (s, *e)))
    else {
        bail!("unsupported infinitive {verb}")
    };
    let ar = class == "ar";
    let endings = [
        match class {
            "ar" => ["o", "as", "a", "amos", "an"],
            "er" => ["o", "es", "e", "emos", "en"],
            _ => ["o", "es", "e", "imos", "en"],
        },
        if ar {
            ["é", "aste", "ó", "amos", "aron"]
        } else {
            ["í", "iste", "ió", "imos", "ieron"]
        },
        if ar {
            ["aba", "abas", "aba", "ábamos", "aban"]
        } else {
            ["ía", "ías", "ía", "íamos", "ían"]
        },
        ["é", "ás", "á", "emos", "án"],
        ["ía", "ías", "ía", "íamos", "ían"],
        if ar {
            ["e", "es", "e", "emos", "en"]
        } else {
            ["a", "as", "a", "amos", "an"]
        },
        if ar {
            ["ara", "aras", "ara", "áramos", "aran"]
        } else {
            ["iera", "ieras", "iera", "iéramos", "ieran"]
        },
    ];
    let mut table = json!({
        "infinitive":verb, "english":[],
        "conjugations":{
            "gerund":format!("{stem}{}",if ar {"ando"} else {"iendo"}),
            "participle":format!("{stem}{}",if ar {"ado"} else {"ido"}),
        }
    });
    for (tense, suffixes) in FINITE.iter().zip(endings) {
        let (mood, name) = tense.split_once('.').unwrap();
        let root = if matches!(name, "future" | "conditional") {
            base
        } else {
            stem
        };
        for (i, subject) in SUBJECTS.iter().enumerate() {
            let prefix = if reflexive {
                format!("{} ", CLITICS[i])
            } else {
                String::new()
            };
            table["conjugations"][mood][name][*subject] =
                json!(format!("{prefix}{root}{}", suffixes[i]));
        }
    }
    if reflexive {
        table["kind"] = json!("pronominal");
        let suffix = if ar { "ándo" } else { "iéndo" };
        for (subject, clitic) in SUBJECTS.iter().zip(CLITICS) {
            table["pronominal_gerunds"][*subject] = json!(format!("{stem}{suffix}{clitic}"));
        }
    }
    Ok(table)
}

pub fn correct(table: &mut Value, tense: &str, subject: &str, spelling: &str) -> Result<()> {
    let spelling = spelling.nfc().collect::<String>();
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphabetic() && c.is_lowercase());
    let slot = if matches!(tense, "gerund" | "participle") {
        ensure!(
            subject.is_empty() && word(&spelling),
            "use an empty subject and one bare word"
        );
        &mut table["conjugations"][tense]
    } else {
        ensure!(
            tense != "pronominal_gerunds" || table["kind"] == "pronominal",
            "this is a non-pronominal table; only the bare gerund belongs here"
        );
        let Some(i) = SUBJECTS.iter().position(|s| *s == subject) else {
            bail!("unknown subject")
        };
        let pronominal = table["kind"] == "pronominal";
        let clitic = CLITICS[i];
        if tense == "pronominal_gerunds" {
            ensure!(
                pronominal && spelling.strip_suffix(clitic).is_some_and(word),
                "expected an attached gerund ending in {clitic}"
            );
            &mut table["pronominal_gerunds"][subject]
        } else {
            ensure!(FINITE.contains(&tense), "unknown tense");
            if pronominal {
                ensure!(
                    spelling
                        .strip_prefix(&format!("{clitic} "))
                        .is_some_and(word),
                    "expected {clitic} followed by a space and one word"
                );
            } else {
                ensure!(word(&spelling), "expected a single lowercase word");
            }
            let (mood, name) = tense.split_once('.').unwrap();
            &mut table["conjugations"][mood][name][subject]
        }
    };
    ensure!(slot.is_string(), "missing cell");
    *slot = json!(spelling);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_complete_regular_tables() {
        for name in ["hablar", "comer", "añadir", "levantarse"] {
            let source: Value = crate::load(
                Path::new("database")
                    .join(name)
                    .join("conjugations.json")
                    .as_path(),
            )
            .unwrap();
            let mut generated = regular(name).unwrap();
            generated["english"] = source["english"].clone();
            assert_eq!(generated, source);
        }
    }

    use std::path::Path;

    #[test]
    fn corrections_are_scoped_and_idempotent() {
        let mut draft = regular("irse").unwrap();
        let original = draft.clone();
        for (tense, subject, form) in [
            ("indicative.present", "yo", "voy"),
            ("indicative.present", "yo", "te vas"),
            ("indicative.present", "yo", "me voy ahora"),
            ("pronominal_gerunds", "yo", "yéndote"),
            ("participle", "tú", "ido"),
            ("future", "él", "se irá"),
            ("gerund", "", "se yendo"),
        ] {
            assert!(correct(&mut draft, tense, subject, form).is_err());
            assert_eq!(draft, original);
        }
        for _ in 0..2 {
            correct(&mut draft, "indicative.present", "yo", "me voy").unwrap();
            correct(&mut draft, "pronominal_gerunds", "yo", "yéndome").unwrap();
        }
        let mut expected = original;
        expected["conjugations"]["indicative"]["present"]["yo"] = json!("me voy");
        expected["pronominal_gerunds"]["yo"] = json!("yéndome");
        assert_eq!(draft, expected);
    }
}
