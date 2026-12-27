//! The full-screen pages: library, search, an opened list and "Your
//! listening", with the song that plays along the bottom.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Layout, Rect, Size},
    style::Modifier,
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_width::UnicodeWidthStr;

use super::{listening, player, scene, valley, widgets};
use crate::{
    engine::{CatalogItem, CatalogKind},
    tui::{
        app::{App, ArtKey, ArtKind, Control, Library, List, Page, Search},
        headline,
        input::Input,
        playback::{PlayStatus, format_time},
        theme::Theme,
        world,
    },
};

/// From this width a page has its cover on the right.
const WITH_COVER: u16 = 100;
/// From this height a page's name is set in big type.
const WITH_HEADLINE: u16 = 20;

/// The landscape behind a page: a view of its own, stepping well back.
pub fn backdrop(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    if theme.bg.is_none() {
        return;
    }
    if let Some(Page::Listening(l)) = app.page() {
        listening::backdrop(frame, theme, area, l);
        return;
    }
    let (at, moon) = match app.page() {
        Some(Page::Library(_)) => (310.0, (0.7, 0.62)),
        Some(Page::Search(_)) => (75.0, (0.1, 0.62)),
        _ => (230.0, valley::NO_MOON),
    };
    let place = valley::Place {
        at,
        moon,
        quiet: 0.7,
        horizon: world::HORIZON,
    };
    valley::still(frame, theme, area, place, None);
}

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 1);
    let area = if app.playback.track.is_some() && area.height >= 9 {
        let [page, _, song] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        draw_song(frame, app, theme, song, now);
        page
    } else {
        area
    };
    match app.page().cloned() {
        Some(Page::Library(l)) => draw_library(frame, app, theme, area, &l, now),
        Some(Page::Search(s)) => draw_search(frame, app, theme, area, &s, now),
        Some(Page::List(l)) => draw_list(frame, app, theme, area, &l, now),
        Some(Page::Listening(l)) => listening::draw(frame, app, theme, area, &l, now),
        None => {}
    }
}

/// The song that plays, in one line: what it is, the buttons, how far.
fn draw_song(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let Some(track) = app.playback.track.clone() else {
        return;
    };
    scene::clear(frame, area);
    let wide = area.width >= 90;
    let [name, _, buttons, _, bar] = Layout::horizontal([
        Constraint::Fill(3),
        Constraint::Length(2),
        Constraint::Length(if wide { 27 } else { 9 }),
        Constraint::Length(2),
        Constraint::Fill(4),
    ])
    .areas(area);
    let room = usize::from(name.width);
    let title = widgets::fit(&track.title, room);
    let left = room.saturating_sub(title.width() + 2);
    let mut line = vec![Span::styled(title, widgets::bold().fg(theme.text.into()))];
    if left > 4 {
        let artist = widgets::fit(&track.artist_line(), left);
        line.push(Span::styled(format!("  {artist}"), theme.fg(theme.sky)));
    }
    frame.render_widget(Line::from(line), name);
    // A click on the song goes back to the player.
    app.hits.controls.push((name, Control::Panel(app.panel)));
    let playing = matches!(
        app.playback.status,
        PlayStatus::Playing | PlayStatus::Loading
    );
    let play = if playing { "  ❚❚  " } else { "  ▶  " };
    let dark = (theme.text, theme.ink);
    let mut all = vec![(play, (theme.ink, theme.text), Control::PlayPause)];
    if wide {
        all.insert(0, (" ◀◀ ", dark, Control::Previous));
        all.push((" ▶▶ ", dark, Control::Next));
    }
    let mut parts = Vec::new();
    for (label, (ink, paper), control) in all {
        if !parts.is_empty() {
            parts.push((Span::raw(" "), None));
        }
        parts.extend(
            widgets::pill(label, ink, paper)
                .into_iter()
                .map(|s| (s, Some(control))),
        );
    }
    player::draw_buttons(frame, app, buttons, parts, Alignment::Center);
    player::draw_progress(frame, app, theme, bar, now);
}

