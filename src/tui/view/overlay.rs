//! Pop-ups: search, library, devices, open link, client ID, themes and help.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

use super::widgets;
use crate::{
    engine::{CatalogItem, CatalogKind},
    tui::{
        actions::{self, Group},
        app::{App, Overlay, filtered},
        headline,
        input::Input,
        look::Look,
        playback::format_time,
        theme::Theme,
    },
};

/// Draw `overlay`. `live` is false for a pop-up fading away after it
/// closed: its highlight stays put instead of following the (gone) list.
pub fn draw(
    frame: &mut Frame,
    app: &App,
    overlay: &Overlay,
    theme: &Theme,
    area: Rect,
    now: Instant,
    live: bool,
) {
    // How highlighted row `i` is when `selected` is chosen: gliding from
    // the last row, 0 to 1.
    let glow = |i: usize, selected: usize| -> f32 {
        if live && app.highlight.current == Some(selected) {
            app.highlight.weight(i, now)
        } else if i == selected {
            1.0
        } else {
            0.0
        }
    };
    let glow = &glow;
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let wide = widgets::centered(area, 84, area.height.min(38));
    match overlay {
        Overlay::Search(search) => {
            let inner = widgets::modal(frame, app, theme, wide, "Search");
            let [input, _, list, hint] = sections(inner);
            draw_input(
                frame,
                theme,
                input,
                &search.input,
                "Songs, artists, albums, playlists",
            );
            if search.loading {
                status(frame, theme, list, &format!("{spin} Searching…"));
            } else if search.input.trimmed().is_empty() {
                status(frame, theme, list, "Start typing to search Spotify.");
            } else if search.results.is_empty() && !search.shown_query.is_empty() {
                status(frame, theme, list, "No results. Try fewer words.");
            } else {
                let items: Vec<&CatalogItem> = search.results.iter().collect();
                draw_items(frame, theme, list, &items, search.selected, glow);
            }
            hints(
                frame,
                theme,
                hint,
                &[
                    ("enter", "play"),
                    ("tab", "add to queue"),
                    ("↑↓", "choose"),
                    ("esc", "close"),
                ],
            );
        }
        Overlay::Library { filter, selected } => {
            let inner = widgets::modal(frame, app, theme, wide, "Library");
            let [input, _, list, hint] = sections(inner);
            draw_input(frame, theme, input, filter, "Filter playlists");
            match &app.playlists {
                None if app.playlists_error.is_some() => status(
                    frame,
                    theme,
                    list,
                    &format!(
                        "Couldn't load your playlists. {} Press esc and l to try again.",
                        app.playlists_error.as_deref().unwrap_or_default()
                    ),
                ),
                None => status(
                    frame,
                    theme,
                    list,
                    &format!("{spin} Loading your playlists…"),
                ),
                Some(items) => {
                    let items = filtered(items, filter);
                    if items.is_empty() {
                        status(frame, theme, list, "No playlists match.");
                    } else {
                        draw_items(frame, theme, list, &items, *selected, glow);
                    }
                }
            }
            hints(
                frame,
                theme,
                hint,
                &[("enter", "play"), ("↑↓", "choose"), ("esc", "close")],
            );
        }
        Overlay::Devices { selected } => {
            let height = (app.devices.len() as u16 * 2 + 8).clamp(12, 22);
            let inner = widgets::modal(
                frame,
                app,
                theme,
                widgets::centered(area, 60, height),
                "Devices",
            );
            let [list, hint] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
            if app.devices.is_empty() {
                let lines = vec![
                    Line::styled("No Spotify devices found.", theme.fg(theme.text)),
                    Line::default(),
                    Line::styled(
                        "Open Spotify on this computer, your phone or a speaker. It shows up here within a few seconds.",
                        theme.fg(theme.muted),
                    ),
                ];
                frame.render_widget(
                    Paragraph::new(lines).wrap(Wrap { trim: true }),
                    widgets::inset(list, 0, 1),
                );
            } else {
                let lines: Vec<Line> = app
                    .devices
                    .iter()
                    .enumerate()
                    .flat_map(|(i, d)| {
                        let marker = if d.is_active { "● " } else { "  " };
                        let line = Line::from(vec![
                            Span::styled(marker, theme.fg(theme.accent)),
                            Span::styled(
                                widgets::fit(&d.name, 36),
                                widgets::bold().fg(theme.text.into()),
                            ),
                            Span::styled(format!("  {}", d.kind), theme.fg(theme.muted)),
                        ]);
                        [
                            widgets::hairline(theme, theme.surface, list.width),
                            selectable(theme, line, glow(i, *selected), list.width),
                        ]
                    })
                    .collect();
                frame.render_widget(Paragraph::new(lines), list);
            }
            hints(
                frame,
                theme,
                hint,
                &[("enter", "move playback here"), ("esc", "close")],
            );
        }
        Overlay::Link { input, error } => {
            let inner = widgets::modal(frame, app, theme, widgets::centered(area, 72, 13), "Open");
            prompt(
                frame,
                theme,
                inner,
                input,
                "https://open.spotify.com/…",
                error.as_deref(),
                "Paste a link to a song, album, playlist or artist.",
            );
        }
        Overlay::ClientId { input, error } => {
            let inner = widgets::modal(
                frame,
                app,
                theme,
                widgets::centered(area, 76, 15),
                "Client ID",
            );
            prompt(
                frame,
                theme,
                inner,
                input,
                "32 letters and digits",
                error.as_deref(),
                "Create an app at developer.spotify.com/dashboard with the redirect URI \
                 http://127.0.0.1:5588/login, then paste its client ID. Leave it empty to use \
                 the default.",
            );
        }
        Overlay::Help => draw_help(frame, app, theme, area),
        Overlay::Palette { input, selected } => {
            draw_palette(frame, app, theme, area, input, *selected, glow);
        }
        Overlay::Welcome => draw_welcome(frame, app, theme, area, now),
        Overlay::Themes { selected, .. } => draw_themes(frame, app, theme, area, *selected, glow),
    }
}

