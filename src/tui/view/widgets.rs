//! Small drawing helpers shared by the screens.

use std::{
    borrow::Cow,
    sync::atomic::{AtomicBool, Ordering},
};

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::tui::{app::App, bidi, color::Rgb, headline, theme::Theme};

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

/// Cut `text` to `width` columns, left in reading order.
pub fn truncated(text: &str, width: usize) -> String {
    truncate(text, width).into_owned()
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

/// Whether pills can have round ends (see `draws_shapes`).
static ROUND: AtomicBool = AtomicBool::new(false);

pub fn configure_pills(round: bool) {
    ROUND.store(round, Ordering::Relaxed);
}

/// The two ends of a pill of `colour`, over whatever is behind it.
pub fn caps(colour: Rgb) -> (Span<'static>, Span<'static>) {
    let (left, right) = if ROUND.load(Ordering::Relaxed) {
        ("\u{e0b6}", "\u{e0b4}")
    } else {
        ("▐", "▌")
    };
    let style = Style::new().fg(colour.into());
    (Span::styled(left, style), Span::styled(right, style))
}

/// `text` as a pill: `ink` on `paper`.
pub fn pill(text: &str, ink: Rgb, paper: Rgb) -> Vec<Span<'static>> {
    let (left, right) = caps(paper);
    vec![
        left,
        Span::styled(text.to_owned(), bold().fg(ink.into()).bg(paper.into())),
        right,
    ]
}

/// The prompt that labels things, as in a shell: `[name@ember ~]$ `.
pub fn prompt(app: &App) -> String {
    let name = app
        .username
        .as_deref()
        .and_then(|n| n.split_whitespace().next())
        .unwrap_or("you");
    format!("[{}@ember ~]$ ", fit(&name.to_lowercase(), 16))
}

/// A thick white frame around `area`, on the cells just outside it.
pub fn outline(frame: &mut Frame, area: Rect, colour: Rgb) {
    let buf = frame.buffer_mut();
    let all = buf.area;
    let mut put = |x: i32, y: i32, symbol: &str, flip: bool| {
        if x < i32::from(all.x) || y < i32::from(all.y) {
            return;
        }
        let Some(cell) = buf.cell_mut((x as u16, y as u16)) else {
            return;
        };
        let Some(behind) = super::cell_rgb(cell.bg) else {
            // Nothing painted here (`--transparent`), so leave it that way.
            cell.set_symbol(if flip { "▔" } else { symbol })
                .set_fg(colour.into());
            cell.modifier = Modifier::empty();
            return;
        };
        // There is no "upper quarter" everywhere, so the bottom edge is the
        // lower three quarters in the colour behind, on the frame's own.
        let (fg, bg) = if flip {
            (behind, colour)
        } else {
            (colour, behind)
        };
        cell.set_symbol(symbol).set_fg(fg.into()).set_bg(bg.into());
        cell.modifier = Modifier::empty();
    };
    let (l, t) = (i32::from(area.x), i32::from(area.y));
    let (r, b) = (i32::from(area.right()), i32::from(area.bottom()));
    for x in l..r {
        put(x, t - 1, "▂", false);
        put(x, b, "▆", true);
    }
    for y in t..b {
        put(l - 1, y, "▐", false);
        put(r, y, "▌", false);
    }
}

/// Take the landscape's characters out of `area` (keeping its light), so
/// words there don't run into them.
pub fn hush(frame: &mut Frame, area: Rect) {
    let buf = frame.buffer_mut();
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            buf[(x, y)].set_symbol(" ");
        }
    }
}

/// A row of `width` columns at `area`'s left edge, with a gap either side
/// cleared of the landscape.
pub fn hush_row(frame: &mut Frame, area: Rect, width: usize) {
    if width == 0 || area.height == 0 {
        return;
    }
    let width = (width as u16).min(area.width);
    let x = area.x.saturating_sub(2);
    let at = Rect::new(x, area.y, area.x - x + width + 2, 1);
    hush(frame, at);
}

/// A pop-up window: a solid pane in the album's colour with a white frame,
/// a prompt line and, when it's tall enough, its name as a headline.
/// Clears what's below and returns the inner area.
pub fn modal(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, title: &str) -> Rect {
    let pane = inset(area, 1, 1);
    // The frame goes over the player, not over a cleared cell.
    outline(frame, pane, theme.text);
    frame.render_widget(Clear, pane);
    frame.buffer_mut().set_style(pane, theme.surface_style());
    let mut inner = inset(pane, 2, 0);
    if pane.height >= 12 {
        // Air under the hints, to match the top.
        inner.height -= 1;
    }
    let mut take = |rows: u16| {
        let rows = rows.min(inner.height);
        let top = Rect {
            height: rows,
            ..inner
        };
        inner.y += rows;
        inner.height -= rows;
        top
    };
    if pane.height >= 12 {
        take(1);
    }
    let line = Line::from(vec![
        Span::styled(prompt(app), theme.fg(theme.sky)),
        Span::styled(
            title.to_lowercase(),
            bold()
                .fg(theme.text.into())
                .add_modifier(Modifier::UNDERLINED),
        ),
    ]);
    frame.render_widget(Paragraph::new(line), take(1));
    if pane.height >= 25 && headline::width(title, HEAD).is_some_and(|w| w <= pane.width - 4) {
        take(1);
        headline::draw(frame, take(HEAD), title, HEAD, theme.surface, |_, _| {
            theme.text
        });
    }
    if pane.height >= 10 {
        take(1);
    }
    inner
}

/// Rows of a pop-up's headline.
const HEAD: u16 = 4;

/// Rows a pop-up of this height spends on its frame, prompt and headline.
pub fn modal_chrome(area_height: u16) -> u16 {
    match area_height.saturating_sub(2) {
        25.. => 11,
        12.. => 6,
        10.. => 4,
        _ => 3,
    }
}

/// A ruled line across `area`, like the ones between a list's rows.
pub fn hairline(theme: &Theme, behind: Rgb, width: u16) -> Line<'static> {
    Line::styled(
        "─".repeat(usize::from(width)),
        Style::new().fg(behind.mix(theme.text, 0.2).into()),
    )
}

/// Key hints such as `space play   / search`, dropping hints that don't fit.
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
            spans.push(Span::raw("   "));
        }
        spans.push(Span::styled(*key, bold().fg(theme.text.into())));
        spans.push(Span::styled(format!(" {label}"), theme.fg(theme.muted)));
        used += w;
    }
    Line::from(spans)
}

/// A centred single line.
pub fn centered_line(frame: &mut Frame, area: Rect, line: Line) {
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), area);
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
