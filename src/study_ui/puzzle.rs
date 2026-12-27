use super::{Attempt, ReviewAction, Screen, Study, now, shortcuts::ShortcutBar, tr};
use crate::reading::puzzles::Puzzle;
use anyhow::Result;
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent},
    prelude::*,
};
use std::collections::HashSet;

pub(super) struct Board {
    puzzle: Box<Puzzle>,
    row: usize,
    col: usize,
    chosen: Vec<Option<usize>>,
    excluded: HashSet<(usize, usize)>,
}

impl Board {
    fn new(puzzle: &Puzzle) -> Self {
        Self {
            puzzle: Box::new(puzzle.clone()),
            row: 0,
            col: 0,
            chosen: vec![None; puzzle.rows.len()],
            excluded: HashSet::new(),
        }
    }

    // Only store explicit moves. Removing or moving an O releases exactly
    // the cells it ruled out, preserving the player's independent deductions.
    fn mark(&self, r: usize, c: usize) -> char {
        if self.chosen[r] == Some(c) {
            'O'
        } else if self.chosen[r].is_some()
            || self.chosen.contains(&Some(c))
            || self.excluded.contains(&(r, c))
        {
            'X'
        } else {
            '·'
        }
    }

    fn edit(&mut self, key: KeyCode) {
        let (r, c) = (self.row, self.col);
        let n = self.chosen.len();
        match key {
            KeyCode::Up => self.row = r.saturating_sub(1),
            KeyCode::Down => self.row = (r + 1).min(n - 1),
            KeyCode::Left => self.col = c.saturating_sub(1),
            KeyCode::Right => self.col = (c + 1).min(n - 1),
            KeyCode::Char('o' | 'O') => {
                let selected = self.chosen[r] == Some(c);
                if let Some(other) = self.chosen.iter().position(|&col| col == Some(c)) {
                    self.chosen[other] = None;
                }
                self.chosen[r] = (!selected).then_some(c);
                self.excluded.remove(&(r, c));
            }
            KeyCode::Char('x' | 'X') => {
                if self.chosen[r] == Some(c) {
                    self.chosen[r] = None;
                }
                if !self.excluded.remove(&(r, c)) {
                    self.excluded.insert((r, c));
                }
            }
            KeyCode::Backspace | KeyCode::Delete | KeyCode::Char(' ') => {
                if self.chosen[r] == Some(c) {
                    self.chosen[r] = None;
                }
                self.excluded.remove(&(r, c));
            }
            _ => {}
        }
    }

    fn correct(&self) -> bool {
        self.chosen
            .iter()
            .copied()
            .eq(self.puzzle.solution.iter().copied().map(Some))
    }

    #[cfg(unix)]
    pub(super) fn debug_state(&self) -> serde_json::Value {
        let p = &self.puzzle;
        serde_json::json!({"kind":"reading_puzzle", "id":p.id, "title":p.title,
            "clues":p.clues, "rows":p.rows, "columns":p.columns, "selected":self.chosen})
    }

    pub(super) fn lines(
        &self,
        attempt: Option<&Attempt>,
        width: u16,
        mx: bool,
    ) -> (Vec<Line<'static>>, Vec<Line<'static>>, usize) {
        let p = &self.puzzle;
        let mut face = vec![Line::from(p.title.clone()).bold()];
        face.extend(
            p.clues
                .iter()
                .enumerate()
                .map(|(i, text)| Line::from(format!("{}. {text}", i + 1))),
        );
        face.push(Line::from(tr(
            mx,
            "Use the arrow keys. Mark one O in each row and column.",
            "Usa las flechas. Marca una sola O por fila y por columna.",
        )));
        let label_width =
            |labels: &[String]| labels.iter().map(|s| s.chars().count()).max().unwrap();
        let left = label_width(&p.rows) + 1;
        let cell = (label_width(&p.columns) + 2).max(4);
        // In narrow terminals keep the current column visible.
        let available = usize::from(width).saturating_sub(4).min(62);
        let count = (available.saturating_sub(left) / cell).clamp(1, p.columns.len());
        let start = self.col.saturating_sub(count - 1);
        let columns = start..start + count;
        let mut head = vec![Span::raw(" ".repeat(left - 1)), "│".dark_gray()];
        for c in columns.clone() {
            let label = format!("{:^cell$}", p.columns[c]);
            head.push(if c == self.col && attempt.is_none() {
                label.cyan().bold()
            } else {
                label.bold()
            });
        }
        let mut grid = vec![
            Line::from(head),
            Line::from(format!(
                "{}┼{}",
                "─".repeat(left - 1),
                "─".repeat(count * cell)
            ))
            .dark_gray(),
        ];
        for (r, name) in p.rows.iter().enumerate() {
            let label = format!("{name:<width$}", width = left - 1);
            let mut line = vec![if r == self.row && attempt.is_none() {
                label.cyan().bold()
            } else {
                label.into()
            }];
            line.push("│".dark_gray());
            for c in columns.clone() {
                let value = self.mark(r, c);
                let text = format!("{value:^cell$}");
                line.push(if (r, c) == (self.row, self.col) && attempt.is_none() {
                    text.black().on_cyan().bold()
                } else if value == 'O' {
                    if attempt.is_some() && p.solution[r] != c {
                        text.red().bold()
                    } else {
                        text.green().bold()
                    }
                } else if self.excluded.contains(&(r, c)) {
                    text.yellow()
                } else if value == 'X' {
                    text.gray()
                } else {
                    text.dark_gray()
                });
            }
            grid.push(Line::from(line));
        }
        let mut focus = self.row + 2;
        if let Some(a) = attempt {
            grid.push(Line::default());
            grid.push(if a.right {
                Line::from(tr(mx, "Correct!", "¡Correcto!")).green().bold()
            } else {
                Line::from(if a.action == ReviewAction::GiveUp {
                    tr(mx, "Solution", "Solución")
                } else {
                    tr(
                        mx,
                        "Incorrect · Solution",
                        "Respuesta incorrecta · Solución",
                    )
                })
                .yellow()
                .bold()
            });
            if !a.right {
                grid.push(Line::from(
                    p.rows
                        .iter()
                        .enumerate()
                        .map(|(r, name)| format!("{name} → {}", p.columns[p.solution[r]]))
                        .collect::<Vec<_>>()
                        .join(" · "),
                ));
            }
            focus = grid.len() - 1;
        }
        (face, grid, focus)
    }
}

