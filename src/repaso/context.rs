// Context cards use an attested pairing of a Spanish entry and an English
// prompt. Different examples of that pairing share one review schedule.
use super::{Card, History, Key, Round, Session, dispute, human};
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Serialize)]
pub(super) struct Target {
    pub(super) sentence: i64,
    documents: Vec<super::source::Document>,
    before: String,
    pub(super) text: String,
    after: String,
    expression: bool,
    #[serde(skip)]
    pub(super) translation: String,
}

impl Target {
    pub(super) fn span(&self) -> Range<usize> {
        self.before.len()..self.before.len() + self.text.len()
    }
}

fn folded(text: &str) -> String {
    text.nfc()
        .collect::<String>()
        .to_lowercase()
        .replace('’', "'")
        .replace(['‐', '‑'], "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// Keep original byte offsets for accented or decomposed text. Use whole
// tokens so "spoon" cannot match "spoonful", or "pan" match "pantalla".
struct Words<'a> {
    source: &'a str,
    tokens: Vec<(Range<usize>, String)>,
}

impl<'a> Words<'a> {
    fn new(source: &'a str) -> Self {
        let mut tokens = vec![];
        let mut start = None;
        for (i, c) in source
            .char_indices()
            .chain(std::iter::once((source.len(), ' ')))
        {
            // A gloss must cover the entire compound, e.g. family-friendly.
            let internal_hyphen = matches!(c, '-' | '‐' | '‑')
                && start.is_some()
                && source[i + c.len_utf8()..].starts_with(char::is_alphanumeric);
            if c.is_alphanumeric() || is_combining_mark(c) || internal_hyphen {
                start.get_or_insert(i);
            } else if let Some(begin) = start.take() {
                tokens.push((begin..i, folded(&source[begin..i])));
            }
        }
        Self { source, tokens }
    }

    // Keep the article in the question when the answer requires it. Only
    // cross whitespace, never punctuation or contractions like "del".
    fn matching_article(&self, start: usize, answer: &str) -> Option<usize> {
        let (first, _) = answer.split_once(char::is_whitespace)?;
        let index = self.tokens.partition_point(|(span, _)| span.end <= start);
        let (span, article) = self.tokens[..index].last()?;
        if !self.source[span.end..start].trim().is_empty() {
            return None;
        }
        match (first.to_ascii_lowercase().as_str(), article.as_str()) {
            ("the", "el" | "la" | "los" | "las") | ("a" | "an", "un" | "una") => Some(span.start),
            _ => None,
        }
    }

    fn spans(&self, term: &str) -> Vec<Range<usize>> {
        let needle = folded(term);
        let words = Words::new(&needle);
        let Some((first, rest)) = words.tokens.split_first() else {
            return vec![];
        };
        self.tokens
            .windows(rest.len() + 1)
            .filter_map(|group| {
                if group[0].1 != first.1 {
                    return None;
                }
                let span = group[0].0.start..group[rest.len()].0.end;
                (folded(&self.source[span.clone()]) == needle).then_some(span)
            })
            .collect()
    }

    fn unique_span(&self, term: &str) -> Option<Range<usize>> {
        let mut spans = self.spans(term);
        if spans.len() == 1 { spans.pop() } else { None }
    }
}

struct Example {
    key: Key,
    span: Range<usize>,
    answer: String,
    expression: bool,
    translation: Option<String>,
}

// Traverse only constituent links, including words nested inside expressions.
// Never borrow a translation from another entry with the same spelling.
pub(super) const TERMS: &str = "WITH RECURSIVE parts(id) AS (
    SELECT child FROM links WHERE parent=? AND role='part'
    UNION
    SELECT child FROM parts JOIN entries e USING(id) JOIN links ON parent=parts.id
    WHERE e.kind='expression' AND role='part'
)
SELECT e.id,e.text,e.kind,t.id,t.text
FROM parts CROSS JOIN entries e USING(id)
LEFT JOIN translations tr ON tr.entry_id=e.id LEFT JOIN english_terms t ON t.id=tr.english_id
LEFT JOIN learning v ON v.id=e.id
WHERE v.merged IS NULL AND e.kind IN ('verb','form','expression','word')";

fn examples(
    terms: &mut rusqlite::Statement<'_>,
    reviews: &dispute::Reviews,
    sentence: i64,
    es: &str,
    en: &str,
) -> Result<Vec<Example>> {
    analyze(terms, reviews, sentence, es, en, None)
}

struct Term {
    text: String,
    expression: bool,
    glosses: Vec<(i64, String)>,
}

