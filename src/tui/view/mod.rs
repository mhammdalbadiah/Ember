//! Drawing. Everything here is a pure function of [`App`], except that the
//! player records where the progress bar and cover went (for mouse clicks
//! and cover encoding).

mod horizon;
mod listening;
mod logo;
mod lyrics;
mod overlay;
mod pages;
mod player;
mod scene;
mod sign_in;
mod valley;
mod widgets;

pub use widgets::configure_pills;

use std::time::Instant;

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use super::{
    app::{App, Control, NoticeKind, Overlay, Page, Panel, SleepTimer},
    color::Rgb,
    look::Look,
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
        if app.page().is_some() {
            pages::backdrop(frame, app, &theme, area);
        } else {
            player::backdrop(frame, app, &theme, area, now);
        }
    }
    if !app.in_player() && area.width >= MIN_WIDTH && area.height >= MIN_HEIGHT {
        valley::backdrop(frame, app, &theme, area, now);
    }

    // Focus has the whole window, whatever its size, for the words alone.
    let words_only = app.in_player()
        && app.look == Look::Focus
        && app.page().is_none()
        && app.playback.track.is_some();

    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        if words_only {
            player::draw_focus(frame, app, &theme, area, now);
            draw_notice(frame, app, &theme, area, now);
            return;
        }
        // Too small for the player, but enough for the song and its progress.
        if app.in_player()
            && app.playback.track.is_some()
            && area.width >= COMPACT_WIDTH
            && area.height >= 2
        {
            if theme.bg.is_some() {
                let place = valley::Place {
                    at: 24.0,
                    moon: valley::NO_MOON,
                    quiet: 0.6,
                    horizon: crate::tui::world::HORIZON,
                };
                valley::still(frame, &theme, area, place, None);
            }
            let scene = frame.buffer_mut().clone();
            player::draw_compact(frame, app, &theme, area, now);
            scene::clear_around_words(frame, &scene);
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

    let [header, body, footer] = chrome(area);
    app.scene = theme.bg.map(|_| frame.buffer_mut().clone());

    // A lost connection still shows in the header.
    let reconnecting = matches!(app.connection, ConnectionState::Reconnecting { .. });
    if !words_only || reconnecting {
        draw_header(frame, app, &theme, header, now);
    }
    if words_only {
        let area = if reconnecting { body } else { area };
        player::draw_focus(frame, app, &theme, area, now);
    } else if app.in_player() && app.page().is_some() {
        pages::draw(frame, app, &theme, body, now);
    } else if app.in_player() {
        player::draw(frame, app, &theme, body, now);
    } else {
        sign_in::draw(frame, app, &theme, body, now);
    }
    if !words_only {
        draw_footer(frame, app, &theme, footer);
    }
    if let Some(scene) = app.scene.take() {
        scene::clear_around_words(frame, &scene);
    }
    if let Some(t) = app.fade_in_level(now) {
        fade_in(frame, &theme, body, t);
    }
    draw_overlay(frame, app, &theme, area, body, now);
    draw_notice(frame, app, &theme, body, now);
}

/// The header, the space between and the footer. Tall windows give both
/// bars a little air.
fn chrome(area: Rect) -> [Rect; 3] {
    let air = u16::from(area.height >= AIRY);
    let [_, header, body, footer, _] = Layout::vertical([
        Constraint::Length(air),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(air),
    ])
    .areas(area);
    [header, body, footer]
}

/// From this height the bars keep a row clear of the window's edges.
const AIRY: u16 = 32;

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

