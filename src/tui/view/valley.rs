//! Valley: the song set in huge type over a landscape drawn in characters.
//! The same landscape is behind the home and sign-in screens.

use std::{cell::RefCell, time::Instant};

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{player, scene, widgets};
use crate::history;
use crate::tui::{
    app::{App, Control},
    cipher::Settle,
    color::Rgb,
    headline,
    look::Look,
    playback::PlayStatus,
    theme::Theme,
    world::{self, Glyph, Mood, View},
};

/// Where things go in the wide layout.
struct Stage {
    panel: Rect,
    cover: Rect,
    /// The prompt line, the title, the artist, the bar and the buttons.
    song: Rect,
    /// Rows of the title.
    title: u16,
}

/// Rows under the title: artist, gap, progress, gap, buttons.
const UNDER: u16 = 5;

fn stage(app: &App, area: Rect) -> Stage {
    let text = app.playback.track.as_ref().map_or("", |t| t.title.as_str());
    let max = (area.height / 8).clamp(headline::MIN_ROWS, headline::MAX_ROWS);
    // A song's video stands on the right, as tall as the player.
    let video = app.expects_video().then(|| {
        let height = area.height.saturating_sub(2).min(area.width * 3 / 10);
        let width = height * 9 / 8;
        Rect {
            x: area.right().saturating_sub(width + 1),
            y: area.y + (area.height - height) / 2,
            width,
            height,
        }
    });
    let whole = area;
    let area = match video {
        Some(video) => Rect {
            width: video.x - area.x - 5,
            ..area
        },
        None => area,
    };
    // Plain text when the title can't be set (or won't fit) in big type.
    let title = headline::fit(text, area.width, max).unwrap_or(1);
    let song_rows = (title + UNDER + 2).min(area.height);
    let [top, song] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(song_rows)]).areas(area);
    // The cover on the right, with room for its frame.
    let side = top.height.saturating_sub(3).min(area.width / 5).max(1);
    let cover = Rect {
        x: area.right().saturating_sub(side * 2 + 1),
        y: top.y + 1,
        width: side * 2,
        height: side,
    };
    if let Some(cover) = video {
        return Stage {
            panel: Rect {
                height: top.height.saturating_sub(1),
                ..top
            },
            cover: cover.intersection(whole),
            song,
            title,
        };
    }
    let panel = Rect {
        width: cover.x.saturating_sub(area.x + 5),
        height: top.height.saturating_sub(1),
        ..top
    };
    Stage {
        panel,
        cover,
        song,
        title,
    }
}

/// The player's area in a window: between the bars, with margins.
fn body(window: Rect) -> Rect {
    let [_, body, _] = super::chrome(window);
    widgets::inset(body, 2, 1)
}

fn is_wide(area: Rect) -> bool {
    area.width >= player::WIDE && area.height >= 22
}

pub fn draw_wide(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    if !is_wide(area) {
        player::draw_small(frame, app, theme, area, now);
        return;
    }
    let s = stage(app, area);
    let slot = player::draw_cover(frame, app, theme, s.cover, now);
    widgets::outline(frame, slot, theme.text);
    player::draw_panel(frame, app, theme, s.panel, now);

    let Some(track) = app.playback.track.clone() else {
        return;
    };
    let mut row = 0;
    let mut next = |rows: u16| {
        let at = Rect {
            y: s.song.y + row,
            height: rows.min(s.song.height.saturating_sub(row)),
            ..s.song
        };
        row += rows;
        at
    };
    player::draw_status(frame, app, theme, next(1), now);
    let at = next(s.title);
    if s.title >= headline::MIN_ROWS {
        headline::draw_settling(
            frame,
            at,
            &track.title,
            s.title,
            theme.base(),
            app.title_settle(now),
            |_, _| theme.text,
        );
    } else {
        let title = widgets::fit(&track.title, usize::from(at.width));
        frame.render_widget(
            Paragraph::new(Line::styled(title, widgets::bold().fg(theme.text.into()))),
            at,
        );
    }
    let half = usize::from(s.song.width / 2);
    let mut role = vec![Span::styled(
        widgets::fit(&track.artist_line(), half),
        widgets::bold().fg(theme.text.into()),
    )];
    if let Some(album) = &track.album {
        role.push(Span::styled(
            format!("   {}", widgets::fit(album, half.saturating_sub(4))),
            theme.fg(theme.sky),
        ));
    }
    let role = Line::from(role);
    let at = next(1);
    frame.render_widget(role, at);
    next(1);
    let at = next(1);
    player::draw_progress(frame, app, theme, at, now);
    next(1);
    let buttons = next(1);
    player::draw_controls(frame, app, theme, buttons, ratatui::layout::Alignment::Left);
    let volume = Rect {
        x: buttons.right().saturating_sub(20),
        width: 20.min(buttons.width),
        ..buttons
    };
    // Only where the buttons leave it room.
    if buttons.width >= 70 {
        player::draw_volume(frame, app, theme, volume);
    }
}

