//! The lyrics: a list that follows the song, and the line being sung in
//! huge type. Lines still to come are characters of the landscape; their
//! letters shuffle and settle into words before their turn.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::widgets;
use crate::tui::{
    app::{App, Control, LYRIC_LEAD_MS},
    bidi,
    cipher::Settle,
    color::Rgb,
    headline,
    look::Look,
    lyrics::{BREAK_ENDS_MS, Lyrics, SETTLE_MS},
    theme::Theme,
};

/// Letters change this often while they shuffle, and in lines further off.
const TICK_MS: u32 = 60;
const SLOW_TICK_MS: u32 = 1_000;
/// Lines after the one being sung that can be read; later ones are still
/// characters.
const AHEAD: usize = 2;
/// The biggest type for lyrics that share the screen with the cover.
const BESIDE_COVER: u16 = 6;
/// The line being sung wraps into at most this many rows of type.
const WRAPS: usize = 3;

type Timed = [(u32, String)];

/// Where the song is, a touch early so words light up as they're heard.
fn position(app: &App, now: Instant) -> u32 {
    app.playback.position(now).saturating_add(LYRIC_LEAD_MS)
}

/// How far line `index` has settled, given that the lines up to `ahead`
/// after the one being sung (`current`) read clearly.
fn settle(
    text: &Timed,
    index: usize,
    current: Option<usize>,
    ahead: usize,
    position: u32,
) -> Settle {
    let last_clear = current.map_or(ahead - 1, |c| c + ahead);
    if index < last_clear || Lyrics::is_rest(text, index) {
        return Settle::DONE;
    }
    if index == last_clear {
        let since = position.saturating_sub(current.map_or(0, |c| text[c].0));
        Settle::new(since as f32 / SETTLE_MS as f32, position / TICK_MS)
    } else {
        Settle::new(-1.0, position / SLOW_TICK_MS)
    }
    .seeded(index)
}

