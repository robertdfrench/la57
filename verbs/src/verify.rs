//! Offline evidence for a candidate table. Never resolve a disagreement by
//! copying the other table: it may be the one that needs correction.
use crate::{
    load,
    table::{CLITICS, FINITE, SUBJECTS},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path};

fn cell<'a>(table: &'a Value, part: &str, subject: &str) -> Result<&'a str> {
    let forms = &table["conjugations"];
    let value = if let Some((mood, tense)) = part.split_once('.') {
        &forms[mood][tense][subject]
    } else if part == "pronominal_gerunds" {
        &table[part][subject]
    } else {
        &forms[part]
    };
    value
        .as_str()
        .with_context(|| format!("missing {part} {subject}"))
}

fn bare<'a>(table: &'a Value, part: &str, i: usize) -> Result<&'a str> {
    let spelling = cell(table, part, SUBJECTS[i])?;
    if table["kind"] == "pronominal" {
        return spelling
            .strip_prefix(&format!("{} ", CLITICS[i]))
            .with_context(|| format!("{part} {}: expected pronoun {}", SUBJECTS[i], CLITICS[i]));
    }
    Ok(spelling)
}

fn compare(errors: &mut Vec<String>, label: &str, actual: &str, evidence: &str, source: &str) {
    if actual != evidence {
        errors.push(format!(
            "{label}: {actual:?} conflicts with {source} {evidence:?}"
        ));
    }
}

fn related_forms(table: &Value, errors: &mut Vec<String>) -> Result<()> {
    // Ustedes preterite minus -ron gives the -ra series. The last vowel
    // of the stem takes a written accent in the nosotros form.
    let plural = bare(table, "indicative.preterite", 4)?;
    if let Some(stem) = plural
        .strip_suffix("ron")
        .filter(|s| s.ends_with(['a', 'e']))
    {
        for (i, ending) in ["ra", "ras", "ra", "ramos", "ran"].iter().enumerate() {
            let expected = if i == 3 {
                let accent = if stem.ends_with('a') { 'á' } else { 'é' };
                format!("{}{accent}{ending}", &stem[..stem.len() - 1])
            } else {
                format!("{stem}{ending}")
            };
            compare(
                errors,
                &format!("subjunctive.imperfect {}", SUBJECTS[i]),
                bare(table, "subjunctive.imperfect", i)?,
                &expected,
                &format!("indicative.preterite Uds. {plural} →"),
            );
        }
    } else {
        errors.push(format!(
            "indicative.preterite Uds.: expected -aron or -eron, got {plural}"
        ));
    }

    // Check all ten stems, even if the two tenses agree in the first person.
    let mut first = None;
    for (part, endings) in [
        ("indicative.future", ["é", "ás", "á", "emos", "án"]),
        (
            "indicative.conditional",
            ["ía", "ías", "ía", "íamos", "ían"],
        ),
    ] {
        for (i, suffix) in endings.iter().enumerate() {
            let form = bare(table, part, i)?;
            let label = format!("{part} {}", SUBJECTS[i]);
            if let Some(stem) = form.strip_suffix(suffix).filter(|s| !s.is_empty()) {
                let (name, reference) = first.get_or_insert((label.clone(), stem));
                compare(
                    errors,
                    &format!("{label} stem"),
                    stem,
                    reference,
                    &format!("{name} stem"),
                );
            } else {
                errors.push(format!("{label}: {form} needs ending -{suffix}"));
            }
        }
    }
    if table["kind"] == "pronominal" {
        let gerund = cell(table, "gerund", "-")?;
        let accented = gerund
            .strip_suffix("ando")
            .map(|s| format!("{s}ándo"))
            .or_else(|| gerund.strip_suffix("endo").map(|s| format!("{s}éndo")))
            .with_context(|| format!("gerund: cannot attach pronoun to {gerund}"))?;
        for (subject, clitic) in SUBJECTS.into_iter().zip(CLITICS) {
            compare(
                errors,
                &format!("pronominal_gerunds {subject}"),
                cell(table, "pronominal_gerunds", subject)?,
                &format!("{accented}{clitic}"),
                "attached form",
            );
        }
    }
    Ok(())
}

