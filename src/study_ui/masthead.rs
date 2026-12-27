use ratatui::prelude::*;

pub(super) const BANNERS: [&[u8]; crate::course::ROUTE_KM.len()] = [
    include_bytes!("banners/01.png"),
    include_bytes!("banners/02.png"),
    include_bytes!("banners/03.png"),
    include_bytes!("banners/04.png"),
    include_bytes!("banners/05.png"),
    include_bytes!("banners/06.png"),
    include_bytes!("banners/07.png"),
    include_bytes!("banners/08.png"),
    include_bytes!("banners/09.png"),
    include_bytes!("banners/10.png"),
    include_bytes!("banners/11.png"),
];

// The same landscapes sampled at terminal resolution. Each half-block carries two pixels.
const WIDTH: usize = 80;
const HEIGHT: usize = 18;
const PIXELS: &[u8; WIDTH * HEIGHT * 3 * BANNERS.len()] = include_bytes!("banners/terminal.rgb");

pub(super) fn draw(frame: &mut Frame, area: Rect, level: usize) {
    let color = |x, y| {
        let i = (((level - 1) * HEIGHT + y) * WIDTH + x) * 3;
        Color::Rgb(PIXELS[i], PIXELS[i + 1], PIXELS[i + 2])
    };
    for dy in 0..area.height {
        let sample =
            |half: usize| (2 * usize::from(dy) + half) * HEIGHT / (2 * usize::from(area.height));
        for dx in 0..area.width {
            let x = usize::from(dx) * WIDTH / usize::from(area.width);
            frame.buffer_mut()[(area.x + dx, area.y + dy)]
                .set_char('▀')
                .set_fg(color(x, sample(0)))
                .set_bg(color(x, sample(1)));
        }
    }
}
