//! Drawing the animated coal logo: real pixels where the terminal supports
//! images (Ghostty, kitty, WezTerm…), half blocks everywhere else.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Rect, Size},
};
use ratatui_image::Image;

use super::widgets;
use crate::tui::{app::App, color::Rgb, logo};

/// The logo's footprint in cells: big when there's room, else small.
pub fn size_for(height: u16) -> Size {
    if height >= 16 {
        Size::new(32, 16)
    } else {
        Size::new(16, 8)
    }
}

/// Draw the logo centred at the top of `area`.
pub fn draw(frame: &mut Frame, app: &mut App, area: Rect, size: Size, now: Instant) {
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
    let (side, pixels) = logo::scaled(&logo::frames()[index], factor);
    let buf = frame.buffer_mut();
    for cell in blocks(side, &pixels) {
        let at = (slot.x + cell.x, slot.y + cell.y);
        if cell.x >= slot.width || cell.y >= slot.height {
            continue;
        }
        // Only the coal is drawn: what's behind shows around it.
        let Some(target) = buf.cell_mut(at) else {
            continue;
        };
        target.set_symbol(cell.symbol).set_fg(cell.fg.into());
        if let Some(bg) = cell.bg {
            target.set_bg(bg.into());
        }
    }
}

/// A cell of the logo in half blocks.
struct Block {
    x: u16,
    y: u16,
    symbol: &'static str,
    fg: Rgb,
    bg: Option<Rgb>,
}

/// Half blocks for a square picture: each cell shows two pixels, top as
/// foreground. Cells with nothing in them are left out.
fn blocks(side: usize, pixels: &[Option<Rgb>]) -> Vec<Block> {
    let mut out = Vec::new();
    for row in 0..side / 2 {
        for x in 0..side {
            let top = pixels[row * 2 * side + x];
            let bottom = pixels[(row * 2 + 1) * side + x];
            let (symbol, fg, bg) = match (top, bottom) {
                (None, None) => continue,
                (Some(t), b) => ("▀", t, b),
                (None, Some(b)) => ("▄", b, None),
            };
            out.push(Block {
                x: x as u16,
                y: row as u16,
                symbol,
                fg,
                bg,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_block_sizes() {
        let frame = &logo::frames()[0];
        for (factor, cols, rows) in [(2, 32, 16), (4, 16, 8)] {
            let (side, pixels) = logo::scaled(frame, factor);
            let cells = blocks(side, &pixels);
            assert!(!cells.is_empty());
            assert!(cells.iter().all(|c| c.x < cols && c.y < rows));
        }
    }
}