/// What a page has at its top.
struct Head<'a> {
    /// After the prompt, like a command: "open library".
    command: &'a str,
    name: &'a str,
    /// The line under the name.
    about: Line<'static>,
}

/// Draws the prompt, the page's name and the line about it. Returns the room
/// left under them.
fn draw_head(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    area: Rect,
    head: Head,
    now: Instant,
) -> Rect {
    let mut rest = area;
    let mut take = |rows: u16| {
        let rows = rows.min(rest.height);
        let at = Rect {
            height: rows,
            ..rest
        };
        rest.y += rows;
        rest.height -= rows;
        at
    };
    let prompt = Line::from(vec![
        Span::styled(widgets::prompt(app), theme.fg(theme.sky)),
        Span::styled(
            head.command.to_owned(),
            widgets::bold()
                .fg(theme.text.into())
                .add_modifier(Modifier::UNDERLINED),
        ),
    ]);
    frame.render_widget(prompt, take(1));
    // Long names are cut to what fits in the smallest big type.
    let most = if area.height >= 34 {
        6
    } else {
        headline::MIN_ROWS
    };
    let big = (area.height >= WITH_HEADLINE)
        .then(|| {
            shortened(head.name, area.width)
                .and_then(|name| Some((headline::fit(&name, area.width, most)?, name)))
        })
        .flatten();
    match big {
        Some((rows, name)) => {
            let at = take(rows);
            let settle = app.page_settle(now);
            headline::draw_settling(frame, at, &name, rows, theme.base(), settle, |_, _| {
                theme.text
            });
        }
        None => {
            let name = widgets::fit(head.name, usize::from(area.width));
            let line = widgets::words(name, widgets::bold().fg(theme.text.into()));
            frame.render_widget(line, take(1));
        }
    }
    if area.height >= 8 {
        frame.render_widget(head.about, take(1));
        take(1);
    }
    rest
}

/// `name`, cut at a word so that it fits `width` in big type.
fn shortened(name: &str, width: u16) -> Option<String> {
    let fits = |text: &str| headline::fit(text, width, headline::MIN_ROWS).is_some();
    if fits(name) {
        return Some(name.to_owned());
    }
    let mut words: Vec<&str> = name.split_whitespace().collect();
    while words.len() > 1 {
        words.pop();
        let cut = format!("{}…", words.join(" "));
        if fits(&cut) {
            return Some(cut);
        }
        let plain = words.join(" ");
        if fits(&plain) {
            return Some(plain);
        }
    }
    None
}

/// The columns of a page: the words, and the cover's place if there's room.
fn columns(area: Rect) -> (Rect, Option<Rect>) {
    if area.width < WITH_COVER || area.height < 14 {
        return (area, None);
    }
    // Square, no wider than a third of the page.
    let side = (area.width / 3 / 2).min(area.height.saturating_sub(4));
    let cover = Rect {
        x: area.right() - side * 2 - 1,
        y: area.y + 2,
        width: side * 2,
        height: side,
    };
    let words = Rect {
        width: cover.x - area.x - 5,
        ..area
    };
    (words, Some(cover))
}

/// The page's picture in a white frame, and a few words under it.
fn draw_art(frame: &mut Frame, app: &mut App, theme: &Theme, at: Rect, under: Vec<Line<'static>>) {
    let url = app.page_art();
    let loaded = url.as_ref().is_some_and(|u| app.has_cover(u));
    let hidden = app.overlay.is_some() && app.cover_blocks_overlays;
    let picture = url.filter(|_| loaded).and_then(|url| {
        app.art(ArtKey {
            url,
            size: Size::new(at.width, at.height),
            kind: ArtKind::Page,
        })
    });
    scene::clear(frame, at);
    match picture.and_then(|p| p.first()) {
        Some(picture) if !hidden => frame.render_widget(picture, at),
        _ => {
            let line = widgets::words("♪", theme.fg(theme.muted));
            widgets::centered_line(frame, widgets::centered(at, at.width, 1), line);
        }
    }
    widgets::outline(frame, at, theme.text);
    for (i, line) in under.into_iter().enumerate() {
        let row = Rect {
            y: at.bottom() + 2 + i as u16,
            height: 1,
            ..at
        };
        if row.y < frame.area().bottom().saturating_sub(5) {
            frame.render_widget(line, row);
        }
    }
}

