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
    engine::ConnectionState,
    tui::{app::App, theme::Theme},
};

pub fn draw(frame: &mut Frame, app: &App, theme: &Theme, area: Rect, now: Instant) {
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let width = area.width.saturating_sub(4).min(68);

    let mut lines = logo::lines(theme.bg);
    lines.push(Line::default());
    lines.push(Line::styled("e m b e r", theme.accent_style()));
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
            lines.push(button("enter", "Sign in with Spotify"));
            lines.push(Line::default());
            lines.push(subtle(
                "Ember controls the Spotify app on this computer or any",
            ));
            lines.push(subtle("of your devices. A Premium account is required."));
            lines.push(Line::default());
            let id = if app.custom_client_id {
                Line::from(vec![
                    Span::styled("✓ ", theme.fg(theme.accent)),
                    Span::styled("Using your own client ID", theme.fg(theme.subtle)),
                    Span::styled("   i to change", theme.fg(theme.muted)),
                ])
            } else {
                Line::from(vec![
                    Span::styled("Tip: ", theme.fg(theme.warning)),
                    Span::styled(
                        "press i to use your own client ID (avoids rate limits).",
                        theme.fg(theme.muted),
                    ),
                ])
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
                "Trying again in {retry_in_secs} s. Press r to try now."
            )));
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
    let height = wrapped_height(&lines_for_height, width);
    frame.render_widget(paragraph, widgets::centered(area, width, height));
}

/// Rows the lines take once wrapped to `width`.
fn wrapped_height(lines: &[Line], width: u16) -> u16 {
    let width = usize::from(width.max(1));
    lines
        .iter()
        .map(|l| l.width().div_ceil(width).max(1) as u16)
        .sum()
}