/// The home screen: a greeting in huge type and the ways to start.
pub fn draw_home(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let loading = app.playback.status == PlayStatus::Loading;
    let name = app
        .username
        .as_deref()
        .and_then(|n| n.split_whitespace().next())
        .map(|n| widgets::truncated(n, 14));
    let head = match &name {
        _ if loading => "Starting…".to_owned(),
        Some(name) => format!("Hello, {name}"),
        None => "Ember".to_owned(),
    };
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let role = if loading {
        format!("{spin} Starting playback")
    } else {
        "Nothing is playing yet. Pick something to start.".to_owned()
    };
    // The lists played last, then the ways to find something else.
    let recents = app.recents.iter().enumerate().map(|(i, item)| Fact {
        key: (i + 1).to_string(),
        text: widgets::fit(&item.name, 40),
        more: item.kind.label().to_lowercase(),
        control: Some(Control::Recent(i)),
    });
    let ways = [
        ("space", "Resume", "or paste a Spotify link", ' '),
        ("/", "Search", "songs, artists, albums", '/'),
        ("l", "Library", "open your playlists", 'l'),
        ("h", "Your listening", "minutes, top songs, streaks", 'h'),
        ("L", "Liked Songs", "songs you love", 'L'),
        ("d", "Devices", "pick where it plays", 'd'),
    ];
    let ways = ways.into_iter().map(|(key, name, about, code)| Fact {
        key: key.into(),
        text: name.into(),
        more: about.into(),
        control: Some(Control::Key(KeyCode::Char(code))),
    });
    let most = if app.recents.is_empty() { 6 } else { 4 };
    let facts: Vec<Fact> = recents.take(4).chain(ways.take(most)).collect();
    let (today, streak) = app.summary;
    let mut role = role;
    if !loading && !app.recents.is_empty() {
        role = "Pick up where you left off.".to_owned();
    }
    if !loading && today >= 60_000 {
        role.push_str(&format!("   {} today", history::length(today)));
    }
    if !loading && streak > 1 {
        role.push_str(&format!("   {streak} days in a row"));
    }
    let lines = if loading { Vec::new() } else { facts };
    hero(frame, app, theme, area, &head, &role, &[], &lines, now);
}

/// One ruled row: a key, what it does, and a little more on the right.
pub struct Fact {
    pub key: String,
    pub text: String,
    pub more: String,
    /// What a click on it does.
    pub control: Option<Control>,
}

