//! The now-playing screen: cover, song, progress, controls, and a panel
//! with synced lyrics or the queue.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect, Size},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};
use ratatui_image::Image;

use super::{logo, widgets};
use crate::{
    engine::Repeat,
    tui::{
        app::{App, Panel},
        lyrics::Lyrics,
        playback::{PlayStatus, format_time},
        theme::Theme,
    },
};

/// Side-by-side layout from this width.
const WIDE: u16 = 96;

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 1);
    if app.playback.track.is_none() {
        draw_idle(frame, app, theme, area, now);
        return;
    }

    if area.width >= WIDE && area.height >= 18 {
        let [left, _, right] = Layout::horizontal([
            Constraint::Percentage(46),
            Constraint::Length(3),
            Constraint::Min(20),
        ])
        .areas(area);
        // Cover on top, details under it, both on the cover's width.
        let [cover, details] =
            Layout::vertical([Constraint::Min(4), Constraint::Length(9)]).areas(left);
        let slot = draw_cover(frame, app, theme, cover);
        let width = slot.width.max(44).min(left.width);
        let details = Rect {
            x: left.x + (left.width - width) / 2,
            width,
            ..details
        };
        draw_details(frame, app, theme, details, now);
        draw_panel(frame, app, theme, right, now);
    } else {
        // Cover beside the details, panel underneath.
        let top_height = 11.min(area.height);
        let [top, _, panel] = Layout::vertical([
            Constraint::Length(top_height),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(area);
        let cover_width = if area.width >= 64 { top_height * 2 } else { 0 };
        let [cover, _, details] = Layout::horizontal([
            Constraint::Length(cover_width),
            Constraint::Length(if cover_width > 0 { 3 } else { 0 }),
            Constraint::Min(20),
        ])
        .areas(top);
        if cover_width > 0 {
            draw_cover(frame, app, theme, cover);
        }
        let details = Rect {
            y: details.y + details.height.saturating_sub(9) / 2,
            height: details.height.min(9),
            ..details
        };
        draw_details(frame, app, theme, details, now);
        if panel.height >= 4 {
            draw_panel(frame, app, theme, panel, now);
        }
    }
}

fn draw_idle(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let mut lines = Vec::new();
    if app.playback.status == PlayStatus::Loading {
        let spin = widgets::spinner(now.duration_since(app.started).as_millis());
        lines.push(Line::styled(
            format!("{spin} Starting playback…"),
            theme.accent_style(),
        ));
    } else {
        lines.push(Line::styled(
            "Nothing playing",
            widgets::bold().fg(theme.text.into()),
        ));
        lines.push(Line::default());
        lines.push(Line::styled(
            "Press / to search, l for your playlists or L for Liked Songs.",
            theme.fg(theme.subtle),
        ));
        lines.push(Line::styled(
            "You can also paste a Spotify link, or press space to resume.",
            theme.fg(theme.muted),
        ));
    }
    let text_height = lines.len() as u16;
    let logo_size = logo::size_for(area.height.saturating_sub(text_height + 2));
    let block = widgets::centered(area, area.width, logo_size.height + 1 + text_height);
    logo::draw(frame, app, theme, block, logo_size, now);
    let text = Rect {
        y: block.y + logo_size.height + 1,
        height: text_height.min(block.height.saturating_sub(logo_size.height + 1)),
        ..block
    };
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), text);
}

/// The cover, centred and as large as fits (cells are about twice as tall
/// as they are wide). Returns the area it occupies.
fn draw_cover(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) -> Rect {
    let height = area.height.min(area.width / 2).max(1);
    let size = Size::new(height * 2, height);
    let slot = widgets::centered(area, size.width, size.height);

    let encoded = app
        .cover
        .as_ref()
        .and_then(|c| c.encoded.as_ref())
        .filter(|(s, p)| {
            // Use an older encoding while a new size is prepared, if it fits.
            let ps = p.size();
            *s == size || (ps.width <= slot.width && ps.height <= slot.height)
        });

    if app.cover.is_some() && app.covers_enabled {
        app.hits.cover = Some(size);
    }
    // Sixel and iTerm2 images can't be drawn over, so hide them under pop-ups.
    let hidden = app.overlay.is_some() && app.cover_blocks_overlays;
    match encoded {
        Some((_, protocol)) if !hidden => {
            let ps = protocol.size();
            let at = widgets::centered(slot, ps.width, ps.height);
            frame.render_widget(Image::new(protocol), at);
        }
        _ => {
            // Placeholder: a frame in the accent colour with a note.
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(theme.fg(theme.border));
            let inner = block.inner(slot);
            frame.render_widget(block, slot);
            if inner.height > 0 {
                let label = if app.covers_enabled { "♪" } else { "" };
                widgets::centered_line(
                    frame,
                    widgets::centered(inner, inner.width, 1),
                    Line::styled(label, theme.fg(theme.accent)),
                );
            }
        }
    }
    slot
}

