use super::{Attempt, CardInquiry, Proposal, Screen, Study};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    prelude::*,
    widgets::{Block, Borders},
};
use std::time::{Duration, Instant};

const FLASH: Duration = Duration::from_millis(240);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Shortcut {
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    pub(super) event: KeyEvent,
    pub(super) available: bool,
}

fn shortcut(key: &'static str, label: &'static str, code: KeyCode) -> Shortcut {
    let modifiers = if key.starts_with("Ctrl+") {
        KeyModifiers::CONTROL
    } else if key.starts_with("Shift+") {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    Shortcut {
        key,
        label,
        event: KeyEvent::new(code, modifiers),
        available: true,
    }
}

impl Shortcut {
    fn when(mut self, available: bool) -> Self {
        self.available = available;
        self
    }

    fn on_upper_row(self) -> bool {
        matches!(self.event.code, KeyCode::F(1 | 7) | KeyCode::Char('d'))
    }
}

impl Study {
    pub(super) fn shortcuts(&self) -> Vec<Shortcut> {
        let mut keys = self.actions();
        if self.store.course.mode == crate::course::StudyMode::Drills {
            keys.retain(|s| !matches!(s.event.code, KeyCode::F(1..=6 | 8) | KeyCode::Char('d')));
        }
        if self.store.course.in_mexico() {
            for button in &mut keys {
                if button.key == "Space" {
                    button.key = "Espacio";
                }
                button.label = match button.label {
                    "Rule out" => "Descartar",
                    "Mark" => "Marcar",
                    "Clear" => "Borrar",
                    "Quit" => "Salir",
                    "Cancel" => "Cancelar",
                    "Request practice" => "Pedir ejercicios",
                    "New line" => "Salto de línea",
                    "Digraph" => "Dígrafo",
                    "Return to card" => "Volver a la tarjeta",
                    "Close explanation" => "Cerrar explicación",
                    "Write" => "Escribir",
                    "Read" => "Leer",
                    "Scroll up" => "Subir",
                    "Scroll down" => "Bajar",
                    "Clarify question" => "Aclarar pregunta",
                    "Dispute result" => "Cuestionar resultado",
                    "Explain" => "Explicar",
                    "Check" => "Revisar",
                    "Next" => "Siguiente",
                    "Dispute card" => "Cuestionar tarjeta",
                    "Choose" => "Elegir",
                    "Submit" => "Enviar",
                    "Follow up" => "Responder",
                    "Keep card" => "Conservar tarjeta",
                    "Apply correction" => "Aplicar corrección",
                    "Retire card" => "Retirar tarjeta",
                    "Submit dispute" => "Enviar objeción",
                    "Send follow-up" => "Enviar respuesta",
                    "Ask Codex" => "Preguntar a Codex",
                    "Continue" => "Continuar",
                    "Custom practice" => "Práctica personalizada",
                    "Retry saved corrections" => "Reintentar correcciones",
                    "Retry preparation" => "Reintentar preparación",
                    "Give up" => "Rendirse",
                    "Back to reply" => "Volver a la respuesta",
                    "Cancel dispute" => "Cancelar objeción",
                    "Reviews" => "Repasar",
                    label => label,
                };
            }
        }
        keys
    }

    fn actions(&self) -> Vec<Shortcut> {
        use KeyCode::*;
        let reviewing = matches!(self.screen, Screen::Review) && self.current.is_some();
        let quit = shortcut("Ctrl+C", "Quit", Char('c'));
        if matches!(self.screen, Screen::Puzzle(_)) {
            let mut keys = if self.attempt.is_some() {
                vec![shortcut("Enter", "Continue", Enter)]
            } else {
                vec![
                    shortcut("X", "Rule out", Char('x')),
                    shortcut("O", "Mark", Char('o')),
                    shortcut("Space", "Clear", Char(' ')),
                    shortcut("Enter", "Check", Enter),
                    shortcut("Esc", "Give up", Esc),
                ]
            };
            keys.push(quit);
            return keys;
        }
        if self.pending.is_some() && !reviewing {
            return vec![shortcut("Esc", "Cancel", Esc), quit];
        }
        if matches!(self.screen, Screen::Custom { .. }) {
            return vec![
                shortcut("Enter", "Request practice", Enter),
                shortcut("Ctrl+N", "New line", Char('n')),
                shortcut("Ctrl+K", "Digraph", Char('k')),
                shortcut("Esc", "Cancel", Esc),
                quit,
            ];
        }
        if matches!(self.screen, Screen::Explanation { .. }) {
            return vec![
                shortcut("Esc", "Return to card", Esc),
                shortcut("F7", "Close explanation", F(7)),
                shortcut("F2", "Write", F(2)),
                shortcut("F3", "Read", F(3)),
                shortcut("PgUp", "Scroll up", PageUp),
                shortcut("PgDn", "Scroll down", PageDown),
                quit,
            ];
        }
        let mut keys = Vec::new();
        if reviewing {
            let answering = self.attempt.is_none();
            let disputable = self.attempt.as_ref().is_some_and(Attempt::disputable);
            keys.push(shortcut("F1", "Clarify question", F(1)));
            keys.push(shortcut("D", "Dispute result", Char('d')).when(disputable));
            keys.push(shortcut("F7", "Explain", F(7)));

            keys.push(shortcut(
                "Enter",
                if answering { "Check" } else { "Next" },
                Enter,
            ));
            keys.push(shortcut("F6", "Dispute card", F(6)));
            for (digit, name) in [('1', "1"), ('2', "2"), ('3', "3"), ('4', "4")]
                .into_iter()
                .take(self.review_choices().len())
            {
                keys.push(shortcut(name, "Choose", Char(digit)).when(answering));
            }
        }
        let mut add = |key, label, code| keys.push(shortcut(key, label, code));
        match &self.screen {
            Screen::Writing => {
                add("Enter", "Submit", Enter);
                add("Ctrl+N", "New line", Char('n'));
            }
            Screen::CardFeedback {
                kind: CardInquiry::Dispute,
                reply,
                history,
                ..
            } => {
                if let Some(reply) = reply {
                    add("F6", "Follow up", F(6));
                    add(
                        "Enter",
                        match reply.proposal {
                            Proposal::Keep => "Keep card",
                            Proposal::Correct(_) => "Apply correction",
                            Proposal::Retire => "Retire card",
                        },
                        Enter,
                    );
                } else {
                    add(
                        "Enter",
                        if history.is_empty() {
                            "Submit dispute"
                        } else {
                            "Send follow-up"
                        },
                        Enter,
                    );
                    add("Ctrl+N", "New line", Char('n'));
                }
            }
            Screen::CardFeedback { reply, .. } => match reply.as_deref().map(|r| &r.proposal) {
                None => add("Enter", "Ask Codex", Enter),
                Some(Proposal::Correct(_)) => add("A", "Apply correction", Char('a')),
                Some(Proposal::Retire) => add("R", "Retire card", Char('r')),
                Some(Proposal::Keep) => add("Enter", "Return to card", Enter),
            },
            Screen::Feedback => add("Enter", "Continue", Enter),
            Screen::Review
            | Screen::Custom { .. }
            | Screen::Explanation { .. }
            | Screen::Puzzle(_)
            | Screen::LevelUp(_) => {}
        }
        if matches!(self.screen, Screen::Review | Screen::Feedback) {
            add("F2", "Write", F(2));
            add("F3", "Read", F(3));
        }
        if matches!(
            self.screen,
            Screen::Review | Screen::Writing | Screen::Feedback
        ) {
            add("F8", "Custom practice", F(8));
        }
        // Keep the digraph slot when a typed review switches from Check to Next.
        if self.editable() || (reviewing && self.review_choices().is_empty()) {
            add("Ctrl+K", "Digraph", Char('k'));
        }
        if !matches!(self.screen, Screen::Review) {
            add("PgUp", "Scroll up", PageUp);
            add("PgDn", "Scroll down", PageDown);
        }
        if !matches!(self.screen, Screen::CardFeedback { .. }) {
            if self.expansion_error.is_some() {
                add("F4", "Retry saved corrections", F(4));
            }
            if self.vocabulary_errors().next().is_some() {
                if matches!(self.screen, Screen::Review) && !reviewing {
                    add("F7", "Explain", F(7));
                }
                add("F5", "Retry preparation", F(5));
            }
        }
        let escape = shortcut(
            "Esc",
            match self.screen {
                Screen::Review if self.pending.is_some() => "Cancel",
                Screen::Review => "Give up",
                Screen::CardFeedback {
                    kind: CardInquiry::Dispute,
                    reply: None,
                    ref history,
                    ..
                } if !history.is_empty() => "Back to reply",
                Screen::CardFeedback {
                    kind: CardInquiry::Dispute,
                    ..
                } => "Cancel dispute",
                Screen::CardFeedback { .. } => "Return to card",
                _ => "Reviews",
            },
            Esc,
        );
        keys.push(escape.when(
            !matches!(self.screen, Screen::Review)
                || self.pending.is_some()
                || (reviewing && self.attempt.is_none()),
        ));
        keys.push(quit);
        if reviewing {
            for s in &mut keys {
                if self.pending.is_some() {
                    s.available = s.event.code == Esc || *s == quit;
                } else if s.event.code == Char('k') {
                    s.available = self.editable();
                }
            }
        }
        keys
    }
}

struct Flash {
    keys: Vec<Shortcut>,
    pressed: Shortcut,
    // Start the timer on the first visible frame, after the command has run.
    until: Option<Instant>,
}

#[derive(Default)]
pub(super) struct ShortcutBar {
    // Keep the activated command visible even when its action changes screens.
    flash: Option<Flash>,
    buttons: Vec<(Rect, Shortcut)>,
}

impl ShortcutBar {
    pub(super) fn remaining(&self) -> Option<Duration> {
        self.flash
            .as_ref()
            .and_then(|f| f.until)
            .map(|until| until.saturating_duration_since(Instant::now()))
    }

    fn press(&mut self, keys: Vec<Shortcut>, event: KeyEvent) {
        if let Some(&pressed) = keys.iter().find(|s| {
            s.available && s.event.code == event.code && s.event.modifiers == event.modifiers
        }) {
            self.flash = Some(Flash {
                keys,
                pressed,
                until: None,
            });
        }
    }

    fn place(buttons: &mut Vec<(Rect, Shortcut)>, keys: &[Shortcut], width: u16) -> u16 {
        buttons.clear();
        let (mut x, mut y) = (0u16, 0u16);
        let reviewing = keys.first().is_some_and(|s| s.event.code == KeyCode::F(1));
        let mut upper = reviewing;
        for &s in keys {
            let size = (Span::raw(s.key).width() + 1 + Span::raw(s.label).width()) as u16;
            // Check/Next and Give up/Cancel share slots across review states.
            let slot = match (reviewing, s.event.code) {
                (true, KeyCode::Enter) if matches!(s.label, "Revisar" | "Siguiente") => {
                    "Enter Siguiente".len() as u16
                }
                (true, KeyCode::Esc) if matches!(s.label, "Rendirse" | "Cancelar") => {
                    "Esc Rendirse".len() as u16
                }
                (true, KeyCode::Enter) => "Enter Check".len() as u16,
                (true, KeyCode::Esc) => "Esc Give up".len() as u16,
                _ => size,
            };
            if x > 0 && ((upper && !s.on_upper_row()) || x.saturating_add(slot) > width) {
                x = 0;
                y += 1;
            }
            upper = reviewing && s.on_upper_row();
            if s.available {
                buttons.push((Rect::new(x, y, size.min(width), 1), s));
            }
            x = x.saturating_add(slot + 2);
        }
        y + 1
    }

    fn draw(&mut self, frame: &mut Frame, current: Vec<Shortcut>) -> u16 {
        if self.remaining() == Some(Duration::ZERO) {
            self.flash = None;
        }
        if let Some(flash) = &mut self.flash {
            flash.until.get_or_insert_with(|| Instant::now() + FLASH);
        }
        let pressed = self.flash.as_ref().map(|f| f.pressed);
        let keys = self
            .flash
            .as_ref()
            .map_or(current.as_slice(), |f| f.keys.as_slice());
        let rows = Self::place(&mut self.buttons, keys, frame.area().width);
        let area = frame.area();
        let height = rows.min(area.height);
        for (rect, s) in &mut self.buttons {
            rect.x += area.x;
            rect.y += area.bottom() - height;
            *rect = rect.intersection(area);
            let active = Some(*s) == pressed;
            let lit = Style::new().fg(Color::Cyan).bg(Color::Black).reversed();
            let key = if active { lit } else { Style::new().cyan() };
            let label = if active { lit } else { Style::new().white() };
            frame.render_widget(
                Line::from(vec![
                    Span::styled(s.key, key),
                    Span::styled(" ", label),
                    Span::styled(s.label, label),
                ]),
                *rect,
            );
        }
        self.buttons.retain(|(_, s)| current.contains(s));
        if height < area.height {
            let divider = Rect::new(area.x, area.bottom() - height - 1, area.width, 1);
            frame.render_widget(
                Block::default()
                    .borders(Borders::TOP)
                    .border_style(Style::new().dark_gray()),
                divider,
            );
            return height + 1;
        }
        height
    }

    pub(super) fn click(&self, at: Position) -> Option<KeyEvent> {
        self.buttons
            .iter()
            .find(|(rect, _)| rect.contains(at))
            .map(|(_, s)| s.event)
    }
}

impl Study {
    pub(super) fn draw_shortcuts(&mut self, frame: &mut Frame) -> u16 {
        self.bar.draw(frame, self.shortcuts())
    }

    pub(super) fn flash_shortcut(&mut self, event: KeyEvent) {
        let keys = self.shortcuts();
        self.bar.press(keys, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn grading_keeps_the_review_rows_and_click_targets_in_place() {
        let clarify = shortcut("F1", "Clarify question", KeyCode::F(1));
        let dispute = shortcut("D", "Dispute result", KeyCode::Char('d'));
        let edit = shortcut("Ctrl+K", "Digraph", KeyCode::Char('k'));
        let read = shortcut("F3", "Read", KeyCode::F(3));
        let give_up = shortcut("Esc", "Give up", KeyCode::Esc);
        let quit = shortcut("Ctrl+C", "Quit", KeyCode::Char('c'));
        let check = shortcut("Enter", "Check", KeyCode::Enter);
        let next = shortcut("Enter", "Next", KeyCode::Enter);
        for width in [25, 40, 80] {
            let mut term = Terminal::new(TestBackend::new(width, 10)).unwrap();
            let mut bar = ShortcutBar::default();
            let before = vec![
                clarify,
                dispute.when(false),
                check,
                edit,
                read,
                give_up,
                quit,
            ];
            let after = vec![
                clarify,
                dispute,
                next,
                edit.when(false),
                read,
                give_up.when(false),
                quit,
            ];
            let mut height = 0;
            term.draw(|frame| {
                height = bar.draw(frame, before.clone());
            })
            .unwrap();
            let buttons = bar.buttons.clone();
            let rect = |buttons: &[(Rect, Shortcut)], s: Shortcut| {
                buttons.iter().find(|(_, key)| *key == s).unwrap().0
            };
            bar.press(before.clone(), dispute.event);
            assert!(bar.flash.is_none());
            term.draw(|frame| assert_eq!(bar.draw(frame, after.clone()), height))
                .unwrap();
            for s in [clarify, read, quit] {
                assert_eq!(rect(&buttons, s), rect(&bar.buttons, s));
            }
            let enter = rect(&bar.buttons, next);
            let d = rect(&bar.buttons, dispute);
            assert_eq!(rect(&buttons, check).as_position(), enter.as_position());
            assert!(d.y < enter.y);
            assert!(rect(&bar.buttons, clarify).y <= d.y);
            assert_eq!(bar.click(d.as_position()), Some(dispute.event));
            assert_eq!(bar.click(rect(&buttons, edit).as_position()), None);
            term.draw(|frame| {
                bar.draw(frame, before);
            })
            .unwrap();
            assert_eq!(bar.click(d.as_position()), None);
        }
    }

    #[test]
    fn bottom_bar_wraps_and_flashes_the_original_action_across_a_screen_change() {
        let check = shortcut("Enter", "Check", KeyCode::Enter);
        let digraph = shortcut("Ctrl+K", "Digraph", KeyCode::Char('k'));
        let next = shortcut("Enter", "Next", KeyCode::Enter);
        let mut bar = ShortcutBar::default();
        let mut term = Terminal::new(TestBackend::new(17, 6)).unwrap();
        term.draw(|frame| {
            assert_eq!(bar.draw(frame, vec![check, digraph]), 3);
        })
        .unwrap();
        let buf = term.backend().buffer();
        for x in 0..17 {
            assert_eq!(buf[(x, 3)].symbol(), "─");
        }
        assert_eq!(bar.click(Position::new(0, 3)), None);
        assert_eq!(buf[(0, 4)].fg, Color::Cyan);
        assert_eq!(buf[(6, 4)].fg, Color::White);
        assert_eq!(buf[(0, 5)].symbol(), "C");
        assert_eq!(bar.click(Position::new(9, 5)), Some(digraph.event));

        bar.press(
            vec![check, digraph],
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE),
        );
        assert!(bar.flash.is_none());
        bar.press(vec![check, digraph], check.event);
        term.draw(|frame| {
            bar.draw(frame, vec![next]);
        })
        .unwrap();
        let buf = term.backend().buffer();
        assert_eq!(buf[(6, 4)].symbol(), "C");
        for x in 0..11 {
            assert_eq!(buf[(x, 4)].fg, Color::Cyan);
            assert_eq!(buf[(x, 4)].bg, Color::Black);
            assert!(buf[(x, 4)].modifier.contains(Modifier::REVERSED));
        }
        assert_eq!(bar.click(Position::new(0, 4)), None);
        bar.flash.as_mut().unwrap().until = Some(Instant::now());
        term.draw(|frame| {
            bar.draw(frame, vec![next]);
        })
        .unwrap();
        let buf = term.backend().buffer();
        assert_eq!(buf[(6, 5)].symbol(), "N");
        assert_eq!(buf[(6, 5)].fg, Color::White);
        assert_eq!(buf[(6, 5)].bg, Color::Reset);
        assert_eq!(bar.click(Position::new(6, 5)), Some(next.event));
    }
}
