use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

// The source catalog stores each verb in parts. Bundle complete records for
// filtered drills, and all known headwords for vocabulary duplicate checks.
fn assemble(dir: &Path, out: &Path) -> io::Result<bool> {
    let read = |part: &str| -> io::Result<Value> {
        Ok(serde_json::from_reader(io::BufReader::new(
            fs::File::open(dir.join(format!("{part}.json")))?,
        ))?)
    };
    let mut verb = read("conjugations")?;
    for part in [
        "indicative.present",
        "indicative.preterite",
        "indicative.imperfect",
        "indicative.future",
        "indicative.conditional",
        "subjunctive.present",
        "subjunctive.imperfect",
        "gerundo",
        "participle",
    ] {
        let examples = match read(part) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            result => result?,
        };
        if let Some((mood, tense)) = part.split_once('.') {
            verb["examples"][mood][tense] = examples;
        } else {
            verb["examples"][part] = examples;
        }
    }
    fs::write(out, serde_json::to_vec(&verb)?)?;
    Ok(true)
}

// Package just the forms needed by each authored clause. A verb's table can be
// used even while some of its legacy sentence/example files are still absent.
fn bundle_clauses(database: &Path, out: &Path) -> io::Result<()> {
    let clauses = include_str!("data/verb-clauses.tsv");
    let extra: std::collections::HashMap<_, _> = include_str!("data/supplemental-forms.tsv")
        .lines()
        .map(|line| line.split_once('\t').expect("supplemental verb and forms"))
        .collect();
    let mut vocabulary: Value =
        serde_json::from_str(include_str!("data/sentence-vocabulary.json"))?;
    let meanings = vocabulary["meanings"].as_object_mut().unwrap();
    for line in include_str!("data/starter.tsv")
        .lines()
        .chain(include_str!("data/supplemental-meanings.tsv").lines())
    {
        let (verb, answers) = line.split_once('\t').expect("verb definition");
        meanings
            .entry(verb)
            .or_insert_with(|| serde_json::json!(answers.split('|').collect::<Vec<_>>()));
    }
    let mut records = Vec::new();
    for line in clauses.lines() {
        let columns: Vec<_> = line.split('\t').collect();
        // A fifth column can supply a distinct English reading of the preterite,
        // for example "met" for conocí while conocía means "knew".
        let [verb, subject, clause, translation, ref overrides @ ..] = columns[..] else {
            panic!("invalid clause: {line}")
        };
        let preterite = match overrides {
            [] => None,
            [s] if !s.trim().is_empty() => Some(*s),
            _ => panic!("{verb}: expected at most one complete preterite translation"),
        };
        let (english_subject, action) = translation
            .split_once(" {")
            .unwrap_or_else(|| panic!("{verb}: expected an English subject and verb"));
        let (forms, complement) = action
            .split_once('}')
            .unwrap_or_else(|| panic!("{verb}: incomplete English verb"));
        let forms: Vec<_> = forms.split('|').collect();
        let [base, present, past, participle_en] = forms[..] else {
            panic!("{verb}: expected English base, present, past, and past participle")
        };
        assert!(
            [english_subject, base, present, past, participle_en]
                .iter()
                .all(|s| !s.trim().is_empty())
                && !complement.contains(['{', '}']),
            "{verb}: invalid English clause"
        );
        let split_table = database.join(verb).join("conjugations.json");
        let legacy_table = database.join(format!("{verb}.json"));
        // Personal tables have no impersonal subject. Keep using the authored
        // hay/hubo/... series even after the personal haber table is installed.
        let use_table = subject != "impersonal" && (split_table.exists() || legacy_table.exists());
        let (simple, participle) = if use_table {
            let path = if split_table.exists() {
                split_table
            } else {
                legacy_table
            };
            let table: Value = serde_json::from_slice(&fs::read(path)?)?;
            let glosses = meanings
                .entry(verb)
                .or_insert_with(|| serde_json::json!([]))
                .as_array_mut()
                .unwrap();
            if let Some(english) = table["english"].as_array() {
                for gloss in english {
                    if !glosses.contains(gloss) {
                        glosses.push(gloss.clone());
                    }
                }
            }
            let forms = &table["conjugations"];
            let mut simple = Vec::new();
            for (mood, tense) in [
                ("indicative", "present"),
                ("indicative", "preterite"),
                ("indicative", "imperfect"),
                ("indicative", "future"),
                ("indicative", "conditional"),
                ("subjunctive", "present"),
                ("subjunctive", "imperfect"),
            ] {
                simple.push(
                    forms[mood][tense][subject]
                        .as_str()
                        .unwrap_or_else(|| panic!("{verb}: missing {tense} for {subject}"))
                        .to_owned(),
                );
            }
            (
                simple,
                forms["participle"]
                    .as_str()
                    .expect("missing participle")
                    .to_owned(),
            )
        } else {
            let fields: Vec<_> = extra
                .get(verb)
                .unwrap_or_else(|| panic!("{verb}: missing forms"))
                .split('\t')
                .map(str::to_owned)
                .collect();
            assert_eq!(
                fields.len(),
                8,
                "{verb}: expected seven simple forms and participle"
            );
            (fields[..7].to_vec(), fields[7].clone())
        };
        records.push(serde_json::json!({
            "verb": verb, "subject": subject, "clause": clause, "simple": simple,
            "participle": participle,
            "english": {
                "subject": english_subject, "base": base, "present": present,
                "past": past, "participle": participle_en, "complement": complement,
                "preterite": preterite
            }
        }));
    }
    fs::write(
        out.join("vocabulary.json"),
        serde_json::to_vec(&vocabulary)?,
    )?;
    fs::write(
        out.join("conjugation-drills.json"),
        serde_json::to_vec(&records)?,
    )
}

fn main() -> io::Result<()> {
    let database = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("verbs/database");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", database.display());
    println!("cargo:rerun-if-changed=data/verb-clauses.tsv");
    println!("cargo:rerun-if-changed=data/supplemental-forms.tsv");
    println!("cargo:rerun-if-changed=data/starter.tsv");
    println!("cargo:rerun-if-changed=data/sentence-vocabulary.json");
    println!("cargo:rerun-if-changed=data/supplemental-meanings.tsv");
    bundle_clauses(&database, &out)?;
    let mut entries = fs::read_dir(&database)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    let mut code = String::from("const VERBS: &[(&str, &str)] = &[\n");
    let mut names = Vec::new();
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().into_string().expect("UTF-8 verb name");
        let (file, embedded) = if path.is_dir() {
            names.push(name.clone());
            let file = format!("{name}.json");
            let embedded = out.join(&file);
            if !path.join("conjugations.json").exists() || !assemble(&path, &embedded)? {
                continue;
            }
            (file, embedded)
        } else if let Some(stem) = name.strip_suffix(".json") {
            names.push(stem.to_owned());
            (name, path)
        } else {
            continue;
        };
        code.push_str(&format!("({file:?}, include_str!({embedded:?})),\n"));
    }
    code.push_str("];\n");
    names.extend(
        include_str!("data/verb-clauses.tsv")
            .lines()
            .map(|line| line.split_once('\t').unwrap().0.to_owned()),
    );
    names.sort();
    names.dedup();
    code.push_str(&format!("pub const HEADWORDS: &[&str] = &{names:?};\n"));
    fs::write(out.join("verb_data.rs"), code)
}