impl Study {
    pub(super) fn open_puzzle(&mut self, puzzle: &Puzzle) {
        self.screen = Screen::Puzzle(Board::new(puzzle));
        self.current = None;
        self.attempt = None;
        self.reading = None;
        self.reset_input();
        self.bar = ShortcutBar::default();
    }

    pub(super) fn puzzle_key(&mut self, key: KeyEvent) -> Result<()> {
        let Screen::Puzzle(board) = &mut self.screen else {
            return Ok(());
        };
        match key.code {
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
            KeyCode::Enter if self.attempt.is_some() => self.next()?,
            _ if self.attempt.is_some() => {}
            KeyCode::Enter if board.chosen.contains(&None) => {
                self.error = tr(
                    self.store.course.in_mexico(),
                    "Mark one O in each row before checking.",
                    "Marca una O en cada fila antes de revisar.",
                )
                .into();
                self.scroll = 0;
            }
            KeyCode::Enter | KeyCode::Esc => {
                let action = if key.code == KeyCode::Enter {
                    ReviewAction::Submit
                } else {
                    ReviewAction::GiveUp
                };
                let right = action == ReviewAction::Submit && board.correct();
                let course = &mut self.store.course;
                let previous_level = course.level();
                let when = now();
                let attempt = Attempt {
                    before: course
                        .puzzle_reviews
                        .get(&board.puzzle.id)
                        .cloned()
                        .unwrap_or_default(),
                    points_before: course.points,
                    corrections_before: course.corrections_remaining(),
                    when,
                    right,
                    action,
                    diff: None,
                    verdict: None,
                };
                course.record_puzzle(&board.puzzle, right, when);
                if course.points.depleted() {
                    return self.restart();
                }
                self.store.save()?;
                self.error.clear();
                self.attempt = Some(attempt);
                self.debug_action = Some("puzzle_graded");
                self.follow_cursor = true;
                self.show_result(previous_level);
            }
            code => {
                self.error.clear();
                board.edit(code);
                self.follow_cursor = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{course::Store, reading::puzzles::PUZZLES};
    use ratatui::{backend::TestBackend, crossterm::event::KeyModifiers};

    #[test]
    fn automatic_crosses_follow_every_move_and_preserve_manual_marks() {
        use KeyCode::*;
        let mut b = Board::new(&PUZZLES[0]);
        b.edit(Char('x'));
        b.edit(Right);
        b.edit(Char('O'));
        for (r, c) in [(0, 0), (0, 2), (1, 1), (2, 1)] {
            assert_eq!(b.mark(r, c), 'X');
        }
        assert_eq!(b.mark(0, 1), 'O');
        assert_eq!(b.mark(2, 2), '·');
        b.edit(Down);
        b.edit(Char('o'));
        assert_eq!(b.mark(0, 0), 'X');
        assert_eq!(b.mark(0, 2), '·');
        assert_eq!(b.mark(1, 1), 'O');
        b.edit(Right);
        b.edit(Char('o'));
        assert_eq!(b.chosen, [None, Some(2), None]);
        b.edit(Char(' '));
        assert_eq!(b.mark(0, 2), '·');
        assert_eq!(b.mark(0, 0), 'X');
        b.edit(Up);
        b.edit(Left);
        b.edit(Left);
        b.edit(Backspace);
        assert_eq!(b.mark(0, 0), '·');
    }

    #[test]
    fn read_shortcut_and_study_stream_skip_unlocked_puzzles() {
        use crate::course::Exercise;
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            Study::new(Store::open_at(&dir.path().join("progress.json"), &[], &[], &[]).unwrap());
        let read = KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE);
        app.next().unwrap();
        app.key(read).unwrap();
        assert!(matches!(app.screen, Screen::Review));
        let text = "El viaje. Ana va en tren. Luis no va en bici. Kevin va en camión.";
        app.store.course.active[0].exercise =
            Exercise::meaning(text.into(), vec!["test".into()]).unwrap();
        app.store.course.active[0].review.grade(true, now());
        app.key(read).unwrap();
        assert!(matches!(app.screen, Screen::Review));
        assert!(app.error.contains("closest unread story"));
        app.next().unwrap();
        assert!(matches!(app.screen, Screen::Review));
        assert!(app.current.is_some());
    }

    #[test]
    fn puzzle_controls_follow_the_route_while_clues_stay_in_spanish() {
        let mut term = Terminal::new(TestBackend::new(100, 32)).unwrap();
        let mut render = |app: &mut Study| {
            term.draw(|frame| app.draw(frame)).unwrap();
            term.backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };
        for km in [974, 2098, 2099, 2322] {
            let dir = tempfile::tempdir().unwrap();
            let mut app = Study::new(
                Store::open_at(&dir.path().join("progress.json"), &[], &[], &[]).unwrap(),
            );
            app.store.course.earned_km = km;
            app.open_puzzle(&PUZZLES[1]);
            let text = render(&mut app);
            for clue in ["El viaje", "Ana no va en tren.", "Camión"] {
                assert!(text.contains(clue), "{km} km · {clue}");
            }
            for (english, spanish) in [
                ("Mexican Spanish", "Español de México"),
                ("Health", "Salud"),
                ("Progress", "Avance"),
                ("Reading comprehension", "Comprensión de lectura"),
                ("Use the arrow keys", "Usa las flechas"),
                ("Space Clear", "Espacio Borrar"),
                ("Enter Check", "Enter Revisar"),
                ("Ctrl+C Quit", "Ctrl+C Salir"),
            ] {
                assert_eq!(text.contains(english), km < 2099, "{km} km · {english}");
                assert_eq!(text.contains(spanish), km >= 2099, "{km} km · {spanish}");
            }
            app.puzzle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                .unwrap();
            assert!(app.error.starts_with(if km < 2099 {
                "Mark one O"
            } else {
                "Marca una O"
            }));
            app.puzzle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))
                .unwrap();
            let result = render(&mut app);
            assert!(result.contains(if km < 2099 { "Solution" } else { "Solución" }));
            assert!(result.contains(if km < 2099 {
                "Enter Continue"
            } else {
                "Enter Continuar"
            }));
        }
    }