/// The line that takes text, with a rule under it.
fn draw_field(
    frame: &mut Frame,
    theme: &Theme,
    area: Rect,
    input: &Input,
    placeholder: &str,
) -> Rect {
    if area.height < 4 {
        return area;
    }
    let row = |y: u16| Rect {
        y: area.y + y,
        height: 1,
        ..area
    };
    scene::clear(frame, row(0));
    super::overlay::draw_input(frame, theme, row(0), input, placeholder);
    frame.render_widget(widgets::hairline(theme, theme.base(), area.width), row(1));
    Rect {
        y: area.y + 2,
        height: area.height - 2,
        ..area
    }
}

fn draw_message(frame: &mut Frame, theme: &Theme, area: Rect, text: &str) {
    let at = widgets::inset(area, 0, 1);
    let line = widgets::words(text.to_owned(), theme.fg(theme.subtle));
    frame.render_widget(
        Paragraph::new(line).wrap(ratatui::widgets::Wrap { trim: true }),
        at,
    );
}

fn spin(app: &App, now: Instant) -> &'static str {
    widgets::spinner(now.duration_since(app.started).as_millis())
}

// ---- the pages -------------------------------------------------------------

fn draw_library(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    page: &Library,
    now: Instant,
) {
    let (words, cover) = columns(area);
    let count = app.playlists.as_ref().map(|all| {
        let own = |i: &&CatalogItem| i.kind == CatalogKind::Playlist;
        all.iter().filter(own).count()
    });
    let about = match count {
        Some(1) => "1 playlist".to_owned(),
        Some(n) => format!("{n} playlists"),
        None => "Everything you've saved".to_owned(),
    };
    let head = Head {
        command: "library",
        name: "Library",
        about: widgets::words(about, widgets::bold().fg(theme.text.into())),
    };
    let rest = draw_head(frame, app, theme, words, head, now);
    let table = draw_field(frame, theme, rest, &page.filter, "Type to filter");
    if app.playlists.is_none() {
        let text = match &app.playlists_error {
            Some(why) => format!("Couldn't load your playlists. {why} Press ctrl+r to try again."),
            None => format!("{} Loading your playlists…", spin(app, now)),
        };
        draw_message(frame, theme, table, &text);
    } else if app.page_rows().is_empty() {
        draw_message(frame, theme, table, "No playlists match.");
    } else {
        draw_cards(frame, app, theme, table, now);
    }
    if let Some(at) = cover {
        let under = chosen_words(app, theme, at.width);
        draw_art(frame, app, theme, at, under);
    }
}

/// The chosen item's name and what it is, for under its cover.
fn chosen_words(app: &App, theme: &Theme, width: u16) -> Vec<Line<'static>> {
    let rows = app.page_rows();
    let Some((_, item)) = app.page_selected().and_then(|i| rows.get(i)) else {
        return Vec::new();
    };
    let fit = |text: &str| widgets::fit(text, usize::from(width));
    vec![
        widgets::words(fit(&item.name), widgets::bold().fg(theme.text.into())),
        widgets::words(fit(&item.detail), theme.fg(theme.sky)),
    ]
}

