use super::{Course, Exercise, Kind, normalized};
use std::collections::HashMap;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

fn letters(text: &str) -> String {
    text.nfd()
        .filter(|c| !is_combining_mark(*c) && c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect()
}

impl Exercise {
    pub(super) fn leaks_spelling(&self, text: &str) -> bool {
        if !matches!(self.kind, Kind::Blank | Kind::MultipleChoice) || text.is_empty() {
            return false;
        }
        let text = normalized(text);
        if [
            "pronounced ",
            "word pronounce ",
            "se pronuncia ",
            "sounds like ",
            "listen to the audio",
            "listen to the recording",
            "escucha el audio",
            "escucha la grabación",
            "phonetic spelling",
            "pronunciation:",
        ]
        .iter()
        .any(|cue| text.contains(cue))
        {
            return true;
        }
        let spelling_cue = ["spell", "ortograf", "accent mark", "lleva tilde"]
            .iter()
            .any(|cue| {
                text.contains(cue)
                    || self
                        .instructions
                        .as_deref()
                        .is_some_and(|s| s.to_lowercase().contains(cue))
            });
        if spelling_cue
            && self.answers.iter().any(|answer| {
                let key = letters(answer);
                text.split(|c: char| !c.is_alphabetic())
                    .any(|word| !word.is_empty() && letters(word) == key)
            })
        {
            return true;
        }
        // A syllabified key can leak the spelling even without a pronunciation label.
        text.split_whitespace().any(|token| {
            token
                .trim_matches(|c: char| !c.is_alphabetic())
                .contains(['-', '‐', '‑', '·', '/'])
                && self.answers.iter().any(|a| letters(token) == letters(a))
        })
    }
}

impl Course {
    // Repair both the live exercise and the writing-feedback copy. Keeping old and new
    // identities as aliases preserves numbered cards, pending corrections and reviews.
    pub(super) fn repair_text_cues(&mut self) -> bool {
        let mut repairs = HashMap::new();
        for card in self
            .active
            .iter()
            .chain(&self.postponed)
            .chain(&self.withdrawn)
            .map(|e| &e.exercise)
            .chain(&self.waiting)
            .chain(
                self.writing
                    .iter()
                    .flat_map(|s| s.mistakes.iter().flat_map(|m| m.exercises())),
            )
        {
            let bad_prompt = card.leaks_spelling(&card.prompt);
            if !bad_prompt
                && !card
                    .instructions
                    .as_deref()
                    .is_some_and(|s| card.leaks_spelling(s))
            {
                continue;
            }
            let key = card.identity();
            if repairs.contains_key(&key) {
                continue;
            }
            let gloss = card.answers.first().and_then(|a| {
                self.word_answers(a)
                    .into_iter()
                    .find(|g| letters(g) != letters(a))
                    .or_else(|| match a.as_str() {
                        "aquí" => Some("here".into()),
                        "matemáticas" => Some("mathematics".into()),
                        _ => None,
                    })
            });
            let explicit_gloss = card
                .instructions
                .as_deref()
                .and_then(|cue| cue.split_once("meaning "))
                .and_then(|(_, tail)| tail.trim_start().strip_prefix(['‘', '“', '"', '\'']))
                .and_then(|tail| tail.split_once(['’', '”', '"', '\'']))
                .map(|(gloss, _)| gloss.trim_end_matches('.').to_owned());
            let instructions = match (card.kind == Kind::MultipleChoice, explicit_gloss.or(gloss)) {
                (true, Some(g)) => format!("Choose the spelling that means “{g}.”"),
                (false, Some(g)) => format!("Complete the sentence with the word meaning “{g}.”"),
                (true, None) => "Choose the spelling that fits the sentence.".into(),
                (false, None) => "Complete the sentence using the correct spelling.".into(),
            };
            // A legacy card may have embedded the direction alongside the sentence.
            let prompt = if bad_prompt {
                card.prompt
                    .split_inclusive(['.', '!', '?', '\n'])
                    .filter(|s| !card.leaks_spelling(s))
                    .map(str::trim)
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                card.prompt.clone()
            };
            let prompt = if prompt.trim().is_empty() && card.kind == Kind::Blank {
                "____".into()
            } else {
                prompt
            };
            repairs.insert(key, (instructions, prompt));
        }
        let mut changed = false;
        for card in self
            .active
            .iter_mut()
            .chain(&mut self.postponed)
            .chain(&mut self.withdrawn)
            .map(|e| &mut e.exercise)
            .chain(&mut self.waiting)
            .chain(self.writing.iter_mut().flat_map(|s| {
                s.mistakes
                    .iter_mut()
                    .flat_map(|m| std::iter::once(&mut m.exercise).chain(&mut m.variants))
            }))
        {
            if matches!(card.kind, Kind::Blank | Kind::MultipleChoice) {
                let old = card.identity();
                if let Some((directions, prompt)) = repairs.get(&old) {
                    card.instructions = Some(directions.clone());
                    if card.prompt != *prompt {
                        card.prompt = prompt.clone();
                        card.reading = None;
                    }
                    let id = self.card_ids[&old];
                    if self
                        .card_ids
                        .get(&card.identity())
                        .is_some_and(|other| *other != id)
                    {
                        card.instructions = Some(format!("Spelling practice #{id}. {directions}"));
                    }
                    self.card_ids.insert(card.identity(), id);
                    changed = true;
                }
                if card
                    .reading
                    .as_ref()
                    .is_some_and(|r| card.leaks_spelling(&r.hint))
                {
                    card.reading.as_mut().unwrap().hint.clear();
                    changed = true;
                }
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course::{Entry, Submission};
    use serde_json::json;

    #[test]
    fn written_pronunciations_are_rejected_and_saved_cards_keep_their_ids() {
        let old: Exercise =
            serde_json::from_value(json!({"kind":"blank","prompt":"Ven ____ a mi lado.",
            "instructions":"Write the word pronounced a-QUÍ.", "answers":["aquí"]}))
            .unwrap();
        assert!(old.validate().is_err());
        assert!(old.leaks_spelling("Use «A-QUI»."));
        assert!(old.leaks_spelling("Spell aquí."));
        let mut course = Course::starter();
        course.active.push(Entry {
            exercise: old.clone(),
            review: Default::default(),
        });
        let submission: Submission = serde_json::from_value(json!({"prompt":"¿Dónde estás?","original":"Aqui.",
            "corrected":"Aquí.","feedback":"","follow_up":"","vocabulary":[],"mistakes":[{"excerpt":"Aqui",
            "correction":"Aquí","explanation":"Accent","exercise":old}]})).unwrap();
        course.finish_writing(submission);
        let id = course.card_id(&old);
        assert!(course.repair_text_cues());
        assert!(!course.repair_text_cues());
        let live = &course.active.last().unwrap().exercise;
        let saved = &course.writing[0].mistakes[0].exercise;
        assert_eq!(live.instructions, saved.instructions);
        assert!(live.instructions.as_ref().unwrap().contains("here"));
        assert!(live.validate().is_ok());
        assert!(live.grade("aquí"));
        assert!(!live.grade("aqui"));
        assert_eq!(course.card_id(saved), id);
        assert_eq!(course.pending_correction_ids(), &[id]);
    }
}