    #[test]
    fn incomplete_boards_are_free_and_a_solution_is_graded_once() {
        use KeyCode::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("progress.json");
        let mut app = Study::new(Store::open_at(&path, &[], &[], &[]).unwrap());
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.open_puzzle(&PUZZLES[0]);
        app.key(press(Enter)).unwrap();
        assert!(!app.error.is_empty());
        assert!(app.store.course.puzzle_reviews.is_empty());
        for k in [
            Char('o'),
            Right,
            Down,
            Char('O'),
            Right,
            Down,
            Char('o'),
            Enter,
        ] {
            app.key(press(k)).unwrap();
        }
        assert!(app.attempt.as_ref().unwrap().right);
        app.key(press(Esc)).unwrap();
        app.key(press(Enter)).unwrap();
        assert_eq!(app.store.course.earned_km, 1);
        drop(app);
        let reopened = Store::open_at(&path, &[], &[], &[]).unwrap();
        let review = &reopened.course.puzzle_reviews["edades"];
        assert_eq!((review.correct, review.incorrect), (1, 0));
        assert!(review.due > now() + 86_000);
    }

    #[test]
    fn wrong_grid_and_giving_up_share_the_same_scoring_as_cards() {
        use KeyCode::*;
        let dir = tempfile::tempdir().unwrap();
        let mut app =
            Study::new(Store::open_at(&dir.path().join("progress.json"), &[], &[], &[]).unwrap());
        app.open_puzzle(&PUZZLES[1]);
        for k in [
            Char('o'),
            Right,
            Down,
            Char('o'),
            Right,
            Down,
            Char('o'),
            Enter,
        ] {
            app.key(KeyEvent::new(k, KeyModifiers::NONE)).unwrap();
        }
        assert!(!app.attempt.as_ref().unwrap().right);
        assert_eq!(app.store.course.points.balance(), 988.0);
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        let buffer = term.backend().buffer();
        let text: String = (0..24)
            .flat_map(|y| (0..80).map(move |x| buffer[(x, y)].symbol()))
            .collect();
        assert!(text.contains("Reading comprehension"));
        assert!(text.contains("Incorrect · Solution"));
        assert!(text.contains("Ana → Camión"));
        app.open_puzzle(&PUZZLES[1]);
        app.key(KeyEvent::new(Esc, KeyModifiers::NONE)).unwrap();
        assert_eq!(app.store.course.points.balance(), 940.0);
        assert_eq!(app.store.course.earned_km, 0);
        assert_eq!(app.store.course.puzzle_reviews["viaje"].incorrect, 2);
    }
}
