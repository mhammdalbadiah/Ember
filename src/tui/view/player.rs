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

use super::{logo, widgets};
use crate::{
    engine::Repeat,
    tui::{
        app::{App, ArtKey, ArtKind, Control, LYRIC_LEAD_MS, Panel},
        art,
        color::Rgb,
        look::Look,
        lyrics::Lyrics,
        media::Picture,
        playback::{PlayStatus, format_time},
        spectrum,
        theme::{self, Theme},
    },
};

/// Side-by-side layout from this width.
pub(super) const WIDE: u16 = 96;
/// Columns of Flow's neighbouring covers that peek out.
const PEEK: u16 = 7;

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 1);
    if app.playback.track.is_none() {
        draw_idle(frame, app, theme, area, now);
        return;
    }
    let look = app.look;
    let glass = look == Look::Glass && theme.bg.is_some();
    if look == Look::Focus {
        draw_focus(frame, app, theme, area, now);
        return;
    }

    // Wave: the bars take the bottom of the screen.
    let area = if look == Look::Wave {
        let bars = match area.height {
            26.. => 7,
            20.. => 5,
            16.. => 3,
            _ => 0,
        };
        let [rest, bar_area] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(bars)]).areas(area);
        draw_bars(frame, app, theme, bar_area, now);
        rest
    } else {
        area
    };

    if area.width >= WIDE && area.height >= 18 {
        match look {
            Look::Flow => draw_flow_wide(frame, app, theme, area, now),
            Look::Vinyl => draw_vinyl_wide(frame, app, theme, area, now),
            Look::Wave => draw_wave_wide(frame, app, theme, area, now),
            Look::Glass => draw_glass_wide(frame, app, theme, area, now, glass),
            Look::Cassette => draw_cassette_wide(frame, app, theme, area, now),
            Look::Aurora => draw_glass_wide(frame, app, theme, area, now, false),
            Look::Horizon => super::horizon::draw_wide(frame, app, theme, now),
            Look::Focus => {}
        }
    } else {
        // Cover beside the details, panel underneath.
        let top_height = 11.min(area.height);
        let [top, _, panel] = Layout::vertical([
            Constraint::Length(top_height),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(area);
        let (top, panel) = if glass {
            frost(frame, app, theme, top, now);
            if panel.height >= 4 {
                frost(frame, app, theme, panel, now);
            }
            (widgets::inset(top, 2, 1), widgets::inset(panel, 2, 1))
        } else {
            (top, panel)
        };
        let top_height = top.height;
        let cover_width = if area.width >= 64 { top_height * 2 } else { 0 };
        let [cover, _, details] = Layout::horizontal([
            Constraint::Length(cover_width),
            Constraint::Length(if cover_width > 0 { 3 } else { 0 }),
            Constraint::Min(20),
        ])
        .areas(top);
        if cover_width > 0 {
            if look == Look::Vinyl {
                draw_vinyl(frame, app, theme, cover, now);
            } else {
                draw_cover(frame, app, theme, cover, now);
            }
        }
        let tall = details_height(app, details.width, details.height);
        let details = Rect {
            y: details.y + details.height.saturating_sub(tall) / 2,
            height: details.height.min(tall),
            ..details
        };
        draw_details(frame, app, theme, details, now);
        if panel.height >= 4 {
            draw_panel(frame, app, theme, panel, now);
        }
    }
}

// ---- wide layouts, one per theme ---------------------------------------

/// Flow: the covers in a row across the top middle, the song centred under
/// them, the lyrics below.
fn draw_flow_wide(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let title_width = app
        .playback
        .track
        .as_ref()
        .map_or(0, |t| t.title.chars().count() as u16 * BIG_W);
    let details_width = title_width.clamp(52, area.width.max(52));
    let tall = if area.height >= 34 {
        details_height(app, details_width, DETAILS_TALL)
    } else {
        DETAILS
    };
    let stage = ((area.height.saturating_sub(tall + 1)) * 11 / 20).clamp(8, 24);
    let [covers, details, _, panel] = Layout::vertical([
        Constraint::Length(stage),
        Constraint::Length(tall),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    let covers = widgets::centered(covers, (stage * 2 + 2 * (PEEK + 1)) * 3 / 2, covers.height);
    draw_flow_cover(frame, app, theme, covers, now);
    draw_details_aligned(
        frame,
        app,
        theme,
        widgets::centered(details, details_width, details.height),
        now,
        Alignment::Center,
    );
    if panel.height >= 4 {
        draw_panel(
            frame,
            app,
            theme,
            widgets::centered(panel, 84, panel.height),
            now,
        );
    }
}

/// Vinyl: the lyrics on the left, the turntable and the song on the right.
fn draw_vinyl_wide(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let [left, _, right] = Layout::horizontal([
        Constraint::Min(20),
        Constraint::Length(3),
        Constraint::Percentage(48),
    ])
    .areas(area);
    let tall = if right.height >= 30 {
        details_height(app, right.width, DETAILS_TALL)
    } else {
        DETAILS
    };
    let [record, _, details] = Layout::vertical([
        Constraint::Min(4),
        Constraint::Length(1),
        Constraint::Length(tall),
    ])
    .areas(right);
    let slot = draw_vinyl(frame, app, theme, record, now);
    let width = slot.width.max(48).min(right.width);
    draw_details_aligned(
        frame,
        app,
        theme,
        Rect {
            x: right.x + (right.width - width) / 2,
            width,
            ..details
        },
        now,
        Alignment::Center,
    );
    draw_panel(frame, app, theme, left, now);
}

/// Wave: a stage across the top (cover beside the song), the lyrics centred
/// under it and the bars along the bottom.
fn draw_wave_wide(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let stage = (area.height * 2 / 5).clamp(9, 18);
    let [top, _, panel] = Layout::vertical([
        Constraint::Length(stage),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    let title_width = app
        .playback
        .track
        .as_ref()
        .map_or(0, |t| t.title.chars().count() as u16 * BIG_W);
    let row = widgets::centered(top, stage * 2 + 4 + title_width.max(52), stage);
    let [cover, _, details] = Layout::horizontal([
        Constraint::Length(stage * 2),
        Constraint::Length(4),
        Constraint::Min(20),
    ])
    .areas(row);
    draw_cover(frame, app, theme, cover, now);
    let tall = details_height(app, details.width, details.height);
    let details = Rect {
        y: details.y + details.height.saturating_sub(tall) / 2,
        height: details.height.min(tall),
        ..details
    };
    draw_details(frame, app, theme, details, now);
    if panel.height >= 4 {
        draw_panel(
            frame,
            app,
            theme,
            widgets::centered(panel, 84, panel.height),
            now,
        );
    }
}

/// Glass: two frosted panels, the cover and song on the left, lyrics on the
/// right.
fn draw_glass_wide(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    frosted: bool,
) {
    let [left, _, right] = Layout::horizontal([
        Constraint::Percentage(46),
        Constraint::Length(3),
        Constraint::Min(20),
    ])
    .areas(area);
    let (left, right) = if frosted {
        frost(frame, app, theme, left, now);
        frost(frame, app, theme, right, now);
        (widgets::inset(left, 3, 1), widgets::inset(right, 3, 1))
    } else {
        (left, right)
    };
    let tall = if left.height >= 30 {
        details_height(app, left.width, DETAILS_TALL)
    } else {
        DETAILS
    };
    let [cover, _, details] = Layout::vertical([
        Constraint::Min(4),
        Constraint::Length(1),
        Constraint::Length(tall),
    ])
    .areas(left);
    let slot = draw_cover(frame, app, theme, cover, now);
    let width = slot.width.max(48).min(left.width);
    let details = Rect {
        x: left.x + (left.width - width) / 2,
        width,
        ..details
    };
    draw_details(frame, app, theme, details, now);
    draw_panel(frame, app, theme, right, now);
}

// ---- theme backgrounds ---------------------------------------------------

/// Paint behind the whole screen: Wave's glow or Glass's blurred cover.
/// Only when Ember paints the background (not with `--transparent`).
pub fn backdrop(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let Some(base) = theme.bg else { return };
    if app.playback.track.is_none() {
        return;
    }
    let (w, h) = (f32::from(area.width.max(1)), f32::from(area.height.max(1)));
    match app.look {
        Look::Wave => {
            let buf = frame.buffer_mut();
            for y in area.top()..area.bottom() {
                let down = f32::from(y - area.y) / h;
                for x in area.left()..area.right() {
                    // Strongest at the bottom middle, like light from below.
                    let across = (f32::from(x - area.x) / w - 0.5).abs() * 2.0;
                    let glow = down.powf(2.2) * (1.0 - 0.45 * across);
                    let c = base.mix(theme.accent, 0.02 + 0.30 * glow);
                    buf[(x, y)].set_bg(c.into());
                }
            }
        }
        Look::Glass => {
            let Some(cover) = &app.cover else { return };
            let accent = cover.cover.accent.unwrap_or(theme::DEFAULT_ACCENT);
            let t = ease(app.change_progress(now));
            let from = app.backdrop_from.as_ref().filter(|_| t < 1.0);
            let buf = frame.buffer_mut();
            for y in area.top()..area.bottom() {
                let fy = f32::from(y - area.y) / h;
                for x in area.left()..area.right() {
                    let fx = f32::from(x - area.x) / w;
                    let mut c = cover.cover.backdrop.at(fx, fy);
                    if let Some(from) = from {
                        c = from.backdrop.at(fx, fy).mix(c, t);
                    }
                    buf[(x, y)].set_bg(theme::glass_tint(c, accent).into());
                }
            }
        }
        Look::Aurora => {
            let Some(cover) = &app.cover else { return };
            // The album's colours: its accent and two from the cover itself,
            // lifted so they glow.
            let accent = cover.cover.accent.unwrap_or(theme::DEFAULT_ACCENT);
            let lift = |c: Rgb| {
                let (h, s, l) = c.to_hsl();
                Rgb::from_hsl(h, s.max(0.55), l.clamp(0.45, 0.62))
            };
            let palette = [
                accent,
                lift(cover.cover.backdrop.at(0.2, 0.3)),
                lift(cover.cover.backdrop.at(0.8, 0.7)),
            ];
            // On the song's clock: it drifts while playing and holds still
            // when paused.
            let t = app.playback.position(now) as f32 / 1000.0;
            let fade = app.change_progress(now);
            let buf = frame.buffer_mut();
            for y in area.top()..area.bottom() {
                let fy = f32::from(y - area.y) / h;
                for x in area.left()..area.right() {
                    let fx = f32::from(x - area.x) / w;
                    let mut c = base;
                    for (i, colour) in palette.iter().enumerate() {
                        let glow = art::aurora(fx, fy, t, i) * fade.max(0.35);
                        c = c.mix(*colour, glow * 0.42);
                    }
                    buf[(x, y)].set_bg(c.into());
                }
            }
        }
        Look::Focus => {
            // A soft light behind the words.
            let buf = frame.buffer_mut();
            for y in area.top()..area.bottom() {
                let fy = f32::from(y - area.y) / h - 0.45;
                for x in area.left()..area.right() {
                    let fx = (f32::from(x - area.x) / w - 0.5) * 1.4;
                    let d = (fx * fx + fy * fy).sqrt().min(1.0);
                    let glow = (1.0 - d).powi(2);
                    buf[(x, y)].set_bg(base.mix(theme.accent, 0.13 * glow).into());
                }
            }
        }
        Look::Horizon => super::horizon::backdrop(frame, app, theme, area, base, now),
        Look::Flow => ambient(frame, app, theme, area, now, (0.5, 0.22)),
        // The record's art carries its own background: no wash behind it.
        Look::Vinyl => {}
        Look::Cassette => ambient(frame, app, theme, area, now, (0.74, 0.45)),
    }
}

/// The album's light spilling across the screen: the cover's own colours,
/// stretched and darkened, brightest around `centre` (where the art sits,
/// as fractions of the screen) and falling off to the plain background.
/// Cross-fades with the cover when the song changes.
fn ambient(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    centre: (f32, f32),
) {
    let Some(base) = theme.bg else { return };
    let Some(cover) = &app.cover else { return };
    let t = ease(app.change_progress(now));
    let from = app.backdrop_from.as_ref().filter(|_| t < 1.0);
    let (w, h) = (f32::from(area.width.max(1)), f32::from(area.height.max(1)));
    // Rich but dark: keep the hue, lift the saturation, cap the light so
    // text always reads.
    let deepen = |c: Rgb| {
        let (hue, sat, light) = c.to_hsl();
        Rgb::from_hsl(hue, (sat * 1.25).min(0.85), light.clamp(0.10, 0.24))
    };
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        let fy = f32::from(y - area.y) / h;
        for x in area.left()..area.right() {
            let fx = f32::from(x - area.x) / w;
            // Cells are twice as tall as wide: stretch x so the light is round.
            let dx = (fx - centre.0) * 1.15;
            let dy = (fy - centre.1) * 1.6;
            let d = (dx * dx + dy * dy).sqrt();
            let glow = (1.0 - d).max(0.0).powf(1.5);
            // Sample the cover zoomed in around its middle, so the wash
            // keeps the art's big shapes, not its details.
            let (u, v) = (0.2 + fx * 0.6, 0.15 + fy * 0.7);
            let mut c = cover.cover.backdrop.at(u, v);
            if let Some(from) = from {
                c = from.backdrop.at(u, v).mix(c, t);
            }
            let strength = 0.10 + 0.62 * glow;
            buf[(x, y)].set_bg(base.mix(deepen(c), strength).into());
        }
    }
}

/// A frosted panel: lighter than what's behind it, with a pale rim.
fn frost(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    if area.width < 4 || area.height < 3 {
        return;
    }
    let _ = (app, now);
    let white = Rgb(255, 255, 255);
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            let behind = match cell.bg {
                ratatui::style::Color::Rgb(r, g, b) => Rgb(r, g, b),
                _ => theme.base(),
            };
            cell.set_bg(theme::frosted(behind).into());
        }
    }
    let rim = theme.base().mix(white, 0.32).mix(theme.accent, 0.2);
    frame.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(rim.into())),
        area,
    );
}

fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Wave's bars, from the bottom up in eighths of a cell.
fn draw_bars(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    if area.height == 0 || area.width < 4 {
        // No room for bars: nothing left moving that would keep redrawing.
        app.bars = spectrum::Motion::default();
        return;
    }
    const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let count = usize::from(area.width / 2);
    let seed = app.playback.track.as_ref().map_or(0, |t| {
        t.uri
            .bytes()
            .fold(7u64, |h, b| h.wrapping_mul(31) ^ u64::from(b))
    });
    // The computer's sound when Ember can hear it, else the pattern (on the
    // clock, not the song's position, so it moves while the position is on
    // its way from Spotify). Paused: nothing, and the bars sink to rest.
    let targets = app.playback.is_moving().then(|| {
        app.heard
            .as_deref()
            .and_then(|h| spectrum::fresh(h, now))
            .map(|bands| spectrum::resample(&bands, count))
            .unwrap_or_else(|| {
                spectrum::pattern(count, now.duration_since(app.started).as_secs_f32(), seed)
            })
    });
    let bars = app.bars.step(targets.as_deref(), count, now).to_vec();
    let rows = area.height;
    let buf = frame.buffer_mut();
    for (i, level) in bars.iter().enumerate() {
        let x = area.x + (i as u16) * 2 + (area.width % 2);
        let total = (level * f32::from(rows) * 8.0).round() as u16;
        for r in 0..rows {
            let y = area.bottom() - 1 - r;
            let filled = total.saturating_sub(r * 8).min(8);
            if filled == 0 {
                break;
            }
            let up = f32::from(r) / f32::from(rows.max(1));
            // The album's palette, bottom to top: its second tone rising
            // into the accent, white-hot at the peaks.
            let colour = theme
                .secondary
                .mix(theme.accent, (up * 1.6).min(1.0))
                .mix(theme.text, (up - 0.6).max(0.0) * 0.6);
            buf[(x, y)]
                .set_symbol(EIGHTHS[usize::from(filled)])
                .set_fg(colour.into());
        }
    }
}

