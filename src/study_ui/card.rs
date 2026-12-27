use crate::course::{Exercise, Kind};
use ratatui::{
    Frame,
    prelude::*,
    widgets::{Block, BorderType, Borders, Paragraph, Wrap},
};

pub(super) const WRITING: Color = Color::Rgb(253, 227, 166);
pub(super) const READING: Color = Color::Rgb(235, 208, 228);
pub(super) const NEUTRAL: Color = Color::Rgb(219, 222, 231);
const CHOICES: Color = Color::Rgb(252, 208, 177);
const MEANING: Color = Color::Rgb(190, 222, 247);
const SENSE: Color = Color::Rgb(218, 201, 246);
const CONJUGATION: Color = Color::Rgb(194, 229, 223);
const TRANSLATION: Color = Color::Rgb(246, 219, 180);
const BLANK: Color = Color::Rgb(244, 208, 225);
pub(super) const PALETTE: [Color; 9] = [
    MEANING,
    SENSE,
    CONJUGATION,
    TRANSLATION,
    BLANK,
    CHOICES,
    WRITING,
    READING,
    NEUTRAL,
];
pub(super) const INK: Color = Color::Rgb(36, 40, 55);
pub(super) const DIRECTION: Color = Color::Rgb(64, 62, 83);
pub(super) const ERROR: Color = Color::Rgb(137, 34, 44);
pub(super) const DEBUG_NOTICE: Color = Color::Rgb(110, 64, 10);

pub(super) fn exercise_color(card: &Exercise) -> Color {
    match card.kind {
        Kind::MultipleChoice => CHOICES,
        Kind::Sense if !card.choices.is_empty() => CHOICES,
        Kind::Meaning | Kind::Introduction => MEANING,
        Kind::Sense => SENSE,
        Kind::Conjugation(_) => CONJUGATION,
        Kind::Translation => TRANSLATION,
        Kind::Blank => BLANK,
    }
}

pub(super) fn heading() -> Line<'static> {
    Line::from(vec!["Mexic".green(), "an Sp".white(), "anish".red()]).bold()
}

pub(super) struct CardView<'a> {
    pub title: String,
    pub face: Vec<Line<'a>>,
    pub response: Vec<Line<'a>>,
    // Where the browser inserts its native answer field among the response lines.
    pub answer_row: Option<usize>,
    pub color: Color,
    // Logical response line and text up to the editing cursor (or chosen option).
    pub focus: Option<(usize, String)>,
}

// Intersect a section of the scrollable page with the visible terminal rows.
fn visible(column: Rect, scroll: u16, start: u16, height: u16) -> (Rect, u16) {
    let skip = scroll.saturating_sub(start).min(height);
    let offset = start.saturating_sub(scroll).min(column.height);
    (
        Rect::new(
            column.x,
            column.y + offset,
            column.width,
            (height - skip).min(column.height - offset),
        ),
        skip,
    )
}