pub(super) fn cell_rgb(c: ratatui::style::Color) -> Option<Rgb> {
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
            if let Some(c) = cell_rgb(cell.fg) {
                cell.fg = c.mix(base, amount).into();
            }
            if let Some(c) = cell_rgb(cell.bg) {
                // White pills dim with their round ends, which are text.
                let amount = if c.luminance() > 0.3 {
                    amount
                } else {
                    amount * 0.6
                };
                cell.bg = c.mix(base, amount).into();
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
                    cell_rgb(old.fg).unwrap_or(theme.text),
                    cell_rgb(old.bg).unwrap_or(base),
                    old.modifier,
                )
            };
            let new_bg = cell_rgb(cell.bg).unwrap_or(base);
            let bg = old_bg.mix(new_bg, level);
            if level < 0.5 {
                let fg = old_fg.mix(bg, level * 2.0);
                cell.set_symbol(&old_symbol);
                cell.modifier = old_modifier;
                cell.fg = fg.into();
            } else {
                let new_fg = cell_rgb(cell.fg).unwrap_or(theme.text);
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

/// From this width the header has the navigation (and the panel no longer
/// needs its own tabs).
const NAV_WIDTH: u16 = 112;

/// Whether the header shows the navigation in this window.
fn has_nav(window: Rect) -> bool {
    window.width >= NAV_WIDTH
}

fn draw_header(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let nav = has_nav(frame.area()) && app.in_player();
    let area = widgets::inset(area, 2, 0);
    frame.render_widget(
        Paragraph::new(Line::from(widgets::pill(" ember ", theme.text, theme.ink))),
        area,
    );

    // The right side, built from the edge inwards.
    let mut groups: Vec<Vec<(Span<'static>, Option<Control>)>> = Vec::new();
    let plain = |spans: Vec<Span<'static>>, control: Option<Control>| {
        spans.into_iter().map(|s| (s, control)).collect::<Vec<_>>()
    };
    if let ConnectionState::Reconnecting { retry_in_secs, .. } = &app.connection {
        let text = format!(
            " {} reconnecting (retry in {}) ",
            widgets::spinner(now.duration_since(app.started).as_millis()),
            crate::engine::web::api::wait_text(std::time::Duration::from_secs(*retry_in_secs))
        );
        groups.push(plain(widgets::pill(&text, theme.ink, theme.warning), None));
    } else if !app.in_player() {
        groups.push(plain(
            widgets::pill(
                concat!(" v", env!("CARGO_PKG_VERSION"), " "),
                theme.sky,
                theme.ink,
            ),
            None,
        ));
    } else {
        // Where it plays: the white pill at the end.
        let device = app.devices.iter().find(|d| d.is_active);
        let device = device.map_or("devices".to_owned(), |d| widgets::fit(&d.name, 24));
        groups.push(plain(
            widgets::pill(&format!(" {device} "), theme.ink, theme.text),
            Some(Control::Key(KeyCode::Char('d'))),
        ));
        if nav {
            groups.push(nav_pill(app, theme));
        }
        if let Some(sleep) = &app.sleep {
            let label = match sleep {
                SleepTimer::At { until, .. } => {
                    let left = until.saturating_duration_since(now).as_secs().div_ceil(60);
                    format!(" ☾ {left} min ")
                }
                SleepTimer::EndOf(_) => " ☾ end of song ".to_owned(),
            };
            groups.push(plain(
                widgets::pill(&label, theme.sky, theme.ink),
                Some(Control::Key(KeyCode::Char('z'))),
            ));
        }
    }
    // Never over the name on the left.
    let mut right = area.right();
    for group in groups {
        let width: u16 = group.iter().map(|(s, _)| s.width() as u16).sum();
        if right < area.x + 11 + width {
            break;
        }
        let at = Rect {
            x: right - width,
            width,
            ..area
        };
        draw_parts(frame, app, at, group);
        right = at.x.saturating_sub(1);
    }
}

/// The places to go, with a white pill around the one you're in.
fn nav_pill(app: &App, theme: &Theme) -> Vec<(Span<'static>, Option<Control>)> {
    let open = |f: fn(&Overlay) -> bool| app.overlay.as_ref().is_some_and(f);
    let on = |f: fn(&Page) -> bool| app.overlay.is_none() && app.page().is_some_and(f);
    let free = app.overlay.is_none() && app.page().is_none() && app.playback.track.is_some();
    let key = |c: char| Control::Key(KeyCode::Char(c));
    let items = [
        (
            "lyrics",
            free && app.panel == Panel::Lyrics,
            Control::Panel(Panel::Lyrics),
        ),
        (
            "up next",
            free && app.panel == Panel::Queue,
            Control::Panel(Panel::Queue),
        ),
        ("search", on(|p| matches!(p, Page::Search(_))), key('/')),
        (
            "library",
            on(|p| matches!(p, Page::Library(_) | Page::List(_))),
            key('l'),
        ),
        (
            "listening",
            on(|p| matches!(p, Page::Listening(_))),
            key('h'),
        ),
        (
            "themes",
            open(|o| matches!(o, Overlay::Themes { .. })),
            key('t'),
        ),
        ("help", open(|o| matches!(o, Overlay::Help)), key('?')),
    ];
    let on_ink = |s: Span<'static>| {
        let style = s.style.bg(theme.ink.into());
        s.style(style)
    };
    let (left, right) = widgets::caps(theme.ink);
    let mut parts = vec![(left, None)];
    for (name, active, control) in items {
        if active {
            let (l, r) = widgets::caps(theme.text);
            let label = Span::styled(
                format!(" {name} "),
                widgets::bold().fg(theme.ink.into()).bg(theme.text.into()),
            );
            parts.extend([on_ink(l), label, on_ink(r)].map(|s| (s, Some(control))));
        } else {
            let label = Span::styled(format!("  {name}  "), widgets::bold().fg(theme.text.into()));
            parts.push((on_ink(label), Some(control)));
        }
    }
    parts.push((right, None));
    parts
}

