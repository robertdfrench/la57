// Reference data never becomes part of the library until an import uses it.
use crate::db::Entry;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub struct Dictionary(Connection);

#[derive(Default)]
pub struct Lookup {
    // Only direct definitions can fill an entry. Inflections must keep their
    // own English meanings, even when the infinitive has a single sense.
    pub automatic: Option<String>,
    pub choices: Vec<String>,
}

impl Lookup {
    pub fn apply(&self, mut entry: Entry) -> Entry {
        if entry.meaning.is_empty()
            && let Some(gloss) = &self.automatic
        {
            entry.meaning.clone_from(gloss);
            entry.wiktionary = true;
        }
        entry
    }
}

impl Dictionary {
    pub fn configured() -> Result<Option<Self>> {
        let path = match std::env::var_os("BASE_DICTIONARY") {
            Some(value) if value.is_empty() => return Ok(None),
            Some(value) => PathBuf::from(value),
            None => {
                let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/dictionary.sqlite");
                if !path.try_exists()? {
                    return Ok(None);
                }
                path
            }
        };
        Self::open(&path)
            .map(Some)
            .with_context(|| format!("Cannot read dictionary {}", path.display()))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; BEGIN")?;
        ensure!(
            db.prepare("SELECT 1 FROM metadata WHERE key='format' AND value='base-es-en-v1'")?
                .exists([])?,
            "Unsupported dictionary format"
        );
        Ok(Self(db))
    }

    pub fn lookup(&self, word: &str, pos: &str) -> Result<Lookup> {
        let pos = match pos {
            "NOUN" => "noun",
            "ADJ" => "adj",
            "ADV" => "adv",
            "INTJ" => "intj",
            "VERB" | "AUX" => "verb",
            "PHRASE" => "",
            _ => return Ok(Lookup::default()),
        };
        let mut stmt = self.0.prepare_cached(
            "SELECT gloss, priority, simple FROM senses
             WHERE word=?1 AND (pos=?2 OR ?2='')
             ORDER BY priority DESC, rowid LIMIT 4",
        )?;
        let mut rows = stmt.query([word, pos])?;
        let mut result = Lookup::default();
        let mut count = 0;
        while let Some(row) = rows.next()? {
            count += 1;
            let gloss: String = row.get(0)?;
            if count == 1 && row.get::<_, bool>(2)? {
                result.automatic = Some(gloss.clone());
            } else {
                result.automatic = None;
            }
            let prefix = match row.get::<_, i32>(1)? {
                2 => "(Mexico) ",
                1 => "(Latin America) ",
                _ => "",
            };
            let hint = if gloss.chars().count() > 60 {
                gloss
                    .split_once(" (")
                    .map_or(gloss.as_str(), |(short, _)| short)
            } else {
                &gloss
            };
            let hint = format!("{prefix}{hint}");
            if hint.chars().count() <= 100
                && result.choices.len() < 3
                && !result.choices.contains(&hint)
            {
                result.choices.push(hint);
            }
        }
        // An inflected expression can be attested only under its base form.
        // Offer that reading as context without copying its number or tense.
        if count == 0 && pos.is_empty() {
            let mut linked = self.0.prepare_cached(
                "SELECT DISTINCT f.lemma, s.gloss FROM forms f
                 JOIN senses s ON s.word=f.lemma
                 WHERE f.word=? AND length(s.gloss)<=100
                 ORDER BY s.priority DESC, s.rowid LIMIT 3",
            )?;
            let hints = linked.query_map([word], |row| {
                let lemma: String = row.get(0)?;
                let gloss: String = row.get(1)?;
                Ok(format!("{lemma} — {gloss}"))
            })?;
            result.choices = hints.collect::<rusqlite::Result<_>>()?;
        }
        Ok(result)
    }
}
