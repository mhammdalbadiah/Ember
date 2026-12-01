//! Drawing the animated coal logo: real pixels where the terminal supports
//! images (Ghostty, kitty, WezTerm…), half blocks everywhere else.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Rect, Size},
    style::{Color, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use ratatui_image::Image;

use super::widgets;
use crate::tui::{app::App, color::Rgb, logo, theme::Theme};

/// The logo's footprint in cells: big when there's room, else small.
pub fn size_for(height: u16) -> Size {
    if height >= 16 {
        Size::new(32, 16)
    } else {
        Size::new(16, 8)
    }
}

/// Draw the logo centred at the top of `area`.
pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, size: Size, now: Instant) {
    let slot = Rect {
        height: size.height.min(area.height),
        ..widgets::centered(area, size.width, area.height)
    };
    let index = if app.logo_animated {
        logo::frame_index(now.duration_since(app.started))
    } else {
        0
    };

    if app.graphics && app.overlay.is_none() {
        app.hits.logo = Some(size);
        if let Some((encoded_size, frames)) = &app.logo.encoded
            && *encoded_size == size
            && let Some(protocol) = frames.get(index).or_else(|| frames.first())
        {
            frame.render_widget(Image::new(protocol), slot);
            return;
        }
    }

    let factor = (logo::SIZE / usize::from(size.width)).max(1);
    frame.render_widget(
        Paragraph::new(lines(&logo::frames()[index], factor, theme.bg)),
        slot,
    );
}

/// Half-block lines: each cell shows two pixels, top as foreground.
fn lines(frame: &logo::Frame, factor: usize, background: Option<Rgb>) -> Vec<Line<'static>> {
    let (side, pixels) = logo::scaled(frame, factor);
    let bg = background.map_or(Color::Reset, Color::from);
    (0..side / 2)
        .map(|row| {
            let spans: Vec<Span> = (0..side)
                .map(|x| {
                    let top = pixels[row * 2 * side + x];
                    let bottom = pixels[(row * 2 + 1) * side + x];
                    match (top, bottom) {
                        (None, None) => Span::styled(" ", Style::new().bg(bg)),
                        (Some(t), b) => Span::styled(
                            "▀",
                            Style::new().fg(t.into()).bg(b.map_or(bg, Color::from)),
                        ),
                        (None, Some(b)) => Span::styled("▄", Style::new().fg(b.into()).bg(bg)),
                    }
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_block_sizes() {
        let frame = &logo::frames()[0];
        let big = lines(frame, 2, None);
        assert_eq!(big.len(), 16);
        assert!(big.iter().all(|l| l.width() == 32));
        let small = lines(frame, 4, None);
        assert_eq!(small.len(), 8);
        assert!(small.iter().all(|l| l.width() == 16));
    }
}