/// Input row, gap, list, hint row.
fn sections(inner: Rect) -> [Rect; 4] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner)
}

fn draw_input(frame: &mut Frame, theme: &Theme, area: Rect, input: &Input, placeholder: &str) {
    let mut spans = vec![Span::styled("❯ ", widgets::bold().fg(theme.sky.into()))];
    if input.text.is_empty() {
        spans.push(Span::styled("▏", theme.fg(theme.sky)));
        spans.push(Span::styled(placeholder.to_owned(), theme.fg(theme.muted)));
    } else {
        // Keep the end of long input visible.
        let room = (area.width as usize).saturating_sub(4);
        let text = &input.text;
        let mut start = 0;
        while text[start..].width() > room {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
        spans.push(Span::styled(
            text[start..].to_owned(),
            widgets::bold().fg(theme.text.into()),
        ));
        spans.push(Span::styled("▏", theme.fg(theme.sky)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn prompt(
    frame: &mut Frame,
    theme: &Theme,
    inner: Rect,
    input: &Input,
    placeholder: &str,
    error: Option<&str>,
    help: &str,
) {
    let [text, _, field, _, err, hint] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(widgets::inset(inner, 0, 1));
    frame.render_widget(
        Paragraph::new(Line::styled(help.to_owned(), theme.fg(theme.subtle)))
            .wrap(Wrap { trim: true }),
        text,
    );
    draw_input(frame, theme, field, input, placeholder);
    if let Some(error) = error {
        frame.render_widget(
            Paragraph::new(Line::styled(error.to_owned(), theme.fg(theme.error))),
            err,
        );
    }
    hints(
        frame,
        theme,
        hint,
        &[("enter", "confirm"), ("esc", "cancel")],
    );
}

fn status(frame: &mut Frame, theme: &Theme, area: Rect, text: &str) {
    frame.render_widget(
        Paragraph::new(Line::styled(text.to_owned(), theme.fg(theme.muted))),
        widgets::inset(area, 1, 1),
    );
}

fn hints(frame: &mut Frame, theme: &Theme, area: Rect, pairs: &[(&str, &str)]) {
    frame.render_widget(
        Paragraph::new(widgets::hints(theme, pairs, area.width as usize)),
        area,
    );
}

fn kind_colour(theme: &Theme, kind: CatalogKind) -> Style {
    let hue = match kind {
        CatalogKind::Track | CatalogKind::Collection => theme.accent.mix(theme.sky, 0.4),
        CatalogKind::Album => theme.secondary.mix(theme.text, 0.35),
        CatalogKind::Artist | CatalogKind::Playlist => theme.sky,
    };
    theme.fg(hue)
}

/// A small picture for each kind of item.
fn kind_icon(kind: CatalogKind) -> &'static str {
    match kind {
        CatalogKind::Track => "♪",
        CatalogKind::Album => "◉",
        CatalogKind::Artist => "☺",
        CatalogKind::Playlist => "≡",
        CatalogKind::Collection => "♥",
    }
}

/// A scrolling list of catalogue items with the selection kept in view.
/// Each item is a two-line card (icon, name and length; then what it is
/// and who it's by) when there's room, one line otherwise.
fn draw_items(
    frame: &mut Frame,
    theme: &Theme,
    area: Rect,
    items: &[&CatalogItem],
    selected: usize,
    glow: &dyn Fn(usize, usize) -> f32,
) {
    let per: usize = if area.height >= 10 { 3 } else { 1 };
    let height = (area.height as usize + per / 3) / per;
    let width = area.width as usize;
    let selected = selected.min(items.len().saturating_sub(1));
    let first = selected.saturating_sub(height.saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    for (i, item) in items.iter().enumerate().skip(first).take(height) {
        let weight = glow(i, selected);
        let icon = Span::styled(
            format!(" {} ", kind_icon(item.kind)),
            kind_colour(theme, item.kind).add_modifier(ratatui::style::Modifier::BOLD),
        );
        let time = item
            .duration_ms
            .map(|d| format!("  {}", format_time(d)))
            .unwrap_or_default();
        let label = item.kind.label().to_lowercase();
        if per == 1 {
            let room = width.saturating_sub(time.width() + 8);
            let name = widgets::fit(&item.name, room);
            let detail_room = room.saturating_sub(name.width() + 3);
            let detail = if detail_room > 3 && !item.detail.is_empty() {
                format!("  {}", widgets::fit(&item.detail, detail_room))
            } else {
                String::new()
            };
            let used = 3 + name.width() + detail.width() + time.width() + 2;
            let line = Line::from(vec![
                icon,
                Span::styled(name, widgets::bold().fg(theme.text.into())),
                Span::styled(detail, theme.fg(theme.muted)),
                Span::raw(" ".repeat(width.saturating_sub(used))),
                Span::styled(time, theme.fg(theme.muted)),
            ]);
            lines.push(selectable(theme, line, weight, area.width));
            continue;
        }
        let room = width.saturating_sub(time.width() + 8);
        let name = widgets::fit(&item.name, room);
        let used = 3 + name.width() + time.width() + 2;
        let top = Line::from(vec![
            icon,
            Span::styled(name, widgets::bold().fg(theme.text.into())),
            Span::raw(" ".repeat(width.saturating_sub(used))),
            Span::styled(time, theme.fg(theme.muted)),
        ]);
        let mut below = vec![
            Span::raw("   "),
            Span::styled(label, kind_colour(theme, item.kind)),
        ];
        if !item.detail.is_empty() {
            below.push(Span::raw("   "));
            below.push(Span::styled(
                widgets::fit(&item.detail, width.saturating_sub(24)),
                theme.fg(theme.subtle),
            ));
        }
        lines.push(selectable(theme, top, weight, area.width));
        lines.push(selectable(theme, Line::from(below), weight, area.width));
        lines.push(widgets::hairline(theme, theme.surface, area.width));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// Mark the selected row: ink on white, like the page you're on in the
/// navigation. `weight` (0 to 1) is how selected it is, so the highlight
/// can glide between rows: the colours fade rather than jump.
fn selectable<'a>(theme: &Theme, line: Line<'a>, weight: f32, width: u16) -> Line<'a> {
    let weight = weight.clamp(0.0, 1.0);
    let mut spans = vec![Span::raw("  ")];
    spans.extend(line.spans);
    let mut line = Line::from(spans);
    if weight > 0.02 {
        for span in &mut line.spans {
            if let Some(fg) = span.style.fg.and_then(super::cell_rgb) {
                span.style.fg = Some(fg.mix(theme.ink, weight).into());
            }
            if let Some(bg) = span.style.bg.and_then(super::cell_rgb) {
                span.style.bg = Some(bg.mix(theme.text, weight).into());
            }
        }
        let pad = (width as usize).saturating_sub(line.width());
        line.spans.push(Span::raw(" ".repeat(pad)));
        let paper = theme.surface.mix(theme.text, weight);
        line = line.style(Style::new().bg(paper.into()));
    }
    line
}

/// Every key, grouped, in two columns when there's room. The list is the
/// command palette's, so the two always agree.
fn draw_help(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let entries: Vec<actions::Entry> = actions::all()
        .into_iter()
        .filter(|e| !e.keys.is_empty())
        .collect();
    let two = area.width >= 84;
    let column = if two { 36 } else { 40 };
    let group_lines = |groups: &[Group]| -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for group in groups {
            if !lines.is_empty() {
                lines.push(Line::default());
            }
            lines.push(Line::styled(
                group.name(),
                widgets::bold().fg(theme.text.into()),
            ));
            lines.push(widgets::hairline(theme, theme.surface, column));
            for e in entries.iter().filter(|e| e.group == *group) {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{:<8}", e.keys),
                        widgets::bold().fg(theme.sky.into()),
                    ),
                    Span::styled(e.label.clone(), theme.fg(theme.text)),
                ]));
            }
        }
        lines
    };
    let (left, right) = if two {
        (
            group_lines(&[Group::Playback]),
            group_lines(&[Group::Music, Group::Looks, Group::Ember]),
        )
    } else {
        (group_lines(&Group::ALL), Vec::new())
    };
    let rows = left.len().max(right.len()) as u16;
    let width = if two { 84 } else { 46 };
    let height = rows + 2;
    let height = (height + widgets::modal_chrome(height + 6)).min(area.height);
    let inner = widgets::modal(
        frame,
        app,
        theme,
        widgets::centered(area, width, height),
        "Help",
    );
    let [body, _, hint] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    if two {
        let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
            .areas(body);
        frame.render_widget(Paragraph::new(left), l);
        frame.render_widget(Paragraph::new(right), r);
    } else {
        frame.render_widget(Paragraph::new(left), body);
    }
    hints(
        frame,
        theme,
        hint,
        &[
            (":", "command palette"),
            ("click", "buttons, ♥, volume, the bar"),
            ("esc", "close"),
        ],
    );
}