fn draw_search(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    page: &Search,
    now: Instant,
) {
    let (words, cover) = columns(area);
    // What you type is the headline. Its end stays in view.
    let typed = page.input.text.trim_start();
    let name = if typed.is_empty() { "Search" } else { typed };
    let mut from = 0;
    while headline::fit(&name[from..], words.width, headline::MIN_ROWS).is_none()
        && let Some(space) = name[from..].find(' ')
    {
        from += space + 1;
    }
    let about = if page.loading {
        format!("{} Searching…", spin(app, now))
    } else if typed.is_empty() {
        "Songs, artists, albums and playlists".to_owned()
    } else {
        match page.results.len() {
            0 => String::new(),
            1 => "1 result".to_owned(),
            n => format!("{n} results"),
        }
    };
    let head = Head {
        command: "search",
        name: &name[from..],
        about: widgets::words(about, widgets::bold().fg(theme.text.into())),
    };
    let rest = draw_head(frame, app, theme, words, head, now);
    let table = draw_field(frame, theme, rest, &page.input, "Type anything");
    if app.page_rows().is_empty() {
        if typed.trim().is_empty() {
            draw_message(frame, theme, table, "Start typing to search Spotify.");
        } else if !page.shown_query.is_empty() && !page.loading && page.due.is_none() {
            draw_message(frame, theme, table, "No results. Try fewer words.");
        }
    } else {
        draw_cards(frame, app, theme, table, now);
    }
    if let Some(at) = cover {
        let under = chosen_words(app, theme, at.width);
        draw_art(frame, app, theme, at, under);
    }
}

fn draw_list(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    page: &List,
    now: Instant,
) {
    let (words, cover) = columns(area);
    let uri = page.item.uri.clone();
    let listing = app.listings.get(&uri);
    let name = listing
        .and_then(|l| l.name.clone())
        .filter(|_| page.item.name.is_empty())
        .unwrap_or_else(|| page.item.name.clone());
    let kind = page.item.kind;
    let mut about = vec![Span::styled(
        kind.label().to_owned(),
        widgets::bold().fg(theme.text.into()),
    )];
    let detail = listing
        .and_then(|l| l.detail.clone())
        .unwrap_or_else(|| page.item.detail.clone());
    // The kind says it already; its own songs are counted below.
    if matches!(kind, CatalogKind::Album | CatalogKind::Artist) && !detail.is_empty() {
        let detail = widgets::fit(&detail, usize::from(words.width / 2));
        about.push(Span::styled(format!("   {detail}"), theme.fg(theme.sky)));
    }
    if let Some(l) = listing {
        let songs = l.items.iter().filter(|i| i.kind == CatalogKind::Track);
        let (count, ms) = songs.fold((0, 0), |(n, ms), i| {
            (n + 1, ms + u64::from(i.duration_ms.unwrap_or(0)))
        });
        let total = l.total.map_or(count, |t| t as usize);
        if kind != CatalogKind::Artist {
            let songs = if total == 1 { "song" } else { "songs" };
            about.push(Span::styled(
                format!("   {total} {songs}"),
                theme.fg(theme.sky),
            ));
        }
        if kind != CatalogKind::Artist && l.next.is_none() && ms > 0 {
            let long = crate::history::length(ms);
            about.push(Span::styled(format!("   {long}"), theme.fg(theme.sky)));
        } else if l.next.is_some() && kind != CatalogKind::Artist {
            let busy = if app.listings.is_loading(&uri) {
                format!("   {} {count} loaded", spin(app, now))
            } else {
                format!("   {count} loaded")
            };
            about.push(Span::styled(busy, theme.fg(theme.subtle)));
        }
    }
    let command = format!("open {}", kind.label().to_lowercase());
    let head = Head {
        command: &command,
        name: &name,
        about: Line::from(about),
    };
    let rest = draw_head(frame, app, theme, words, head, now);
    let table = draw_field(frame, theme, rest, &page.filter, "Type to filter");
    if app.listings.get(&uri).is_none() {
        let text = match app.listings.problem(&uri) {
            Some(why) => format!("{why} Press ctrl+r to try again, or ctrl+s to shuffle it."),
            None => format!("{} Loading songs…", spin(app, now)),
        };
        draw_message(frame, theme, table, &text);
    } else if app.page_rows().is_empty() {
        let text = if !page.filter.trimmed().is_empty() {
            "No songs match."
        } else {
            "Nothing in here yet."
        };
        draw_message(frame, theme, table, text);
    } else {
        draw_songs(frame, app, theme, table, kind, now);
    }
    if let Some(at) = cover {
        draw_art(frame, app, theme, at, Vec::new());
    }
}

