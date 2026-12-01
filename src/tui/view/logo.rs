//! The pixel-art Ember logo, drawn with half blocks (two pixels per cell).

use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};

use crate::tui::color::Rgb;

const GRID: &str = include_str!("../../../assets/logo/ember-16.txt");

/// Palette from `assets/logo/README.md`.
fn pixel(c: char) -> Option<Rgb> {
    Some(Rgb::hex(match c {
        'W' => 0xFFF8DC,
        'Y' => 0xFFED4A,
        'G' => 0xFFD700,
        'O' => 0xFF6B2B,
        'R' => 0xFF4500,
        'D' => 0xCC3300,
        'C' => 0x3D1A00,
        _ => return None,
    }))
}

/// The logo as lines, 16 columns by 8 rows. `background` fills transparent
/// pixels; `None` keeps the terminal's own background.
pub fn lines(background: Option<Rgb>) -> Vec<Line<'static>> {
    let rows: Vec<Vec<Option<Rgb>>> = GRID
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().map(pixel).collect())
        .collect();
    let bg = background.map_or(Color::Reset, Color::from);
    rows.chunks(2)
        .map(|pair| {
            let top = &pair[0];
            let bottom = pair.get(1);
            let spans = top
                .iter()
                .enumerate()
                .map(|(x, t)| {
                    let b = bottom.and_then(|row| row.get(x).copied().flatten());
                    match (t, b) {
                        (None, None) => Span::styled(" ", Style::new().bg(bg)),
                        (Some(t), b) => Span::styled(
                            "▀",
                            Style::new().fg((*t).into()).bg(b.map_or(bg, Color::from)),
                        ),
                        (None, Some(b)) => Span::styled("▄", Style::new().fg(b.into()).bg(bg)),
                    }
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logo_is_sixteen_by_eight() {
        let lines = lines(None);
        assert_eq!(lines.len(), 8);
        assert!(lines.iter().all(|l| l.width() == 16));
    }
}
