//! The welcome screen: sign-in, connection progress and errors.

use std::time::Instant;

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};

use super::{logo, widgets};
use crate::{
    config::redirect_uri,
    engine::ConnectionState,
    tui::{app::App, theme::Theme},
};

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let width = area.width.saturating_sub(4).min(68);

    let mut lines = vec![Line::styled("e m b e r", theme.accent_style())];
    lines.push(Line::styled(
        "Spotify, beautifully, in your terminal.",
        theme.fg(theme.muted),
    ));
    lines.push(Line::default());
    lines.push(Line::default());

    let text = |s: &str| Line::styled(s.to_owned(), theme.fg(theme.text));
    let subtle = |s: &str| Line::styled(s.to_owned(), theme.fg(theme.subtle));
    let button = |key: &str, label: &str| {
        Line::from(vec![
            Span::styled(
                format!(" {key} "),
                Style::new()
                    .fg(theme.base().into())
                    .bg(theme.accent.into())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("  {label}"), theme.fg(theme.text)),
        ])
    };

    match &app.connection {
        ConnectionState::Starting | ConnectionState::Connecting => {
            lines.push(Line::styled(
                format!("{spin}  Connecting to Spotify…"),
                theme.fg(theme.accent),
            ));
        }
        ConnectionState::SignedOut { .. } => {
            if let Some(error) = &app.sign_in_error {
                lines.push(Line::styled(
                    error.clone(),
                    Style::new()
                        .fg(theme.error.into())
                        .add_modifier(Modifier::BOLD),
                ));
                lines.push(Line::default());
            }
            if !app.custom_client_id {
                setup_steps(&mut lines, theme);
                lines.push(Line::default());
                lines.push(Line::from(vec![
                    Span::styled("No time now? ", theme.fg(theme.muted)),
                    Span::styled("enter", theme.fg(theme.accent)),
                    Span::styled(
                        " tries the shared client ID, which Spotify often rate-limits.",
                        theme.fg(theme.muted),
                    ),
                ]));
            } else {
                lines.push(button("enter", "Sign in with Spotify"));
                lines.push(Line::default());
                lines.push(subtle(
                    "Ember plays music itself where Spotify allows it, or",
                ));
                lines.push(subtle(
                    "through the Spotify app. A Premium account is required.",
                ));
                lines.push(Line::default());
            }
            let id = if app.custom_client_id {
                Line::from(vec![
                    Span::styled("✓ ", theme.fg(theme.accent)),
                    Span::styled("Using your own client ID", theme.fg(theme.subtle)),
                    Span::styled("   i to change", theme.fg(theme.muted)),
                ])
            } else {
                Line::default()
            };
            lines.push(id);
        }
        ConnectionState::WaitingForBrowser {
            url,
            browser_opened,
        } => {
            lines.push(Line::styled(
                format!("{spin}  Waiting for you to approve Ember in your browser…"),
                theme.fg(theme.accent),
            ));
            lines.push(Line::default());
            if *browser_opened {
                lines.push(subtle(
                    "Didn't see a browser tab? Press enter to open it again,",
                ));
                lines.push(subtle("or c to copy the link."));
            } else {
                lines.push(text(
                    "Ember couldn't open a browser. Open this link to sign in:",
                ));
                lines.push(Line::default());
                lines.push(Line::styled(url.clone(), theme.fg(theme.accent)));
                lines.push(Line::default());
                lines.push(subtle("Press c to copy it."));
            }
        }
        ConnectionState::Reconnecting {
            message,
            retry_in_secs,
        } => {
            lines.push(Line::styled(
                format!("{spin}  {message}"),
                theme.fg(theme.warning),
            ));
            lines.push(subtle(&format!(
                "Trying again in {}. Press r to try now.",
                crate::engine::web::api::wait_text(std::time::Duration::from_secs(*retry_in_secs))
            )));
        }
        ConnectionState::Failed { message } if message.contains("press i") => {
            lines.push(Line::styled(
                "Spotify is rate-limiting the shared client ID",
                Style::new()
                    .fg(theme.warning.into())
                    .add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::default());
            setup_steps(&mut lines, theme);
        }
        ConnectionState::Failed { message } => {
            lines.push(Line::styled(
                "Something needs your attention",
                Style::new()
                    .fg(theme.error.into())
                    .add_modifier(Modifier::BOLD),
            ));
            lines.push(Line::default());
            lines.push(text(message));
            lines.push(Line::default());
            lines.push(subtle("Press r to try again or x to sign out."));
        }
        ConnectionState::Connected { .. } => {}
    }

    let lines_for_height = lines.clone();
    let paragraph = Paragraph::new(lines)
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: false });
    let text_height = wrapped_height(&lines_for_height, width);
    let logo_size = logo::size_for(area.height.saturating_sub(text_height + 2));
    let total = logo_size.height + 1 + text_height;
    let block = widgets::centered(area, width.max(logo_size.width), total);
    logo::draw(frame, app, theme, block, logo_size, now);
    let text_area = Rect {
        y: block.y + logo_size.height + 1,
        height: block.height.saturating_sub(logo_size.height + 1),
        ..widgets::centered(block, width, block.height)
    };
    frame.render_widget(paragraph, text_area);
}

/// Rows the lines take once wrapped to `width`.
fn wrapped_height(lines: &[Line], width: u16) -> u16 {
    let width = usize::from(width.max(1));
    lines
        .iter()
        .map(|l| l.width().div_ceil(width).max(1) as u16)
        .sum()
}

/// The one-time client ID setup, step by step, with the keys that help.
fn setup_steps(lines: &mut Vec<Line<'static>>, theme: &Theme) {
    let step = |n: &str, text: &str, key: &str, action: &str| {
        Line::from(vec![
            Span::styled(format!("{n}  "), theme.accent_style()),
            Span::styled(text.to_owned(), theme.fg(theme.text)),
            Span::styled(format!("   {key}"), theme.accent_style()),
            Span::styled(format!(" {action}"), theme.fg(theme.muted)),
        ])
    };
    let note = |text: String| Line::styled(text, theme.fg(theme.subtle));
    lines.push(Line::styled(
        "One-time setup: your own Spotify client ID (about 2 minutes)",
        widgets::bold().fg(theme.text.into()),
    ));
    lines.push(Line::default());
    lines.push(step(
        "1",
        "Log in to the Spotify developer dashboard",
        "o",
        "opens it",
    ));
    lines.push(step(
        "2",
        "Create app, name it Ember, Redirect URI:",
        "c",
        "copies it",
    ));
    lines.push(Line::styled(redirect_uri(), theme.accent_style()));
    lines.push(note("Tick \"Web API\", agree to the terms, Save.".into()));
    lines.push(step(
        "3",
        "Open the app's Settings, copy the Client ID",
        "i",
        "paste it",
    ));
    lines.push(note(
        "Under User Management, add the email of your Spotify account.".into(),
    ));
    lines.push(step("4", "Sign in", "enter", "opens Spotify"));
}