impl CardView<'_> {
    pub fn draw(mut self, frame: &mut Frame, area: Rect, scroll: &mut u16) {
        if area.is_empty() {
            return;
        }
        self.face.insert(0, Line::default());
        self.face.insert(0, Line::from(self.title));
        let available = area
            .width
            .saturating_sub(if area.width >= 30 { 4 } else { 0 })
            .min(76);
        let padding = if available >= 12 { 2 } else { 0 };
        let inset = padding + 1;
        let natural = self.face.iter().map(Line::width).max().unwrap_or(0);
        let width = (natural.saturating_add(usize::from(2 * inset))).min(available.into()) as u16;
        let column = |width| {
            Rect::new(
                area.x + (area.width - width) / 2,
                area.y,
                width,
                area.height,
            )
        };
        let card_column = column(width);
        let inner_width = width.saturating_sub(2 * inset).max(1);
        let wrap = Wrap { trim: false };
        let face = Paragraph::new(self.face)
            .wrap(wrap)
            .style(Style::new().fg(INK).bg(self.color));
        let rows = |p: &Paragraph, w| p.line_count(w).min(u16::MAX as usize) as u16;
        let face_rows = rows(&face, inner_width);
        let vertical_inset = if area.height >= 14 { 2 } else { 1 };
        let card_height = face_rows.saturating_add(2 * vertical_inset);
        let response_start = card_height.saturating_add(1);
        let focus_row = self.focus.map(|(line, prefix)| {
            let mut lines = self.response[..line].to_vec();
            lines.push(Line::from(prefix));
            rows(&Paragraph::new(lines).wrap(wrap), width).saturating_sub(1)
        });
        let has_response = !self.response.is_empty();
        let response = Paragraph::new(self.response).wrap(wrap);
        let response_rows = rows(&response, width);
        let height = if has_response {
            response_start.saturating_add(response_rows)
        } else {
            card_height
        };
        if let Some(row) = focus_row {
            let row = response_start.saturating_add(row);
            *scroll = (*scroll)
                .min(row)
                .max(row.saturating_add(1).saturating_sub(area.height));
        }
        *scroll = (*scroll).min(height.saturating_sub(area.height));
        let top =
            (area.height.saturating_sub(card_height) / 2).min(area.height.saturating_sub(height));
        let (card, skipped) = visible(card_column, *scroll, top, card_height);
        if !card.is_empty() {
            let mut borders = Borders::LEFT | Borders::RIGHT;
            if skipped == 0 {
                borders |= Borders::TOP;
            }
            if skipped.saturating_add(card.height) == card_height {
                borders |= Borders::BOTTOM;
            }
            frame.render_widget(
                Block::new()
                    .borders(borders)
                    .border_type(BorderType::Rounded)
                    .style(Style::new().fg(INK).bg(self.color)),
                card,
            );
            let (mut text, skip) = visible(
                card_column,
                *scroll,
                top.saturating_add(vertical_inset),
                face_rows,
            );
            text.x += inset.min(width);
            text.width = width.saturating_sub(2 * inset);
            frame.render_widget(face.scroll((skip, 0)), text);
        }
        let (area, skip) = visible(
            card_column,
            *scroll,
            top.saturating_add(response_start),
            response_rows,
        );
        frame.render_widget(response.scroll((skip, 0)), area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn title_and_exercise_formats_have_distinct_colors() {
        let title = heading();
        assert_eq!(title.to_string(), "Mexican Spanish");
        assert_eq!(
            title.spans.iter().map(Span::width).collect::<Vec<_>>(),
            [5; 3]
        );
        assert_eq!(
            title
                .spans
                .iter()
                .map(|s| s.style.fg.unwrap())
                .collect::<Vec<_>>(),
            [Color::Green, Color::White, Color::Red]
        );
        let mut card: Exercise = serde_json::from_value(
            serde_json::json!({"kind":"meaning","prompt":"manzana","answers":["apple"]}),
        )
        .unwrap();
        let meaning = exercise_color(&card);
        card.kind = Kind::Sense;
        let sense = exercise_color(&card);
        card.choices = vec![
            "An apple".into(),
            "A pear".into(),
            "A grape".into(),
            "A plum".into(),
        ];
        let choice = exercise_color(&card);
        assert_eq!(choice, CHOICES);
        assert_eq!(
            std::collections::HashSet::from([meaning, sense, choice, WRITING]).len(),
            4
        );
    }

    #[test]
    fn a_short_card_is_centered_and_choices_are_outside_its_border() {
        for (w, h) in [(100, 32), (40, 20)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            let mut scroll = 0;
            terminal
                .draw(|frame| {
                    CardView {
                        title: "#315 · Choose an answer".into(),
                        face: vec!["¿Quién firma?".into()],
                        response: vec!["1. La gerente".into(), "2. La cajera".into()],
                        color: CHOICES,
                        answer_row: None,
                        focus: None,
                    }
                    .draw(frame, frame.area(), &mut scroll);
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            let at = |text| {
                (0..h)
                    .find_map(|y| {
                        (0..w)
                            .find(|&x| buffer[(x, y)].symbol() == text)
                            .map(|x| (x, y))
                    })
                    .unwrap()
            };
            let (left, top) = at("╭");
            let (right, bottom) = at("╯");
            assert!(left > 0 && (w - 1 - right).abs_diff(left) <= 1);
            assert!(top.abs_diff(h - 1 - bottom) <= 1);
            let (x, y) = at("#");
            let option = (bottom + 1..h)
                .find(|&y| buffer[(left, y)].symbol() == "1")
                .unwrap();
            assert_eq!(buffer[(left, option)].bg, Color::Reset);
            assert_eq!(buffer[(x, y)].bg, CHOICES);
        }
    }

    #[test]
    fn a_long_response_follows_the_cursor_and_scrolls_back_to_the_prompt() {
        let mut terminal = Terminal::new(TestBackend::new(28, 9)).unwrap();
        let mut scroll = 0;
        for editing in [true, false] {
            if !editing {
                scroll = 0;
            }
            terminal
                .draw(|frame| {
                    let mut response = vec![Line::from("una respuesta larga"); 20];
                    response.push("fin▏".into());
                    CardView {
                        title: "Escritura".into(),
                        face: vec!["Escribe dos frases.".into()],
                        color: WRITING,
                        response,
                        answer_row: None,
                        focus: editing.then(|| (20, "fin▏".into())),
                    }
                    .draw(frame, frame.area(), &mut scroll);
                })
                .unwrap();
            let b = terminal.backend().buffer();
            assert_eq!(b.content.iter().any(|c| c.symbol() == "▏"), editing);
            assert_eq!(b.content.iter().any(|c| c.symbol() == "╭"), !editing);
        }
    }
}