/// A huge heading with a line under it, some text, then ruled rows, with
/// the coal glowing on the right when there's room.
#[allow(clippy::too_many_arguments)]
pub fn hero(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    head: &str,
    role: &str,
    text: &[Line<'static>],
    facts: &[Fact],
    now: Instant,
) {
    let with_logo = area.width >= 116 && area.height >= 24;
    let width = if with_logo {
        area.width - 40
    } else {
        area.width
    };
    // Ruled rows when there's room for the rules, tight ones otherwise.
    let count = facts.len() as u16;
    let words = text.len() as u16 + u16::from(!text.is_empty());
    let spare = area.height.saturating_sub(words + 4);
    let ruled = spare > count * 2 + headline::MIN_ROWS;
    let facts_rows = if ruled && count > 0 {
        count * 2 + 1
    } else {
        count
    };
    let room = spare.saturating_sub(facts_rows);
    let rows = headline::fit(head, width, room.min(headline::MAX_ROWS)).unwrap_or(1);
    let total = rows + 3 + words + facts_rows;
    let mut y = area.y + area.height.saturating_sub(total) / 2;
    if with_logo {
        let size = super::logo::size_for(area.height);
        let at = Rect {
            x: area.right().saturating_sub(size.width + 2),
            y: area.y + area.height.saturating_sub(size.height) / 2,
            width: size.width,
            height: size.height,
        };
        super::logo::draw(frame, app, at, size, now);
    }
    let mut next = |rows: u16| {
        let at = Rect {
            x: area.x,
            y: y.min(area.bottom()),
            width,
            height: rows.min(area.bottom().saturating_sub(y)),
        };
        y += rows;
        at
    };
    let at = next(rows);
    if rows >= headline::MIN_ROWS {
        // The greeting settles as the valley arrives.
        let uptime = now.saturating_duration_since(app.started).as_secs_f32();
        let settle = Settle::new(uptime / ARRIVAL.as_secs_f32() - 0.1, app.shuffle_tick(now));
        headline::draw_settling(frame, at, head, rows, theme.base(), settle, |_, _| {
            theme.text
        });
    } else {
        frame.render_widget(
            Paragraph::new(Line::styled(
                head.to_owned(),
                widgets::bold().fg(theme.text.into()),
            )),
            at,
        );
    }
    let role = Line::from(Span::styled(
        role.to_owned(),
        widgets::bold().fg(theme.text.into()),
    ));
    let at = next(1);
    frame.render_widget(role, at);
    next(1);
    for line in text {
        let at = next(1);
        // Only as wide as its words: a line's style covers its whole row.
        let width = at.width.min(line.width() as u16);
        frame.render_widget(line, Rect { width, ..at });
    }
    if !text.is_empty() {
        next(1);
    }
    let list = width.min(76);
    let rule = theme
        .fg(theme.text.mix(theme.base(), 0.62))
        .remove_modifier(Modifier::BOLD);
    for (i, fact) in facts.iter().enumerate() {
        if ruled {
            frame.render_widget(Line::styled("─".repeat(usize::from(list)), rule), next(1));
        }
        let at = Rect {
            width: list,
            ..next(1)
        };
        scene::clear(frame, at);
        if let Some(control) = fact.control {
            app.hits.controls.push((at, control));
        }
        let left = Line::from(vec![
            Span::styled(
                format!("{:<8}", fact.key),
                widgets::bold().fg(theme.sky.into()),
            ),
            Span::styled(fact.text.clone(), widgets::bold().fg(theme.text.into())),
        ]);
        let more = fact.more.chars().count() + 2;
        if left.width() + more <= usize::from(list) {
            frame.render_widget(
                Line::styled(fact.more.clone(), theme.fg(theme.subtle)).right_aligned(),
                at,
            );
        }
        frame.render_widget(left, at);
        if ruled && i + 1 == facts.len() {
            frame.render_widget(Line::styled("─".repeat(usize::from(list)), rule), next(1));
        }
    }
}

/// How far the home screen's valley has gone by after `uptime` seconds:
/// slower and slower, in five steps a second once the scene has arrived.
fn home_drift(uptime: f64) -> f64 {
    const SETTLES: f64 = 60.0;
    let shown = if uptime < ARRIVAL.as_secs_f64() {
        uptime
    } else {
        (uptime * 5.0).floor() / 5.0
    };
    0.4 * SETTLES * (1.0 - (-shown / SETTLES).exp())
}

/// Paint the landscape behind the whole window.
pub fn backdrop(frame: &mut Frame, app: &App, theme: &Theme, window: Rect, now: Instant) {
    if theme.bg.is_none() {
        // `--transparent`: the terminal's own background shows instead.
        return;
    }
    let playing = app.in_player() && app.playback.track.is_some();
    let uptime = now.saturating_duration_since(app.started).as_secs_f64();
    // Playing: on the turntable's motor, so it glides to a stop on pause.
    // At home: a slow drift that settles over the first minutes, so an
    // Ember left open there goes quiet. Either wraps where the map repeats.
    let time = if playing {
        f64::from(app.spin.turn(now)) / 1000.0
    } else {
        home_drift(uptime)
    };
    let view = View {
        time: (time % f64::from(world::LAP)) as f32,
        moon: if playing { (0.06, 0.56) } else { (0.16, 0.6) },
        arrived: (uptime / ARRIVAL.as_secs_f64()).min(1.0) as f32,
        horizon: world::HORIZON,
    };
    let area = body(window);
    let song = (playing && app.look == Look::Valley && is_wide(area)).then(|| stage(app, area));
    let scene = world::render(window.width, window.height, &Mood::new(theme), view);
    let base = theme.base();
    let buf = frame.buffer_mut();
    for (i, glyph) in scene.iter().enumerate() {
        let x = window.x + (i % usize::from(window.width)) as u16;
        let y = window.y + (i / usize::from(window.width)) as u16;
        // The land dims under words, softly at the edges.
        let quiet = match &song {
            Some(s) => {
                let past = f32::from(x) - f32::from(s.panel.right());
                let beside = 1.0 - (past / 4.0).clamp(0.0, 1.0);
                let over = f32::from(s.song.y) - f32::from(y);
                let under = 1.0 - (over / 4.0).clamp(0.0, 1.0);
                (beside * (1.0 - under) * 0.66).max(under * 0.34)
            }
            None if playing => 0.62,
            None => {
                let across = f32::from(x - window.x) / f32::from(window.width);
                0.6 * (1.0 - ((across - 0.45) / 0.25).clamp(0.0, 1.0))
            }
        };
        let paper = glyph.paper.mix(base, quiet * 0.8);
        buf[(x, y)]
            .set_symbol(glyph.symbol)
            .set_fg(glyph.ink.mix(paper, quiet).into())
            .set_bg(paper.into());
    }
}

/// Where the still valley behind another theme is seen from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Seconds into the journey.
    pub at: f32,
    /// The moon, as in [`View`]; out of sight when it's far off.
    pub moon: (f32, f32),
    /// How far the scene steps back behind the words, 0 to 1.
    pub quiet: f32,
    /// As in [`View`].
    pub horizon: f32,
}

