//! "Your listening": the minutes of music in huge type, over a mountain
//! ridge whose height is how much was listened to each day.

use std::time::Instant;

use chrono::{Datelike, NaiveDate};
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr;

use super::{pages, player, scene, valley, widgets};
use crate::{
    history::{self, Range, Top},
    tui::{
        app::{App, Control, Listening},
        headline,
        theme::Theme,
        world,
    },
};

/// The ridge's share of the page.
fn ridge(area: Rect) -> Rect {
    let height = (area.height * 2 / 5).clamp(4, 18);
    Rect {
        y: area.bottom() - height,
        height,
        ..area
    }
}

/// The sky of the valley, kept calm: the land here is the chart.
pub fn backdrop(frame: &mut Frame, theme: &Theme, area: Rect, _page: &Listening) {
    let place = valley::Place {
        at: 140.0,
        moon: (0.78, 0.7),
        quiet: 0.6,
        horizon: -0.7,
    };
    valley::still(frame, theme, area, place, None);
}

pub fn draw(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    page: &Listening,
    now: Instant,
) {
    let stats = &page.stats;
    let with_ridge = area.height >= 22;
    if with_ridge {
        draw_ridge(frame, theme, ridge(area), &stats.days);
    }
    let words = Rect {
        height: if with_ridge {
            area.height - ridge(area).height
        } else {
            area.height
        },
        ..area
    };
    let mut y = words.y;
    let mut next = |rows: u16| {
        let at = Rect {
            y: y.min(words.bottom()),
            height: rows.min(words.bottom().saturating_sub(y)),
            ..words
        };
        y += rows;
        at
    };
    draw_ranges(frame, app, theme, next(1), page.range);
    // The headline: how long.
    let total = history::length(stats.total_ms);
    let most = if area.height >= 34 {
        7
    } else {
        headline::MIN_ROWS
    };
    let rows = headline::fit(&total, area.width * 2 / 3, most).filter(|_| area.height >= 18);
    match rows {
        Some(rows) => {
            let settle = app.page_settle(now);
            headline::draw_settling(
                frame,
                next(rows),
                &total,
                rows,
                theme.base(),
                settle,
                |_, _| theme.text,
            );
        }
        None => {
            let line = widgets::words(total, widgets::bold().fg(theme.text.into()));
            frame.render_widget(line, next(1));
        }
    }
    frame.render_widget(summary(theme, page, area.width), next(1));
    next(1);
    if stats.plays == 0 {
        let text = if !app.history_on {
            "Counting is switched off (history = false in config.toml)."
        } else {
            "Nothing here yet. Songs show up once you've listened to them for a while."
        };
        frame.render_widget(widgets::words(text, theme.fg(theme.subtle)), next(1));
        return;
    }
    // Songs and artists side by side.
    let two = area.width >= 90;
    let gap = 5;
    let column = if two {
        (area.width - gap) / 2
    } else {
        area.width
    };
    let rest = Rect {
        y,
        height: words.bottom().saturating_sub(y + 2 * u16::from(with_ridge)),
        ..words
    };
    if rest.height < 3 {
        return;
    }
    let left = Rect {
        width: column,
        ..rest
    };
    let selected = app.page_selected();
    draw_top(frame, app, theme, left, "Songs", &stats.songs, |app, i| {
        if app.overlay.is_none() && app.highlight.current == selected {
            app.highlight.weight(i, now)
        } else {
            f32::from(u8::from(selected == Some(i)))
        }
    });
    if two {
        let right = Rect {
            x: left.right() + gap,
            width: column,
            ..rest
        };
        draw_artists(frame, theme, right, &stats.artists);
    }
}