// ---- covers --------------------------------------------------------------

/// Flow: the cover with the last song's and the next one's peeking out
/// either side. Returns the main cover's area.
fn draw_flow_cover(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) -> Rect {
    let room = area.width.saturating_sub(2 * (PEEK + 1));
    let height = area.height.min(room / 2).max(1);
    if !app.covers_enabled || height < 8 {
        return draw_cover(frame, app, theme, area, now);
    }
    let slot = widgets::centered(area, height * 2, height);
    let side_height = (height * 3 / 4).max(2);
    let y = slot.y + (height - side_height) / 2;
    let (before, after) = app.neighbours();
    let before = before.and_then(|t| t.art_url.clone());
    let after = after.and_then(|t| t.art_url.clone());
    for (url, kind, x) in [
        (before, ArtKind::Before, slot.x.saturating_sub(PEEK + 1)),
        (after, ArtKind::After, slot.right() + 1),
    ] {
        let Some(url) = url.filter(|u| app.has_cover(u)) else {
            continue;
        };
        let size = Size::new(PEEK, side_height);
        let hidden = app.overlay.is_some() && app.cover_blocks_overlays;
        if let Some([protocol]) = app.art(ArtKey { url, size, kind })
            && !hidden
        {
            let at = Rect::new(x, y, protocol.size().width, protocol.size().height);
            frame.render_widget(protocol, at.intersection(area));
        }
    }
    draw_cover(frame, app, theme, slot, now)
}

/// Vinyl: the cover as the label of a record that turns with the song.
/// Shows the plain cover until the record is ready.
fn draw_vinyl(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) -> Rect {
    let height = area.height.min(area.width / 2).max(1);
    let size = Size::new(height * 2, height);
    let slot = widgets::centered(area, size.width, size.height);
    let Some(url) = app.cover.as_ref().map(|c| c.url.clone()) else {
        return draw_cover(frame, app, theme, area, now);
    };
    let hidden = app.overlay.is_some() && app.cover_blocks_overlays;
    let turn = app.spin.turn(now);
    let animated = app.logo_animated;
    // Make the next song's record ahead of time, so a skip swaps the label
    // straight away.
    if let Some(next) = app.neighbours().1.and_then(|t| t.art_url.clone())
        && next != url
        && app.has_cover(&next)
    {
        let _ = app.art(ArtKey {
            url: next,
            size,
            kind: ArtKind::Vinyl,
        });
    }
    let key = ArtKey {
        url,
        size,
        kind: ArtKind::Vinyl,
    };
    let ready = app.art(key.clone()).is_some();
    // Until this song's record is ready, the last one keeps turning (with
    // the old label) instead of the screen dropping back to a flat cover.
    let shown = if ready {
        app.last_record = Some(key.clone());
        Some(key)
    } else {
        app.last_record
            .clone()
            .filter(|k| k.size == size && app.art_ready(k).is_some())
    };
    let Some(frames) = shown.as_ref().and_then(|k| app.art_ready(k)) else {
        return draw_cover(frame, app, theme, area, now);
    };
    if !hidden {
        draw_record(frame, frames, slot, animated.then_some(turn));
    }
    slot
}

