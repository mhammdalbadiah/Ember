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

use unicode_width::UnicodeWidthStr;

use super::{
    lyrics, scene,
    valley::{self, Sky},
    widgets,
};
use crate::{
    engine::{Repeat, TrackInfo},
    tui::{
        app::{App, ArtKey, ArtKind, Control, Panel},
        art,
        cipher::Settle,
        color::Rgb,
        headline,
        look::Look,
        lyrics::Lyrics,
        media::Picture,
        playback::{PlayStatus, format_time},
        spectrum,
        theme::{self, Theme},
        video, world,
    },
};

/// Side-by-side layout from this width.
pub(super) const WIDE: u16 = 96;
/// Columns of Flow's neighbouring covers that peek out.
const PEEK: u16 = 7;

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 1);
    if app.playback.track.is_none() {
        valley::draw_home(frame, app, theme, area, now);
        return;
    }
    let look = app.look;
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
            Look::Glass => {
                let glass = theme.bg.is_some();
                draw_glass_wide(frame, app, theme, area, now, glass);
            }
            Look::Cassette => draw_cassette_wide(frame, app, theme, area, now),
            Look::Aurora => draw_glass_wide(frame, app, theme, area, now, false),
            Look::Horizon => super::horizon::draw_wide(frame, app, theme, now),
            Look::Valley => valley::draw_wide(frame, app, theme, area, now),
            Look::Focus => {}
        }
    } else {
        draw_small(frame, app, theme, area, now);
    }
}