/// The lyrics in `area`. `gap` is the rows from one line to the next
/// (`None`: 2 when there's room, else 1).
pub fn draw(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    gap: Option<usize>,
) {
    // Follow the sung line first: the glide below needs to know it.
    if let Lyrics::Synced(text) = &app.lyrics {
        let line = Lyrics::current_line(text, position(app, now));
        app.lyric_cursor.follow(line, now);
    }
    if let Lyrics::Synced(text) = &app.lyrics {
        // Every line is a place to jump to.
        let (scroll, gap) = scroll(app, area, now, gap);
        let rows = (0..area.height).filter_map(|row| {
            let line = usize::try_from(scroll + row as isize).ok()?;
            let index = line / gap;
            let real = line.is_multiple_of(gap) && !Lyrics::is_rest(text, index);
            let at = Rect::new(area.x, area.y + row, area.width, 1);
            real.then_some((at, Control::Lyric(index)))
        });
        let rows: Vec<_> = rows.collect();
        app.hits.controls.extend(rows);
    }
    let app = &*app;
    let width = area.width as usize;
    let message = |text: &str| Line::styled(text.to_owned(), theme.fg(theme.muted));
    let lines: Vec<Line> = match &app.lyrics {
        Lyrics::Loading => {
            let spin = widgets::spinner(now.duration_since(app.started).as_millis());
            vec![message(&format!("{spin} Looking for lyrics…"))]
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
        Lyrics::Synced(text) => synced(app, theme, text, area, now, gap),
    };
    let centred =
        app.look != Look::Valley && matches!(app.lyrics, Lyrics::Synced(_) | Lyrics::Plain(_));
    let paragraph = Paragraph::new(lines).alignment(if centred {
        Alignment::Center
    } else {
        Alignment::Left
    });
    frame.render_widget(paragraph, area);
}

/// The row of the whole song's lyrics at the top of `area`, and the rows
/// from one line to the next.
fn scroll(app: &App, area: Rect, now: Instant, gap: Option<usize>) -> (isize, usize) {
    let cursor = app.lyric_cursor;
    let t = super::player::ease(cursor.progress(now));
    let height = area.height as usize;
    // A blank row between lines when there's room: easier to read.
    let gap = gap.unwrap_or(if height >= 16 { 2 } else { 1 }).max(1);
    let focus_row = (height * 2 / 5 / gap * gap) as f32;
    // The lines glide up into place rather than jumping: the scroll
    // position (in rows) eases from the last line to this one.
    let to = cursor.current.unwrap_or(0) as f32 * gap as f32;
    let from = cursor.previous.map_or(to, |p| p as f32 * gap as f32);
    let top = (from + (to - from) * t).round() as isize - focus_row as isize;
    (top, gap)
}

/// The rows of synced lyrics around the line being sung.
fn synced(
    app: &App,
    theme: &Theme,
    text: &Timed,
    area: Rect,
    now: Instant,
    gap: Option<usize>,
) -> Vec<Line<'static>> {
    let position = position(app, now);
    let cursor = app.lyric_cursor;
    let current = cursor.current;
    let t = super::player::ease(cursor.progress(now));
    let height = area.height as usize;
    let (scroll, gap) = scroll(app, area, now, gap);

    // How faded a line is, 0 (bright) to 1 (gone), for the line sung.
    let fade_for = |index: usize, sung: Option<usize>| -> f32 {
        if sung == Some(index) {
            return 0.0;
        }
        let distance = sung.map_or(index + 1, |c| c.abs_diff(index));
        let past = sung.is_some_and(|c| index < c);
        (0.10 + distance as f32 * 0.09 + if past { 0.16 } else { 0.0 }).min(0.68)
    };
    // The album's second tone colours the lines around.
    let around = theme.text.mix(theme.sky, 0.35);
    let colour_for = |fade: f32| {
        if fade <= 0.0 {
            theme.text
        } else {
            around.mix(theme.base(), fade)
        }
    };
    let line_at = |index: usize| -> Line<'static> {
        let words = widgets::fit(&text[index].1, area.width as usize);
        // Colours cross-fade from the last line's look to this one's.
        let before = colour_for(fade_for(index, cursor.previous.or(current)));
        let after = colour_for(fade_for(index, current));
        let colour = if t < 1.0 { before.mix(after, t) } else { after };
        if current != Some(index) {
            let words = settle(text, index, current, AHEAD, position).apply(&words);
            return Line::styled(words, theme.fg(colour));
        }
        // The words light up one after another as they're sung.
        let mut style = Style::new();
        if t > 0.5 {
            style = widgets::bold();
        }
        let count = text[index].1.split_whitespace().count();
        let sung = Lyrics::words_sung(text, index, position).min(count);
        let backwards = is_backwards(&text[index].1);
        let waiting = before.mix(theme.accent.mix(theme.text, 0.35), t);
        let mut spans = Vec::with_capacity(count * 2);
        for (k, word) in words.split_whitespace().enumerate() {
            // Right-to-left lines are laid out last word first.
            let k = if backwards {
                count.saturating_sub(k + 1)
            } else {
                k
            };
            if !spans.is_empty() {
                spans.push(Span::raw(" "));
            }
            let c = if k < sung { colour } else { waiting };
            spans.push(Span::styled(word.to_owned(), style.fg(c.into())));
        }
        Line::from(spans)
    };
    (0..height as isize)
        .map(|row| {
            usize::try_from(scroll + row)
                .ok()
                .filter(|r| r.is_multiple_of(gap) && r / gap < text.len())
                .map_or_else(Line::default, |r| line_at(r / gap))
        })
        .collect()
}

fn is_backwards(text: &str) -> bool {
    bidi::visual(text) != text
}

/// Lyrics beside the cover: the line being sung in big type when there's
/// room, else the list.
pub fn draw_set(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    if !draw_big(frame, app, theme, area, now, Alignment::Left) {
        draw(frame, app, theme, area, now, None);
    }
}

/// The line in big type.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lead {
    index: usize,
    /// How far its letters have settled.
    level: f32,
    /// Fades in from the background, 0 to 1.
    shown: f32,
}

