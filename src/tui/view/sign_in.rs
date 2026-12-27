//! The welcome screen: sign-in, connection progress and errors.

use std::time::Instant;

use ratatui::{Frame, layout::Rect, text::Line};

use super::{
    valley::{self, Fact},
    widgets,
};
use crate::{
    config::redirect_uri,
    engine::ConnectionState,
    tui::{app::App, theme::Theme},
};

pub fn draw(frame: &mut Frame, app: &mut App, theme: &Theme, area: Rect, now: Instant) {
    let area = widgets::inset(area, 2, 1);
    let spin = widgets::spinner(now.duration_since(app.started).as_millis());
    let mut role = "Spotify in your terminal.".to_owned();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut facts = Vec::new();
    let subtle = |s: &str| Line::styled(s.to_owned(), theme.fg(theme.subtle));
    let strong = |s: String, colour| Line::styled(s, widgets::bold().fg(colour));

    match &app.connection {
        ConnectionState::Starting | ConnectionState::Connecting => {
            role = format!("{spin} Connecting to Spotify");
        }
        ConnectionState::SignedOut { .. } => {
            if let Some(error) = &app.sign_in_error {
                lines.push(strong(error.clone(), theme.error.into()));
            }
            if app.custom_client_id {
                lines.push(subtle(
                    "Ember plays music itself where Spotify allows it, or through the",
                ));
                lines.push(subtle("Spotify app. You need a Premium account."));
                facts.push(fact("enter", "Sign in with Spotify", "opens your browser"));
                facts.push(fact("i", "Change your client ID", "using your own ✓"));
            } else {
                setup_steps(&mut lines, &mut facts, theme);
                facts.push(fact("enter", "Skip this for now", "shared ID, often busy"));
            }
        }
        ConnectionState::WaitingForBrowser {
            url,
            browser_opened,
        } => {
            role = format!("{spin} Waiting for you to approve Ember in your browser");
            if !*browser_opened {
                lines.push(subtle(
                    "Ember couldn't open a browser. Open this link to sign in:",
                ));
                // The whole link, over as many rows as it takes.
                let width = usize::from(area.width.min(76)).max(1);
                let letters: Vec<char> = url.chars().collect();
                for part in letters.chunks(width) {
                    lines.push(strong(part.iter().collect(), theme.sky.into()));
                }
            }
            facts.push(fact(
                "enter",
                "Open the browser again",
                "no tab? press this",
            ));
            facts.push(fact("c", "Copy the link", "to paste it yourself"));
        }
        ConnectionState::Reconnecting {
            message,
            retry_in_secs,
        } => {
            role = format!("{spin} {message}");
            let wait = std::time::Duration::from_secs(*retry_in_secs);
            facts.push(fact(
                "r",
                "Try again now",
                &format!("in {}", crate::engine::web::api::wait_text(wait)),
            ));
        }
        ConnectionState::Failed { message } if message.contains("press i") => {
            lines.push(strong(
                "Spotify is rate-limiting the shared client ID.".into(),
                theme.warning.into(),
            ));
            setup_steps(&mut lines, &mut facts, theme);
        }
        ConnectionState::Failed { message } => {
            role = "Something needs your attention.".to_owned();
            lines.extend(
                wrap(message, usize::from(area.width.min(76)))
                    .into_iter()
                    .map(|l| strong(l, theme.error.into())),
            );
            facts.push(fact("r", "Try again", ""));
            facts.push(fact("x", "Sign out", "and start over"));
        }
        ConnectionState::Connected { .. } => {}
    }
    valley::hero(frame, app, theme, area, "Ember", &role, &lines, &facts, now);
}

fn fact(key: &str, text: &str, more: &str) -> Fact {
    Fact {
        key: key.to_owned(),
        text: text.to_owned(),
        more: more.to_owned(),
        control: None,
    }
}

/// `text` in lines of at most `width` columns, broken between words.
fn wrap(text: &str, width: usize) -> Vec<String> {
    use unicode_width::UnicodeWidthStr;
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(last) if last.width() + 1 + word.width() <= width => {
                last.push(' ');
                last.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// The one-time client ID setup, step by step, with the keys that help.
fn setup_steps(lines: &mut Vec<Line<'static>>, facts: &mut Vec<Fact>, theme: &Theme) {
    lines.push(Line::styled(
        "One-time setup: your own Spotify client ID, about 2 minutes.",
        theme.fg(theme.text),
    ));
    facts.push(fact(
        "o",
        "Open the Spotify dashboard",
        "log in, press Create app",
    ));
    facts.push(fact("c", "Copy the redirect URI", &redirect_uri()));
    facts.push(fact("", "Tick Web API and save", "name the app Ember"));
    facts.push(fact("i", "Paste the app's client ID", "from its Settings"));
    facts.push(fact(
        "",
        "Add your account's email",
        "under User Management",
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_between_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert!(wrap("", 7).is_empty());
        assert_eq!(wrap("incomprehensible", 4), ["incomprehensible"]);
    }
}