/// The cover beside the details and the panel underneath, for windows
/// without room for a theme's own layout.
pub(super) fn draw_small(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) {
    let look = app.look;
    let glass = look == Look::Glass && theme.bg.is_some();
    {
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
    let title_width = title_width(app);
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
    // The last row is the frame's.
    let covers = Rect {
        height: covers.height - 1,
        ..covers
    };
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
    let width = slot.width.max(48).max(title_width(app)).min(right.width);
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
    let title_width = title_width(app);
    let row = widgets::centered(top, stage * 2 + 4 + title_width.max(52), stage);
    let [cover, _, details] = Layout::horizontal([
        Constraint::Length(stage * 2),
        Constraint::Length(4),
        Constraint::Min(20),
    ])
    .areas(row);
    let slot = draw_cover(frame, app, theme, cover, now);
    widgets::outline(frame, slot, theme.text);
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
    if !frosted {
        widgets::outline(frame, slot, theme.text);
    }
    let width = slot.width.max(48).max(title_width(app)).min(left.width);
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
    let still = |at, moon, quiet| valley::Place {
        at,
        moon,
        quiet,
        horizon: world::HORIZON,
    };
    if app.playback.track.is_none() {
        valley::backdrop(frame, app, theme, area, now);
        return;
    }
    match app.look {
        Look::Wave => {
            // Light from below, where the bars are.
            let sky = |fx: f32, fy: f32| {
                let across = (fx - 0.5).abs() * 2.0;
                let glow = fy.powf(1.6) * (1.0 - 0.45 * across);
                base.mix(theme.accent, 0.06 + 0.55 * glow)
            };
            let place = still(61.0, valley::NO_MOON, 0.42);
            valley::still(
                frame,
                theme,
                area,
                place,
                Some(Sky {
                    at: &sky,
                    key: Some(0),
                }),
            );
        }
        Look::Glass => {
            let Some(cover) = &app.cover else { return };
            let accent = cover.cover.accent.unwrap_or(theme::DEFAULT_ACCENT);
            let t = ease(app.change_progress(now));
            let from = app.backdrop_from.as_ref().filter(|_| t < 1.0);
            // The valley under the cover's own colours.
            let sky = |fx: f32, fy: f32| {
                let mut c = cover.cover.backdrop.at(fx, fy);
                if let Some(from) = from {
                    c = from.backdrop.at(fx, fy).mix(c, t);
                }
                theme::glass_tint(c, accent).mix(accent, 0.12)
            };
            let key = from.is_none().then(|| hash(&cover.url));
            let place = still(150.0, valley::NO_MOON, 0.2);
            valley::still(frame, theme, area, place, Some(Sky { at: &sky, key }));
        }
        Look::Aurora => {
            let Some(cover) = &app.cover else { return };
            // The album's colours: its accent and two from the cover itself,
            // lifted so they glow.
            let accent = cover.cover.accent.unwrap_or(theme::DEFAULT_ACCENT);
            let lift = |c: Rgb| {
                let (h, s, l) = c.to_hsl();
                Rgb::from_hsl(h, s.max(0.6), l.clamp(0.5, 0.64))
            };
            let palette = [
                accent,
                lift(cover.cover.backdrop.at(0.2, 0.3)),
                lift(cover.cover.backdrop.at(0.8, 0.7)),
            ];
            // On the song's clock: it drifts while playing and holds still
            // when paused.
            let t = app.playback.position(now) as f32 / 1000.0;
            let fade = app.change_progress(now).max(0.35);
            let sky = |fx: f32, fy: f32| {
                let mut c = base;
                for (i, colour) in palette.iter().enumerate() {
                    c = c.mix(*colour, art::aurora(fx, fy, t, i) * fade * 0.95);
                }
                c
            };
            // Low land, so the sky has the room.
            let place = valley::Place {
                horizon: -0.5,
                ..still(24.0, valley::NO_MOON, 0.1)
            };
            valley::still(
                frame,
                theme,
                area,
                place,
                Some(Sky {
                    at: &sky,
                    key: None,
                }),
            );
        }
        // The words float over a quiet night.
        Look::Focus => valley::still(frame, theme, area, still(95.0, (0.74, 0.5), 0.62), None),
        Look::Horizon => super::horizon::backdrop(frame, app, theme, area, base, now),
        Look::Valley => valley::backdrop(frame, app, theme, area, now),
        // The moon rises behind the cover.
        Look::Flow => valley::still(frame, theme, area, still(200.0, (0.0, 0.62), 0.45), None),
        // Here the record is the moon.
        Look::Vinyl => valley::still(
            frame,
            theme,
            area,
            still(120.0, valley::NO_MOON, 0.45),
            None,
        ),
        Look::Cassette => {
            valley::still(frame, theme, area, still(40.0, valley::NO_MOON, 0.45), None)
        }
    }
}

/// A number for a piece of text, the same every time.
fn hash(text: &str) -> u64 {
    text.bytes()
        .fold(7, |h, b| h.wrapping_mul(31) ^ u64::from(b))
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
            // Frosted glass: the picture behind loses its characters.
            cell.set_symbol(" ").set_bg(theme::frosted(behind).into());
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

pub(super) fn ease(t: f32) -> f32 {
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
    let seed = app.playback.track.as_ref().map_or(0, |t| hash(&t.uri));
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
            let cell = &mut buf[(x, y)];
            if filled < 8 {
                cell.set_symbol(EIGHTHS[usize::from(filled)])
                    .set_fg(colour.into());
            } else {
                // Full cells are characters too, denser towards the top.
                cell.set_symbol(world::character(0.45 + up * 0.5))
                    .set_fg(theme.base().mix(colour, 0.25).into())
                    .set_bg(colour.into());
            }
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
    let slot = draw_cover(frame, app, theme, slot, now);
    widgets::outline(frame, slot, theme.text);
    slot
}

/// Vinyl: the cover as the label of a record that turns with the song.
/// Shows the plain cover until the record is ready.
fn draw_vinyl(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) -> Rect {
    let height = area.height.min(area.width / 2).max(1);
    let size = Size::new(height * 2, height);
    let slot = widgets::centered(area, size.width, size.height);
    // The record's picture has the plain background in its corners.
    let [_, body, _] = super::chrome(frame.area());
    scene::clearing(frame, app, body, slot, theme.base(), 7.0);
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

/// The shape a song's video gets in this theme.
fn video_size(app: &App, area: Rect) -> Size {
    let (w, h) = (u32::from(area.width), u32::from(area.height));
    // Flow's row of covers and Horizon's sun are built around a square.
    let square = matches!(app.look, Look::Flow | Look::Horizon);
    // Elsewhere it's a little taller than wide where there's room across,
    // and as slim as it was filmed (9 by 16) where there isn't. A cell is
    // twice as tall as wide.
    let widest = if square { h * 2 } else { h * 3 / 2 };
    let slimmest = if square { h * 2 } else { h * 9 / 8 };
    let (w, h) = if w >= slimmest {
        (w.min(widest), h)
    } else {
        (w, w * h / slimmest.max(1))
    };
    Size::new(w.max(1) as u16, h.max(1) as u16)
}

/// The song's video in the cover's place, if it has one and it's ready.
fn draw_video(frame: &mut Frame, app: &mut App, area: Rect, now: Instant) -> Option<Rect> {
    if area.height < 4 || !app.expects_video() {
        return None;
    }
    let size = video_size(app, area);
    app.hits.video = Some(size);
    let pictures = app.video_pictures(size)?;
    let index = video::frame_at(app.playback.position(now), pictures.len());
    let picture = pictures.get(index)?;
    let shown = picture.size();
    let slot = widgets::centered(area, shown.width, shown.height);
    frame.render_widget(picture, slot);
    Some(slot)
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
    if let Some(slot) = draw_video(frame, app, area, now) {
        return slot;
    }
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
/// Rows of the big title.
const BIG_H: u16 = headline::MIN_ROWS;

/// Whether `title` can be set in big type within `width` columns.
fn big_title_fits(title: &str, width: u16) -> bool {
    headline::width(title, BIG_H).is_some_and(|w| w <= width)
}

/// The columns this song's big title takes (0 if it can't be set).
pub(super) fn title_width(app: &App) -> u16 {
    let track = app.playback.track.as_ref();
    track
        .and_then(|t| headline::width(&t.title, BIG_H))
        .unwrap_or(0)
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

/// The title in big type.
fn draw_big_title(
    frame: &mut Frame,
    theme: &Theme,
    area: Rect,
    title: &str,
    settle: Settle,
    align: Alignment,
) {
    let width = headline::width(title, BIG_H).unwrap_or(0);
    let at = Rect {
        x: start_x(area, width, align),
        width: width.min(area.width),
        ..area
    };
    headline::draw_settling(frame, at, title, BIG_H, theme.base(), settle, |_, _| {
        theme.text
    });
}

/// The prompt line over the title: whether it plays, and the heart.
pub(super) fn draw_status(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) {
    draw_status_aligned(frame, app, theme, area, now, Alignment::Left);
}

fn draw_status_aligned(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    align: Alignment,
) {
    if area.height == 0 {
        return;
    }
    let label = match app.playback.status {
        PlayStatus::Playing => "now playing".to_owned(),
        PlayStatus::Paused => "paused".to_owned(),
        PlayStatus::Loading => {
            let spin = widgets::spinner(now.duration_since(app.started).as_millis());
            format!("{spin} loading")
        }
        PlayStatus::Idle => "stopped".to_owned(),
    };
    let mut parts = vec![
        (
            Span::styled(widgets::prompt(app), theme.fg(theme.sky)),
            None,
        ),
        (
            Span::styled(
                label,
                widgets::bold()
                    .fg(theme.text.into())
                    .add_modifier(Modifier::UNDERLINED),
            ),
            None,
        ),
    ];
    if let Some(liked) = app.liked {
        let (heart, colour) = if liked {
            ("  ♥ ", theme.accent)
        } else {
            ("  ♡ ", theme.subtle)
        };
        parts.push((Span::styled(heart, theme.fg(colour)), Some(Control::Like)));
    }
    draw_buttons(frame, app, area, parts, align);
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
    if let Some(r) = widgets::row(area, 0) {
        draw_status_aligned(frame, app, theme, r, now, align);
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
        draw_big_title(frame, theme, at, &track.title, app.title_settle(now), align);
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
            widgets::bold().fg(theme.text.into()),
        )];
        if !album.is_empty() {
            spans.push(Span::styled(
                format!("   {}", widgets::fit(&album, width * 2 / 5)),
                theme.fg(theme.sky),
            ));
        }
        vec![Line::from(spans)]
    } else {
        vec![
            Line::styled(widgets::fit(&artist, width), theme.fg(theme.text)),
            Line::styled(widgets::fit(&album, width), theme.fg(theme.sky)),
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
        draw_controls(frame, app, theme, r, Alignment::Center);
    }
    if let Some(r) = widgets::row(area, y + 3) {
        draw_volume(frame, app, theme, r);
    }
}

pub(super) fn draw_progress(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
) {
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

/// Draw `parts` in `area`, recording where the clickable ones went.
pub(super) fn draw_buttons(
    frame: &mut Frame,
    app: &mut App,
    area: Rect,
    parts: Vec<(Span<'static>, Option<Control>)>,
    align: Alignment,
) {
    let width: usize = parts.iter().map(|(s, _)| s.width()).sum();
    let mut x = start_x(area, width as u16, align);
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
    frame.render_widget(Paragraph::new(line).alignment(align), area);
}

pub(super) fn draw_controls(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    align: Alignment,
) {
    // Every button is a pill: dark ones to press, the album's colour when
    // switched on, and a white one to play.
    let wide = area.width >= 52;
    let playing = app.playback.status == PlayStatus::Playing;
    let repeat = match app.playback.repeat {
        _ if !wide => " ↻ ",
        Repeat::Off => " repeat ",
        Repeat::Context => " repeat all ",
        Repeat::Track => " repeat one ",
    };
    let toggle = |on: bool| {
        if on {
            (theme.ink, theme.accent)
        } else {
            (theme.text, theme.ink)
        }
    };
    let dark = (theme.text, theme.ink);
    let buttons = [
        (" ◀◀ ", dark, Control::Previous),
        (
            if playing { "  ❚❚  " } else { "  ▶  " },
            (theme.ink, theme.text),
            Control::PlayPause,
        ),
        (" ▶▶ ", dark, Control::Next),
        (
            if wide { " shuffle " } else { " ⇄ " },
            toggle(app.playback.shuffle),
            Control::Shuffle,
        ),
        (
            repeat,
            toggle(app.playback.repeat != Repeat::Off),
            Control::Repeat,
        ),
    ];
    let mut parts = Vec::new();
    for (label, (ink, paper), control) in buttons {
        if !parts.is_empty() {
            parts.push((Span::raw(" "), None));
        }
        let pill = widgets::pill(label, ink, paper);
        parts.extend(pill.into_iter().map(|s| (s, Some(control))));
    }
    draw_buttons(frame, app, area, parts, align);
}

pub(super) fn draw_volume(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect) {
    let volume = app.playback.volume;
    let filled = ((usize::from(volume) + 5) / 10).min(10);
    let parts = vec![
        (Span::styled("vol ", theme.fg(theme.sky)), None),
        (
            Span::styled("▰".repeat(filled), theme.fg(theme.text)),
            Some(Control::Volume),
        ),
        (
            Span::styled("▱".repeat(10 - filled), theme.fg(theme.border)),
            Some(Control::Volume),
        ),
        (
            Span::styled(format!(" {volume:>3}%"), theme.fg(theme.text)),
            None,
        ),
    ];
    draw_buttons(frame, app, area, parts, Alignment::Center);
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
    // With the navigation in the header, the whole panel is words.
    let body = if super::has_nav(frame.area()) {
        area
    } else {
        let [tabs, _, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(area);
        let mut parts = Vec::new();
        for (name, panel) in [(" lyrics ", Panel::Lyrics), (" up next ", Panel::Queue)] {
            let pill = if app.panel == panel {
                widgets::pill(name, theme.ink, theme.text)
            } else {
                widgets::pill(name, theme.text, theme.ink)
            };
            let control = Some(Control::Panel(panel));
            parts.extend(pill.into_iter().map(|s| (s, control)));
            parts.push((Span::raw(" "), None));
        }
        if app.panel == Panel::Lyrics && matches!(app.lyrics, Lyrics::Plain(_)) {
            parts.push((Span::styled(" not synced", theme.fg(theme.muted)), None));
        }
        draw_buttons(frame, app, tabs, parts, Alignment::Left);
        body
    };

    // Glass has its own quiet place for words, and Valley's is part of its
    // backdrop.
    if !matches!(app.look, Look::Glass | Look::Valley) {
        // Aurora's curtains are quiet already.
        let strength = if app.look == Look::Aurora { 0.45 } else { 1.0 };
        scene::quiet(frame, app, body, theme.base(), strength);
    }
    match app.panel {
        Panel::Lyrics if app.look == Look::Valley => lyrics::draw_set(frame, app, theme, body, now),
        Panel::Lyrics => lyrics::draw(frame, app, theme, body, now, None),
        Panel::Queue => draw_queue(frame, app, theme, body, now),
    }
    // Switching between lyrics and the queue fades the new one in.
    if let Some(t) = app.panel_fade_level(now) {
        super::fade_in(frame, theme, body, t);
    }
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
        Some(queue) => {
            // Ruled rows, like a table of contents, when there's room.
            let ruled = area.height >= 9;
            let per = if ruled { 2 } else { 1 };
            let rule = theme.fg(theme.text.mix(theme.base(), 0.72));
            let row = |(i, t): (usize, &TrackInfo)| {
                let number = format!("{:>2}  ", i + 1);
                let time = format!("  {}", format_time(t.duration_ms));
                let room = width.saturating_sub(number.len() + time.len());
                let title = widgets::fit(&t.title, room);
                let artist_room = room.saturating_sub(title.width() + 3);
                let artist = if artist_room > 4 {
                    format!("   {}", widgets::fit(&t.artist_line(), artist_room - 1))
                } else {
                    String::new()
                };
                let used = number.len() + title.width() + artist.width();
                let pad = " ".repeat(width.saturating_sub(used + time.len()));
                Line::from(vec![
                    Span::styled(number, theme.fg(theme.sky)),
                    Span::styled(title, widgets::bold().fg(theme.text.into())),
                    Span::styled(artist, theme.fg(theme.subtle)),
                    Span::raw(pad),
                    Span::styled(time, theme.fg(theme.text)),
                ])
            };
            let mut lines = Vec::new();
            for entry in queue.iter().take(area.height as usize / per).enumerate() {
                if ruled {
                    lines.push(Line::styled("─".repeat(width), rule));
                }
                lines.push(row(entry));
            }
            lines
        }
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
    draw_buttons(frame, app, top, parts, Alignment::Center);

    // The words, with three rows between lines; without synced lyrics the
    // song's name sits in the middle instead.
    let lyrics_area = widgets::centered(middle, 90, middle.height);
    match app.lyrics {
        Lyrics::Synced(_) | Lyrics::Plain(_) | Lyrics::Loading => {
            if lyrics::draw_big(frame, app, theme, middle, now, Alignment::Center) {
                // Set in big type.
            } else {
                let gap = if middle.height >= 18 { 3 } else { 2 };
                lyrics::draw(frame, app, theme, lyrics_area, now, Some(gap));
            }
        }
        _ => {
            let rows = [
                Line::styled(
                    widgets::fit(&track.title, 60),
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
    draw_controls(frame, app, theme, controls, Alignment::Center);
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
    let width = shell.width.max(48).max(title_width(app)).min(right.width);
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
    widgets::hush(frame, shell);
    widgets::outline(frame, shell, theme.text);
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
