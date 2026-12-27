pub(super) use crate::course::trip::route_stop as banner;
use ratatui::{Frame, prelude::*, widgets::Paragraph};

pub(super) fn draw(frame: &mut Frame, level: usize, bonus: bool) {
    let area = frame.area();
    let (name, art) = banner(level);
    let mx = level >= crate::course::FRONTERA_LEVEL;
    let mut title = Text::raw(art.trim_end());
    if title.width() > area.width as usize || title.height() + 2 > area.height as usize {
        title = Text::raw(name);
    }
    let height = title.height() as u16;
    let width = title.width().min(area.width as usize) as u16;
    let show_level = area.height >= height + 4;
    let gap = u16::from(area.height >= height + 3);
    let mut y = area.y
        + area
            .height
            .saturating_sub(height + 1 + gap + 2 * u16::from(show_level))
            / 2;
    if y >= area.y + 5 {
        super::masthead::draw(
            frame,
            Rect::new(area.x, area.y, area.width, (y - area.y - 1).min(9)),
            level,
        );
    }
    let row = |y| Rect::new(area.x, y, area.width, 1);
    if show_level {
        let label = if mx {
            format!("Nivel {level}")
        } else if level == 3 {
            "Level 3 · Louisiana".to_owned()
        } else {
            format!("Level {level}")
        };
        frame.render_widget(
            Line::from(format!("🎉  {label}{}", if bonus { "  🔥 5×" } else { "" }))
                .centered()
                .yellow()
                .bold(),
            row(y),
        );
        y += 2;
    }
    // Center the entire block so that the glyphs' strokes stay aligned.
    let x = area.x + (area.width - width) / 2;
    frame.render_widget(Paragraph::new(title.bold()), Rect::new(x, y, width, height));
    y += height + gap;
    if y < area.bottom() {
        let prompt = if mx && area.width >= 29 {
            Line::from(vec![
                "Presiona ".into(),
                "Enter".cyan().bold(),
                " para continuar".into(),
            ])
        } else if !mx && area.width >= 23 {
            Line::from(vec![
                "Press ".into(),
                "Enter".cyan().bold(),
                " to Continue".into(),
            ])
        } else {
            Line::from("Enter").cyan().bold()
        };
        frame.render_widget(prompt.centered(), row(y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn rows(level: usize, width: u16, height: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|frame| draw(frame, level, false)).unwrap();
        let buf = term.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn all_route_names_fit_at_eighty_columns_and_fall_back_without_clipping() {
        let names = [
            "Knoxville",
            "Tuscaloosa",
            "New Orleans",
            "San Antonio",
            "Laredo",
            "Frontera",
            "Monterrey",
            "San Luis Potosí",
            "Querétaro",
            "Ciudad de México",
            "Cuernavaca",
        ];
        assert_eq!(names.len(), crate::course::ROUTE_KM.len());
        for (i, name) in names.into_iter().enumerate() {
            let level = i + 1;
            let (label, art) = banner(level);
            assert_eq!(label, name);
            let large = rows(level, 80, 24);
            let x = (80 - art.lines().map(str::len).max().unwrap()) / 2;
            let y = large
                .iter()
                .position(|s| s.contains(art.lines().next().unwrap()))
                .unwrap();
            for (j, line) in art.lines().enumerate() {
                assert_eq!(&large[y + j][x..x + line.len()], line);
            }
            for output in [large, rows(level, 30, 6)] {
                let message = if level >= 6 {
                    "Presiona Enter para continuar"
                } else {
                    "Press Enter to Continue"
                };
                assert!(output.iter().any(|s| s.trim() == message));
            }
            assert!(rows(level, 30, 6).iter().any(|s| s.trim() == name));
        }
    }
}
