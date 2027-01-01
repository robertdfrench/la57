// Context cards use an attested pairing of a Spanish entry and an English
// prompt. Different examples of that pairing share one review schedule.
use super::{Card, Direction, History, Key, Round, Session, dispute};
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

    fn unique_span(&self, term: &str) -> Option<Range<usize>> {
        let needle = folded(term);
        let words = Words::new(&needle);
        let (first, rest) = words.tokens.split_first()?;
        let mut spans = self.tokens.windows(rest.len() + 1).filter_map(|group| {
            if group[0].1 != first.1 {
                return None;
            }
            let span = group[0].0.start..group[rest.len()].0.end;
            (folded(&self.source[span.clone()]) == needle).then_some(span)
        });
        let span = spans.next()?;
        spans.next().is_none().then_some(span)
    }
}

struct Example {
    key: Key,
    span: Range<usize>,
    answer: String,
    expression: bool,
    opaque: bool,
    translation: Option<String>,
}

// Traverse only constituent links, including words nested inside expressions.
// Never borrow a translation from another entry with the same spelling.
const TERMS: &str = "WITH RECURSIVE parts(id) AS (
    SELECT child FROM links WHERE parent=? AND role='part'
    UNION
    SELECT child FROM parts JOIN entries e USING(id) JOIN links ON parent=parts.id
    WHERE e.kind='expression' AND role='part'
)
SELECT e.id,e.text,e.kind,t.id,t.text
FROM parts CROSS JOIN entries e USING(id)
JOIN translations tr ON tr.entry_id=e.id JOIN english_terms t ON t.id=tr.english_id
LEFT JOIN learning v ON v.id=e.id
WHERE v.merged IS NULL AND coalesce(v.class,'')=''
  AND (e.kind IN ('verb','form','expression') OR
       (e.kind='word' AND e.label IN ('','Word','Noun','Adjective','Adverb','Interjection')))
  AND e.normalized<>t.normalized";

fn examples(
    terms: &mut rusqlite::Statement<'_>,
    opaque: &HashSet<i64>,
    reviews: &dispute::Reviews,
    sentence: i64,
    es: &str,
    en: &str,
) -> Result<Vec<Example>> {
    let es = Words::new(es);
    let en = Words::new(en);
    if es.tokens.len() < 2 {
        return Ok(vec![]);
    }
    let mut rows = terms.query([sentence])?;
    let mut matches = vec![];
    let mut targets = HashMap::new();
    let mut prompts = HashMap::new();
    while let Some(row) = rows.next()? {
        let entry = row.get(0)?;
        let text = row.get_ref(1)?.as_str()?;
        let expression = row.get_ref(2)?.as_str()? == "expression";
        let prompt = row.get(3)?;
        let answer = row.get_ref(4)?.as_str()?;
        if answer.split_whitespace().count() > 5
            || text.split_whitespace().count() > 5
            || matches!(
                answer.to_ascii_lowercase().as_str(),
                "a" | "the"
                    | "is"
                    | "are"
                    | "be"
                    | "was"
                    | "were"
                    | "to"
                    | "in"
                    | "of"
                    | "it"
                    | "or"
                    | "and"
            )
        {
            continue;
        }
        let Some(span) = es.unique_span(text) else {
            continue;
        };
        let Some(meaning) = en.unique_span(answer) else {
            continue;
        };
        *targets.entry(span.clone()).or_insert(0) += 1;
        *prompts.entry(prompt).or_insert(0) += 1;
        matches.push(Example {
            key: Key {
                entry,
                from: Direction::Context,
                prompt: Some(prompt),
            },
            span,
            answer: en.source[meaning].into(),
            expression,
            opaque: expression && opaque.contains(&entry),
            translation: None,
        });
    }
    matches.retain(|m| targets[&m.span] == 1 && prompts[&m.key.prompt.unwrap()] == 1);
    // Keep idioms intact. Prefer individual words over transparent phrases.
    let idioms: Vec<_> = matches
        .iter()
        .filter(|m| m.opaque)
        .map(|m| m.span.clone())
        .collect();
    let has_word = matches.iter().any(|m| !m.expression);
    matches.retain(|m| {
        m.opaque
            || (!m.expression || !has_word)
                && !idioms
                    .iter()
                    .any(|span| span.start <= m.span.start && span.end >= m.span.end)
    });
    matches.retain(|m| !reviews.held.contains(&(m.key, sentence)));
    // Expand only the displayed span after choosing the vocabulary item.
    // Its entry, English prompt and review schedule stay the same.
    for m in &mut matches {
        if let Some(start) = es.matching_article(m.span.start, &m.answer) {
            m.span.start = start;
            m.expression = true;
        }
        // Apply only after matching the original linked gloss. A reviewed
        // answer need not be a literal substring of the saved translation.
        if let Some(edit) = reviews.edits.get(&(m.key, sentence))
            && edit.original.front == es.source
            && edit.original.answer == m.answer
            && edit.original.translation.as_deref() == Some(en.source)
            && edit.original.target.as_deref() == Some(&es.source[m.span.clone()])
            && let Some(text) = &edit.updated.target
            && let Some(span) = es.unique_span(text)
        {
            m.span = span;
            m.expression = text.split_whitespace().count() > 1;
            m.answer = edit.updated.answer.clone();
            m.translation = edit.updated.translation.clone();
        }
    }
    Ok(matches)
}

