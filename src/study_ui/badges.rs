use crate::course::ROUTE_KM;
use ratatui::{Frame, prelude::*, widgets::Paragraph};

const FRONTERA: &str = "Frontera";

// UN/LOCODE cities, ISO 3166-2 for Louisiana, and the local abbreviation CDMX.
const ROUTE: [&str; ROUTE_KM.len()] = [
    "US-TYS", // Knoxville
    "US-TCL", // Tuscaloosa
    "US-LA",  // Louisiana
    "US-SAT", // San Antonio
    "US-LRD", // Laredo
    FRONTERA, // Border crossing
    "MX-MTY", // Monterrey
    "MX-SLP", // San Luis Potosí
    "MX-QRO", // Querétaro
    "CDMX",   // Ciudad de México
    "MX-CVC", // Cuernavaca
];

// Each stack shares borders between badges. Frontera occupies just one row.
fn height(levels: &[&str]) -> usize {
    2 * levels.len() + 1
        - usize::from(levels.first() == Some(&FRONTERA))
        - usize::from(levels.last() == Some(&FRONTERA))
}

pub(super) fn earned(level: usize) -> Vec<Line<'static>> {
    badge_lines(&ROUTE[..level], false, false)
}

fn badge_lines(visible: &[&str], clipped_above: bool, clipped_below: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (i, &code) in visible.iter().enumerate() {
        if code == FRONTERA {
            lines.push(Line::from(FRONTERA).centered());
            continue;
        }
        let (left, right) = if code.starts_with("US-") {
            (Color::Red, Color::Blue)
        } else {
            (Color::Green, Color::Red)
        };
        let edge = |start: &'static str, middle: &'static str, end: &'static str| {
            Line::from(vec![start.fg(left), middle.white(), end.fg(right)])
        };
        if i == 0 || visible[i - 1] == FRONTERA {
            let above = clipped_above && lines.len() <= 1;
            lines.push(edge(
                "╭──",
                if above {
                    "─▲──"
                } else {
                    "────"
                },
                "──╮",
            ));
        } else {
            lines.push(edge("├──", "────", "──┤"));
        }
        lines.push(Line::from(vec![
            "│".fg(left),
            Span::raw(format!("{code:^8}")),
            "│".fg(right),
        ]));
        if i + 1 == visible.len() || visible[i + 1] == FRONTERA {
            let below = clipped_below && i + 2 >= visible.len();
            lines.push(edge(
                "╰──",
                if below {
                    "─▼──"
                } else {
                    "────"
                },
                "──╯",
            ));
        }
    }
    lines
}

#[derive(Default)]
pub(super) struct Badges {
    area: Rect,
    offset: usize,
    max_offset: usize,
}

impl Badges {
    // Return the area available to the study interface beside the stack.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, level: usize) -> Rect {
        const WIDTH: u16 = 10;
        let levels = &ROUTE[..level];
        if levels.is_empty() || area.width <= WIDTH || area.height < 3 {
            *self = Self::default();
            return area;
        }
        self.max_offset = 0;
        while height(&levels[self.max_offset..]) > usize::from(area.height) {
            self.max_offset += 1;
        }
        self.offset = self.offset.min(self.max_offset);
        let mut visible = &levels[self.offset..];
        while height(visible) > usize::from(area.height) {
            visible = &visible[..visible.len() - 1];
        }

        let lines = badge_lines(visible, self.offset > 0, self.offset < self.max_offset);
        self.area = Rect::new(area.right() - WIDTH, area.y, WIDTH, lines.len() as u16);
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
    fn cities_unlock_at_their_driving_distances() {
        use crate::course::level_at;
        assert_eq!(&ROUTE[..level_at(0.0)], ["US-TYS"]);
        assert_eq!(&ROUTE[..level_at(505.0)], ["US-TYS", "US-TCL"]);
        for (i, &km) in ROUTE_KM.iter().enumerate().skip(1) {
            assert_eq!(level_at(km - 0.01), i);
            assert_eq!(level_at(km), i + 1);
        }
        assert_eq!(level_at(3334.0), ROUTE.len());
    }

    fn row(buf: &Buffer, y: u16) -> String {
        (40..50).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn frontera_is_plain_between_two_closed_stacks() {
        let mut terminal = Terminal::new(TestBackend::new(50, 23)).unwrap();
        let mut stack = Badges::default();
        terminal
            .draw(|frame| {
                assert_eq!(stack.draw(frame, frame.area(), ROUTE.len()).width, 40);
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        for (y, expected) in [
            (1, "│ US-TYS │"),
            (3, "│ US-TCL │"),
            (5, "│ US-LA  │"),
            (7, "│ US-SAT │"),
            (9, "│ US-LRD │"),
            (10, "╰────────╯"),
            (11, " Frontera "),
            (12, "╭────────╮"),
            (13, "│ MX-MTY │"),
            (15, "│ MX-SLP │"),
            (17, "│ MX-QRO │"),
            (19, "│  CDMX  │"),
            (21, "│ MX-CVC │"),
        ] {
            assert_eq!(row(buf, y), expected);
        }
        for y in 0..23 {
            if y == 11 {
                for x in 40..50 {
                    assert_eq!(buf[(x, y)].fg, Color::Reset);
                    assert!(buf[(x, y)].modifier.is_empty());
                }
                continue;
            }
            let sides = if y < 11 {
                [Color::Red, Color::Blue]
            } else {
                [Color::Green, Color::Red]
            };
            assert_eq!([buf[(40, y)].fg, buf[(49, y)].fg], sides);
            assert_eq!(
                buf[(44, y)].fg,
                if y % 2 == 0 {
                    Color::White
                } else {
                    Color::Reset
                }
            );
        }
    }

    #[test]
    fn short_stack_scrolls_across_the_border_and_shrinks_when_progress_drops() {
        let mut terminal = Terminal::new(TestBackend::new(50, 9)).unwrap();
        let mut stack = Badges::default();
        terminal
            .draw(|frame| {
                assert_eq!(stack.draw(frame, frame.area(), 1).width, 40);
            })
            .unwrap();
        assert_eq!(row(terminal.backend().buffer(), 1), "│ US-TYS │");
        assert_eq!(row(terminal.backend().buffer(), 3), "          ");
        terminal
            .draw(|frame| {
                stack.draw(frame, frame.area(), ROUTE.len());
            })
            .unwrap();
        assert!(!stack.scroll(Position::new(0, 0), true));
        for _ in 0..ROUTE.len() {
            assert!(stack.scroll(Position::new(41, 1), true));
        }
        terminal
            .draw(|frame| {
                stack.draw(frame, frame.area(), ROUTE.len());
            })
            .unwrap();
        assert_eq!(row(terminal.backend().buffer(), 7), "│ MX-CVC │");
        terminal
            .draw(|frame| {
                stack.draw(frame, frame.area(), 6);
            })
            .unwrap();
        assert_eq!(row(terminal.backend().buffer(), 7), " Frontera ");
        terminal
            .draw(|frame| {
                stack.draw(frame, frame.area(), 1);
            })
            .unwrap();
        assert_eq!(row(terminal.backend().buffer(), 1), "│ US-TYS │");
        assert_eq!(row(terminal.backend().buffer(), 7), "          ");
    }
}
