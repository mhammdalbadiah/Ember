//! Everything the player can do, in one list: the command palette searches
//! it and the help screen shows it, so the two never disagree.

use crossterm::event::KeyCode;

use super::look::Look;

/// What choosing an entry does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// The same as pressing this key in the player.
    Key(KeyCode),
    /// Switch to this theme and keep it.
    Theme(Look),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub group: Group,
    pub label: String,
    /// The key that does it, as shown (the one from `config.toml` if changed).
    pub keys: String,
    /// Other words it's found by.
    pub also: &'static str,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Playback,
    Music,
    Looks,
    Ember,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Playback, Group::Music, Group::Looks, Group::Ember];

    pub fn name(self) -> &'static str {
        match self {
            Group::Playback => "Playback",
            Group::Music => "Music",
            Group::Looks => "Look",
            Group::Ember => "Ember",
        }
    }
}

fn key(group: Group, keys: &'static str, label: &str, also: &'static str, code: KeyCode) -> Entry {
    let keys = super::bindings::current().shown(code).unwrap_or(keys);
    Entry {
        group,
        label: label.to_owned(),
        keys: keys.to_owned(),
        also,
        action: Action::Key(code),
    }
}

/// Every entry, in the order the help screen shows them.
pub fn all() -> Vec<Entry> {
    use Group::*;
    use KeyCode::Char;
    let mut list = vec![
        key(
            Playback,
            "space",
            "Play / pause",
            "resume stop toggle",
            Char(' '),
        ),
        key(Playback, "n", "Next song", "skip forward", Char('n')),
        key(Playback, "p", "Previous song", "back", Char('p')),
        key(
            Playback,
            "g",
            "First song in the list",
            "go top restart playlist album beginning",
            Char('g'),
        ),
        key(
            Playback,
            "→",
            "Seek forward 5 s",
            "shift 15",
            KeyCode::Right,
        ),
        key(
            Playback,
            "←",
            "Seek back 5 s",
            "shift 15 rewind",
            KeyCode::Left,
        ),
        key(
            Playback,
            "0–9",
            "Jump to 0–90 %",
            "restart beginning",
            Char('0'),
        ),
        key(
            Playback,
            "]",
            "Next lyric line",
            "jump seek words",
            Char(']'),
        ),
        key(
            Playback,
            "[",
            "Lyric line again",
            "jump back previous words",
            Char('['),
        ),
        key(Playback, "+", "Volume up", "louder", Char('+')),
        key(Playback, "-", "Volume down", "quieter", Char('-')),
        key(Playback, "m", "Mute", "silence unmute", Char('m')),
        key(Playback, "s", "Shuffle", "random", Char('s')),
        key(Playback, "r", "Repeat: off, all, one", "loop", Char('r')),
        key(
            Playback,
            "z",
            "Sleep timer",
            "stop later bedtime",
            Char('z'),
        ),
        key(
            Music,
            "/",
            "Search Spotify",
            "find song artist album",
            Char('/'),
        ),
        key(
            Music,
            "l",
            "Library: open your playlists",
            "albums lists browse",
            Char('l'),
        ),
        key(Music, "a", "Open this album", "record songs", Char('a')),
        key(
            Music,
            "A",
            "Open this artist",
            "singer band more",
            Char('A'),
        ),
        key(
            Music,
            "h",
            "Your listening",
            "history stats top songs minutes streak",
            Char('h'),
        ),
        key(
            Music,
            "L",
            "Play Liked Songs",
            "favourites hearts",
            Char('L'),
        ),
        key(
            Music,
            "f",
            "Like / unlike this song",
            "heart save favourite",
            Char('f'),
        ),
        key(
            Music,
            "o",
            "Open a Spotify link",
            "paste url uri",
            Char('o'),
        ),
        key(
            Music,
            "tab",
            "Lyrics / up next",
            "queue words",
            KeyCode::Tab,
        ),
        key(
            Music,
            "d",
            "Play on another device",
            "speaker phone transfer",
            Char('d'),
        ),
        key(
            Looks,
            "v",
            "Song videos on / off",
            "canvas clip loop movie",
            Char('v'),
        ),
        key(Looks, "t", "Choose a theme", "style appearance", Char('t')),
    ];
    for look in Look::ALL {
        list.push(Entry {
            group: Looks,
            label: format!("Theme: {}", look.name()),
            keys: String::new(),
            also: look.blurb(),
            action: Action::Theme(look),
        });
    }
    list.extend([
        key(Ember, "?", "Keys and help", "shortcuts", Char('?')),
        key(
            Ember,
            "E",
            "Let Ember play music itself",
            "speaker built-in",
            Char('E'),
        ),
        key(Ember, "X", "Sign out", "log out logout account", Char('X')),
        key(Ember, "q", "Quit", "exit close", Char('q')),
    ]);
    list
}