/// The record's frames in `slot`, turned to `position` (ms of turning;
/// still when `None`).
///
/// With kitty graphics the first frame is the whole record, still, and
/// the rest are its label turning, drawn over the middle cells; otherwise
/// every frame is the whole record.
fn draw_record(frame: &mut Frame, frames: &[Picture], slot: Rect, position: Option<u32>) {
    let Some(first) = frames.first() else {
        return;
    };
    let layered = frames.len() > 1 && frames[1].size() != first.size();
    let place = |p: &Picture| {
        let size = p.size();
        widgets::centered(slot, size.width, size.height)
    };
    if layered {
        frame.render_widget(first, place(first));
        let labels = &frames[1..];
        let index = position.map_or(0, |p| art::vinyl_frame(p, labels.len()));
        if let Some(label) = labels.get(index) {
            frame.render_widget(label, place(label));
        }
    } else {
        let index = position.map_or(0, |p| art::vinyl_frame(p, frames.len()));
        if let Some(picture) = frames.get(index) {
            frame.render_widget(picture, place(picture));
        }
    }
}

fn draw_idle(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    if app.playback.status == PlayStatus::Loading {
        let spin = widgets::spinner(now.duration_since(app.started).as_millis());
        let line = Line::styled(format!("{spin} Starting playback…"), theme.accent_style());
        let logo_size = logo::size_for(area.height.saturating_sub(3));
        let block = widgets::centered(area, area.width, logo_size.height + 2);
        logo::draw(frame, app, theme, block, logo_size, now);
        let text = Rect {
            y: block.y + logo_size.height + 1,
            height: 1,
            ..block
        };
        frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), text);
        return;
    }
    // A home screen: the ember, a welcome, and a row of tiles for the
    // ways to start something.
    let tiles: [(&str, &str, &str); 4] = [
        ("/", "Search", "songs, artists"),
        ("l", "Library", "your playlists"),
        ("L", "Liked Songs", "songs you love"),
        ("d", "Devices", "pick a speaker"),
    ];
    const TILE_W: u16 = 26;
    const TILE_H: u16 = 5;
    let across: u16 = if area.width >= TILE_W * 4 + 6 {
        4
    } else if area.width >= TILE_W * 2 + 2 {
        2
    } else {
        1
    };
    let rows = 4u16.div_ceil(across);
    let tiles_h = if area.height >= 20 { rows * TILE_H } else { 0 };
    let text_h = 4;
    let logo_size = logo::size_for(area.height.saturating_sub(tiles_h + text_h + 3).min(18));
    let block_h = logo_size.height + 1 + text_h + tiles_h;
    let block = widgets::centered(area, area.width, block_h);
    logo::draw(frame, app, theme, block, logo_size, now);
    let mut y = block.y + logo_size.height + 1;

    let hello = match app.username.as_deref() {
        Some(name) => format!("Welcome back, {}", widgets::fit(name, 30)),
        None => "Welcome to Ember".to_owned(),
    };
    let text = vec![
        Line::styled(hello, widgets::bold().fg(theme.text.into())),
        Line::styled(
            "Nothing is playing yet. Pick something to start.",
            theme.fg(theme.subtle),
        ),
        Line::styled(
            "Paste a Spotify link anywhere to play it, or press space to resume.",
            theme.fg(theme.muted),
        ),
    ];
    frame.render_widget(
        Paragraph::new(text).alignment(Alignment::Center),
        Rect {
            y,
            height: 3.min(area.bottom().saturating_sub(y)),
            ..block
        },
    );
    y += text_h;
    if tiles_h == 0 {
        return;
    }
    let row_w = across * TILE_W + (across - 1) * 2;
    let x0 = area.x + area.width.saturating_sub(row_w) / 2;
    for (i, (key, name, blurb)) in tiles.iter().enumerate() {
        let (col, row) = (i as u16 % across, i as u16 / across);
        let tile = Rect::new(
            x0 + col * (TILE_W + 2),
            y + row * TILE_H,
            TILE_W,
            TILE_H - 1,
        )
        .intersection(area);
        if tile.height < 3 {
            continue;
        }
        // Each tile takes a step along the album palette.
        let tint = theme.accent.mix(theme.secondary, i as f32 / 3.0);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme.fg(tint.mix(theme.base(), 0.45)))
            .style(Style::new().bg(theme.base().mix(tint, 0.08).into()));
        let inner = block.inner(tile);
        frame.render_widget(block, tile);
        let lines = vec![
            Line::from(vec![
                Span::styled(
                    format!(" {key} "),
                    Style::new()
                        .fg(theme.base().into())
                        .bg(tint.into())
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(*name, widgets::bold().fg(theme.text.into())),
            ]),
            Line::styled(format!("     {blurb}"), theme.fg(theme.muted)),
        ];
        frame.render_widget(Paragraph::new(lines), widgets::inset(inner, 1, 0));
    }
}