pub(super) fn valid_target(sentence: &str, original: &str, proposed: &str) -> bool {
    let words = Words::new(sentence);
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
    opaque: &HashSet<i64>,
    reviews: &dispute::Reviews,
) -> Result<HashSet<Key>> {
    let mut blocked = HashSet::new();
    if history.is_empty() {
        return Ok(blocked);
    }
    // A held example only blocks the schedule when there is no alternative.
    for &(key, _) in &reviews.held {
        if key.from == Direction::Context && history.contains_key(&key) {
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
            opaque,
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
                opaque,
                reviews,
                id,
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
            )? {
                if m.key == key && !crate::issues::overlaps(db, id, m.span)? {
                    blocked.remove(&key);
                    break 'sources;
                }
            }
        }
    }
    Ok(blocked)
}

pub(super) fn opaque_expressions(db: &Connection) -> Result<HashSet<i64>> {
    Ok(db
        .prepare("SELECT id FROM learning_values WHERE expression AND score>=70")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn prepare(
    db: &Connection,
    round: Round,
    history: &History,
    now: u64,
) -> Result<Session> {
    let mut sentences = db.prepare(&format!(
        "SELECT id,text,meaning,id IN (SELECT sentence FROM source_issues),{} AS focused
         FROM entries WHERE kind='sentence' AND trim(meaning)<>''
         ORDER BY focused DESC,(id IS ?2) DESC,random()",
        super::source::FOCUSED
    ))?;
    let opaque = opaque_expressions(db)?;
    let reviews = dispute::reviews(db)?;
    let blocked = unavailable(db, history, &opaque, &reviews)?;
    let mut terms = db.prepare(TERMS)?;
    let mut choices = HashMap::new();
    let mut due = HashSet::new();
    let mut next_due = None;
    for (&key, p) in history {
        if key.from != Direction::Context || blocked.contains(&key) {
            continue;
        }
        if p.due <= now {
            due.insert(key);
        } else {
            next_due = Some(p.due.min(next_due.unwrap_or(p.due)));
        }
    }
    // Sample due meanings across the whole library. Only the new-card pass
    // prefers focused examples, before deduplicating by meaning.
    let mut sources = HashSet::new();
    for reviewing in [true, false] {
        if reviewing && due.is_empty() {
            continue;
        }
        if choices.len() >= round.size {
            break;
        }
        let focus: &[i64] = if reviewing { &[] } else { &round.focus };
        let mut rows = sentences.query(rusqlite::params![
            serde_json::to_string(focus)?,
            round.first
        ])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let es = row.get_ref(1)?.as_str()?;
            let en = row.get_ref(2)?.as_str()?;
            let flagged: bool = row.get(3)?;
            let focused: bool = row.get(4)?;
            for m in examples(&mut terms, &opaque, &reviews, id, es, en)? {
                let eligible = if reviewing {
                    due.contains(&m.key)
                } else {
                    !history.contains_key(&m.key)
                };
                if !eligible || (flagged && crate::issues::overlaps(db, id, m.span.clone())?) {
                    continue;
                }
                let std::collections::hash_map::Entry::Vacant(slot) = choices.entry(m.key) else {
                    continue;
                };
                due.remove(&m.key);
                let priority = (
                    !reviewing,
                    history.get(&m.key).map_or(0, |p| p.due),
                    !focused,
                    round.first != Some(id),
                    round.first == Some(id) && !m.opaque,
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
                sources.insert(id);
                slot.insert((priority, target, m.answer));
            }
            if (reviewing && due.is_empty()) || (!reviewing && sources.len() >= round.size) {
                break;
            }
        }
    }
    let mut choices: Vec<_> = choices.into_iter().collect();
    choices.sort_unstable_by_key(|(_, (priority, _, _))| *priority);
    let mut seen = HashSet::new();
    let mut cards = vec![];
    for (key, (_, mut target, answer)) in choices {
        let fresh = super::progress::Progress::default();
        let p = history.get(&key).unwrap_or(&fresh);
        if !seen.insert(target.sentence) && p.reviews() == 0 {
            continue;
        }
        target.documents = super::source::documents(db, target.sentence)?;
        if p.reviews() == 0 {
            target
                .documents
                .sort_by_key(|d| !round.focus.contains(&d.id));
        }
        cards.push(Card {
            id: format!("{:032x}", fastrand::u128(..)),
            key,
            front: format!("{}{}{}", target.before, target.text, target.after),
            original_front: None,
            original_answer: None,
            reviews: p.reviews(),
            answer,
            next_days: p.next_days(),
            answered: false,
            context: Some(target),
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
            from: Some(Direction::Context),
            focus: vec![],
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
        let target = card.context.as_ref().unwrap();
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
        assert!(
            unavailable(
                &db,
                &history,
                &opaque_expressions(&db)?,
                &dispute::reviews(&db)?
            )?
            .contains(&initial.key)
        );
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
        assert_eq!(due.cards[0].context.as_ref().unwrap().sentence, other);
        assert!(
            unavailable(
                &db,
                &history,
                &opaque_expressions(&db)?,
                &dispute::reviews(&db)?
            )?
            .is_empty()
        );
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
        assert_eq!(card.context.as_ref().unwrap().text, "banco");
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
        assert_eq!(due.cards[0].context.as_ref().unwrap().sentence, alternative);
        assert_eq!(due.cards[1].context.as_ref().unwrap().sentence, bank);
        Ok(())
    }

    #[test]
    fn focus_only_selects_new_examples() -> Result<()> {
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
        let round = || Round {
            focus: vec![doc],
            ..round(first)
        };
        let mut history = History::new();
        let picks = prepare(&db, round(), &history, 50)?;
        let card = &picks.cards[0];
        assert_eq!(card.sentence(), selected);
        assert_eq!(card.context.as_ref().unwrap().documents[0].id, doc);
        assert_eq!(picks.cards[1].sentence(), other);
        let missed = |due| Progress {
            due,
            missed: 1,
            ..Default::default()
        };
        history.insert(picks.cards[1].key, missed(10));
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
    fn opaque_phrases_are_kept_together() -> Result<()> {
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
        let target = c.context.as_ref().unwrap();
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
