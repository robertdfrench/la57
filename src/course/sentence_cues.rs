use super::{Card, Course, Exercise, Kind};
use std::collections::{HashMap, HashSet};

impl Exercise {
    pub(crate) fn needs_sentence_cue(&self) -> bool {
        self.kind == Kind::Blank || self.conjugation().is_some_and(|c| c.requires_sentence())
    }

    pub(crate) fn check_sentence_cue(&self, cue: Option<&str>) -> anyhow::Result<()> {
        if self.needs_sentence_cue() {
            anyhow::ensure!(
                cue.is_some_and(|s| !s.trim().is_empty()
                    && !s.contains("____")
                    && !self.leaks_spelling(s)
                    && !s.contains('\n')),
                "Supply a complete English translation of the filled Spanish sentence"
            );
        } else {
            anyhow::ensure!(cue.is_none(), "Only sentence blanks take an English cue");
        }
        Ok(())
    }
}

impl Course {
    pub(super) fn saved_exercises_mut(&mut self) -> impl Iterator<Item = &mut Exercise> {
        self.active
            .iter_mut()
            .chain(&mut self.postponed)
            .chain(&mut self.withdrawn)
            .map(|entry| &mut entry.exercise)
            .chain(&mut self.waiting)
            .chain(self.writing.iter_mut().flat_map(|s| {
                s.mistakes
                    .iter_mut()
                    .flat_map(|m| std::iter::once(&mut m.exercise).chain(&mut m.variants))
                    .chain(&mut s.vocabulary)
            }))
    }

    pub(super) fn needs_catalog_cues(&mut self) -> bool {
        self.saved_exercises_mut().any(|c| {
            c.english_cue.is_none() && c.conjugation().is_some_and(|v| v.requires_sentence())
        })
    }

    pub(super) fn restore_sentence_cues(&mut self, catalog: &[Card]) -> bool {
        let originals: HashMap<_, _> = catalog
            .iter()
            .filter(|c| c.english_sentence.is_some())
            .map(|c| (c.id.as_str(), c))
            .collect();
        let blanks: HashMap<_, _> = include_str!("../../data/blank-translations.tsv")
            .lines()
            .map(|line| {
                let mut cols = line.split('\t');
                (
                    cols.next().unwrap(),
                    (cols.next().unwrap(), cols.next().unwrap()),
                )
            })
            .collect();
        let mut changed = false;
        for card in self
            .saved_exercises_mut()
            .filter(|c| c.english_cue.is_none())
        {
            let cue = match &card.kind {
                Kind::Conjugation(c) if c.requires_sentence() => originals
                    .get(c.id.as_str())
                    .filter(|o| {
                        o.sentence == c.sentence
                            && card.prompt.lines().next() == Some(o.prompt.as_str())
                    })
                    .and_then(|o| o.english_sentence.as_deref()),
                Kind::Blank => blanks
                    .get(card.prompt.as_str())
                    .filter(|(answer, _)| card.accepts(answer))
                    .map(|(_, cue)| *cue),
                _ => None,
            };
            if let Some(cue) = cue {
                // Older catalog cards stored the English translation on a trailing line.
                if card.conjugation().is_some()
                    && let Some((rest, last)) = card.prompt.rsplit_once('\n')
                    && last == cue
                {
                    card.prompt = rest.to_owned();
                }
                card.english_cue = Some(cue.to_owned());
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn missing_sentence_cues(&self) -> Vec<Exercise> {
        let mut seen = HashSet::new();
        self.active
            .iter()
            .chain(&self.postponed)
            .map(|e| &e.exercise)
            .chain(&self.waiting)
            .chain(
                self.writing
                    .iter()
                    .flat_map(|s| s.mistakes.iter().flat_map(|m| m.exercises())),
            )
            .filter(|c| {
                c.needs_sentence_cue() && c.english_cue.is_none() && seen.insert(c.identity())
            })
            .cloned()
            .collect()
    }

    pub(crate) fn finish_sentence_cues(&mut self, rows: Vec<(Exercise, String)>) {
        let cues: HashMap<_, _> = rows
            .into_iter()
            .map(|(c, cue)| (c.identity(), (c, cue)))
            .collect();
        for card in self
            .saved_exercises_mut()
            .filter(|c| c.english_cue.is_none() && c.needs_sentence_cue())
        {
            // A learner can dispute or revise this card while the tutor is working.
            if let Some((old, cue)) = cues.get(&card.identity())
                && old.prompt == card.prompt
                && old.answers == card.answers
                && old.kind == card.kind
            {
                card.english_cue = Some(cue.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck;
    use serde_json::json;

    #[test]
    fn saved_cues_preserve_blanks_keys_and_personal_revisions() {
        let catalog = deck::load(
            &["trabajar".into()],
            &[deck::Form::Imperfect],
            &[deck::Exercise::Paired],
        )
        .unwrap();
        let source = &catalog[0];
        let mut old = Exercise::from_card(source.clone());
        let english = old.english_cue.take().unwrap();
        old.prompt.push('\n');
        old.prompt.push_str(&english);
        let old_id = old.identity();
        let mut course = Course::default();
        course.waiting.push_back(old);
        let blank: Exercise = serde_json::from_value(json!({
            "kind": "blank", "prompt":"Desde ____ se ve toda la ciudad.", "answers":["aquí"]
        }))
        .unwrap();
        course.waiting.push_back(blank);
        assert!(course.restore_sentence_cues(&catalog));
        assert!(!course.restore_sentence_cues(&catalog));
        let card = &course.waiting[0];
        assert_eq!(card.identity(), old_id);
        assert_eq!(card.prompt.lines().next(), Some(source.prompt.as_str()));
        assert!(!card.prompt.contains(&english));
        assert_eq!(card.english_cue.as_ref(), Some(&english));
        assert!(card.grade(source.sentence.as_deref().unwrap()));
        assert!(course.waiting[1].grade("aquí"));
        assert!(course.waiting[1].english_cue.is_some());
        assert!(course.missing_sentence_cues().is_empty());

        let card = &mut course.waiting[0];
        card.prompt = "Yo ____ una carta cuando tú me ____ la noticia.".into();
        card.english_cue = None;
        assert!(!course.restore_sentence_cues(&catalog));
        let old_result = course.missing_sentence_cues().pop().unwrap();
        course.waiting[0].prompt = "Yo ____ aquí cuando tú me ____ la noticia.".into();
        course.finish_sentence_cues(vec![(old_result, english)]);
        assert!(course.waiting[0].english_cue.is_none());
    }
}