// Both the study scheduler and the Base inbox use this classification.
// Reading either view never changes the library.
fn analyze(
    terms: &mut rusqlite::Statement<'_>,
    reviews: &dispute::Reviews,
    sentence: i64,
    es: &str,
    en: &str,
    mut inbox: Option<&mut Vec<human::Item>>,
) -> Result<Vec<Example>> {
    let es = Words::new(es);
    let en = Words::new(en);
    let mut rows = terms.query([sentence])?;
    let mut linked = std::collections::BTreeMap::new();
    while let Some(row) = rows.next()? {
        let entry: i64 = row.get(0)?;
        if let std::collections::btree_map::Entry::Vacant(slot) = linked.entry(entry) {
            slot.insert(Term {
                text: row.get(1)?,
                expression: row.get_ref(2)?.as_str()? == "expression",
                glosses: vec![],
            });
        }
        if let Some(id) = row.get::<_, Option<i64>>(3)? {
            linked
                .get_mut(&entry)
                .unwrap()
                .glosses
                .push((id, row.get(4)?));
        }
    }
    let mut matches = vec![];
    let mut targets = HashMap::new();
    for (&entry, term) in &linked {
        let spans = es.spans(&term.text);
        for (prompt, answer) in &term.glosses {
            let meanings = en.spans(answer);
            if meanings.is_empty() || (spans.len() > 1 && spans.len() != meanings.len()) {
                continue;
            }
            for (span, meaning) in spans.iter().cloned().zip(meanings) {
                *targets.entry(span.clone()).or_insert(0) += 1;
                matches.push(Example {
                    key: Key::new(entry, *prompt),
                    span,
                    answer: en.source[meaning].into(),
                    expression: term.expression,
                    translation: None,
                });
            }
        }
    }
    // An expression and each of its constituent words are separate cards.
    // Only competing readings of the very same span are ambiguous.
    matches.retain(|m| targets[&m.span] == 1);
    for m in &mut matches {
        if let Some(start) = es.matching_article(m.span.start, &m.answer) {
            m.span.start = start;
            m.expression = true;
        }
    }
    for (entry, term) in linked {
        let id = (sentence, entry);
        let decision = reviews
            .human
            .decided
            .get(&id)
            .filter(|d| d.front == es.source && d.translation == en.source);
        if let Some(d) = decision {
            matches.retain(|m| m.key.entry != entry);
            if let Some(prompt) = d.prompt {
                matches.push(Example {
                    key: Key::new(entry, prompt),
                    span: d.start..d.start + d.target.len(),
                    answer: d.answer.clone(),
                    expression: term.expression || d.target.split_whitespace().count() > 1,
                    translation: None,
                });
            }
        }
        let model = reviews.human.model.get(&id).filter(|r| r.prompt.is_some());
        if inbox.is_none() && model.is_none() {
            continue;
        }
        // Escalations change the human inbox. In the study view, the
        // dispute hold pauses the example without changing its meaning.
        let escalation = inbox
            .as_ref()
            .and_then(|_| reviews.human.escalated.get(&id));
        if escalation.is_none()
            && (decision.is_some() || matches.iter().any(|m| m.key.entry == entry))
        {
            continue;
        }
        let spans = es.spans(&term.text);
        let reason = if let Some(flag) = escalation {
            flag.explanation.clone()
        } else if spans.is_empty() {
            "The linked term does not match the Spanish wording.".into()
        } else if term.glosses.is_empty() {
            "This term has no saved English meaning.".into()
        } else if spans.iter().any(|s| targets.get(s).is_some_and(|n| *n > 1)) {
            "More than one reading matches this passage.".into()
        } else if spans.len() > 1 {
            "The term repeats and its use is unclear.".into()
        } else {
            "No saved meaning matches the English sentence.".into()
        };
        let mut choices: Vec<_> = term.glosses.into_iter().map(|(_, text)| text).collect();
        choices.sort();
        let span = escalation
            .and_then(|flag| es.spans(&flag.target).into_iter().next())
            .or_else(|| spans.first().cloned())
            .unwrap_or(0..0);
        let item = human::Item {
            sentence,
            entry,
            term: term.text,
            reason,
            choices,
            front: es.source.to_owned(),
            translation: en.source.to_owned(),
            before: es.source[..span.start].to_owned(),
            target: es.source[span].to_owned(),
            escalation: escalation.cloned(),
        };
        // A model answer only fills a gap for this exact source and set of
        // glosses. Human decisions and new dictionary matches take priority.
        if escalation.is_none()
            && let Some(review) = model
            && let Some(prompt) = review.prompt
            && review.input == super::resolve::snapshot(&item)?
        {
            let start = item.before.len();
            matches.push(Example {
                key: Key::new(entry, prompt),
                span: start..start + item.target.len(),
                answer: review.answer.clone(),
                expression: term.expression,
                translation: None,
            });
        } else if let Some(items) = inbox.as_deref_mut() {
            items.push(item);
        }
    }
    for m in &mut matches {
        // Apply only after matching the original linked gloss. A reviewed
        // answer need not be a literal substring of the saved translation.
        if let Some(edit) = reviews.edits.get(&(m.key, sentence))
            && edit.original.front == es.source
            && edit.original.answer == m.answer
            && edit.original.translation == en.source
            && edit.original.target == es.source[m.span.clone()]
        {
            if edit.updated.target != edit.original.target {
                let Some(span) = es.unique_span(&edit.updated.target) else {
                    continue;
                };
                m.span = span;
            }
            m.expression = edit.updated.target.split_whitespace().count() > 1;
            m.answer = edit.updated.answer.clone();
            m.translation = Some(edit.updated.translation.clone());
        }
    }
    Ok(matches)
}

