use super::words;
use crate::course::normalized;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::LazyLock};

// Pause puzzle selection and generation while retaining puzzles in saved courses.
pub(crate) const ENABLED: bool = false;

// There is no answer matrix in the file. Every candidate is a permutation
// of the columns, and the clues must leave exactly one candidate.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    id: String,
    title: String,
    rows: Vec<String>,
    columns: Vec<String>,
    clues: Vec<(String, Rule)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Rule {
    Is(String, String),
    Not(String, String),
    Before(String, String),
    Order(String, String, String),
    More(String, String, i32),
    Apart(String, String, i32),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(try_from = "Definition", into = "Definition")]
pub struct Puzzle {
    pub id: String,
    pub title: String,
    pub rows: Vec<String>,
    pub columns: Vec<String>,
    pub clues: Vec<String>,
    pub solution: Vec<usize>,
    rules: Vec<Rule>,
    vocabulary: HashSet<String>,
}

impl From<Puzzle> for Definition {
    fn from(p: Puzzle) -> Self {
        Self {
            id: p.id,
            title: p.title,
            rows: p.rows,
            columns: p.columns,
            clues: p.clues.into_iter().zip(p.rules).collect(),
        }
    }
}

impl TryFrom<Definition> for Puzzle {
    type Error = anyhow::Error;
    fn try_from(definition: Definition) -> Result<Self> {
        definition.solve()
    }
}

impl Definition {
    pub(crate) fn generated(
        title: String,
        rows: Vec<String>,
        columns: Vec<String>,
        clues: Vec<(String, Rule)>,
    ) -> Result<Puzzle> {
        let id = format!("generated/{}", normalized(&title));
        Self {
            id,
            title,
            rows,
            columns,
            clues,
        }
        .solve()
    }

    fn solve(self) -> Result<Puzzle> {
        let n = self.rows.len();
        ensure!(
            (3..=6).contains(&n) && self.columns.len() == n,
            "Expected a square grid"
        );
        for axis in [&self.rows, &self.columns] {
            let labels: HashSet<_> = axis.iter().map(|s| normalized(s)).collect();
            ensure!(labels.len() == n && !labels.contains(""), "Invalid labels");
        }
        ensure!(
            !self.id.is_empty() && !self.title.is_empty(),
            "Missing puzzle ID or title"
        );
        // Resolve references up front so even a redundant clue cannot mention
        // a nonexistent row or column.
        let index = |labels: &[String], name: &str| {
            labels
                .iter()
                .position(|x| x == name)
                .ok_or_else(|| anyhow::anyhow!("Unknown label {name}"))
        };
        let row = |name: &str| index(&self.rows, name);
        let mut candidates = vec![];
        permutations(&mut (0..n).collect::<Vec<_>>(), 0, &mut candidates);
        for (text, rule) in &self.clues {
            ensure!(!text.trim().is_empty(), "Missing clue");
            match rule {
                Rule::Is(a, b) | Rule::Not(a, b) => {
                    let (a, b) = (row(a)?, index(&self.columns, b)?);
                    candidates.retain(|p| (p[a] == b) == matches!(rule, Rule::Is(..)));
                }
                Rule::Before(a, b) => {
                    let (a, b) = (row(a)?, row(b)?);
                    candidates.retain(|p| p[a] < p[b]);
                }
                Rule::Order(a, b, c) => {
                    let (a, b, c) = (row(a)?, row(b)?, row(c)?);
                    candidates.retain(|p| p[a] < p[b] && p[b] < p[c]);
                }
                Rule::More(a, b, amount) | Rule::Apart(a, b, amount) => {
                    let (a, b) = (row(a)?, row(b)?);
                    let values = self
                        .columns
                        .iter()
                        .map(|v| v.parse::<u32>())
                        .collect::<Result<Vec<_>, _>>()?;
                    ensure!(*amount > 0, "Expected positive difference");
                    candidates.retain(|p| {
                        let diff = i64::from(values[p[a]]) - i64::from(values[p[b]]);
                        let gap = if matches!(rule, Rule::Apart(..)) {
                            diff.abs()
                        } else {
                            diff
                        };
                        gap == i64::from(*amount)
                    });
                }
            }
        }
        ensure!(
            candidates.len() == 1,
            "{} has {} solutions",
            self.id,
            candidates.len()
        );
        let (clues, rules): (Vec<_>, _) = self.clues.into_iter().unzip();
        let vocabulary = std::iter::once(&self.title)
            .chain(&self.rows)
            .chain(&self.columns)
            .chain(&clues)
            .flat_map(|s| words(s))
            .collect();
        Ok(Puzzle {
            id: self.id,
            title: self.title,
            rows: self.rows,
            columns: self.columns,
            clues,
            rules,
            solution: candidates.pop().unwrap(),
            vocabulary,
        })
    }
}

fn permutations(cols: &mut [usize], start: usize, all: &mut Vec<Vec<usize>>) {
    if start == cols.len() {
        all.push(cols.to_vec());
        return;
    }
    for i in start..cols.len() {
        cols.swap(start, i);
        permutations(cols, start + 1, all);
        cols.swap(start, i);
    }
}

pub static PUZZLES: LazyLock<Vec<Puzzle>> = LazyLock::new(|| {
    let defs: Vec<Definition> =
        serde_json::from_str(include_str!("../../data/logic-puzzles.json")).unwrap();
    let mut ids = HashSet::new();
    defs.into_iter()
        .map(|d| {
            assert!(ids.insert(d.id.clone()), "Duplicate puzzle ID {}", d.id);
            d.solve().expect("valid logic puzzle")
        })
        .collect()
});

impl Puzzle {
    pub fn missing(&self, introduced: &HashSet<String>) -> std::collections::BTreeSet<String> {
        self.vocabulary.difference(introduced).cloned().collect()
    }

    pub fn ready(&self, introduced: &HashSet<String>) -> bool {
        self.vocabulary.is_subset(introduced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_unique_solutions_and_most_grids_are_larger_than_the_example() {
        assert_eq!(PUZZLES[0].solution, [0, 1, 2]);
        assert!(PUZZLES.iter().filter(|p| p.rows.len() > 3).count() > PUZZLES.len() / 2);
        for puzzle in PUZZLES.iter() {
            let mut cols = puzzle.solution.clone();
            cols.sort_unstable();
            assert_eq!(cols, (0..puzzle.rows.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn no_invalid_or_ambiguous_answer_can_be_loaded() {
        let example = || {
            serde_json::from_str::<Vec<Definition>>(include_str!("../../data/logic-puzzles.json"))
                .unwrap()
                .remove(0)
        };
        let mut bad = example();
        bad.columns[1] = "25".into();
        assert!(bad.solve().is_err());
        let mut bad = example();
        bad.clues.truncate(1);
        assert!(bad.solve().is_err());
        let mut bad = example();
        bad.clues.push((
            "Carlos tiene 25 años.".into(),
            Rule::Is("Carlos".into(), "25".into()),
        ));
        assert!(bad.solve().is_err());
    }

    #[test]
    fn every_label_title_and_clue_word_is_required() {
        let p = &PUZZLES[1];
        for word in ["viaje", "camión", "ana", "va"] {
            let mut known = p.vocabulary.clone();
            assert!(known.remove(word));
            assert!(!p.ready(&known));
            known.insert(word.into());
            assert!(p.ready(&known));
        }
    }
}