fn draw_details(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let Some(track) = app.playback.track.clone() else {
        return;
    };
    let width = area.width as usize;
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let (glyph, label, colour) = match app.playback.status {
        PlayStatus::Playing => ("▶", "now playing", theme.accent),
        PlayStatus::Paused => ("❚❚", "paused", theme.muted),
        PlayStatus::Loading => (spin, "loading", theme.accent),
        PlayStatus::Idle => ("■", "stopped", theme.muted),
    };
    let rows = [
        Line::from(vec![
            Span::styled(format!("{glyph} "), theme.fg(colour)),
            Span::styled(widgets::spaced(label), theme.fg(colour)),
        ]),
        Line::styled(
            widgets::fit(&track.title, width),
            Style::new()
                .fg(theme.text.into())
                .add_modifier(Modifier::BOLD),
        ),
        Line::styled(
            widgets::fit(&track.artist_line(), width),
            theme.fg(theme.subtle),
        ),
        Line::styled(
            widgets::fit(track.album.as_deref().unwrap_or(""), width),
            theme.fg(theme.muted),
        ),
    ];
    for (i, line) in rows.into_iter().enumerate() {
        if let Some(r) = widgets::row(area, i as u16) {
            frame.render_widget(Paragraph::new(line), r);
        }
    }
    if let Some(r) = widgets::row(area, 5) {
        draw_progress(frame, app, theme, r, now);
    }
    if let Some(r) = widgets::row(area, 7) {
        draw_controls(frame, app, theme, r);
    }
    if let Some(r) = widgets::row(area, 8) {
        draw_volume(frame, app, theme, r);
    }
}

fn draw_progress(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let position = app.playback.position(now);
    let duration = app.playback.track.as_ref().map_or(0, |t| t.duration_ms);
    let elapsed = format_time(position);
    let total = format_time(duration);
    let label_width = elapsed.len().max(total.len()) as u16;
    let [left, _, bar, _, right] = Layout::horizontal([
        Constraint::Length(label_width),
        Constraint::Length(2),
        Constraint::Min(4),
        Constraint::Length(2),
        Constraint::Length(label_width),
    ])
    .areas(area);
    frame.render_widget(
        Paragraph::new(Span::styled(elapsed, theme.fg(theme.subtle))).alignment(Alignment::Right),
        left,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(total, theme.fg(theme.muted))),
        right,
    );

    app.hits.progress = Some(bar);
    let width = bar.width as usize;
    let progress = app.playback.progress(now).clamp(0.0, 1.0);
    // Two steps per cell (full and half blocks) for smooth motion.
    let steps = (progress * (width.saturating_sub(1) * 2) as f64).round() as usize;
    let knob = steps / 2;
    let half = steps % 2 == 1;
    let dim = theme.accent.mix(theme.base(), 0.3);
    let playing = app.playback.is_playing();

    let spans: Vec<Span> = (0..width)
        .map(|i| {
            if i < knob {
                // A gentle gradient towards the knob.
                let t = if knob > 1 {
                    i as f32 / (knob - 1) as f32
                } else {
                    1.0
                };
                Span::styled("━", theme.fg(dim.mix(theme.accent, t)))
            } else if i == knob {
                let glyph = if playing { "●" } else { "○" };
                let glyph = if half && i + 1 < width { "━" } else { glyph };
                Span::styled(glyph, theme.fg(theme.accent))
            } else if i == knob + 1 && half {
                Span::styled(if playing { "●" } else { "○" }, theme.fg(theme.accent))
            } else {
                Span::styled("─", theme.fg(theme.border))
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(Line::from(spans)), bar);
}

fn draw_controls(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let on = |active: bool| {
        if active {
            theme.accent_style()
        } else {
            theme.fg(theme.muted)
        }
    };
    let play = match app.playback.status {
        PlayStatus::Playing => " ❚❚ ",
        _ => "  ▶ ",
    };
    let repeat = match app.playback.repeat {
        Repeat::Off => "↻ repeat",
        Repeat::Context => "↻ repeat all",
        Repeat::Track => "↻ repeat one",
    };
    let button = Style::new()
        .fg(theme.base().into())
        .bg(theme.accent.into())
        .add_modifier(Modifier::BOLD);
    let line = Line::from(vec![
        Span::styled("⇄ shuffle", on(app.playback.shuffle)),
        Span::raw("     "),
        Span::styled("◀◀", theme.fg(theme.text)),
        Span::raw("   "),
        Span::styled(play, button),
        Span::raw("   "),
        Span::styled("▶▶", theme.fg(theme.text)),
        Span::raw("     "),
        Span::styled(repeat, on(app.playback.repeat != Repeat::Off)),
    ]);
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), area);
}

fn draw_volume(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let volume = app.playback.volume;
    let filled = (usize::from(volume) + 5) / 10;
    let line = Line::from(vec![
        Span::styled("vol ", theme.fg(theme.muted)),
        Span::styled("▰".repeat(filled), theme.fg(theme.accent)),
        Span::styled("▱".repeat(10 - filled.min(10)), theme.fg(theme.border)),
        Span::styled(format!(" {volume:>3}%"), theme.fg(theme.subtle)),
    ]);
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), area);
}

// ---- lyrics and queue ---------------------------------------------------