pub(super) fn ambiguous(
    terms: &mut rusqlite::Statement<'_>,
    reviews: &dispute::Reviews,
    sentence: i64,
    es: &str,
    en: &str,
) -> Result<Vec<human::Item>> {
    let mut items = vec![];
    analyze(terms, reviews, sentence, es, en, Some(&mut items))?;
    Ok(items)
}

// A previously issued attempt may have become ambiguous, or a human may
// have changed the answer while the student still had the old card open.
pub(super) fn current(db: &Connection, card: &Card, reviews: &dispute::Reviews) -> Result<bool> {
    let mut stmt = db.prepare(
        "SELECT text,meaning FROM entries WHERE id=? AND kind='sentence' AND trim(meaning)<>''",
    )?;
    let mut rows = stmt.query([card.sentence()])?;
    let Some(row) = rows.next()? else {
        return Ok(false);
    };
    let front = row.get_ref(0)?.as_str()?;
    let en = row.get_ref(1)?.as_str()?;
    if front != card.front {
        return Ok(false);
    }
    let matches = examples(&mut db.prepare(TERMS)?, reviews, card.sentence(), front, en)?;
    Ok(matches.into_iter().any(|m| {
        m.key == card.key
            && m.span == card.context.span()
            && m.answer == card.answer
            && m.translation.as_deref().unwrap_or(en) == card.context.translation
    }))
}

pub(super) fn valid_selection(front: &str, term: &str, before: &str, target: &str) -> bool {
    let Some(tail) = front.strip_prefix(before) else {
        return false;
    };
    if target.is_empty() || !tail.starts_with(target) {
        return false;
    }
    let words = Words::new(front);
    let span = before.len()..before.len() + target.len();
    let originals = words.spans(term);
    words.spans(target).contains(&span)
        && (originals.is_empty()
            || originals
                .iter()
                .any(|s| s.start < span.end && span.start < s.end))
}

pub(super) fn valid_target(sentence: &str, original: &str, proposed: &str) -> bool {
    let words = Words::new(sentence);
    if original == proposed {
        return !words.spans(original).is_empty();
    }
    let (Some(old), Some(new)) = (words.unique_span(original), words.unique_span(proposed)) else {
        return false;
    };
    old.start < new.end && new.start < old.end && &sentence[new] == proposed
}

// A removed example can have an existing schedule. Check only the affected
// meanings and their other attestations, leaving the original history intact.
pub(super) fn unavailable(
    db: &Connection,
    history: &History,
    reviews: &dispute::Reviews,
) -> Result<HashSet<Key>> {
    let mut blocked = HashSet::new();
    if history.is_empty() {
        return Ok(blocked);
    }
    // A held example only blocks the schedule when there is no alternative.
    for &(key, _) in &reviews.held {
        if history.contains_key(&key) {
            blocked.insert(key);
        }
    }
    let mut flagged = db.prepare(
        "SELECT id,text,meaning FROM entries WHERE id IN (SELECT sentence FROM source_issues)",
    )?;
    let mut rows = flagged.query([])?;
    let mut terms = db.prepare(TERMS)?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        for m in examples(
            &mut terms,
            reviews,
            id,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
        )? {
            if history.contains_key(&m.key) && crate::issues::overlaps(db, id, m.span)? {
                blocked.insert(m.key);
            }
        }
    }
    if blocked.is_empty() {
        return Ok(blocked);
    }
    let mut alternatives = db.prepare(
        "WITH RECURSIVE parents(id) AS (
            SELECT ? UNION SELECT parent FROM parents JOIN links ON child=parents.id
            JOIN entries ON entries.id=parent WHERE role='part' AND entries.kind IN ('expression','sentence')
         ) SELECT id,text,meaning FROM parents JOIN entries USING(id) WHERE kind='sentence' AND meaning<>''",
    )?;
    for key in blocked.clone() {
        let mut rows = alternatives.query([key.entry])?;
        'sources: while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            for m in examples(
                &mut terms,
                reviews,
                id,
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
            )? {
                if m.key == key
                    && !reviews.held.contains(&(key, id))
                    && !crate::issues::overlaps(db, id, m.span)?
                {
                    blocked.remove(&key);
                    break 'sources;
                }
            }
        }
    }
    Ok(blocked)
}

#[derive(Serialize)]
pub(super) struct Completion {
    completed: usize,
    total: usize,
    percent: usize,
}