/// No moon.
pub const NO_MOON: (f32, f32) = (0.0, 9.0);

/// A sky of a theme's own: its colour at a place, 0 to 1 across and down.
pub struct Sky<'a> {
    pub at: &'a dyn Fn(f32, f32) -> Rgb,
    /// The same number means the same sky, so the scene can be kept from
    /// one frame to the next. `None` for a sky that moves.
    pub key: Option<u64>,
}

/// A scene kept for the next frames, and what it was drawn for.
struct Kept {
    theme: Theme,
    window: Rect,
    place: Place,
    sky: Option<u64>,
    cells: Vec<Glyph>,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
}

/// The valley at rest behind a theme's own pictures, under its own `sky` if
/// it has one.
pub fn still(frame: &mut Frame, theme: &Theme, window: Rect, place: Place, sky: Option<Sky>) {
    let key = sky.as_ref().map(|s| s.key);
    let keep = key != Some(None);
    let key = key.flatten();
    KEPT.with_borrow_mut(|kept| {
        let same = kept.as_ref().is_some_and(|k| {
            keep && k.theme == *theme && k.window == window && k.place == place && k.sky == key
        });
        if !same {
            *kept = Some(Kept {
                theme: *theme,
                window,
                place,
                sky: key,
                cells: draw_still(theme, window, place, sky.as_ref()),
            });
        }
        let cells = kept.as_ref().map_or(&[][..], |k| &k.cells);
        let buf = frame.buffer_mut();
        for (at, glyph) in window.positions().zip(cells) {
            buf[at]
                .set_symbol(glyph.symbol)
                .set_fg(glyph.ink.into())
                .set_bg(glyph.paper.into());
        }
        if !keep {
            *kept = None;
        }
    });
}

fn draw_still(theme: &Theme, window: Rect, place: Place, sky: Option<&Sky>) -> Vec<Glyph> {
    let view = View {
        time: place.at,
        moon: place.moon,
        arrived: 1.0,
        horizon: place.horizon,
    };
    let mood = Mood::new(theme);
    let mut cells = match sky {
        Some(sky) => world::render_under(window.width, window.height, &mood, view, sky.at),
        None => world::render(window.width, window.height, &mood, view),
    };
    for glyph in &mut cells {
        glyph.paper = glyph.paper.mix(theme.base(), place.quiet * 0.8);
        glyph.ink = glyph.ink.mix(glyph.paper, place.quiet);
    }
    cells
}

/// How long the landscape takes to appear when Ember starts.
pub const ARRIVAL: std::time::Duration = std::time::Duration::from_millis(1400);