/// Which line belongs in big type: the one being sung, or during a break
/// the next one once singing is about to start again.
fn lead(text: &Timed, position: u32) -> Option<Lead> {
    let current = Lyrics::current_line(text, position);
    if let Some(index) = current.filter(|i| !Lyrics::is_rest(text, *i)) {
        // After a break the line was already there, waiting.
        let waited = index == 0 || Lyrics::is_rest(text, index - 1);
        let since = (position - text[index].0) as f32;
        return Some(Lead {
            index,
            level: if waited { 1.0 } else { since / 450.0 },
            shown: if waited { 1.0 } else { 0.4 + since / 300.0 }.min(1.0),
        });
    }
    let index = current.map_or(0, |i| i + 1);
    let until = text.get(index)?.0.saturating_sub(position);
    (until < BREAK_ENDS_MS && !Lyrics::is_rest(text, index)).then(|| Lead {
        index,
        // In place a moment before the first word.
        level: 1.0 - (until as f32 - 300.0) / 1_500.0,
        shown: ((BREAK_ENDS_MS - until) as f32 / 500.0).min(1.0),
    })
}

/// Words as rows of (word, width) at `rows` rows tall, wrapped to `room`.
fn wrap(words: &[&str], rows: u16, room: u16) -> Option<Vec<Vec<(usize, u16)>>> {
    let mut out: Vec<Vec<(usize, u16)>> = vec![Vec::new()];
    let mut used = 0;
    for (k, word) in words.iter().enumerate() {
        let w = headline::width(word, rows)?;
        if w > room {
            return None;
        }
        if used > 0 && used + space(rows) + w > room {
            out.push(Vec::new());
            used = 0;
        }
        if used > 0 {
            used += space(rows);
        }
        used += w;
        out.last_mut()?.push((k, w));
    }
    Some(out)
}

/// The space between words in big type.
fn space(rows: u16) -> u16 {
    rows.div_ceil(2)
}

/// The line being sung in huge type, its words lighting up as they come,
/// with the lines around it in plain text. False (and nothing drawn) when
/// there's no room, no timing or a letter that can't be set in big type.
pub fn draw_big(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    now: Instant,
    align: Alignment,
) -> bool {
    let centred = align == Alignment::Center;
    let Lyrics::Synced(text) = &app.lyrics else {
        return false;
    };
    if area.height < 14 || area.width < 56 {
        return false;
    }
    let position = position(app, now);
    let current = Lyrics::current_line(text, position);
    app.lyric_cursor.follow(current, now);

    let lead = lead(text, position);
    let words: Vec<&str> =
        lead.map_or_else(Vec::new, |l| text[l.index].1.split_whitespace().collect());
    // Two rows before the line, two lines after it.
    let (above, below) = if centred {
        (4, 4)
    } else {
        // Always in the same place, however many rows the line takes.
        (3.max(area.height / 6), 4)
    };
    let room = area.width.saturating_sub(if centred { 4 } else { 0 });
    let largest = if centred {
        headline::MAX_ROWS
    } else {
        BESIDE_COVER
    };
    let (rows, wrapped) = if words.is_empty() {
        (1, Vec::new())
    } else {
        let set = (headline::MIN_ROWS..=largest)
            .rev()
            .filter_map(|rows| wrap(&words, rows, room).map(|w| (rows, w)))
            .find(|(rows, w)| {
                w.len() <= WRAPS && w.len() as u16 * rows + above + below <= area.height
            });
        let Some(set) = set else {
            return false;
        };
        set
    };
    let tall = (wrapped.len() as u16 * rows).max(1);
    let top = if centred {
        area.y + (area.height - tall) / 2
    } else {
        area.y + above
    };
    let backwards = lead.is_some_and(|l| is_backwards(&text[l.index].1));

    if let Some(lead) = lead {
        let sung = if current == Some(lead.index) {
            Lyrics::words_sung(text, lead.index, position)
        } else {
            0
        };
        let waiting = theme.base().mix(theme.sky, 0.62);
        for (r, line) in wrapped.iter().enumerate() {
            let width: u16 =
                line.iter().map(|(_, w)| w).sum::<u16>() + space(rows) * (line.len() as u16 - 1);
            let left = if centred {
                area.x + (area.width - width.min(area.width)) / 2
            } else if backwards {
                area.right() - width.min(area.width)
            } else {
                area.x
            };
            let mut pen = 0;
            for &(k, w) in line {
                let x = if backwards {
                    left + width - pen - w
                } else {
                    left + pen
                };
                let ink = if k < sung { theme.text } else { waiting };
                let ink = theme.base().mix(ink, lead.shown);
                // One word after another, each overlapping the next.
                let level = (lead.level * (words.len() + 1) as f32 - k as f32) / 2.0;
                let settle = Settle::new(level, position / TICK_MS).seeded(k + 1);
                let at = Rect::new(x, top + r as u16 * rows, w, rows);
                headline::draw_settling(frame, at, words[k], rows, theme.base(), settle, |_, _| {
                    ink
                });
                pen += w + space(rows);
            }
        }
    } else {
        let note = Line::styled("♪", widgets::bold().fg(theme.sky.into()));
        plain(frame, area, top, note, align);
    }

    // The line before, the next one in clear, and those after still
    // shuffling.
    let faded = |amount: f32| theme.text.mix(theme.sky, 0.4).mix(theme.base(), amount);
    let mut places = Vec::new();
    let mut quiet = |index: Option<usize>, y: u16, colour: Rgb| {
        let Some((i, (_, words))) = index.and_then(|i| Some((i, text.get(i)?))) else {
            return;
        };
        let words = widgets::fit(words, usize::from(area.width));
        let sung = lead.map(|l| l.index).or(current);
        let settle = settle(text, i, sung, 1, position);
        let words = settle.apply(&words);
        // Characters step back; words come forward as they settle.
        let shown = settle.level.max(0.0);
        let colour = faded(0.5).mix(colour, shown);
        let align = if !centred && is_backwards(&text[i].1) {
            Alignment::Right
        } else {
            align
        };
        plain(frame, area, y, Line::styled(words, theme.fg(colour)), align);
        let at = Rect::new(area.x, y, area.width, 1).intersection(area);
        places.push((at, Control::Lyric(i)));
    };
    let next = lead.map(|l| l.index).or(current).map_or(0, |i| i + 1);
    let before = next.checked_sub(if lead.is_some() { 2 } else { 1 });
    let before = before.filter(|i| !Lyrics::is_rest(text, *i));
    quiet(
        before,
        top.saturating_sub(if centred { 3 } else { 2 }),
        faded(0.55),
    );
    let mut y = top + tall + 1;
    for step in 0..3 {
        if y >= area.bottom() {
            break;
        }
        quiet(Some(next + step), y, faded([0.12, 0.45, 0.62][step]));
        y += 2;
    }
    app.hits.controls.extend(places);
    true
}