// Use exactly the meanings selectable in practice, once per scheduling key.
// A temporary dispute pauses practice without changing the denominator.
pub(super) fn completion(
    db: &Connection,
    document: i64,
    history: &History,
    reviews: &dispute::Reviews,
) -> Result<Completion> {
    let mut sentences = db.prepare_cached(
        "SELECT id,text,meaning,id IN (SELECT sentence FROM source_issues)
         FROM entries WHERE kind='sentence' AND trim(meaning)<>'' AND id IN (
           SELECT l.child FROM links l JOIN entries d ON l.parent=d.id
           WHERE l.parent=? AND d.kind='document' AND l.role='part'
         )",
    )?;
    let mut terms = db.prepare_cached(TERMS)?;
    let mut keys = HashSet::new();
    let mut rows = sentences.query([document])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let flagged: bool = row.get(3)?;
        for m in examples(
            &mut terms,
            reviews,
            id,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
        )? {
            if !flagged || !crate::issues::overlaps(db, id, m.span)? {
                keys.insert(m.key);
            }
        }
    }
    let total = keys.len();
    let completed = keys
        .iter()
        .filter(|key| history.get(key).is_some_and(|p| p.correct > 0))
        .count();
    // Round down so 94.9% never looks unlocked.
    let percent = (completed * 100).checked_div(total).unwrap_or(0);
    Ok(Completion {
        completed,
        total,
        percent,
    })
}