/// Draw `parts` from the left of `area`, recording the clickable ones.
fn draw_parts(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    parts: Vec<(Span<'static>, Option<Control>)>,
) {
    let mut x = area.x;
    for (span, control) in &parts {
        let w = span.width() as u16;
        if let Some(control) = control {
            let hit = Rect::new(x, area.y, w, 1).intersection(area);
            if !hit.is_empty() {
                app.hits.controls.push((hit, *control));
            }
        }
        x += w;
    }
    let line = Line::from(parts.into_iter().map(|(s, _)| s).collect::<Vec<_>>());
    frame.render_widget(Paragraph::new(line), area);
}

/// What the keys do on the open page.
fn page_keys(app: &App) -> &'static [(&'static str, &'static str)] {
    match app.page() {
        Some(Page::Library(_)) => &[
            ("enter", "open"),
            ("tab", "play"),
            ("ctrl+s", "shuffle"),
            ("type", "to filter"),
            ("esc", "back"),
        ],
        Some(Page::Search(_)) => &[
            ("enter", "play or open"),
            ("tab", "add to queue"),
            ("↑↓", "choose"),
            ("esc", "back"),
        ],
        Some(Page::List(_)) => &[
            ("enter", "play from here"),
            ("tab", "add to queue"),
            ("ctrl+s", "shuffle all"),
            ("type", "to filter"),
            ("esc", "back"),
        ],
        Some(Page::Listening(_)) => &[
            ("←→", "time"),
            ("↑↓", "songs"),
            ("enter", "play"),
            ("esc", "back"),
        ],
        None => &[],
    }
}

/// The prompt bar at the bottom: a dark pill with the keys for right now.
/// Clicking it opens the command palette.
fn draw_footer(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    let area = widgets::inset(area, 2, 0);
    let pairs: &[(&str, &str)] = if app.overlay.is_some() {
        &[("esc", "close")]
    } else if app.in_player() && app.page().is_some() {
        page_keys(app)
    } else if app.in_player() {
        &[
            (":", "any command"),
            ("space", "play"),
            ("n/p", "skip"),
            ("←→", "seek"),
            ("f", "like"),
            ("/", "search"),
            ("l", "library"),
            ("t", "themes"),
            ("?", "help"),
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
    let prompt = widgets::prompt(app);
    // A narrow window keeps the keys and drops the prompt.
    let prompt = if area.width >= 72 {
        prompt
    } else {
        String::new()
    };
    let used = unicode_width::UnicodeWidthStr::width(prompt.as_str()) + 4;
    let keys = widgets::hints(theme, pairs, (area.width as usize).saturating_sub(used));
    let ink = |s: Span<'static>| {
        let style = s.style.bg(theme.ink.into());
        s.style(style)
    };
    let (left, right) = widgets::caps(theme.ink);
    let mut spans = vec![
        left,
        ink(Span::styled(
            format!(" {prompt}"),
            widgets::bold().fg(theme.sky.into()),
        )),
    ];
    spans.extend(
        keys.spans
            .into_iter()
            .map(|s| ink(Span::styled(s.content.into_owned(), s.style))),
    );
    spans.push(ink(Span::raw(" ")));
    spans.push(right);
    let width = spans.iter().map(Span::width).sum::<usize>() as u16;
    let at = widgets::centered(area, width, 1);
    if app.in_player() && app.overlay.is_none() {
        app.hits
            .controls
            .push((at, Control::Key(KeyCode::Char(':'))));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), at);
}

