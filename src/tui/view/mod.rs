//! Drawing. Everything here is a pure function of [`App`], except that the
//! player records where the progress bar and cover went (for mouse clicks
//! and cover encoding).

mod horizon;
mod logo;
mod overlay;
mod player;
mod sign_in;
mod widgets;

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    app::{App, NoticeKind, SleepTimer},
    color::Rgb,
    theme::Theme,
};
use crate::engine::ConnectionState;

/// Below this size Ember asks for a bigger window instead of drawing a
/// cramped layout.
const MIN_WIDTH: u16 = 40;
const MIN_HEIGHT: u16 = 12;
/// From this width a small window shows the compact player.
const COMPACT_WIDTH: u16 = 24;

pub fn draw(frame: &mut Frame, app: &mut App, now: Instant) {
    app.spin
        .follow(app.in_player() && app.playback.is_playing(), now);
    app.sync_motion(now);
    let theme = app.theme(now);
    let area = frame.area();
    frame.render_widget(Block::new().style(theme.background()), area);
    app.hits = Default::default();
    if app.in_player() && area.width >= MIN_WIDTH && area.height >= MIN_HEIGHT {
        player::backdrop(frame, app, &theme, area, now);
    }

    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        // Too small for the player, but enough for the song and its progress.
        if app.in_player()
            && app.playback.track.is_some()
            && area.width >= COMPACT_WIDTH
            && area.height >= 2
        {
            player::draw_compact(frame, app, &theme, area, now);
            draw_notice(frame, app, &theme, area, now);
            return;
        }
        let msg = Paragraph::new(vec![
            Line::styled("Ember", theme.accent_style()),
            Line::styled("Make the window a little bigger.", theme.fg(theme.subtle)),
        ])
        .alignment(ratatui::layout::Alignment::Center);
        frame.render_widget(msg, widgets::centered(area, area.width, 2));
        return;
    }

    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, app, &theme, header, now);
    if app.in_player() {
        player::draw(frame, app, &theme, body, now);
    } else {
        sign_in::draw(frame, app, &theme, body, now);
    }
    if let Some(t) = app.fade_in_level(now) {
        fade_in(frame, &theme, body, t);
    }
    draw_footer(frame, app, &theme, footer);
    draw_overlay(frame, app, &theme, area, body, now);
    draw_notice(frame, app, &theme, body, now);
}

/// How much the player dims behind a pop-up, so the pop-up has focus.
const SCRIM: f32 = 0.5;

/// The pop-up, fading in over the dimmed player when it opens and away
/// when it closes.
fn draw_overlay(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, body: Rect, now: Instant) {
    let (overlay, level, live) = match (&app.overlay, &app.overlay_motion.closing) {
        (Some(o), _) => (o, app.overlay_motion.open_level(now), true),
        (None, Some((o, _))) => (o, app.overlay_motion.close_level(now), false),
        (None, None) => return,
    };
    if level <= 0.0 {
        return;
    }
    // The theme picker sits beside a live preview: no dimming there.
    if !matches!(overlay, super::app::Overlay::Themes { .. }) {
        dim(frame, theme, area, SCRIM * level);
    }
    if level >= 1.0 {
        overlay::draw(frame, app, overlay, theme, body, now, live);
        return;
    }
    let before = frame.buffer_mut().clone();
    overlay::draw(frame, app, overlay, theme, body, now, live);
    blend(frame, &before, theme, body, level);
}

/// Whether a cell holds part of a picture (kitty placeholders or sixel),
/// whose colours mustn't be touched.
fn is_image(cell: &ratatui::buffer::Cell) -> bool {
    cell.symbol().starts_with('\u{10EEEE}') || cell.symbol().starts_with('\x1b')
}

fn rgb(c: ratatui::style::Color) -> Option<Rgb> {
    match c {
        ratatui::style::Color::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        _ => None,
    }
}

/// Dim everything in `area` towards the background by `amount`.
fn dim(frame: &mut Frame, theme: &Theme, area: Rect, amount: f32) {
    let base = theme.base();
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if is_image(cell) {
                continue;
            }
            if let Some(c) = rgb(cell.fg) {
                cell.fg = c.mix(base, amount).into();
            }
            if let Some(c) = rgb(cell.bg) {
                cell.bg = c.mix(base, amount * 0.6).into();
            }
        }
    }
}

