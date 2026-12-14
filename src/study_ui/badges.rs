use ratatui::{Frame, prelude::*, widgets::Paragraph};

// ISO 3166-2:MX, sorted by Spanish subdivision name. Ciudad de México uses its local abbreviation.
const CODES: [&str; 32] = [
    "MX-AGU", "MX-BCN", "MX-BCS", "MX-CAM", "MX-CHP", "MX-CHH", "CDMX", "MX-COA", "MX-COL",
    "MX-DUR", "MX-GUA", "MX-GRO", "MX-HID", "MX-JAL", "MX-MEX", "MX-MIC", "MX-MOR", "MX-NAY",
    "MX-NLE", "MX-OAX", "MX-PUE", "MX-QUE", "MX-ROO", "MX-SLP", "MX-SIN", "MX-SON", "MX-TAB",
    "MX-TAM", "MX-TLA", "MX-VER", "MX-YUC", "MX-ZAC",
];

fn earned(mastered: usize, associated: usize) -> &'static [&'static str] {
    // Fibonacci thresholds are integers, so only the whole part of log2 matters.
    let association_points = (associated as u128 + 1).ilog2() as usize;
    let score = mastered.saturating_add(association_points);
    let (mut threshold, mut next) = (1, 2);
    let mut count = 0;
    while count < CODES.len() && score >= threshold {
        count += 1;
        (threshold, next) = (next, threshold + next);
    }
    &CODES[..count]
}

#[derive(Default)]
pub(super) struct Badges {
    area: Rect,
    offset: usize,
    max_offset: usize,
}

impl Badges {
    // Return the area available to the study interface beside the stack.
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        mastered: usize,
        associated: usize,
    ) -> Rect {
        const WIDTH: u16 = 10;
        let codes = earned(mastered, associated);
        let capacity = usize::from(area.height.saturating_sub(1) / 2);
        if codes.is_empty() || area.width <= WIDTH || capacity == 0 {
            self.area = Rect::default();
            return area;
        }
        self.max_offset = codes.len().saturating_sub(capacity);
        self.offset = self.offset.min(self.max_offset);
        let visible = &codes[self.offset..codes.len().min(self.offset + capacity)];
        self.area = Rect::new(
            area.right() - WIDTH,
            area.y,
            WIDTH,
            (2 * visible.len() + 1) as u16,
        );

        let edge = |left: &'static str, middle: &'static str, right: &'static str| {
            Line::from(vec![left.green(), middle.white(), right.red()])
        };
        let mut lines = vec![edge(
            "╭──",
            if self.offset > 0 {
                "─▲──"
            } else {
                "────"
            },
            "──╮",
        )];
        for (i, code) in visible.iter().enumerate() {
            if i > 0 {
                lines.push(edge("├──", "────", "──┤"));
            }
            lines.push(Line::from(vec![
                "│".green(),
                Span::raw(format!("{code:^8}")),
                "│".red(),
            ]));
        }
        lines.push(edge(
            "╰──",
            if self.offset < self.max_offset {
                "─▼──"
            } else {
                "────"
            },
            "──╯",
        ));
        frame.render_widget(Paragraph::new(lines), self.area);
        Rect {
            width: area.width - WIDTH,
            ..area
        }
    }

    pub fn scroll(&mut self, at: Position, down: bool) -> bool {
        if !self.area.contains(at) || self.max_offset == 0 {
            return false;
        }
        self.offset = if down {
            (self.offset + 1).min(self.max_offset)
        } else {
            self.offset.saturating_sub(1)
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn fibonacci_levels_earn_subdivisions_in_order() {
        for (mastered, associated, expected) in [
            (0, 0, None),
            (0, 1, Some("MX-AGU")),
            (0, 2, Some("MX-AGU")),
            (0, 3, Some("MX-BCN")),
            (1, 4, Some("MX-BCS")),
            (0, 877, Some("MX-CHP")),
            (16, 31, Some("CDMX")),
            (82, 126, Some("MX-COL")),
            (82, 127, Some("MX-DUR")),
            (3524577 - 22, 4194304, Some("MX-YUC")),
            (3524578 - 22, 4194304, Some("MX-ZAC")),
            (usize::MAX, usize::MAX, Some("MX-ZAC")),
        ] {
            assert_eq!(earned(mastered, associated).last().copied(), expected);
        }
    }

    #[test]
    fn stack_is_empty_at_zero_and_scrolls_to_the_final_plain_badge() {
        let mut terminal = Terminal::new(TestBackend::new(50, 9)).unwrap();
        let mut stack = Badges::default();
        terminal
            .draw(|frame| {
                assert_eq!(stack.draw(frame, frame.area(), 0, 0), frame.area());
            })
            .unwrap();
        terminal
            .draw(|frame| {
                assert_eq!(stack.draw(frame, frame.area(), usize::MAX, 0).width, 40);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        let row = |y| (40..50).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert_eq!(row(1), "│ MX-AGU │");
        assert_eq!(row(3), "│ MX-BCN │");
        assert_eq!(
            [buf[(40, 0)].fg, buf[(44, 0)].fg, buf[(49, 0)].fg],
            [Color::Green, Color::White, Color::Red]
        );
        assert_eq!(
            [buf[(40, 1)].fg, buf[(49, 1)].fg],
            [Color::Green, Color::Red]
        );
        assert_eq!(buf[(42, 1)].fg, Color::Reset);
        assert!(!buf[(42, 1)].modifier.contains(Modifier::BOLD));
        assert!(!stack.scroll(Position::new(0, 0), true));
        for _ in 0..CODES.len() {
            assert!(stack.scroll(Position::new(41, 1), true));
        }
        terminal
            .draw(|frame| {
                stack.draw(frame, frame.area(), usize::MAX, 0);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        assert_eq!(
            (40..50).map(|x| buf[(x, 7)].symbol()).collect::<String>(),
            "│ MX-ZAC │"
        );
    }
}