/// How well `query` matches `text`: every query letter in order, with
/// points for word starts and runs. None when it doesn't match.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut bonus = 0;
    let mut penalty = 0;
    let mut letters = 0;
    let mut at = 0;
    let mut last: Option<usize> = None;
    for q in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let starts = |i: usize| i == 0 || !text[i - 1].is_alphanumeric();
        // Prefer running on from the last letter, then the start of a
        // word, then anywhere.
        let follows = last.map(|l| l + 1).filter(|&i| text.get(i) == Some(&q));
        let found = follows
            .or_else(|| (at..text.len()).find(|&i| text[i] == q && starts(i)))
            .or_else(|| (at..text.len()).find(|&i| text[i] == q))?;
        let word_start = starts(found);
        if word_start {
            bonus += 6;
        } else if last.is_some_and(|l| l + 1 == found) {
            bonus += 4;
        }
        // Earlier is better, a little.
        penalty += (found as i32).min(20) / 5;
        letters += 1;
        last = Some(found);
        at = found + 1;
    }
    // Letters scattered through the text aren't a match: most of them must
    // start a word or follow the last one.
    (bonus >= 4 * letters).then_some(bonus - penalty)
}

/// The entries that match `query`, best first; all of them for no query.
pub fn matching(query: &str) -> Vec<Entry> {
    let query = query.trim();
    let entries = all();
    if query.is_empty() {
        return entries;
    }
    let mut scored: Vec<(i32, usize, Entry)> = entries
        .into_iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let label = score(query, &e.label);
            // Extra words count, but less than the label.
            let also = score(query, e.also).map(|s| s / 2);
            let key = (!e.keys.is_empty() && e.keys == query).then_some(100);
            let best = label.max(also).max(key)?;
            Some((best, i, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_letters_in_order() {
        assert!(score("nex", "Next song").is_some());
        assert!(score("tx", "Next").is_none());
        assert_eq!(matching("")[0].label, "Play / pause");
        assert_eq!(matching("vinyl")[0].action, Action::Theme(Look::Vinyl));
        assert_eq!(matching("like")[0].keys, "f");
        assert_eq!(matching("log out")[0].keys, "X");
        assert!(matching("qqqqzzz").is_empty());
        assert_eq!(matching("liked")[0].label, "Play Liked Songs");
        let sl: Vec<String> = matching("sl").into_iter().map(|e| e.label).collect();
        assert_eq!(sl[0], "Sleep timer");
        assert!(!sl.contains(&"Shuffle".to_owned()), "{sl:?}");
    }

    #[test]
    fn a_key_finds_its_entry() {
        assert_eq!(matching("L")[0].label, "Play Liked Songs");
    }

    #[test]
    fn every_theme_is_listed() {
        let themes = all()
            .iter()
            .filter(|e| matches!(e.action, Action::Theme(_)))
            .count();
        assert_eq!(themes, Look::ALL.len());
    }
}