/// Cross-dissolve what was just drawn in `area` with what was there
/// `before`: `level` 0 shows the old, 1 the new. Backgrounds blend
/// straight; text fades out into the blended background, then the new text
/// fades in from it, so no glyph ever pops.
fn blend(
    frame: &mut Frame,
    before: &ratatui::buffer::Buffer,
    theme: &Theme,
    area: Rect,
    level: f32,
) {
    let base = theme.base();
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let old = &before[(x, y)];
            let cell = &mut buf[(x, y)];
            if old == cell || is_image(cell) {
                continue;
            }
            // Wide glyphs would spill into the next cell: show a space.
            let narrow = unicode_width::UnicodeWidthStr::width(old.symbol()) == 1;
            let (old_symbol, old_fg, old_bg, old_modifier) = if is_image(old) || !narrow {
                (
                    " ".to_owned(),
                    base,
                    base,
                    ratatui::style::Modifier::empty(),
                )
            } else {
                (
                    old.symbol().to_owned(),
                    rgb(old.fg).unwrap_or(theme.text),
                    rgb(old.bg).unwrap_or(base),
                    old.modifier,
                )
            };
            let new_bg = rgb(cell.bg).unwrap_or(base);
            let bg = old_bg.mix(new_bg, level);
            if level < 0.5 {
                let fg = old_fg.mix(bg, level * 2.0);
                cell.set_symbol(&old_symbol);
                cell.modifier = old_modifier;
                cell.fg = fg.into();
            } else {
                let new_fg = rgb(cell.fg).unwrap_or(theme.text);
                cell.fg = bg.mix(new_fg, (level - 0.5) * 2.0).into();
            }
            cell.bg = bg.into();
        }
    }
}

/// Fade `area` in: colours start near the plain background and ease to
/// where they belong. Kitty image cells are left alone (their colour is the
/// image's id); the cover has its own cross-fade.
fn fade_in(frame: &mut Frame, theme: &Theme, area: Rect, t: f32) {
    use ratatui::style::Color;
    let eased = 1.0 - (1.0 - t).powi(3);
    let hide = 1.0 - eased;
    let base = theme.base();
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            if cell.symbol().starts_with('\u{10EEEE}') || cell.symbol().starts_with('\x1b') {
                continue;
            }
            if let Color::Rgb(r, g, b) = cell.fg {
                cell.fg = Rgb(r, g, b).mix(base, hide).into();
            }
            if let Color::Rgb(r, g, b) = cell.bg {
                cell.bg = Rgb(r, g, b).mix(base, hide * 0.7).into();
            }
        }
    }
}

fn draw_header(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 0);
    let left = Line::from(vec![
        Span::styled("◆ ", theme.fg(theme.accent)),
        Span::styled("ember", theme.accent_style()),
    ]);
    frame.render_widget(Paragraph::new(left), area);

    let mut right = Vec::new();
    if let ConnectionState::Reconnecting {
        message,
        retry_in_secs,
    } = &app.connection
    {
        let _ = message;
        right.push(Span::styled(
            format!(
                "{} reconnecting (retry in {})",
                widgets::spinner(now.duration_since(app.started).as_millis()),
                crate::engine::web::api::wait_text(std::time::Duration::from_secs(*retry_in_secs))
            ),
            theme.fg(theme.warning),
        ));
    } else if !app.in_player() {
        right.push(Span::styled(
            concat!("v", env!("CARGO_PKG_VERSION")),
            theme.fg(theme.muted),
        ));
    } else {
        if let Some(sleep) = &app.sleep {
            let label = match sleep {
                SleepTimer::At { until, .. } => {
                    let left = until.saturating_duration_since(now).as_secs().div_ceil(60);
                    format!("☾ {left} min")
                }
                SleepTimer::EndOf(_) => "☾ end of song".to_owned(),
            };
            right.push(Span::styled(label, theme.fg(theme.accent)));
            right.push(Span::styled("  ·  ", theme.fg(theme.border)));
        }
        if let Some(device) = app.devices.iter().find(|d| d.is_active) {
            right.push(Span::styled("▸ ", theme.fg(theme.accent)));
            right.push(Span::styled(
                widgets::fit(&device.name, 40),
                theme.fg(theme.subtle),
            ));
        }
        if let Some(user) = &app.username {
            if !right.is_empty() {
                right.push(Span::styled("  ·  ", theme.fg(theme.border)));
            }
            right.push(Span::styled(widgets::fit(user, 30), theme.fg(theme.muted)));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(right)).alignment(ratatui::layout::Alignment::Right),
        area,
    );
}

fn draw_footer(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let area = widgets::inset(area, 2, 0);
    let pairs: &[(&str, &str)] = if app.overlay.is_some() {
        &[]
    } else if app.in_player() {
        &[
            ("space", "play"),
            ("n/p", "skip"),
            ("←→", "seek"),
            ("f", "like"),
            ("/", "search"),
            ("l", "library"),
            ("d", "devices"),
            ("tab", "lyrics/queue"),
            ("t", "theme"),
            ("?", "help"),
            ("q", "quit"),
        ]
    } else {
        match app.connection {
            ConnectionState::SignedOut { .. } if !app.custom_client_id => &[
                ("o", "dashboard"),
                ("c", "copy redirect URI"),
                ("i", "paste client ID"),
                ("enter", "sign in"),
                ("q", "quit"),
            ],
            ConnectionState::SignedOut { .. } => {
                &[("enter", "sign in"), ("i", "client ID"), ("q", "quit")]
            }
            ConnectionState::WaitingForBrowser { .. } => &[
                ("enter", "open browser"),
                ("c", "copy link"),
                ("esc", "cancel"),
                ("q", "quit"),
            ],
            ConnectionState::Failed { .. } => &[
                ("r", "retry"),
                ("i", "client ID"),
                ("o", "dashboard"),
                ("x", "sign out"),
                ("q", "quit"),
            ],
            ConnectionState::Reconnecting { .. } => {
                &[("r", "retry now"), ("i", "client ID"), ("q", "quit")]
            }
            _ => &[("q", "quit")],
        }
    };
    frame.render_widget(
        Paragraph::new(widgets::hints(theme, pairs, area.width as usize))
            .alignment(ratatui::layout::Alignment::Center),
        area,
    );
}