/// The command palette: type a few letters of anything Ember can do.
fn draw_palette(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    area: Rect,
    input: &Input,
    selected: usize,
    glow: &dyn Fn(usize, usize) -> f32,
) {
    let entries = actions::matching(&input.text);
    let height = 26.min(area.height);
    // It opens upwards from the prompt bar.
    let width = 72.min(area.width);
    let at = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.bottom().saturating_sub(height),
        width,
        height,
    };
    let inner = widgets::modal(frame, app, theme, at, "Commands");
    let [field, _, list, hint] = sections(inner);
    draw_input(
        frame,
        theme,
        field,
        input,
        "Type a command: next, vinyl, like, sleep…",
    );
    if entries.is_empty() {
        status(frame, theme, list, "Nothing matches. Try another word.");
    } else {
        let rows = list.height as usize;
        // Keep the chosen row in view.
        let first = selected.saturating_sub(rows.saturating_sub(1));
        let mut lines = Vec::new();
        for (i, e) in entries.iter().enumerate().skip(first).take(rows) {
            // The bar (2), the group (9) and the key badge (8) around it.
            let room = (list.width as usize).saturating_sub(2 + 9 + 8);
            let label = widgets::fit(&e.label, room);
            let keys = if e.keys.is_empty() {
                String::new()
            } else {
                format!(" {} ", e.keys)
            };
            let pad = (room + 8).saturating_sub(label.width() + keys.width());
            let line = Line::from(vec![
                Span::styled(format!("{:<9}", e.group.name()), theme.fg(theme.muted)),
                Span::styled(label, widgets::bold().fg(theme.text.into())),
                Span::raw(" ".repeat(pad)),
                Span::styled(keys, widgets::bold().fg(theme.sky.into())),
            ]);
            lines.push(selectable(theme, line, glow(i, selected), list.width));
        }
        frame.render_widget(Paragraph::new(lines), list);
    }
    hints(
        frame,
        theme,
        hint,
        &[("enter", "run"), ("↑↓", "choose"), ("esc", "close")],
    );
}