// ---- rows ------------------------------------------------------------------

/// The first row shown so that `selected` is in view, a third of the way
/// down where possible, so what comes next is always visible.
fn first_row(selected: usize, shown: usize, len: usize) -> usize {
    selected
        .saturating_sub(shown / 3)
        .min(len.saturating_sub(shown))
}

/// How chosen row `i` is, 0 to 1, as the highlight glides.
fn glow(app: &App, i: usize, selected: Option<usize>, now: Instant) -> f32 {
    if app.overlay.is_none() && app.highlight.current == selected {
        app.highlight.weight(i, now)
    } else {
        f32::from(u8::from(selected == Some(i)))
    }
}

/// Draw `line` on row `at`, `chosen` (0 to 1) of the way to being ink on
/// white, and make it clickable.
pub(super) fn draw_row(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    at: Rect,
    line: Line,
    chosen: f32,
    index: usize,
) {
    scene::clear(frame, at);
    let inside = widgets::inset(at, 1, 0);
    frame.render_widget(line, inside);
    app.hits.controls.push((at, Control::Row(index)));
    if chosen <= 0.02 {
        return;
    }
    let buf = frame.buffer_mut();
    for place in at.intersection(buf.area).positions() {
        let cell = &mut buf[place];
        let behind = super::cell_rgb(cell.bg).unwrap_or(theme.base());
        if let Some(fg) = super::cell_rgb(cell.fg) {
            cell.set_fg(fg.mix(theme.ink, chosen).into());
        }
        cell.set_bg(behind.mix(theme.text, chosen).into());
    }
}

/// Words on the left, more words on the right of a row `width` wide.
fn spread(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: u16) -> Line<'static> {
    let used: usize = left.iter().chain(&right).map(Span::width).sum();
    let mut spans = left;
    spans.push(Span::raw(
        " ".repeat(usize::from(width).saturating_sub(used)),
    ));
    spans.extend(right);
    Line::from(spans)
}

/// Playlists, albums and search results: a name with what it is on the
/// right, ruled when there's room.
fn draw_cards(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let rows: Vec<CatalogItem> = app
        .page_rows()
        .into_iter()
        .map(|(_, i)| i.clone())
        .collect();
    let selected = app.page_selected();
    let per = if area.height >= 12 { 2 } else { 1 };
    let shown = usize::from(area.height.div_ceil(per));
    let first = first_row(selected.unwrap_or(0), shown, rows.len());
    let playing = app.playback.track.as_ref().map(|t| t.uri.clone());
    let width = area.width.saturating_sub(2);
    for (n, item) in rows.iter().skip(first).take(shown).enumerate() {
        let i = first + n;
        let at = Rect {
            y: area.y + n as u16 * per,
            height: 1,
            ..area
        };
        let now_playing = playing.as_deref() == Some(item.uri.as_str());
        let icon = if now_playing {
            "▶"
        } else {
            super::overlay::kind_icon(item.kind)
        };
        let kind = match item.duration_ms {
            Some(ms) => format_time(ms),
            None => item.kind.label().to_lowercase(),
        };
        // The name gets the room it needs; the detail what's left.
        let room = usize::from(width).saturating_sub(4 + 12);
        let name = widgets::fit(&item.name, room * 3 / 5 + room % 5);
        let left = room.saturating_sub(name.width() + 3);
        let mut words = vec![
            Span::styled(
                format!("{icon}  "),
                super::overlay::kind_colour(theme, item.kind),
            ),
            Span::styled(name, widgets::bold().fg(theme.text.into())),
        ];
        if left > 5 && !item.detail.is_empty() {
            words.push(Span::styled(
                format!("   {}", widgets::fit(&item.detail, left)),
                theme.fg(theme.subtle),
            ));
        }
        let end = vec![Span::styled(kind, theme.fg(theme.sky))];
        let chosen = glow(app, i, selected, now);
        draw_row(frame, app, theme, at, spread(words, end, width), chosen, i);
        if per == 2 && at.y + 1 < area.bottom() {
            let rule = Rect { y: at.y + 1, ..at };
            scene::clear(frame, rule);
            frame.render_widget(widgets::hairline(theme, theme.base(), area.width), rule);
        }
    }
}