/// The cover, centred and as large as fits (cells are about twice as tall
/// as they are wide). Returns the area it occupies.
pub(super) fn draw_cover(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) -> Rect {
    let height = area.height.min(area.width / 2).max(1);
    let size = Size::new(height * 2, height);
    let slot = widgets::centered(area, size.width, size.height);

    let room = Size::new(slot.width, slot.height);
    let shown = app.cover.as_ref().and_then(|c| c.shown(size, room, now));

    if app.cover.is_some() && app.covers_enabled {
        app.hits.cover = Some(size);
    }
    // Sixel and iTerm2 images can't be drawn over, so hide them under pop-ups.
    let hidden = app.overlay.is_some() && app.cover_blocks_overlays;
    match shown {
        Some(protocol) if !hidden => {
            let ps = protocol.size();
            let at = widgets::centered(slot, ps.width, ps.height);
            frame.render_widget(protocol, at);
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
    draw_details_aligned(frame, app, theme, area, now, Alignment::Left);
}

/// Rows of the song details: with the big title, or the plain one.
pub const DETAILS_TALL: u16 = 12;
pub const DETAILS: u16 = 9;
/// Columns and rows per letter of the big title.
const BIG_W: u16 = 4;
const BIG_H: u16 = 4;

/// Whether `title` can be drawn in big letters within `width` columns: only
/// for scripts the pixel font has (Arabic and the like stay crisp text).
fn big_title_fits(title: &str, width: u16) -> bool {
    let letters = title.chars().count() as u16;
    !title.is_empty()
        && letters * BIG_W <= width
        && title
            .chars()
            .all(|c| c.is_ascii_graphic() || c == ' ' || ('\u{a0}'..='\u{ff}').contains(&c))
}

/// How tall the details are for this song in `width` columns.
pub fn details_height(app: &App, width: u16, room: u16) -> u16 {
    let big = app
        .playback
        .track
        .as_ref()
        .is_some_and(|t| big_title_fits(&t.title, width));
    if big && room >= DETAILS_TALL {
        DETAILS_TALL
    } else {
        DETAILS
    }
}

/// The title in big pixel letters, lit from below: text-white at the top
/// easing into the accent.
fn draw_big_title(frame: &mut Frame, theme: &Theme, area: Rect, title: &str, align: Alignment) {
    use tui_big_text::{BigText, PixelSize};
    let width = title.chars().count() as u16 * BIG_W;
    let x = start_x(area, width, align);
    let at = Rect::new(x, area.y, width.min(area.width), BIG_H.min(area.height));
    let big = BigText::builder()
        .pixel_size(PixelSize::Quadrant)
        .style(Style::new().fg(theme.text.into()))
        .lines(vec![Line::from(title.to_owned())])
        .build();
    frame.render_widget(big, at);
    let buf = frame.buffer_mut();
    for y in at.top()..at.bottom() {
        let t = f32::from(y - at.y) / f32::from(BIG_H.max(2) - 1);
        // Text-white at the top, through the album's second tone, into
        // the accent at the bottom.
        let colour = if t < 0.5 {
            theme.text.mix(theme.secondary, t * 2.0 * 0.8)
        } else {
            theme
                .text
                .mix(theme.secondary, 0.8)
                .mix(theme.accent, (t - 0.5) * 2.0)
        };
        for x in at.left()..at.right() {
            buf[(x, y)].set_fg(colour.into());
        }
    }
}

/// The song, progress and controls, with the text rows aligned as asked.
pub(super) fn draw_details_aligned(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    align: Alignment,
) {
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
    let mut status = vec![
        Span::styled(format!("{glyph} "), theme.fg(colour)),
        Span::styled(widgets::spaced(label), theme.fg(colour)),
    ];
    let heart = match app.liked {
        Some(true) => Some(Span::styled("♥", theme.fg(theme.accent))),
        Some(false) => Some(Span::styled("♡", theme.fg(theme.muted))),
        None => None,
    };
    if let Some(heart) = heart
        && let Some(r) = widgets::row(area, 0)
    {
        status.push(Span::raw("   "));
        status.push(heart);
        let line = Line::from(status.clone());
        let x = start_x(r, line.width() as u16, align) + line.width() as u16 - 1;
        // A little wider than the glyph, so it's easy to hit.
        let hit = Rect::new(x.saturating_sub(1), r.y, 3, 1).intersection(r);
        app.hits.controls.push((hit, Control::Like));
    }
    if let Some(r) = widgets::row(area, 0) {
        frame.render_widget(Paragraph::new(Line::from(status)).alignment(align), r);
    }
    // The title: big when it fits and there's room, else bold text.
    let big = area.height >= DETAILS_TALL && big_title_fits(&track.title, area.width);
    let mut y = 1;
    if big {
        let at = Rect {
            y: area.y + 1,
            height: BIG_H,
            ..area
        };
        draw_big_title(frame, theme, at, &track.title, align);
        y += BIG_H;
    } else if let Some(r) = widgets::row(area, y) {
        frame.render_widget(
            Paragraph::new(Line::styled(
                widgets::fit(&track.title, width),
                widgets::bold().fg(theme.text.into()),
            ))
            .alignment(align),
            r,
        );
        y += 1;
    }
    // "Artist · Album" on one line under a big title; two lines otherwise.
    let artist = track.artist_line();
    let album = track.album.clone().unwrap_or_default();
    let rows: Vec<Line> = if big {
        let mut spans = vec![Span::styled(
            widgets::fit(&artist, width * 3 / 5),
            widgets::bold().fg(theme.subtle.into()),
        )];
        if !album.is_empty() {
            spans.push(Span::styled("  ·  ", theme.fg(theme.border)));
            spans.push(Span::styled(
                widgets::fit(&album, width * 2 / 5),
                theme.fg(theme.muted),
            ));
        }
        vec![Line::from(spans)]
    } else {
        vec![
            Line::styled(widgets::fit(&artist, width), theme.fg(theme.subtle)),
            Line::styled(widgets::fit(&album, width), theme.fg(theme.muted)),
        ]
    };
    for line in rows {
        if let Some(r) = widgets::row(area, y) {
            frame.render_widget(Paragraph::new(line).alignment(align), r);
        }
        y += 1;
    }
    let y = if big { y + 1 } else { 5 };
    if let Some(r) = widgets::row(area, y) {
        draw_progress(frame, app, theme, r, now);
    }
    if let Some(r) = widgets::row(area, y + 2) {
        draw_controls(frame, app, theme, r);
    }
    if let Some(r) = widgets::row(area, y + 3) {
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
    let elapsed_colour = if app.scrubbing.is_some() {
        theme.accent
    } else {
        theme.subtle
    };
    frame.render_widget(
        Paragraph::new(Span::styled(elapsed, theme.fg(elapsed_colour))).alignment(Alignment::Right),
        left,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(total, theme.fg(theme.muted))),
        right,
    );

    app.hits.progress = Some(bar);
    let width = bar.width as usize;
    let progress = app.playback.shown_progress(now).clamp(0.0, 1.0);
    // Two steps per cell (full and half blocks) for smooth motion.
    let steps = (progress * (width.saturating_sub(1) * 2) as f64).round() as usize;
    let knob = steps / 2;
    let half = steps % 2 == 1;
    // From the album's second tone to the accent at the knob.
    let dim = theme.secondary.mix(theme.base(), 0.25);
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

/// Where a line of `width` columns starts in `area` with `align`.
fn start_x(area: Rect, width: u16, align: Alignment) -> u16 {
    let width = width.min(area.width);
    match align {
        Alignment::Left => area.x,
        Alignment::Center => area.x + (area.width - width) / 2,
        Alignment::Right => area.right() - width,
    }
}

/// Draw `parts` centred in `area`, recording where the clickable ones went.
fn draw_buttons(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    parts: Vec<(Span<'static>, Option<Control>)>,
) {
    let width: usize = parts.iter().map(|(s, _)| s.width()).sum();
    let mut x = start_x(area, width as u16, Alignment::Center);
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
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), area);
}

fn draw_controls(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    // Buttons are chips: a soft pill for each, lit in the album's colours
    // when on, and the play button solid in the accent.
    let chip_bg = theme.base().mix(theme.text, 0.07);
    let chip = |active: bool| {
        if active {
            Style::new()
                .fg(theme.accent.into())
                .bg(theme.base().mix(theme.accent, 0.22).into())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(theme.subtle.into()).bg(chip_bg.into())
        }
    };
    let play = match app.playback.status {
        PlayStatus::Playing => "  ❚❚  ",
        _ => "  ▶   ",
    };
    let repeat = match app.playback.repeat {
        Repeat::Off => " ↻ repeat ",
        Repeat::Context => " ↻ all ",
        Repeat::Track => " ↻ one ",
    };
    let wide = area.width >= 46;
    let shuffle = if wide { " ⇄ shuffle " } else { " ⇄ " };
    let repeat = if wide { repeat } else { " ↻ " };
    let button = Style::new()
        .fg(theme.base().into())
        .bg(theme.accent.into())
        .add_modifier(Modifier::BOLD);
    let skip = Style::new().fg(theme.text.into()).bg(chip_bg.into());
    let gap = |n: usize| (Span::raw(" ".repeat(n)), None);
    let parts = vec![
        (
            Span::styled(shuffle, chip(app.playback.shuffle)),
            Some(Control::Shuffle),
        ),
        gap(if wide { 3 } else { 1 }),
        (Span::styled(" ◀◀ ", skip), Some(Control::Previous)),
        gap(1),
        (Span::styled(play, button), Some(Control::PlayPause)),
        gap(1),
        (Span::styled(" ▶▶ ", skip), Some(Control::Next)),
        gap(if wide { 3 } else { 1 }),
        (
            Span::styled(repeat, chip(app.playback.repeat != Repeat::Off)),
            Some(Control::Repeat),
        ),
    ];
    draw_buttons(frame, app, area, parts);
}

fn draw_volume(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    let volume = app.playback.volume;
    let filled = ((usize::from(volume) + 5) / 10).min(10);
    let parts = vec![
        (Span::styled("vol ", theme.fg(theme.muted)), None),
        (
            Span::styled(
                "▰".repeat(filled),
                theme.fg(theme.secondary.mix(theme.accent, 0.5)),
            ),
            Some(Control::Volume),
        ),
        (
            Span::styled("▱".repeat(10 - filled), theme.fg(theme.border)),
            Some(Control::Volume),
        ),
        (
            Span::styled(format!(" {volume:>3}%"), theme.fg(theme.subtle)),
            None,
        ),
    ];
    draw_buttons(frame, app, area, parts);
    // The two halves of the bar click as one.
    let bar: Vec<Rect> = app
        .hits
        .controls
        .iter()
        .filter(|(_, c)| *c == Control::Volume)
        .map(|(r, _)| *r)
        .collect();
    if let Some(first) = bar.first() {
        let whole = bar.iter().fold(*first, |a, r| a.union(*r));
        app.hits.controls.retain(|(_, c)| *c != Control::Volume);
        app.hits.controls.push((whole, Control::Volume));
    }
}

// ---- lyrics and queue ---------------------------------------------------

pub(super) fn draw_panel(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) {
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
        Panel::Lyrics => draw_lyrics(frame, app, theme, body, now, None),
        Panel::Queue => draw_queue(frame, app, theme, body, now),
    }
    // Switching between lyrics and the queue fades the new one in.
    if let Some(t) = app.panel_fade_level(now) {
        super::fade_in(frame, theme, body, t);
    }
}

/// The lyrics in `area`. `gap` is the rows from one line to the next
/// (`None`: 2 when there's room, else 1).
fn draw_lyrics(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    gap: Option<usize>,
) {
    // Follow the sung line first: the glide below needs to know it.
    if let Lyrics::Synced(text) = &app.lyrics {
        let position = app.playback.position(now).saturating_add(LYRIC_LEAD_MS);
        let line = Lyrics::current_line(text, position);
        app.lyric_cursor.follow(line, now);
    }
    let app = &*app;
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
            let cursor = app.lyric_cursor;
            let current = cursor.current;
            let t = ease(cursor.progress(now));
            let height = area.height as usize;
            // A blank row between lines when there's room: easier to read.
            let gap = gap.unwrap_or(if height >= 16 { 2 } else { 1 });
            let focus_row = (height * 2 / 5 / gap * gap) as f32;
            // The lines glide up into place rather than jumping: the scroll
            // position (in rows) eases from the last line to this one.
            let to = current.unwrap_or(0) as f32 * gap as f32;
            let from = cursor.previous.map_or(to, |p| p as f32 * gap as f32);
            let scroll = (from + (to - from) * t).round() as isize - focus_row as isize;
            let highlight = theme.accent.mix(theme.text, 0.25);
            // How faded a line is, 0 (bright) to 1 (gone), for the line sung.
            let fade_for = |index: usize, sung: Option<usize>| -> f32 {
                match sung {
                    Some(c) if c == index => 0.0,
                    _ => {
                        let distance = sung.map_or(index + 1, |c| c.abs_diff(index));
                        let past = sung.is_some_and(|c| index < c);
                        (0.12 + distance as f32 * 0.09 + if past { 0.12 } else { 0.0 }).min(0.62)
                    }
                }
            };
            let colour_for = |fade: f32| -> Rgb {
                if fade <= 0.0 {
                    highlight
                } else {
                    // The album's second tone colours the lines around.
                    theme.text.mix(theme.secondary, 0.3).mix(theme.base(), fade)
                }
            };
            (0..height as isize)
                .map(|row| {
                    let virtual_row = scroll + row;
                    if virtual_row < 0 || !(virtual_row as usize).is_multiple_of(gap) {
                        return Line::default();
                    }
                    let index = virtual_row as usize / gap;
                    if index >= text.len() {
                        return Line::default();
                    }
                    let words = widgets::fit(&text[index].1, width);
                    // Colours cross-fade from the last line's look to this one's.
                    let before = colour_for(fade_for(index, cursor.previous.or(current)));
                    let after = colour_for(fade_for(index, current));
                    let colour = if t < 1.0 { before.mix(after, t) } else { after };
                    let mut style = Style::new().fg(colour.into());
                    if current == Some(index) && t > 0.5 {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    Line::styled(words, style)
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

/// A small window (a tmux pane, a corner of the screen): the song, the
/// progress bar and the play state, nothing else.
pub fn draw_compact(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let Some(track) = app.playback.track.clone() else {
        return;
    };
    let area = widgets::inset(area, 1, 0);
    let rows = area.height.min(4);
    let area = widgets::centered(area, area.width, rows);
    let glyph = match app.playback.status {
        PlayStatus::Playing => "▶",
        PlayStatus::Paused => "❚❚",
        PlayStatus::Loading => widgets::spinner(now.duration_since(app.started).as_millis()),
        PlayStatus::Idle => "■",
    };
    let heart = match app.liked {
        Some(true) => " ♥",
        _ => "",
    };
    let width = area.width as usize;
    let title_room = width.saturating_sub(4 + heart.len());
    let title = widgets::fit(&track.title, title_room);
    let used = unicode_width::UnicodeWidthStr::width(title.as_str()) + 3 + heart.len();
    let artist_room = width.saturating_sub(used + 3);
    let mut spans = vec![
        Span::styled(format!("{glyph} "), theme.fg(theme.accent)),
        Span::styled(title, widgets::bold().fg(theme.text.into())),
        Span::styled(heart, theme.fg(theme.accent)),
    ];
    if artist_room > 4 {
        spans.push(Span::styled(
            format!("  {}", widgets::fit(&track.artist_line(), artist_room)),
            theme.fg(theme.subtle),
        ));
    }
    let mut row = 0;
    if let Some(r) = widgets::row(area, row) {
        frame.render_widget(Paragraph::new(Line::from(spans)), r);
        row += 1;
    }
    if rows >= 3 {
        row += 1;
    }
    if let Some(r) = widgets::row(area, row) {
        draw_progress(frame, app, theme, r, now);
    }
}

// ---- Focus ---------------------------------------------------------------

/// Focus: the song on one line at the top, big and roomy lyrics in the
/// middle, the progress bar and buttons along the bottom.
fn draw_focus(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let Some(track) = app.playback.track.clone() else {
        return;
    };
    let [top, _, middle, bar, _, controls] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    // "▶ Title · Artist  ♥", centred.
    let glyph = match app.playback.status {
        PlayStatus::Playing => "▶",
        PlayStatus::Paused => "❚❚",
        PlayStatus::Loading => widgets::spinner(now.duration_since(app.started).as_millis()),
        PlayStatus::Idle => "■",
    };
    let room = top.width.saturating_sub(10) as usize;
    let title = widgets::fit(&track.title, room * 3 / 5);
    let artist = widgets::fit(&track.artist_line(), room * 2 / 5);
    let mut parts = vec![
        (
            Span::styled(format!("{glyph}  "), theme.fg(theme.accent)),
            None,
        ),
        (
            Span::styled(title, widgets::bold().fg(theme.text.into())),
            None,
        ),
        (Span::styled("  ·  ", theme.fg(theme.border)), None),
        (Span::styled(artist, theme.fg(theme.subtle)), None),
    ];
    if let Some(liked) = app.liked {
        parts.push((Span::raw("   "), None));
        parts.push((
            Span::styled(
                if liked { "♥" } else { "♡" },
                theme.fg(if liked { theme.accent } else { theme.muted }),
            ),
            Some(Control::Like),
        ));
    }
    draw_buttons(frame, app, top, parts);

    // The words, with three rows between lines; without synced lyrics the
    // song's name sits in the middle instead.
    let lyrics_area = widgets::centered(middle, 90, middle.height);
    match app.lyrics {
        Lyrics::Synced(_) | Lyrics::Plain(_) | Lyrics::Loading => {
            let gap = if middle.height >= 18 { 3 } else { 2 };
            draw_lyrics(frame, app, theme, lyrics_area, now, Some(gap));
        }
        _ => {
            let rows = [
                Line::styled(
                    widgets::spaced(&widgets::fit(&track.title, 40)),
                    widgets::bold().fg(theme.text.into()),
                ),
                Line::default(),
                Line::styled(
                    widgets::fit(&track.artist_line(), 60),
                    theme.fg(theme.subtle),
                ),
            ];
            let at = widgets::centered(middle, middle.width, 3);
            frame.render_widget(
                Paragraph::new(rows.to_vec()).alignment(Alignment::Center),
                at,
            );
        }
    }

    let bar = widgets::centered(bar, 100.min(bar.width), 1);
    draw_progress(frame, app, theme, bar, now);
    draw_controls(frame, app, theme, controls);
}

// ---- Cassette ------------------------------------------------------------

/// Cassette: the lyrics on the left, the tape and the song on the right.
fn draw_cassette_wide(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let [left, _, right] = Layout::horizontal([
        Constraint::Min(20),
        Constraint::Length(3),
        Constraint::Percentage(50),
    ])
    .areas(area);
    let [tape, _, details] = Layout::vertical([
        Constraint::Min(8),
        Constraint::Length(1),
        Constraint::Length(if right.height >= 30 {
            details_height(app, right.width, DETAILS_TALL)
        } else {
            DETAILS
        }),
    ])
    .areas(right);
    let shell = draw_cassette(frame, app, theme, tape, now);
    let width = shell.width.max(48).min(right.width);
    draw_details_aligned(
        frame,
        app,
        theme,
        Rect {
            x: right.x + (right.width - width) / 2,
            width,
            ..details
        },
        now,
        Alignment::Center,
    );
    draw_panel(frame, app, theme, left, now);
}

/// A cassette, as large as fits in `area`: the album on its label, and
/// two reels in the window that wind the tape across as the song plays.
/// The reel with less tape on it turns faster, as on a real deck.
fn draw_cassette(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) -> Rect {
    use ratatui::{
        symbols::Marker,
        widgets::canvas::{Canvas, Circle, Line as CanvasLine},
    };
    // A real cassette is about 1.6 times as wide as it is tall; cells are
    // about twice as tall as wide.
    let width = area.width.min(area.height * 32 / 10).min(72);
    let height = (width * 10 / 32).max(12).min(area.height);
    let shell = widgets::centered(area, width, height);
    if shell.width < 36 || shell.height < 12 {
        return draw_cover(frame, app, theme, area, now);
    }
    let Some(track) = app.playback.track.clone() else {
        return shell;
    };

    let base = theme.base();
    let body = base.mix(theme.accent, 0.16).mix(Rgb(255, 255, 255), 0.04);
    let paper = Rgb(238, 230, 212).mix(theme.accent, 0.08);
    let ink = Rgb(40, 36, 32);
    let window_bg = base.mix(Rgb(0, 0, 0), 0.35);
    let tape = Rgb(132, 88, 54).mix(theme.accent, 0.12);

    // The shell, with a screw in each corner.
    frame.render_widget(
        Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(theme.fg(theme.accent.mix(body, 0.35)))
            .style(Style::new().bg(body.into())),
        shell,
    );
    let screw = Style::new().fg(theme.muted.into()).bg(body.into());
    let buf = frame.buffer_mut();
    for (x, y) in [
        (shell.x + 1, shell.y + 1),
        (shell.right() - 2, shell.y + 1),
        (shell.x + 1, shell.bottom() - 2),
        (shell.right() - 2, shell.bottom() - 2),
    ] {
        buf[(x, y)].set_symbol("⊕").set_style(screw);
    }

    // The label: a coloured stripe, side A and the song.
    let label = Rect {
        x: shell.x + 3,
        y: shell.y + 1,
        width: shell.width - 6,
        height: shell.height * 7 / 10,
    };
    frame.render_widget(Block::new().style(Style::new().bg(paper.into())), label);
    let stripe = Rect { height: 1, ..label };
    frame.render_widget(
        Block::new().style(Style::new().bg(theme.accent.into())),
        Rect {
            y: label.y + 2,
            ..stripe
        },
    );
    let text_x = label.x + 2;
    let text_width = label.width.saturating_sub(4);
    let line = Line::from(vec![
        Span::styled(
            " A ",
            Style::new()
                .fg(paper.into())
                .bg(ink.into())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {}", widgets::fit(&track.title, text_width as usize - 6)),
            Style::new().fg(ink.into()).add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(line),
        Rect::new(text_x, label.y, text_width, 1),
    );
    frame.render_widget(
        Paragraph::new(Line::styled(
            widgets::fit(&track.artist_line(), text_width as usize),
            Style::new().fg(ink.mix(paper, 0.35).into()),
        )),
        Rect::new(text_x, label.y + 1, text_width, 1),
    );
    let duration = format!(
        "{}  ·  Dolby NR  ·  C{}",
        format_time(track.duration_ms),
        (track.duration_ms / 60_000 * 2).clamp(46, 120)
    );
    frame.render_widget(
        Paragraph::new(Line::styled(duration, Style::new().fg(paper.into())))
            .alignment(Alignment::Right),
        Rect::new(text_x, label.y + 2, text_width, 1),
    );

    // The window with the reels.
    let window = Rect {
        x: label.x + label.width / 6,
        y: label.y + 4,
        width: label.width - label.width / 3,
        height: label.height.saturating_sub(5).max(3),
    };
    let progress = app.playback.progress(now) as f32;
    // The reels coast to a stop on pause instead of halting dead.
    let seconds = app.spin.turn(now) as f32 / 1000.0;
    let (w, h) = (
        f64::from(window.width) * 2.0,
        f64::from(window.height) * 4.0,
    );
    let hub = (h * 0.16).max(2.0);
    let full = (h * 0.46).min(w * 0.22);
    // Tape is wound by area, so the radius follows the square root.
    let radius = |share: f32| {
        let inner = hub * 1.25;
        (inner * inner + (full * full - inner * inner) * f64::from(share.clamp(0.0, 1.0))).sqrt()
    };
    let left_r = radius(1.0 - progress);
    let right_r = radius(progress);
    let centres = [(w * 0.27, h * 0.5), (w * 0.73, h * 0.5)];
    // Linear tape speed is constant, so a reel turns at speed / radius.
    let turn = |r: f64| -(f64::from(seconds) * 9.0 / r.max(1.0));
    let spin = [turn(left_r), turn(right_r)];
    let canvas = Canvas::default()
        .marker(Marker::Braille)
        .background_color(window_bg.into())
        .x_bounds([0.0, w])
        .y_bounds([0.0, h])
        .paint(move |ctx| {
            for (i, &(cx, cy)) in centres.iter().enumerate() {
                let r = if i == 0 { left_r } else { right_r };
                // The wound tape: rings, dense enough to read as one pack.
                let mut ring = hub * 1.25;
                while ring <= r {
                    ctx.draw(&Circle {
                        x: cx,
                        y: cy,
                        radius: ring,
                        color: tape.into(),
                    });
                    ring += 0.7;
                }
                ctx.draw(&Circle {
                    x: cx,
                    y: cy,
                    radius: hub,
                    color: Rgb(235, 235, 235).into(),
                });
                // Six teeth on the hub, turning.
                for k in 0..6 {
                    let a = spin[i] + f64::from(k) * std::f64::consts::TAU / 6.0;
                    ctx.draw(&CanvasLine {
                        x1: cx + a.cos() * hub * 0.35,
                        y1: cy + a.sin() * hub * 0.35,
                        x2: cx + a.cos() * hub,
                        y2: cy + a.sin() * hub,
                        color: Rgb(235, 235, 235).into(),
                    });
                }
            }
            // The tape running under both reels.
            ctx.draw(&CanvasLine {
                x1: centres[0].0,
                y1: centres[0].1 - left_r,
                x2: centres[1].0,
                y2: centres[1].1 - right_r,
                color: tape.mix(Rgb(255, 255, 255), 0.15).into(),
            });
        });
    frame.render_widget(canvas, window);

    // The bottom edge: the head opening and its guide holes.
    let bottom = shell.bottom() - 2;
    let opening = widgets::centered(
        Rect::new(shell.x, bottom, shell.width, 1),
        (shell.width / 2).max(20),
        1,
    );
    let holes = Line::from(Span::styled(
        "╱   ○     ●     ●     ○   ╲",
        Style::new().fg(theme.muted.into()).bg(body.into()),
    ));
    frame.render_widget(Paragraph::new(holes).alignment(Alignment::Center), opening);
    shell
}