/// A toast in the bottom-right corner.
fn draw_notice(frame: &mut Frame, app: &App, theme: &Theme, body: Rect, now: Instant) {
    let Some(notice) = &app.notice else { return };
    if body.height < 3 || body.width < 12 {
        return;
    }
    // Fades in and out over what's behind it.
    let opacity = notice.opacity(now);
    let eased = 1.0 - (1.0 - opacity).powi(2);
    let base = theme.base();
    let show = |c: Rgb| base.mix(c, eased);
    let colour = show(match notice.kind {
        NoticeKind::Info => theme.accent,
        NoticeKind::Error => theme.error,
    });
    let max = body.width.saturating_sub(4).min(70) as usize;
    let text = widgets::fit(&notice.text, max.saturating_sub(6));
    let width = (unicode_width::UnicodeWidthStr::width(text.as_str()) + 6) as u16;
    let area = Rect {
        x: body.right().saturating_sub(width + 2),
        y: body.bottom().saturating_sub(3),
        width,
        height: 3,
    };
    frame.render_widget(ratatui::widgets::Clear, area);
    let block = ratatui::widgets::Block::bordered()
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(theme.fg(colour))
        .style(ratatui::style::Style::new().bg(show(theme.surface).into()));
    let line = Line::from(vec![
        Span::styled("● ", theme.fg(colour)),
        Span::styled(text, theme.fg(show(theme.text))),
    ]);
    frame.render_widget(Paragraph::new(line).block(block), area);
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ratatui::{Terminal, backend::TestBackend};

    use crate::{
        engine::{ConnectionState, Event, PlaybackUpdate, TrackInfo},
        tui::{app::App, look::Look, lyrics::Lyrics},
    };

    /// The 1.0 pop-ups draw at every size without panicking, over Horizon
    /// (the busiest backdrop).
    #[test]
    fn new_pop_ups_draw_at_every_size() {
        use crate::tui::{app::Overlay, input::Input};
        let overlays = [
            Overlay::Help,
            Overlay::Welcome,
            Overlay::Palette {
                input: Input::default(),
                selected: 0,
            },
            Overlay::Palette {
                input: Input { text: "th".into() },
                selected: 5,
            },
            Overlay::Palette {
                input: Input {
                    text: "zzzzqqq".into(),
                },
                selected: 0,
            },
        ];
        for overlay in overlays {
            for (w, h) in [(160, 48), (96, 30), (80, 24), (50, 14), (41, 12), (30, 6)] {
                let mut app = App::new(false, true, true);
                let now = Instant::now();
                app.on_engine(
                    Event::Connection(ConnectionState::Connected {
                        username: "me".into(),
                    }),
                    now,
                );
                app.on_engine(
                    Event::Playback(PlaybackUpdate::Track(TrackInfo {
                        uri: "spotify:track:a".into(),
                        title: "Song".into(),
                        duration_ms: 200_000,
                        ..TrackInfo::default()
                    })),
                    now,
                );
                app.look = Look::Horizon;
                app.overlay = Some(overlay.clone());
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                for step in 0..2 {
                    let at = now + Duration::from_millis(300 * step);
                    terminal
                        .draw(|frame| super::draw(frame, &mut app, at))
                        .unwrap();
                }
            }
        }
    }

    /// Every theme draws at every size, playing and paused, without panicking.
    #[test]
    fn every_theme_draws_at_every_size() {
        for look in Look::ALL {
            for (w, h) in [
                (160, 48),
                (130, 40),
                (96, 30),
                (80, 24),
                (50, 14),
                (30, 6),
                (10, 3),
            ] {
                let mut app = App::new(false, true, true);
                let now = Instant::now();
                app.on_engine(
                    Event::Connection(ConnectionState::Connected {
                        username: "me".into(),
                    }),
                    now,
                );
                app.on_engine(
                    Event::Playback(PlaybackUpdate::Track(TrackInfo {
                        uri: "spotify:track:a".into(),
                        title: "A rather long song title to test fitting".into(),
                        artists: vec!["Someone".into()],
                        duration_ms: 200_000,
                        ..TrackInfo::default()
                    })),
                    now,
                );
                app.on_engine(Event::Playback(PlaybackUpdate::Playing), now);
                app.lyrics = Lyrics::Synced(vec![(0, "one".into()), (5_000, "two".into())]);
                app.look = look;
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                for step in 0..3 {
                    let at = now + Duration::from_millis(400 * step);
                    terminal
                        .draw(|frame| super::draw(frame, &mut app, at))
                        .unwrap();
                }
                app.on_engine(Event::Playback(PlaybackUpdate::Paused), now);
                terminal
                    .draw(|frame| super::draw(frame, &mut app, now))
                    .unwrap();
            }
        }
    }
}
