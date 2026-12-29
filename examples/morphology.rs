//! Inspect esMorph's contextual choices or cross-check stored spellings offline.
use anyhow::Result;
use esmorph::{
    Dictionary, Source,
    anyseg::{Column, Segmenter},
};
use rusqlite::{Connection, OpenFlags};

#[path = "../src/verification.rs"]
mod verification;

fn audit(dict: &Dictionary, path: &str, reference: &str) -> Result<()> {
    let open = |path| Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY);
    let db = open(path)?;
    let lex = open(reference)?;
    let mut query = db.prepare(
        "SELECT normalized, sense FROM entries WHERE kind='form' ORDER BY sense, normalized",
    )?;
    let mut wiktionary =
        lex.prepare("SELECT 1 FROM forms WHERE word=? AND pos='verb' AND lemma=?")?;
    let (mut total, mut multi, mut morph, mut wiki, mut neither) = (0, 0, 0, 0, 0);
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let word: String = row.get(0)?;
        let lemma: String = row.get(1)?;
        if word.contains(' ') {
            multi += 1;
            continue;
        }
        total += 1;
        // Disallow guesses, accent repair and noun readings as corroboration.
        let found = dict.analyze(&word).iter().any(|a| {
            a.source == Source::Dictionary
                && a.lemma == lemma
                && a.word == word
                && dict
                    .ud_tag(a.ud)
                    .is_some_and(|t| matches!(t.pos(), "VERB" | "AUX"))
        });
        let linked = wiktionary.exists([&word, &lemma])?;
        morph += usize::from(found);
        wiki += usize::from(linked);
        if !found && !linked {
            neither += 1;
            println!("Review\t{lemma}\t{word}");
        }
    }
    println!(
        "Single-word forms {total}, esMorph {morph}, Wiktionary {wiki}, neither {neither}, multiword skipped {multi}"
    );
    let mut slots = db.prepare(
        "SELECT v.normalized, f.normalized, c.tense, c.person
        FROM conjugations c JOIN entries v ON c.verb=v.id JOIN entries f ON c.form=f.id",
    )?;
    let mut rows = slots.query([])?;
    let (mut checked, mut matches) = (0, 0);
    while let Some(row) = rows.next()? {
        let lemma: String = row.get(0)?;
        let word: String = row.get(1)?;
        let tense: String = row.get(2)?;
        let person: String = row.get(3)?;
        checked += 1;
        if verification::verified(dict, &word, &lemma, &tense, &person) {
            matches += 1;
        } else {
            println!("Review slot\t{lemma}\t{word}\t{tense}\t{person}");
        }
    }
    println!("Compatible feature bundles {matches}/{checked}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let dict = Dictionary::bundled()?;
    if let [flag, path, reference] = args.as_slice()
        && flag == "--audit"
    {
        return audit(&dict, path, reference);
    }
    let text = args.join(" ");
    anyhow::ensure!(
        !text.is_empty(),
        "Pass Spanish text or --audit data/base.sqlite data/dictionary.sqlite"
    );
    let mut doc = Segmenter::new("es").unwrap().segment(&text);
    dict.annotate(&mut doc)?;
    println!("Input\tAnalysis\tLemma\tPOS\tFeatures\tSource\tDiminutive base\tOther lemmas");
    for i in 0..doc.sentence_count() {
        let range = doc.sentence(i).tokens;
        let surfaces: Vec<_> = doc.tokens()[range.clone()]
            .iter()
            .map(|span| span.slice(&text))
            .collect();
        let ranked = dict.analyze_sentence(&surfaces)?;
        for ((token, surface), choices) in range.zip(surfaces).zip(ranked) {
            let Some(first) = choices.first() else {
                continue;
            };
            let others = choices
                .iter()
                .filter(|a| a.lemma != first.lemma)
                .map(|a| a.lemma.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            let other = others.into_iter().collect::<Vec<_>>().join(", ");
            for (part, w) in doc.token_words(token).enumerate() {
                let col = |c| doc.column(c, w).unwrap_or("");
                if col(Column::Upos) == "PUNCT" {
                    continue;
                }
                println!(
                    "{surface}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    doc.form(w),
                    col(Column::Lemma),
                    col(Column::Upos),
                    col(Column::Feats),
                    first.source.as_str(),
                    if part == 0 {
                        dict.diminutive_of(first).unwrap_or("")
                    } else {
                        ""
                    },
                    if part == 0 { &other } else { "" }
                );
            }
        }
    }
    Ok(())
}