pub(super) fn prepare(
    db: &Connection,
    round: Round,
    history: &History,
    now: u64,
) -> Result<Session> {
    // A null filter allows the whole library. An empty list means the
    // configured queue currently has no eligible documents.
    let mut sentences = db.prepare(
        "SELECT id,text,meaning,id IN (SELECT sentence FROM source_issues)
         FROM entries WHERE kind='sentence' AND trim(meaning)<>''
         AND (?1 IS NULL OR id IN (
            SELECT child FROM links WHERE role='part'
            AND parent IN (SELECT value FROM json_each(?1))
         ))
         ORDER BY (id IS ?2) DESC,random()",
    )?;
    let reviews = dispute::reviews(db)?;
    let blocked = unavailable(db, history, &reviews)?;
    let mut terms = db.prepare(TERMS)?;
    // Deduplicate by meaning across examples, never by source sentence.
    let mut choices = HashMap::new();
    let mut due = HashSet::new();
    let mut next_due = None;
    for (&key, p) in history {
        if blocked.contains(&key) {
            continue;
        }
        if p.due <= now {
            due.insert(key);
        } else {
            next_due = Some(p.due.min(next_due.unwrap_or(p.due)));
        }
    }
    // Only new cards are restricted to unlocked documents.
    let mut unlocked = Vec::new();
    for reviewing in [true, false] {
        if reviewing && due.is_empty() {
            continue;
        }
        if choices.len() >= round.size {
            break;
        }
        let filter = if reviewing || round.queue.is_empty() {
            None
        } else {
            for &id in &round.queue {
                let progress = completion(db, id, history, &reviews)?;
                if progress.total == 0 {
                    continue;
                }
                unlocked.push(id);
                if progress.percent < 95 {
                    break;
                }
            }
            Some(serde_json::to_string(&unlocked)?)
        };
        let mut rows = sentences.query(rusqlite::params![filter, round.first])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let es = row.get_ref(1)?.as_str()?;
            let en = row.get_ref(2)?.as_str()?;
            let flagged: bool = row.get(3)?;
            for m in examples(&mut terms, &reviews, id, es, en)? {
                let eligible = if reviewing {
                    due.contains(&m.key)
                } else {
                    !history.contains_key(&m.key)
                };
                if !eligible
                    || reviews.held.contains(&(m.key, id))
                    || (flagged && crate::issues::overlaps(db, id, m.span.clone())?)
                {
                    continue;
                }
                let std::collections::hash_map::Entry::Vacant(slot) = choices.entry(m.key) else {
                    continue;
                };
                due.remove(&m.key);
                let priority = (
                    !reviewing,
                    history.get(&m.key).map_or(0, |p| p.due),
                    round.first != Some(id),
                    fastrand::u64(..),
                );
                let target = Target {
                    sentence: id,
                    documents: vec![],
                    before: es[..m.span.start].into(),
                    text: es[m.span.clone()].into(),
                    after: es[m.span.end..].into(),
                    expression: m.expression,
                    translation: m.translation.unwrap_or_else(|| en.into()),
                };
                slot.insert((priority, target, m.answer));
            }
            if (reviewing && due.is_empty()) || (!reviewing && choices.len() >= round.size) {
                break;
            }
        }
    }
    let mut choices: Vec<_> = choices.into_iter().collect();
    choices.sort_unstable_by_key(|(_, (priority, _, _))| *priority);
    let mut cards = vec![];
    for (key, (_, mut target, answer)) in choices {
        let fresh = super::progress::Progress::default();
        let p = history.get(&key).unwrap_or(&fresh);
        target.documents = super::source::documents(db, target.sentence)?;
        if p.reviews() == 0 && !unlocked.is_empty() {
            target.documents.sort_by_key(|d| {
                unlocked
                    .iter()
                    .position(|id| *id == d.id)
                    .unwrap_or(usize::MAX)
            });
        }
        cards.push(Card {
            id: format!("{:032x}", fastrand::u128(..)),
            key,
            front: format!("{}{}{}", target.before, target.text, target.after),
            reviews: p.reviews(),
            answer,
            next_days: p.next_days(),
            answered: false,
            context: target,
        });
        if cards.len() == round.size {
            break;
        }
    }
    Ok(Session { cards, next_due })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, Entry};
    use crate::repaso::progress::Progress;

    #[test]
    fn spans_respect_accents_word_boundaries_and_repetition() {
        let text = "—¿Dónde está el nin\u{303}o?";
        let words = Words::new(text);
        assert_eq!(&text[words.unique_span("niño").unwrap()], "nin\u{303}o");
        assert!(words.unique_span("nino").is_none());
        assert!(Words::new("La pantalla.").unique_span("pan").is_none());
        assert!(
            Words::new("El papa no es una papa.")
                .unique_span("papa")
                .is_none()
        );
        assert!(Words::new("a spoonful").unique_span("spoon").is_none());
        assert_eq!(
            Words::new("¡Me   caes bien!").unique_span("me caes bien"),
            Some(2..16)
        );
    }

    fn add(db: &Connection, es: &str, en: &str, term: &str, gloss: &str) -> i64 {
        let mut sentence = Entry::new("sentence", es);
        sentence.meaning = en.into();
        let mut target = Entry::new(
            if term.contains(' ') {
                "expression"
            } else {
                "word"
            },
            term,
        );
        target.meaning = gloss.into();
        sentence.parts.push(target);
        db::add(db, &sentence).unwrap()
    }
    fn round(first: i64) -> Round {
        Round {
            size: 20,
            queue: vec![],
            first: Some(first),
        }
    }

    #[test]
    fn required_article_is_part_of_the_underlined_phrase() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let es = "EN EL BAJÍO CONVERGEN EL UNDERGROUND Y LA DIRECCIÓN.";
        let id = add(
            &db,
            es,
            "The underground and management meet in the Bajío.",
            "underground",
            "the underground; underground community",
        );
        let session = prepare(&db, round(id), &History::new(), 100)?;
        let card = &session.cards[0];
        let target = &card.context;
        assert_eq!(target.text, "EL UNDERGROUND");
        assert!(target.expression);
        assert_eq!(
            format!("{}{}{}", target.before, target.text, target.after),
            es
        );
        assert_eq!(card.answer, "The underground");
        crate::issues::detected(&db, id, es, "EL UNDER", "Bad article")?;
        assert!(
            prepare(&db, round(id), &History::new(), 100)?
                .cards
                .is_empty()
        );
        assert_eq!(
            card.key.entry,
            db::find(&db, "word", "underground", "")?.unwrap()
        );
        Ok(())
    }

    #[test]
    fn source_issue_blocks_only_overlapping_examples_and_keeps_the_schedule() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let es = "Rompió el jueves diplomáticas con Cuba.";
        let en = "It broke diplomatic ties with Cuba on Thursday.";
        let id = add(&db, es, en, "diplomáticas", "diplomatic");
        let initial = prepare(&db, round(id), &History::new(), 100)?
            .cards
            .remove(0);
        let mut history = History::new();
        history.insert(
            initial.key,
            Progress {
                due: 120,
                missed: 1,
                ..Default::default()
            },
        );
        crate::issues::detected(&db, id, es, "diplomáticas", "Missing noun")?;
        add(&db, es, en, "jueves", "Thursday");
        let blocked = prepare(&db, round(id), &history, 100)?;
        assert_eq!(blocked.next_due, None);
        assert_eq!(blocked.cards.len(), 1);
        assert_eq!(blocked.cards[0].answer, "Thursday");
        assert!(unavailable(&db, &history, &dispute::reviews(&db)?)?.contains(&initial.key));
        let other = add(
            &db,
            "Notas diplomáticas.",
            "Diplomatic notes.",
            "diplomáticas",
            "diplomatic",
        );
        let due = prepare(&db, round(id), &history, 130)?;
        assert_eq!(due.cards[0].key, initial.key);
        assert_eq!(due.cards[0].reviews, 1);
        assert_eq!(due.cards[0].context.sentence, other);
        assert!(unavailable(&db, &history, &dispute::reviews(&db)?)?.is_empty());
        Ok(())
    }

    #[test]
    fn articles_must_be_adjacent_and_match_the_answer() {
        for (prefix, answer, expected) in [
            ("las ", "the houses", Some(0)),
            ("Veo una\n", "an apple", Some(4)),
            ("Un ", "a dog", Some(0)),
            ("La ", "house", None),
            ("la ", "a house", None),
            ("Él ", "the man", None),
            ("del ", "the country", None),
            ("la, ", "the house", None),
            ("la gran ", "the house", None),
        ] {
            let words = Words::new(prefix);
            assert_eq!(
                words.matching_article(prefix.len(), answer),
                expected,
                "{prefix}"
            );
        }
    }

    #[test]
    fn hyphenated_gloss_is_a_distinct_meaning() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let id = add(
            &db,
            "Un lugar familiar.",
            "A family-friendly place.",
            "familiar",
            "family; familial; family-friendly",
        );
        add(
            &db,
            "Una casa familiar.",
            "A family home.",
            "familiar",
            "family",
        );
        let session = prepare(&db, round(id), &History::new(), 100)?;
        assert_eq!(session.cards.len(), 2);
        assert_eq!(session.cards[0].answer, "family-friendly");
        assert_eq!(session.cards[1].answer, "family");
        assert_ne!(session.cards[0].key.prompt, session.cards[1].key.prompt);
        let words = Words::new("A family‑friendly place.");
        assert!(words.unique_span("family").is_none());
        assert!(words.unique_span("friendly").is_none());
        assert!(words.unique_span("family-friendly").is_some());
        Ok(())
    }

    #[test]
    fn selects_one_contextual_gloss_and_schedules_by_sense() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let bank = add(
            &db,
            "Cerraron el banco.",
            "They closed the bank.",
            "banco",
            "bank; bench",
        );
        let bench = add(
            &db,
            "Me senté en el banco.",
            "I sat on the bench.",
            "banco",
            "bank; bench",
        );
        let alternative = add(
            &db,
            "El banco es azul.",
            "The bench is blue.",
            "banco",
            "bank; bench",
        );
        add(
            &db,
            "Veo el banco.",
            "I see the bench and the bank.",
            "banco",
            "bank; bench",
        );
        add(
            &db,
            "Vamos al banco.",
            "Let's go there.",
            "banco",
            "bank; bench",
        );
        add(
            &db,
            "El banco y otro banco.",
            "The bank and another one.",
            "banco",
            "bank; bench",
        );
        crate::learning::refresh(&db)?;
        let first = prepare(&db, round(bench), &History::new(), 100)?;
        assert_eq!(first.cards.len(), 2);
        let card = &first.cards[0];
        assert_eq!(card.answer, "bench");
        assert_eq!(card.context.text, "banco");
        assert!(!serde_json::to_string(card)?.contains("bench"));
        assert_eq!(first.cards[1].answer, "bank");
        assert_ne!(card.key, first.cards[1].key);
        let mut history = History::new();
        history.insert(
            card.key,
            Progress {
                due: 120,
                missed: 1,
                ..Default::default()
            },
        );
        let later = prepare(&db, round(alternative), &history, 110)?;
        assert_eq!(later.cards.len(), 1);
        assert_eq!(later.cards[0].answer, "bank");
        assert_eq!(later.next_due, Some(120));
        let due = prepare(&db, round(alternative), &history, 120)?;
        assert_eq!(due.cards[0].key, card.key);
        assert_eq!(due.cards[0].context.sentence, alternative);
        assert_eq!(due.cards[1].context.sentence, bank);
        Ok(())
    }

    #[test]
    fn queue_limits_new_examples_but_preserves_due_reviews() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let first = add(&db, "El cielo azul.", "The blue sky.", "azul", "blue");
        let selected = add(&db, "La casa azul.", "The blue house.", "azul", "blue");
        let other = add(&db, "El perro negro.", "The black dog.", "negro", "black");
        let doc = db::ensure_entry(&db, &Entry::new("document", "Uno"), "La casa azul.")?;
        let newer = db::ensure_entry(&db, &Entry::new("document", "Dos"), "La casa azul.")?;
        for id in [doc, newer] {
            db::link(&db, id, selected, "part", 1)?;
        }
        let all = prepare(&db, round(first), &History::new(), 50)?;
        assert_eq!(all.cards.len(), 2);
        assert_eq!(all.cards[1].sentence(), other);
        let round = || Round {
            queue: vec![doc],
            ..round(first)
        };
        let mut history = History::new();
        let picks = prepare(&db, round(), &history, 50)?;
        let card = &picks.cards[0];
        assert_eq!(card.sentence(), selected);
        assert_eq!(card.context.documents[0].id, doc);
        assert_eq!(picks.cards.len(), 1);
        let missed = |due| Progress {
            due,
            missed: 1,
            ..Default::default()
        };
        history.insert(all.cards[1].key, missed(10));
        let mixed = prepare(&db, round(), &history, 50)?;
        assert_eq!(mixed.cards[0].sentence(), other);
        assert_eq!(mixed.cards[1].sentence(), selected);
        assert_eq!(mixed.cards[1].reviews, 0);
        history.insert(card.key, missed(40));
        let due = prepare(&db, round(), &history, 50)?;
        assert_eq!(due.cards[0].sentence(), other);
        assert_eq!(due.cards[1].sentence(), first);
        let early = prepare(&db, round(), &history, 20)?;
        assert_eq!(early.cards.len(), 1);
        assert_eq!(early.cards[0].sentence(), other);
        assert_eq!(early.next_due, Some(40));
        Ok(())
    }

    #[test]
    fn queue_unlocks_at_nineteen_of_twenty_and_never_blocks_reviews() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let document = |name: &str| db::ensure_entry(&db, &Entry::new("document", name), name);
        let first = document("Uno")?;
        let second = document("Dos")?;
        let third = document("Tres")?;
        let empty = document("Vacío")?;
        for i in 0..20 {
            let id = add(
                &db,
                &format!("La casa{i}."),
                &format!("The house{i}."),
                &format!("casa{i}"),
                &format!("house{i}"),
            );
            db::link(&db, first, id, "part", i)?;
        }
        let two = add(&db, "Coche rojo.", "Red car.", "rojo", "red");
        let three = add(&db, "Cielo azul.", "Blue sky.", "azul", "blue");
        db::link(&db, second, two, "part", 0)?;
        db::link(&db, third, three, "part", 0)?;
        let outside = add(&db, "Gato negro.", "Black cat.", "negro", "black");
        let queued = || Round {
            queue: vec![empty, first, second, third],
            ..round(three)
        };
        let mut history = History::new();
        let intro = prepare(&db, queued(), &history, 1)?;
        assert_eq!(intro.cards.len(), 20);
        assert!(
            intro
                .cards
                .iter()
                .all(|c| c.context.documents[0].id == first)
        );
        for c in intro.cards.iter().take(18) {
            history.insert(
                c.key,
                Progress {
                    correct: 1,
                    missed: 1,
                    due: 500,
                    ..Default::default()
                },
            );
        }
        let missed = intro.cards[18].key;
        history.insert(
            missed,
            Progress {
                missed: 1,
                due: 20,
                ..Default::default()
            },
        );
        let due = prepare(&db, round(three), &History::new(), 1)?
            .cards
            .remove(0);
        assert_eq!(due.sentence(), three);
        history.insert(
            due.key,
            Progress {
                missed: 1,
                due: 10,
                ..Default::default()
            },
        );
        let locked = prepare(&db, queued(), &history, 30)?;
        assert_eq!(locked.cards.len(), 3);
        assert_eq!(locked.cards[0].sentence(), three);
        assert_eq!(locked.cards[1].key, missed);
        assert_eq!(locked.cards[2].key, intro.cards[19].key);
        history.get_mut(&missed).unwrap().correct = 1;
        history.get_mut(&missed).unwrap().due = 500;
        history.remove(&due.key);
        let open = prepare(&db, queued(), &history, 30)?;
        assert_eq!(open.cards.len(), 2);
        assert!(open.cards.iter().any(|c| c.sentence() == two));
        assert!(open.cards.iter().any(|c| c.key == intro.cards[19].key));
        assert!(
            open.cards
                .iter()
                .all(|c| c.sentence() != outside && c.sentence() != three)
        );
        let reordered = Round {
            queue: vec![third, first, second],
            ..queued()
        };
        let picks = prepare(&db, reordered, &history, 30)?;
        assert_eq!(picks.cards.len(), 1);
        assert_eq!(picks.cards[0].sentence(), three);
        Ok(())
    }

    #[test]
    fn completion_shares_meanings_and_deduplicates_repeated_examples() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let a = add(&db, "El cielo azul.", "The blue sky.", "azul", "blue");
        let b = add(&db, "La casa azul.", "The blue house.", "azul", "blue");
        let c = add(&db, "El coche rojo.", "The red car.", "rojo", "red");
        let first = db::ensure_entry(&db, &Entry::new("document", "Uno"), "uno")?;
        let second = db::ensure_entry(&db, &Entry::new("document", "Dos"), "dos")?;
        for (pos, id) in [a, a, b, c].into_iter().enumerate() {
            db::link(&db, first, id, "part", pos)?;
        }
        db::link(&db, second, b, "part", 0)?;
        let picks = prepare(&db, round(a), &History::new(), 0)?;
        let blue = picks.cards[0].key;
        let red = picks.cards[1].key;
        let history = History::from([
            (
                blue,
                Progress {
                    correct: 1,
                    missed: 4,
                    ..Default::default()
                },
            ),
            (
                red,
                Progress {
                    missed: 2,
                    ..Default::default()
                },
            ),
        ]);
        let mut reviews = dispute::reviews(&db)?;
        reviews.held.insert((red, c));
        let check = |doc| -> Result<_> {
            let s = completion(&db, doc, &history, &reviews)?;
            Ok((s.completed, s.total, s.percent))
        };
        assert_eq!(check(first)?, (1, 2, 50));
        assert_eq!(check(second)?, (1, 1, 100));
        crate::issues::detected(&db, c, "El coche rojo.", "rojo", "Test flag")?;
        assert_eq!(check(first)?, (1, 1, 100));
        Ok(())
    }

    #[test]
    fn repeated_words_share_one_card_and_can_use_an_unflagged_occurrence() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let sentence = "Pan y más pan.";
        let id = add(&db, sentence, "Bread and more bread.", "pan", "bread");
        let picks = prepare(&db, round(id), &History::new(), 0)?;
        assert_eq!(picks.cards.len(), 1);
        assert_eq!(picks.cards[0].context.text, "Pan");
        crate::issues::detected(&db, id, sentence, "Pan y", "Test flag")?;
        let picks = prepare(&db, round(id), &History::new(), 0)?;
        assert_eq!(picks.cards.len(), 1);
        assert_eq!(picks.cards[0].context.before, "Pan y más ");
        assert!(valid_target(sentence, "pan", "pan"));
        Ok(())
    }

    #[test]
    fn one_sentence_fills_a_round_and_overflow_keeps_its_own_schedule() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let term = |kind: &str, text: &str, meaning: &str| {
            let mut e = Entry::new(kind, text);
            e.meaning = meaning.into();
            e
        };
        let mut sentence = term(
            "sentence",
            "Quiero comer pan fresco con leche y beber agua hoy.",
            "I want to eat fresh bread with milk and drink water today.",
        );
        let mut want = term("form", "quiero", "I want");
        want.sense = "querer".into();
        let mut bread = term("expression", "pan fresco", "fresh bread");
        bread.parts = vec![
            term("word", "pan", "bread"),
            term("word", "fresco", "fresh"),
        ];
        let mut eat = term("expression", "comer pan fresco", "to eat fresh bread");
        eat.parts = vec![term("verb", "comer", "to eat"), bread];
        let mut with = term("word", "con", "with");
        with.label = "Preposition".into();
        sentence.parts = vec![
            want,
            eat,
            with,
            term("word", "leche", "milk"),
            term("word", "y", "and"),
            term("verb", "beber", "drink"),
            term("word", "agua", "water"),
            term("word", "hoy", "today"),
        ];
        let id = db::add(&db, &sentence)?;
        let doc = db::ensure_entry(&db, &Entry::new("document", "Comida"), &sentence.text)?;
        db::link(&db, doc, id, "part", 0)?;
        let ten = || Round {
            size: 10,
            queue: vec![doc],
            ..round(id)
        };
        let mut history = History::new();
        let first = prepare(&db, ten(), &history, 50)?;
        assert_eq!(first.cards.len(), 10);
        for card in &first.cards {
            assert_eq!(card.sentence(), id);
            history.insert(
                card.key,
                Progress {
                    correct: 1,
                    streak: 1,
                    due: 100,
                    ..Default::default()
                },
            );
        }
        assert_eq!(history.len(), 10);
        let counts = completion(&db, doc, &history, &dispute::reviews(&db)?)?;
        assert_eq!((counts.completed, counts.total), (10, 12));
        let rest = prepare(&db, ten(), &history, 60)?;
        assert_eq!(rest.cards.len(), 2);
        assert!(rest.cards.iter().all(|c| !history.contains_key(&c.key)));
        let targets: HashSet<_> = first
            .cards
            .iter()
            .chain(&rest.cards)
            .map(|c| c.context.text.as_str())
            .collect();
        assert_eq!(
            targets,
            HashSet::from([
                "Quiero",
                "comer pan fresco",
                "comer",
                "pan fresco",
                "pan",
                "fresco",
                "con",
                "leche",
                "y",
                "beber",
                "agua",
                "hoy"
            ])
        );
        let due = first.cards[0].key;
        history.get_mut(&due).unwrap().due = 70;
        let mixed = prepare(&db, ten(), &history, 70)?;
        assert_eq!(mixed.cards.len(), 3);
        assert_eq!(mixed.cards[0].key, due);
        assert!(mixed.cards[1..].iter().all(|c| c.reviews == 0));
        Ok(())
    }

    #[test]
    fn idiom_can_be_practiced_as_a_phrase() -> Result<()> {
        let db = db::open(":memory:")?;
        db.execute_batch(include_str!("../schema.sql"))?;
        let id = add(
            &db,
            "¡Ahora sí me caes bien, americano!",
            "Now I like you, American!",
            "me caes bien",
            "I like you",
        );
        crate::learning::refresh(&db)?;
        let session = prepare(&db, round(id), &History::new(), 1)?;
        let c = &session.cards[0];
        let target = &c.context;
        assert!(target.expression);
        assert_eq!(target.text, "me caes bien");
        assert_eq!(
            format!("{}{}{}", target.before, target.text, target.after),
            c.front
        );
        assert_eq!(c.answer, "I like you");
        Ok(())
    }
}