fn draw_panel(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let [tabs, _, body] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(area);
    let tab = |name: &str, active: bool| {
        if active {
            Span::styled(
                widgets::spaced(name),
                theme.accent_style().add_modifier(Modifier::UNDERLINED),
            )
        } else {
            Span::styled(widgets::spaced(name), theme.fg(theme.muted))
        }
    };
    let mut spans = vec![
        tab("lyrics", app.panel == Panel::Lyrics),
        Span::raw("    "),
        tab("up next", app.panel == Panel::Queue),
    ];
    if app.panel == Panel::Lyrics && matches!(app.lyrics, Lyrics::Plain(_)) {
        spans.push(Span::styled("    not synced", theme.fg(theme.muted)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), tabs);

    match app.panel {
        Panel::Lyrics => draw_lyrics(frame, app, theme, body, now),
        Panel::Queue => draw_queue(frame, app, theme, body, now),
    }
}

fn draw_lyrics(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let width = area.width as usize;
    let message = |text: &str| Line::styled(text.to_owned(), theme.fg(theme.muted));
    let lines: Vec<Line> = match &app.lyrics {
        Lyrics::Loading => {
            let spin = widgets::spinner(now.duration_since(app.started).as_millis());
            vec![Line::styled(
                format!("{spin} Looking for lyrics…"),
                theme.fg(theme.muted),
            )]
        }
        Lyrics::NotFound => vec![message("No lyrics found for this song.")],
        Lyrics::Instrumental => vec![Line::styled("♪  Instrumental  ♪", theme.fg(theme.subtle))],
        Lyrics::Unavailable(reason) => vec![message(reason)],
        Lyrics::Plain(text) => {
            // Scroll with the song so the right part is roughly in view.
            let overflow = text.len().saturating_sub(area.height as usize);
            let start = (app.playback.progress(now) * overflow as f64) as usize;
            text.iter()
                .skip(start)
                .take(area.height as usize)
                .map(|l| Line::styled(widgets::fit(l, width), theme.fg(theme.subtle)))
                .collect()
        }
        Lyrics::Synced(text) => {
            // A small lead so the line appears as it's sung, not after.
            let position = app.playback.position(now).saturating_add(250);
            let current = Lyrics::current_line(text, position);
            let height = area.height as usize;
            let focus_row = height * 2 / 5;
            let first = current.unwrap_or(0) as isize - focus_row as isize;
            (0..height as isize)
                .map(|row| {
                    let index = first + row;
                    if index < 0 || index as usize >= text.len() {
                        return Line::default();
                    }
                    let index = index as usize;
                    let words = widgets::fit(&text[index].1, width);
                    match current {
                        Some(c) if c == index => Line::styled(words, theme.accent_style()),
                        _ => {
                            let distance = current.map_or(index + 1, |c| c.abs_diff(index));
                            let past = current.is_some_and(|c| index < c);
                            let fade = 0.25 + distance as f32 * 0.1 + if past { 0.15 } else { 0.0 };
                            Line::styled(words, Style::new().fg(theme.faded(fade.min(0.82))))
                        }
                    }
                })
                .collect()
        }
    };
    let centred = matches!(app.lyrics, Lyrics::Synced(_) | Lyrics::Plain(_));
    let paragraph = Paragraph::new(lines).alignment(if centred {
        Alignment::Center
    } else {
        Alignment::Left
    });
    frame.render_widget(paragraph, area);
}

fn draw_queue(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let width = area.width as usize;
    let lines: Vec<Line> = match &app.queue {
        None => {
            let spin = widgets::spinner(now.duration_since(app.started).as_millis());
            vec![Line::styled(
                format!("{spin} Loading the queue…"),
                theme.fg(theme.muted),
            )]
        }
        Some(queue) if queue.is_empty() => vec![Line::styled(
            "Nothing queued. Press / and then tab to add songs.",
            theme.fg(theme.muted),
        )],
        Some(queue) => queue
            .iter()
            .take(area.height as usize)
            .enumerate()
            .map(|(i, t)| {
                let number = format!("{:>2}  ", i + 1);
                let time = format!("  {}", format_time(t.duration_ms));
                let room = width.saturating_sub(number.len() + time.len());
                let title = widgets::fit(&t.title, room);
                let artist_room =
                    room.saturating_sub(unicode_width::UnicodeWidthStr::width(title.as_str()) + 3);
                let artist = if artist_room > 4 {
                    format!(" · {}", widgets::fit(&t.artist_line(), artist_room))
                } else {
                    String::new()
                };
                let used = number.len()
                    + unicode_width::UnicodeWidthStr::width(title.as_str())
                    + unicode_width::UnicodeWidthStr::width(artist.as_str());
                let pad = " ".repeat(width.saturating_sub(used + time.len()));
                Line::from(vec![
                    Span::styled(number, theme.fg(theme.muted)),
                    Span::styled(title, theme.fg(theme.text)),
                    Span::styled(artist, theme.fg(theme.muted)),
                    Span::raw(pad),
                    Span::styled(time, theme.fg(theme.muted)),
                ])
            })
            .collect(),
    };
    frame.render_widget(Paragraph::new(lines), area);
}