/// An opened list's songs, one a row: number, title, artist, album, length.
fn draw_songs(
    frame: &mut Frame,
    app: &mut App,
    theme: &Theme,
    area: Rect,
    list: CatalogKind,
    now: Instant,
) {
    let rows: Vec<(usize, CatalogItem)> = app
        .page_rows()
        .into_iter()
        .map(|(place, i)| (place, i.clone()))
        .collect();
    let selected = app.page_selected();
    let shown = usize::from(area.height);
    let first = first_row(selected.unwrap_or(0), shown, rows.len());
    let playing = app.playback.track.as_ref().map(|t| t.uri.clone());
    let width = area.width.saturating_sub(2);
    let last = rows.last().map_or(0, |(place, _)| place + 1);
    let digits = last.max(99).to_string().len();
    // An album's songs share the album, so that column would only repeat.
    let all = usize::from(width).saturating_sub(digits + 2 + 7);
    let with_album = list != CatalogKind::Album && all >= 76;
    let (title_w, artist_w, album_w) = match (with_album, all >= 40) {
        (true, _) => (all * 42 / 100, all * 29 / 100, all * 29 / 100),
        (false, true) => (all * 3 / 5, all * 2 / 5, 0),
        _ => (all, 0, 0),
    };
    let cell = |text: &str, width: usize| {
        let text = widgets::fit(text, width.saturating_sub(2));
        let pad = width.saturating_sub(text.width());
        format!("{text}{}", " ".repeat(pad))
    };
    for (n, (place, item)) in rows.iter().skip(first).take(shown).enumerate() {
        let i = first + n;
        let at = Rect {
            y: area.y + n as u16,
            height: 1,
            ..area
        };
        let now_playing = playing.as_deref() == Some(item.uri.as_str());
        let number = if now_playing {
            format!("{:>digits$}  ", "▶")
        } else if item.is_list() {
            format!("{:>digits$}  ", super::overlay::kind_icon(item.kind))
        } else {
            format!("{:>digits$}  ", place + 1)
        };
        let title = if now_playing {
            theme.accent.mix(theme.text, 0.35)
        } else {
            theme.text
        };
        let mut words = vec![
            Span::styled(number, theme.fg(theme.sky)),
            Span::styled(cell(&item.name, title_w), widgets::bold().fg(title.into())),
        ];
        if artist_w > 0 {
            words.push(Span::styled(
                cell(&item.detail, artist_w),
                theme.fg(theme.subtle),
            ));
        }
        if album_w > 0 {
            words.push(Span::styled(
                cell(item.album.as_deref().unwrap_or_default(), album_w),
                theme.fg(theme.muted),
            ));
        }
        let end = match item.duration_ms {
            Some(ms) => format_time(ms),
            None => item.kind.label().to_lowercase(),
        };
        let end = vec![Span::styled(end, theme.fg(theme.text))];
        let chosen = glow(app, i, selected, now);
        draw_row(frame, app, theme, at, spread(words, end, width), chosen, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_row_stays_in_view_with_more_below_it() {
        assert_eq!(first_row(0, 10, 100), 0);
        assert_eq!(first_row(50, 9, 100), 47);
        assert_eq!(first_row(99, 10, 100), 90);
        assert_eq!(first_row(2, 10, 3), 0);
    }

    #[test]
    fn long_names_are_cut_at_a_word() {
        let long = "Songs for driving through the mountains at night";
        let cut = shortened(long, 60).unwrap();
        assert!(cut.len() < long.len() && cut.starts_with("Songs"), "{cut}");
        assert_eq!(shortened("Night", 60).as_deref(), Some("Night"));
    }
}