/// One line of plain text on row `y` of `area`.
fn plain(frame: &mut Frame, area: Rect, y: u16, line: Line, align: Alignment) {
    let at = Rect::new(area.x, y, area.width, 1).intersection(area);
    frame.render_widget(Paragraph::new(line).alignment(align), at);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Vec<(u32, String)> {
        [
            (10_000, "one two"),
            (13_000, "three"),
            (16_000, "♪"),
            (30_000, "four"),
        ]
        .map(|(at, words)| (at, words.to_owned()))
        .to_vec()
    }

    #[test]
    fn the_next_line_shows_up_before_it_is_sung() {
        let text = song();
        assert_eq!(lead(&text, 1_000), None);
        let early = lead(&text, 6_500).unwrap();
        assert_eq!((early.index, early.level < 0.0), (0, true));
        assert!(lead(&text, 9_900).unwrap().level >= 1.0, "in place in time");
        assert_eq!(lead(&text, 10_000).unwrap().level, 1.0, "and stays there");
        // From one line to the next the letters settle as it starts.
        assert!(lead(&text, 13_050).unwrap().level < 0.5);
        assert_eq!(lead(&text, 20_000), None, "a long break");
        assert_eq!(lead(&text, 29_000).unwrap().index, 3);
    }

    #[test]
    fn lines_settle_as_their_turn_comes() {
        let text = song();
        let level = |i, current, at| settle(&text, i, current, 1, at).level;
        assert!(level(1, Some(0), 10_100) < 0.5);
        assert_eq!(level(1, Some(0), 11_000), 1.0);
        assert_eq!(level(3, Some(0), 11_000), -1.0);
        assert_eq!(level(2, Some(0), 10_000), 1.0, "a note has no letters");
        assert_eq!(level(0, None, 5_000), 1.0);
    }
}