fn references(verb: &str, table: &Value, errors: &mut Vec<String>) -> Result<()> {
    let base = verb.strip_suffix("se").unwrap_or(verb);
    // These references are curated separately from generated tables.
    for row in include_str!("../../data/verified-forms.tsv").lines() {
        let [word, part, subject, value]: [&str; 4] = row
            .split('\t')
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| anyhow::anyhow!("invalid verified form {row}"))?;
        if word != base {
            continue;
        }
        let actual = if subject == "-" {
            cell(table, part, subject)?
        } else {
            let i = SUBJECTS
                .iter()
                .position(|s| *s == subject)
                .context("bad reference subject")?;
            bare(table, part, i)?
        };
        compare(
            errors,
            &format!("{part} {subject}"),
            actual,
            value,
            "verified-forms.tsv",
        );
    }

    // Supplemental forms are for the subject of one authored clause only.
    // Impersonal haber does not have a corresponding personal slot.
    if let Some(values) = include_str!("../../data/supplemental-forms.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find_map(|(v, s)| (v == verb).then_some(s))
    {
        let subject = include_str!("../../data/verb-clauses.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .find_map(|(v, s)| (v == verb).then(|| s.split('\t').next().unwrap()))
            .context("missing authored subject")?;
        ensure!(
            values.split('\t').count() == 8,
            "invalid supplemental forms"
        );
        for (part, value) in FINITE
            .into_iter()
            .chain(["participle"])
            .zip(values.split('\t'))
        {
            if subject == "impersonal" && part != "participle" {
                continue;
            }
            compare(
                errors,
                &format!("{part} {subject}"),
                cell(table, part, subject)?,
                value,
                "supplemental-forms.tsv",
            );
        }
    }
    Ok(())
}

pub fn problems(verb: &str, table: &Value) -> Result<Vec<String>> {
    let mut errors = vec![];
    related_forms(table, &mut errors)?;
    references(verb, table, &mut errors)?;
    let other = verb
        .strip_suffix("se")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{verb}se"));
    let file = Path::new("database").join(&other).join("conjugations.json");
    if file.try_exists()? {
        let pair: Value = load(&file)?;
        for part in FINITE {
            for (i, subject) in SUBJECTS.iter().enumerate() {
                compare(
                    &mut errors,
                    &format!("{part} {subject}"),
                    bare(table, part, i)?,
                    bare(&pair, part, i)?,
                    &other,
                );
            }
        }
        for part in ["gerund", "participle"] {
            compare(
                &mut errors,
                part,
                cell(table, part, "-")?,
                cell(&pair, part, "-")?,
                &other,
            );
        }
    }
    Ok(errors)
}

pub fn require_table(verb: &str, table: &Value) -> Result<()> {
    let issues = problems(verb, table)?;
    ensure!(issues.is_empty(), "{verb}: {}", issues.join("\n"));
    crate::jq(verb, crate::TABLE, r#"
        (.schema | part_schema($verb; $part; $extension[0])) as $s
        | .draft | check($s; $s["$defs"]; "conjugations") | check_table($verb)"#,
        &serde_json::json!({"schema":serde_json::from_str::<Value>(include_str!("../schema.json"))?, "draft":table}))
        .with_context(|| format!("{verb}: invalid table"))?;
    Ok(())
}

// Check installed rows against the exact validated key, including older
// groups that predate automatic blank placement.
pub fn exercise(table: &Value, part: &str, rows: &Value) -> Result<()> {
    let rows = rows.as_array().context("expected exercise array")?;
    ensure!(rows.len() == 5, "expected five exercises");
    let mut errors = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let subject = match row["subject"].as_str().context("missing subject")? {
            "ella" | "Ud" | "Ud." | "usted" => "él",
            "ellos" | "ellas" | "ustedes" => "Uds.",
            "nosotras" => "nosotros",
            s => s,
        };
        ensure!(
            SUBJECTS.contains(&subject),
            "row {}: invalid subject {subject}",
            i + 1
        );
        let key = match part {
            "gerundo" if table["kind"] == "pronominal" => "pronominal_gerunds",
            "gerundo" => "gerund",
            _ => part,
        };
        let answer = cell(table, key, subject)?;
        let full = row["full"].as_str().context("missing sentence")?;
        let blank = row["blanked"].as_str().context("missing blank")?;
        if blank.matches("____").count() != 1
            || blank.replace("____", answer).to_lowercase() != full.to_lowercase()
            || row["english"].as_str().is_none_or(|s| s.trim().is_empty())
        {
            errors.push(format!(
                "row {}: {subject} expects {answer:?} and a full translation; {full}",
                i + 1
            ));
        }
    }
    ensure!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(())
}