/// A toast in the bottom-right corner: a white pill.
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
        y: body.bottom().saturating_sub(2),
        width,
        height: 1,
    };
    let paper = show(theme.text);
    let mut line = widgets::pill("", theme.ink, paper);
    line.splice(
        1..2,
        [
            Span::styled(
                " ● ",
                theme.fg(colour.mix(theme.ink, 0.35)).bg(paper.into()),
            ),
            Span::styled(
                format!("{text} "),
                widgets::bold()
                    .fg(paper.mix(theme.ink, eased).into())
                    .bg(paper.into()),
            ),
        ],
    );
    frame.render_widget(Paragraph::new(Line::from(line)), area);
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

    /// The full-screen pages draw at every size: empty, failed, loading and
    /// full, with and without a song playing.
    #[test]
    fn pages_draw_at_every_size() {
        use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers};

        use crate::{
            engine::{CatalogItem, CatalogKind, Listing},
            history::Listen,
        };
        let press = |app: &mut App, code| {
            let key = KeyEvent::new(code, KeyModifiers::NONE);
            app.on_terminal(TermEvent::Key(key), Instant::now());
        };
        let list = CatalogItem {
            kind: CatalogKind::Playlist,
            uri: "spotify:playlist:p".into(),
            name: "A playlist with quite a long name, ليالي الصحراء".into(),
            detail: "me · 60 songs".into(),
            ..CatalogItem::default()
        };
        let songs = (0..60).map(|n| CatalogItem {
            uri: format!("spotify:track:{n}"),
            name: format!("Song {n} أغنية"),
            detail: "Someone, Someone Else".into(),
            album: Some("Album".into()),
            duration_ms: Some(200_000),
            ..CatalogItem::default()
        });
        let listing = Listing {
            uri: list.uri.clone(),
            items: songs.collect(),
            total: Some(90),
            next: Some(60),
            ..Listing::default()
        };
        let listens = (0..200).map(|n| Listen {
            at: chrono::Local::now().timestamp() - n * 40_000,
            ms: 180_000,
            uri: format!("spotify:track:{}", n % 13),
            title: format!("Song {}", n % 13),
            artist: format!("Artist {}", n % 5),
            ..Listen::default()
        });
        let listens: Vec<Listen> = listens.collect();
        for (w, h) in [
            (200, 60),
            (150, 44),
            (112, 30),
            (96, 30),
            (80, 24),
            (50, 14),
            (41, 12),
            (30, 6),
            (10, 3),
        ] {
            for full in [false, true] {
                let now = Instant::now();
                let mut app = App::new(false, true, true);
                let connected = ConnectionState::Connected {
                    username: "me".into(),
                };
                app.on_engine(Event::Connection(connected), now);
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                let mut draw = |app: &mut App| {
                    for step in 0..3 {
                        let at = Instant::now() + Duration::from_millis(200 * step);
                        terminal.draw(|f| super::draw(f, app, at)).unwrap();
                    }
                };
                if full {
                    let track = TrackInfo {
                        uri: "spotify:track:3".into(),
                        title: "Song 3".into(),
                        duration_ms: 200_000,
                        ..TrackInfo::default()
                    };
                    app.on_engine(Event::Playback(PlaybackUpdate::Track(track)), now);
                    app.on_engine(Event::Playlists(vec![list.clone(); 40]), now);
                    app.set_listens(listens.clone());
                    app.recents = vec![list.clone(); 5];
                }
                draw(&mut app);
                press(&mut app, KeyCode::Char('l'));
                draw(&mut app);
                press(&mut app, KeyCode::End);
                draw(&mut app);
                press(&mut app, KeyCode::Enter);
                draw(&mut app);
                if full {
                    let listing = listing.clone();
                    app.on_engine(Event::Listing { offset: 0, listing }, now);
                    press(&mut app, KeyCode::PageDown);
                } else {
                    let (uri, message) = (list.uri.clone(), "It didn't work.".into());
                    app.on_engine(Event::ListingFailed { uri, message }, now);
                    app.on_engine(Event::PlaylistsFailed("No.".into()), now);
                }
                draw(&mut app);
                press(&mut app, KeyCode::Esc);
                press(&mut app, KeyCode::Esc);
                press(&mut app, KeyCode::Char('/'));
                draw(&mut app);
                for c in "a much longer search than fits".chars() {
                    press(&mut app, KeyCode::Char(c));
                }
                draw(&mut app);
                press(&mut app, KeyCode::Esc);
                press(&mut app, KeyCode::Esc);
                press(&mut app, KeyCode::Char('h'));
                for _ in 0..4 {
                    draw(&mut app);
                    press(&mut app, KeyCode::Right);
                }
            }
        }
    }

    /// Focus shows the words and nothing else: no song, controls or bars.
    #[test]
    fn focus_shows_only_the_lyrics() {
        let track = TrackInfo {
            uri: "spotify:track:a".into(),
            title: "Title".into(),
            artists: vec!["Someone".into()],
            duration_ms: 200_000,
            ..TrackInfo::default()
        };
        let words = Lyrics::Synced(vec![(0, "first".into()), (90_000, "second".into())]);
        let missing = "No lyrics for this song.";
        for (w, h) in [(80, 13), (50, 13), (30, 6)] {
            for (lyrics, expected) in [
                (words.clone(), "firstsecond"),
                (Lyrics::NotFound, missing),
                (Lyrics::Loading, "♪"),
            ] {
                let now = Instant::now();
                let mut app = App::new(false, true, true);
                let connected = ConnectionState::Connected {
                    username: "me".into(),
                };
                app.on_engine(Event::Connection(connected), now);
                app.on_engine(Event::Playback(PlaybackUpdate::Track(track.clone())), now);
                app.lyrics = lyrics;
                app.look = Look::Focus;
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                // Settled: "second" is the next line, so it reads clearly.
                app.on_engine(Event::Playback(PlaybackUpdate::Position(60_000)), now);
                let at = now + Duration::from_secs(5);
                terminal.draw(|f| super::draw(f, &mut app, at)).unwrap();
                let buffer = terminal.backend().buffer();
                let text: String = buffer.content().iter().map(|c| c.symbol()).collect();
                assert_eq!(text.replace(' ', ""), expected.replace(' ', ""), "{w}x{h}");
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
