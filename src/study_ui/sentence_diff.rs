use super::card::INK;
use crate::course::{Exercise, normalized};
use ratatui::prelude::*;
use unicode_normalization::UnicodeNormalization;

pub(super) const MISTAKE: Color = Color::Rgb(255, 184, 184);
pub(super) const CORRECTION: Color = Color::Rgb(179, 235, 192);

type Pair = (Option<char>, Option<char>);

// Keep the original case for display, but ignore it when comparing letters.
fn letters(text: &str) -> Vec<char> {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .nfc()
        .collect()
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn changed(pair: Pair) -> bool {
    !matches!(pair, (Some(a), Some(b)) if same(a, b))
}

// Trace a minimum-edit alignment so an extra or missing letter doesn't
// cause the rest of the sentence to be highlighted.
fn align(typed: &[char], key: &[char]) -> Option<(usize, Vec<Pair>)> {
    let width = key.len() + 1;
    let cells = width.saturating_mul(typed.len() + 1);
    // Fall back to the normal answer display for a huge paste.
    if cells > 1_000_000 {
        return None;
    }
    let mut cost = vec![0; cells];
    for (j, cell) in cost[..width].iter_mut().enumerate() {
        *cell = j;
    }
    for (i, &a) in typed.iter().enumerate() {
        let row = (i + 1) * width;
        cost[row] = i + 1;
        for (j, &b) in key.iter().enumerate() {
            let k = row + j + 1;
            cost[k] = (cost[k - width - 1] + usize::from(!same(a, b)))
                .min(1 + cost[k - width].min(cost[k - 1]));
        }
    }

    let (mut i, mut j) = (typed.len(), key.len());
    let mut pairs = Vec::new();
    while i > 0 || j > 0 {
        let k = i * width + j;
        if i > 0
            && j > 0
            && cost[k] == cost[k - width - 1] + usize::from(!same(typed[i - 1], key[j - 1]))
        {
            i -= 1;
            j -= 1;
            pairs.push((Some(typed[i]), Some(key[j])));
        } else if i > 0 && cost[k] == cost[k - width] + 1 {
            i -= 1;
            pairs.push((Some(typed[i]), None));
        } else {
            j -= 1;
            pairs.push((None, Some(key[j])));
        }
    }
    pairs.reverse();
    Some((cost[cells - 1], pairs))
}

fn highlighted(
    label: &'static str,
    text: &str,
    mut changes: impl Iterator<Item = bool>,
    color: Color,
) -> Line<'static> {
    let mut line = Line::from(Span::raw(label).dim());
    let highlight = Style::new().fg(INK).bg(color).bold().underlined();
    // Grading collapses whitespace. Keep the original spacing on screen
    // while consuming just one comparison per internal run of spaces.
    let mut space = true;
    let mut marked = false;
    let mut run = String::new();
    for c in text.nfc() {
        if !c.is_whitespace() || !space {
            let next = changes.next().unwrap_or(false);
            if next != marked && !run.is_empty() {
                let style = if marked { highlight } else { Style::default() };
                line.push_span(Span::styled(std::mem::take(&mut run), style));
            }
            marked = next;
        }
        space = c.is_whitespace();
        run.push(c);
    }
    line.push_span(Span::styled(
        run,
        if marked { highlight } else { Style::default() },
    ));
    line
}

pub(super) struct Diff {
    pub typed: Line<'static>,
    pub correct: Line<'static>,
}

impl Diff {
    pub fn new(exercise: &Exercise, input: &str) -> Option<Self> {
        let original = exercise.conjugation()?.sentence.as_deref()?;
        let canonical = normalized(original);
        let typed = letters(input);
        let mut best = None;
        exercise.any_sentence(|answer| {
            // A verb filling the first blank may be stored in lowercase.
            let answer = if normalized(answer) == canonical {
                original
            } else {
                answer
            };
            if let Some((distance, pairs)) = align(&typed, &letters(answer))
                && best.as_ref().is_none_or(|(d, _)| distance < *d)
            {
                best = Some((distance, pairs));
            }
            false
        });
        let (_, pairs) = best?;
        let key: String = pairs.iter().filter_map(|pair| pair.1).collect();
        let typed_edits = pairs.iter().copied().filter(|p| p.0.is_some()).map(changed);
        let key_edits = pairs.iter().copied().filter(|p| p.1.is_some()).map(changed);
        Some(Self {
            typed: highlighted("Yours    ", input, typed_edits, MISTAKE),
            correct: highlighted("Correct  ", &key, key_edits, CORRECTION),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits(typed: &str, key: &str) -> Vec<Pair> {
        let (distance, pairs) = align(&letters(typed), &letters(key)).unwrap();
        let changes: Vec<_> = pairs.into_iter().filter(|&p| changed(p)).collect();
        assert_eq!(distance, changes.len());
        changes
    }

    #[test]
    fn missing_and_extra_letters_do_not_shift_the_rest_of_the_sentence() {
        assert_eq!(edits("No hay dua.", "No hay duda."), [(None, Some('d'))]);
        assert_eq!(edits("No hay dudas.", "No hay duda."), [(Some('s'), None)]);
        assert_eq!(edits("No hayduda.", "No hay duda."), [(None, Some(' '))]);
        assert_eq!(
            edits("  SI\u{301}   senor", "Sí señor."),
            [(Some('n'), Some('ñ')), (None, Some('.'))]
        );
    }

    fn marked(line: &Line, color: Color) -> String {
        line.spans
            .iter()
            .filter(|span| span.style.bg == Some(color))
            .map(|span| span.content.as_ref())
            .collect()
    }

    #[test]
    fn closest_accepted_sentence_preserves_valid_variants_and_highlights_only_edits() {
        let exercise: Exercise = serde_json::from_value(serde_json::json!({
            "kind":"conjugation", "conjugation":{
                "id":"context/tener/imperfect_subjunctive",
                "slots":[{"verb":"tener","form":"imperfect_subjunctive","answers":["tuviera","tuviese"]}],
                "sentence":"Si tuviera alguna duda, te diría.",
                "alternatives":[["llegara a tener"]]
            },
            "prompt":"Si ____ alguna duda, te diría.\nIf I had any doubts, I'd tell you.",
            "answers":["Te diría si tuviera alguna duda."]
        })).unwrap();
        for answer in [
            "Si tuviese alguna duda, te diría.",
            "Si llegara a tener alguna duda, te diría.",
            "Te diría si tuviera alguna duda.",
        ] {
            let diff = Diff::new(&exercise, &answer.replace("duda", "dude")).unwrap();
            assert_eq!(diff.correct.to_string(), format!("Correct  {answer}"));
            assert_eq!(marked(&diff.typed, MISTAKE), "e");
            assert_eq!(marked(&diff.correct, CORRECTION), "a");
        }
        let input = "SI  tuviese alguna dude, te diria.";
        let diff = Diff::new(&exercise, input).unwrap();
        assert_eq!(diff.typed.to_string(), format!("Yours    {input}"));
        assert_eq!(marked(&diff.typed, MISTAKE), "ei");
        assert_eq!(marked(&diff.correct, CORRECTION), "aí");
        for (input, wrong, right) in [
            ("Si tuviese alguna dua, te diría.", "", "d"),
            ("Si tuviese alguna dudas, te diría.", "s", ""),
            ("Si tuviese algunaduda, te diría.", "", " "),
        ] {
            let diff = Diff::new(&exercise, input).unwrap();
            assert_eq!(marked(&diff.typed, MISTAKE), wrong);
            assert_eq!(marked(&diff.correct, CORRECTION), right);
        }
    }
}