/// The stretches of time to pick from, as pills.
fn draw_ranges(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, current: Range) {
    let mut parts = vec![(
        Span::styled(widgets::prompt(app), theme.fg(theme.sky)),
        None,
    )];
    if area.width < 74 {
        parts.clear();
    }
    for range in Range::ALL {
        let (ink, paper) = if range == current {
            (theme.ink, theme.text)
        } else {
            (theme.text, theme.ink)
        };
        let label = format!(" {} ", range.name());
        let control = Some(Control::Range(range));
        parts.extend(
            widgets::pill(&label, ink, paper)
                .into_iter()
                .map(|s| (s, control)),
        );
        parts.push((Span::raw(" "), None));
    }
    player::draw_buttons(frame, app, area, parts, Alignment::Left);
}

/// "214 songs   38 artists   31% more than the week before   6 days in a row".
fn summary(theme: &Theme, page: &Listening, width: u16) -> Line<'static> {
    let s = &page.stats;
    let many = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    let mut parts = vec![
        many(s.plays as usize, "song"),
        many(s.artist_count, "artist"),
    ];
    if let Some(before) = s.before_ms.filter(|b| *b > 0) {
        let change = (s.total_ms as f64 / before as f64 - 1.0) * 100.0;
        let than = match page.range {
            Range::Week => "the 7 days before",
            Range::Month => "the 30 days before",
            _ => "the year before",
        };
        parts.push(match change.round() as i64 {
            0 => format!("the same as {than}"),
            c if c > 0 => format!("{c}% more than {than}"),
            c => format!("{}% less than {than}", -c),
        });
    }
    if s.streak > 1 {
        parts.push(format!("{} days in a row", s.streak));
    }
    if let Some(hour) = s.best_hour() {
        parts.push(format!("mostly around {hour}:00"));
    }
    let mut spans = Vec::new();
    let mut used = 0;
    for (i, part) in parts.into_iter().enumerate() {
        used += part.width() + 3;
        if used > usize::from(width) {
            break;
        }
        let style = if i == 0 {
            widgets::bold().fg(theme.text.into())
        } else {
            theme.fg(theme.sky)
        };
        let gap = if i == 0 { "" } else { "   " };
        spans.push(Span::styled(format!("{gap}{part}"), style));
    }
    Line::from(spans)
}

fn head(frame: &mut Frame, theme: &Theme, area: Rect, name: &str) -> Rect {
    let line = widgets::words(name.to_owned(), widgets::bold().fg(theme.text.into()));
    frame.render_widget(line, Rect { height: 1, ..area });
    let rule = Rect {
        y: area.y + 1,
        height: 1,
        ..area
    };
    scene::clear(frame, rule);
    frame.render_widget(widgets::hairline(theme, theme.base(), area.width), rule);
    Rect {
        y: area.y + 2,
        height: area.height - 2,
        ..area
    }
}

/// The songs, clickable, with the chosen one in white.
fn draw_top(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    name: &str,
    top: &[Top],
    chosen: impl Fn(&App, usize) -> f32,
) {
    let area = head(frame, theme, area, name);
    let shown = usize::from(area.height);
    let selected = app.page_selected().unwrap_or(0);
    let first = (selected + 1).saturating_sub(shown);
    for (n, song) in top.iter().skip(first).take(shown).enumerate() {
        let i = first + n;
        let at = Rect {
            y: area.y + n as u16,
            height: 1,
            ..area
        };
        let plays = if song.plays == 1 {
            "once".to_owned()
        } else {
            format!("{} times", song.plays)
        };
        let width = usize::from(area.width).saturating_sub(2);
        let room = width.saturating_sub(4 + plays.len() + 2);
        let title = widgets::fit(&song.name, room);
        let left = room.saturating_sub(title.width() + 2);
        let artist = if left > 4 && !song.detail.is_empty() {
            format!("  {}", widgets::fit(&song.detail, left))
        } else {
            String::new()
        };
        let pad = width.saturating_sub(4 + title.width() + artist.width() + plays.len());
        let line = Line::from(vec![
            Span::styled(format!("{:>2}  ", i + 1), theme.fg(theme.sky)),
            Span::styled(title, widgets::bold().fg(theme.text.into())),
            Span::styled(artist, theme.fg(theme.subtle)),
            Span::raw(" ".repeat(pad)),
            Span::styled(plays, theme.fg(theme.sky)),
        ]);
        let chosen = chosen(app, i);
        pages::draw_row(frame, app, theme, at, line, chosen, i);
    }
}