/// What's new in this release, shown once after an update.
fn draw_welcome(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let news: &[(&str, &str)] = &[
        (
            "Lyrics you can read from the sofa",
            "In Valley the line being sung is set in huge type.",
        ),
        (
            "Letters that shuffle",
            "Lines arrive scrambled and settle into words just before their turn.",
        ),
        (
            "One landscape",
            "Every theme now lives in the valley, each with its own view of it.",
        ),
        (
            "A new Arabic typeface",
            "Arabic titles and big lyrics are set in Alexandria.",
        ),
    ];
    let width = 80.min(area.width);
    let rows = news.len() as u16 * 3 + headline::MIN_ROWS + 3;
    let height = (rows + widgets::modal_chrome(rows + 6)).min(area.height);
    let inner = widgets::modal(
        frame,
        app,
        theme,
        widgets::centered(area, width, height),
        "New",
    );
    let [title, _, list, hint] = Layout::vertical([
        Constraint::Length(headline::MIN_ROWS),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    // The version in huge type, with a light sweeping across it.
    let sweep = (now.duration_since(app.started).as_secs_f32() * 0.4).fract() * 1.4 - 0.2;
    let text = "Ember 2.1";
    headline::draw_settling(
        frame,
        title,
        text,
        headline::MIN_ROWS,
        theme.surface,
        app.heading,
        |x, _| {
            let shine = (1.0 - (x - sweep).abs() * 5.0).max(0.0);
            theme.text.mix(theme.accent, shine * 0.8)
        },
    );
    let mut lines = Vec::new();
    for (name, about) in news {
        lines.push(widgets::hairline(theme, theme.surface, list.width));
        lines.push(Line::styled(*name, widgets::bold().fg(theme.text.into())));
        lines.push(Line::styled(
            widgets::fit(about, list.width as usize),
            theme.fg(theme.sky),
        ));
    }
    frame.render_widget(Paragraph::new(lines), list);
    hints(
        frame,
        theme,
        hint,
        &[("v", "try Valley"), ("enter", "start listening")],
    );
}

/// The theme picker, docked on the right so the player shows the preview.
fn draw_themes(
    frame: &mut Frame,
    app: &App,
    theme: &Theme,
    area: Rect,
    selected: usize,
    glow: &dyn Fn(usize, usize) -> f32,
) {
    // Three rows a theme, or two when the window is short.
    let per = if area.height >= Look::ALL.len() as u16 * 3 + 12 {
        3
    } else {
        2
    };
    let height = (Look::ALL.len() as u16 * per + 12).min(area.height);
    let width = 60.min(area.width);
    let at = Rect {
        x: area.right().saturating_sub(width + 2),
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };
    let inner = widgets::modal(frame, app, theme, at, "Themes");
    let [list, hint] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
    let mut lines = Vec::new();
    for (i, look) in Look::ALL.into_iter().enumerate() {
        let chosen = glow(i, selected);
        let marker = if look == app.look { "● " } else { "○ " };
        let name = Line::from(vec![
            Span::styled(marker, theme.fg(theme.sky)),
            Span::styled(format!("{}  ", i + 1), theme.fg(theme.sky)),
            Span::styled(look.name(), widgets::bold().fg(theme.text.into())),
        ]);
        let blurb = Line::from(Span::styled(
            format!(
                "     {}",
                widgets::fit(look.blurb(), list.width.saturating_sub(7) as usize)
            ),
            theme.fg(theme.subtle),
        ));
        lines.push(selectable(theme, name, chosen, list.width));
        lines.push(selectable(theme, blurb, chosen, list.width));
        if per == 3 {
            lines.push(widgets::hairline(theme, theme.surface, list.width));
        }
    }
    // In a short window, keep the chosen theme in view.
    let below = (selected as u16 + 1) * per;
    let skip = below.saturating_sub(list.height);
    frame.render_widget(Paragraph::new(lines).scroll((skip, 0)), list);
    hints(
        frame,
        theme,
        hint,
        &[("↑↓", "preview"), ("enter", "keep"), ("esc", "cancel")],
    );
}
