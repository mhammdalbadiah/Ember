//! Small drawing helpers shared by the screens.

use std::borrow::Cow;

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::tui::{bidi, theme::Theme};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// The spinner frame for `elapsed_ms` since the app started.
pub fn spinner(elapsed_ms: u128) -> &'static str {
    SPINNER[(elapsed_ms / 80 % SPINNER.len() as u128) as usize]
}

/// Cut `text` to `width` columns, ending with an ellipsis when shortened,
/// in the order the terminal should draw it (see [`bidi`]).
pub fn fit(text: &str, width: usize) -> String {
    // Cut in reading order first, so the "…" lands where the text ends,
    // then lay right-to-left text out for the terminal.
    bidi::visual(&truncate(text, width)).into_owned()
}

fn truncate(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    if width == 0 {
        return Cow::Borrowed("");
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    Cow::Owned(out)
}

/// A rectangle of at most `width` x `height`, centred in `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// Shrink `area` by `h` columns and `v` rows on each side.
pub fn inset(area: Rect, h: u16, v: u16) -> Rect {
    Rect {
        x: area.x + h.min(area.width / 2),
        y: area.y + v.min(area.height / 2),
        width: area.width.saturating_sub(h * 2),
        height: area.height.saturating_sub(v * 2),
    }
}

/// One row of `area`, if it has that many.
pub fn row(area: Rect, index: u16) -> Option<Rect> {
    (index < area.height).then(|| Rect {
        y: area.y + index,
        height: 1,
        ..area
    })
}

/// A pop-up frame: clears what's below and returns the inner area.
pub fn modal(frame: &mut Frame, theme: &Theme, area: Rect, title: &str) -> Rect {
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.fg(theme.accent))
        .style(theme.surface_style())
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(title.to_owned(), theme.accent_style()),
            Span::raw(" "),
        ]));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inset(inner, 1, 0)
}

/// Key hints such as `space play · / search`, dropping hints that don't fit.
pub fn hints<'a>(theme: &Theme, pairs: &[(&'a str, &'a str)], width: usize) -> Line<'a> {
    let mut spans = Vec::new();
    let mut used = 0;
    for (i, (key, label)) in pairs.iter().enumerate() {
        let sep = if i == 0 { 0 } else { 3 };
        let w = sep + key.width() + 1 + label.width();
        if used + w > width {
            break;
        }
        if i > 0 {
            spans.push(Span::styled(" · ", theme.fg(theme.border)));
        }
        spans.push(Span::styled(*key, theme.fg(theme.accent)));
        spans.push(Span::styled(format!(" {label}"), theme.fg(theme.muted)));
        used += w;
    }
    Line::from(spans)
}

/// A centred single line.
pub fn centered_line(frame: &mut Frame, area: Rect, line: Line) {
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), area);
}

/// Letter-spaced capitals, for small labels.
pub fn spaced(text: &str) -> String {
    text.to_uppercase()
        .chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_truncates_by_width() {
        assert_eq!(fit("hello", 10), "hello");
        assert_eq!(fit("hello world", 6), "hello…");
        assert_eq!(fit("日本語の歌", 5), "日本…");
        assert_eq!(fit("abc", 0), "");
    }

    #[test]
    fn centred_rect() {
        let r = centered(Rect::new(0, 0, 10, 10), 4, 20);
        assert_eq!(r, Rect::new(3, 0, 4, 10));
    }
}