/// The artists, each with a bar for how long.
fn draw_artists(frame: &mut Frame, theme: &Theme, area: Rect, top: &[Top]) {
    let area = head(frame, theme, area, "Artists");
    let most = top.first().map_or(1, |t| t.ms).max(1);
    for (i, artist) in top.iter().take(usize::from(area.height)).enumerate() {
        let at = Rect {
            y: area.y + i as u16,
            height: 1,
            ..area
        };
        scene::clear(frame, at);
        let width = usize::from(area.width);
        let long = format!("{:>12}", history::length(artist.ms));
        let name_w = (width * 2 / 5).max(12);
        let name = widgets::fit(&artist.name, name_w.saturating_sub(2));
        let pad = name_w.saturating_sub(name.width());
        let room = width.saturating_sub(name_w + long.len() + 2);
        // Half cells, so close ones still differ.
        let halves = (artist.ms as f64 / most as f64 * (room * 2) as f64).round() as usize;
        let mut bar = "━".repeat(halves / 2);
        if !halves.is_multiple_of(2) {
            bar.push('╸');
        }
        let rest = room.saturating_sub(bar.chars().count());
        let line = Line::from(vec![
            Span::styled(name, widgets::bold().fg(theme.text.into())),
            Span::raw(" ".repeat(pad)),
            Span::styled(bar, theme.fg(theme.accent)),
            Span::raw(" ".repeat(rest)),
            Span::styled(long, theme.fg(theme.sky)),
        ]);
        frame.render_widget(line, at);
    }
}

/// How high the ridge is at each column, 0 to 1: smooth between days.
fn heights(days: &[(NaiveDate, u64)], columns: usize) -> Vec<f32> {
    if days.is_empty() {
        return vec![0.0; columns];
    }
    // Long stretches are drawn from sums of a few days, or the ridge would
    // be nothing but needles.
    let group = (days.len() * 3).div_ceil(columns.max(1)).max(1);
    let sums: Vec<f32> = days
        .chunks(group)
        .map(|d| d.iter().map(|(_, ms)| *ms).sum::<u64>() as f32 / d.len() as f32)
        .collect();
    let most = sums.iter().copied().fold(0.0, f32::max).max(1.0);
    (0..columns)
        .map(|x| {
            // Each day sits in the middle of its share of the width.
            let at = (x as f32 + 0.5) / columns as f32 * sums.len() as f32 - 0.5;
            // Past either end the ridge falls away.
            let day = |i: isize| {
                let inside = i.clamp(0, sums.len() as isize - 1);
                let slope = if inside == i { 1.0 } else { 0.45 };
                sums[inside as usize] * slope / most
            };
            let (from, t) = (at.floor(), at - at.floor());
            let t = t * t * (3.0 - 2.0 * t);
            day(from as isize) * (1.0 - t) + day(from as isize + 1) * t
        })
        .collect()
}