pub fn audit() -> Result<()> {
    let mut dirs = fs::read_dir("database")?.collect::<std::io::Result<Vec<_>>>()?;
    dirs.sort_by_key(|e| e.file_name());
    let (mut tables, mut groups, mut failed) = (0, 0, 0);
    for dir in dirs {
        if !dir.path().is_dir() {
            continue;
        }
        let path = dir.path().join("conjugations.json");
        if !path.try_exists()? {
            continue;
        }
        let verb = dir
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF8 verb"))?;
        tables += 1;
        let table: Value = match load(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{verb}: {e:#}");
                failed += 1;
                continue;
            }
        };
        if let Err(e) = require_table(&verb, &table) {
            eprintln!("{e:#}");
            failed += 1;
        }
        for part in FINITE.into_iter().chain(["gerundo", "participle"]) {
            let file = dir.path().join(format!("{part}.json"));
            if file.try_exists()? {
                groups += 1;
                if let Err(e) = load(&file).and_then(|rows| exercise(&table, part, &rows)) {
                    eprintln!("{verb}/{part}: {e:#}");
                    failed += 1;
                }
            }
        }
    }
    println!("Audited {tables} tables and {groups} exercise groups. {failed} files flagged.");
    ensure!(failed == 0, "resolve flagged files before using them");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::regular;
    use serde_json::json;

    fn recorded(word: &str) -> Value {
        load(&Path::new("database").join(word).join("conjugations.json")).unwrap()
    }

    #[test]
    fn plural_preterite_controls_all_five_imperfect_subjunctives() {
        for word in ["hablar", "comer", "decir", "ir", "saberse"] {
            let mut table = recorded(word);
            let mut errors = Vec::new();
            related_forms(&table, &mut errors).unwrap();
            assert!(errors.is_empty(), "{word}: {errors:?}");
            for subject in SUBJECTS {
                let value = &mut table["conjugations"]["subjunctive"]["imperfect"][subject];
                *value = json!(format!("{}x", value.as_str().unwrap()));
            }
            related_forms(&table, &mut errors).unwrap();
            assert_eq!(errors.len(), 5);
            assert!(
                errors
                    .iter()
                    .all(|s| s.contains("indicative.preterite Uds."))
            );
        }
    }

    #[test]
    fn checks_stems_endings_and_stress_even_for_pronominal_verbs() {
        let mut table = recorded("irse");
        table["pronominal_gerunds"]["tú"] = json!("yendote");
        table["conjugations"]["indicative"]["conditional"]["nosotros"] = json!("nos irían");
        table["conjugations"]["indicative"]["future"]["él"] = json!("se será");
        let mut errors = vec![];
        related_forms(&table, &mut errors).unwrap();
        assert_eq!(errors.len(), 3);
        for evidence in ["yéndote", "ending -íamos", "future él stem"] {
            assert!(errors.iter().any(|s| s.contains(evidence)), "{errors:?}");
        }
    }

    #[test]
    fn authored_person_is_not_applied_to_impersonal_haber() {
        let mut errors = vec![];
        references("haber", &recorded("haber"), &mut errors).unwrap();
        assert!(errors.is_empty());
        let mut table = recorded("venir");
        table["conjugations"]["indicative"]["present"]["él"] = json!("vene");
        references("venir", &table, &mut errors).unwrap();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("supplemental-forms.tsv"));
        assert!(errors[0].contains("viene"));
    }

    #[test]
    fn verified_exceptions_cover_both_directions_of_the_pair() {
        for verb in ["abrir", "abrirse"] {
            let mut errors = vec![];
            references(verb, &regular(verb).unwrap(), &mut errors).unwrap();
            assert!(
                errors
                    .iter()
                    .any(|s| s.contains("abierto") && s.contains("abrido"))
            );
        }
    }

    #[test]
    fn published_examples_must_reconstruct_the_sentence_with_the_approved_form() {
        let mut rows: Value = load(Path::new("database/venir/indicative.preterite.json")).unwrap();
        let table = recorded("venir");
        exercise(&table, "indicative.preterite", &rows).unwrap();
        rows[1]["full"] = json!("Nosotros venimos ayer a la estación antes del mediodía.");
        let error = exercise(&table, "indicative.preterite", &rows)
            .unwrap_err()
            .to_string();
        assert!(error.contains("vinimos"));
    }
}