/// The days as a mountain ridge drawn in characters, brightest at its crest.
fn draw_ridge(frame: &mut Frame, theme: &Theme, area: Rect, days: &[(NaiveDate, u64)]) {
    let label = area.height >= 7;
    let ground = Rect {
        height: area.height - u16::from(label),
        ..area
    };
    let heights = heights(days, usize::from(area.width));
    let rows = f32::from(ground.height.saturating_sub(1));
    let buf = frame.buffer_mut();
    for (x, height) in heights.iter().enumerate() {
        // Rough like rock, but the same from frame to frame.
        let rough = ((x * 37 % 11) as f32 / 11.0 - 0.5) * 0.7 * height.min(0.4);
        let top = height * (rows - 1.0) + 0.6 + rough;
        for y in 0..ground.height {
            let up = f32::from(ground.height - 1 - y);
            let depth = top - up;
            if depth < 0.0 {
                continue;
            }
            let into = (depth / rows.max(1.0)).min(1.0);
            let grain = ((x * 13 + usize::from(y) * 29) % 17) as f32 / 17.0;
            let level = (0.86 - into * 0.75 + (grain - 0.5) * 0.22).clamp(0.08, 0.95);
            let ink = theme.accent.mix(theme.sky, (1.0 - depth).max(0.0) * 0.8);
            let ink = ink.mix(theme.base(), into * 0.72);
            let at = (ground.x + x as u16, ground.y + y);
            if let Some(cell) = buf.cell_mut(at) {
                cell.set_symbol(world::character(level)).set_fg(ink.into());
                if let Some(bg) = super::cell_rgb(cell.bg) {
                    let paper = bg.mix(theme.accent, 0.16 * (1.0 - into));
                    cell.set_bg(paper.into());
                }
            }
        }
    }
    draw_best(frame, theme, ground, days);
    if label {
        let at = Rect {
            y: area.bottom() - 1,
            height: 1,
            ..area
        };
        scene::clear(frame, at);
        draw_dates(frame, theme, at, days);
    }
}

/// The column in the middle of day `i`.
fn column(area: Rect, i: usize, days: usize) -> u16 {
    let share = (i as f32 + 0.5) / days.max(1) as f32;
    area.x + (share * f32::from(area.width)) as u16
}

/// Text centred on column `x`, kept inside `area`.
fn around(area: Rect, x: u16, y: u16, width: u16) -> Rect {
    let width = width.min(area.width);
    let from = x
        .saturating_sub(width / 2)
        .clamp(area.x, area.right() - width);
    Rect::new(from, y, width, 1)
}

/// The best day, named over its peak.
fn draw_best(frame: &mut Frame, theme: &Theme, area: Rect, days: &[(NaiveDate, u64)]) {
    let best = (0..days.len()).max_by_key(|i| days[*i].1);
    let Some((i, (day, ms))) = best.map(|i| (i, days[i])).filter(|(_, d)| d.1 > 0) else {
        return;
    };
    if days.len() < 2 || area.y < 2 {
        return;
    }
    let text = format!(" {} · {} ", history::day_name(day), history::length(ms));
    let width = text.width() as u16 + 2;
    let at = around(area, column(area, i, days.len()), area.y - 1, width);
    frame.render_widget(Line::from(widgets::pill(&text, theme.ink, theme.text)), at);
}

/// Days of the week under a short ridge, dates or months under a long one.
fn draw_dates(frame: &mut Frame, theme: &Theme, area: Rect, days: &[(NaiveDate, u64)]) {
    // As many as fit without running into each other.
    let room = usize::from(area.width / 9).max(1);
    let step = days.len().div_ceil(room).max(1);
    for (i, (day, _)) in days.iter().enumerate() {
        // Counted back from today, which always has its name.
        if !(days.len() - 1 - i).is_multiple_of(step) {
            continue;
        }
        let text = if i + 1 == days.len() {
            "today".to_owned()
        } else if days.len() <= 7 {
            day.weekday().to_string()
        } else {
            history::day_name(*day)[4..].to_owned()
        };
        let at = around(
            area,
            column(area, i, days.len()),
            area.y,
            text.width() as u16,
        );
        frame.render_widget(widgets::words(text, theme.fg(theme.sky)), at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ridge_peaks_on_the_best_day() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let days = [(day, 10), (day, 100), (day, 0), (day, 50)];
        let heights = heights(&days, 40);
        let peak = (0..40)
            .max_by(|a, b| heights[*a].total_cmp(&heights[*b]))
            .unwrap();
        assert!((10..20).contains(&peak), "{peak}");
        assert!(heights.iter().all(|h| (0.0..=1.0).contains(h)));
        assert_eq!(super::heights(&[], 5).len(), 5);
        assert_eq!(super::heights(&days, 0).len(), 0);
    }
}
