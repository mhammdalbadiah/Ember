//! The player's keys, as changed in `config.toml`.
//!
//! The player itself only knows its built-in keys. A changed key is turned
//! into the built-in key of its action before the player sees it, and the
//! action's old key is freed (it does nothing, unless another action takes
//! it). The help screen and the palette show the keys in use.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::OnceLock,
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::settings::Keys;

/// An action that can have its own keys: its name in `config.toml`, the
/// key the player knows it by, and every built-in key it frees when moved.
struct Def {
    name: &'static str,
    code: KeyCode,
    defaults: &'static [KeyCode],
}

const fn def(name: &'static str, code: KeyCode, defaults: &'static [KeyCode]) -> Def {
    Def {
        name,
        code,
        defaults,
    }
}

use KeyCode::{BackTab, Char, Down, F, Left, Right, Tab, Up};

const DEFS: &[Def] = &[
    def("play_pause", Char(' '), &[Char(' '), Char('k')]),
    def("next", Char('n'), &[Char('n')]),
    def("previous", Char('p'), &[Char('p')]),
    def("first_song", Char('g'), &[Char('g'), KeyCode::Home]),
    def("seek_forward", Right, &[Right, Char('.')]),
    def("seek_back", Left, &[Left, Char(',')]),
    def("volume_up", Char('+'), &[Char('+'), Char('='), Up]),
    def("volume_down", Char('-'), &[Char('-'), Char('_'), Down]),
    def("mute", Char('m'), &[Char('m')]),
    def("shuffle", Char('s'), &[Char('s')]),
    def("repeat", Char('r'), &[Char('r')]),
    def("sleep_timer", Char('z'), &[Char('z')]),
    def("search", Char('/'), &[Char('/')]),
    def("library", Char('l'), &[Char('l')]),
    def("liked_songs", Char('L'), &[Char('L')]),
    def("like", Char('f'), &[Char('f')]),
    def("open_link", Char('o'), &[Char('o')]),
    def("lyrics_queue", Tab, &[Tab, BackTab]),
    def("devices", Char('d'), &[Char('d')]),
    def("listening", Char('h'), &[Char('h')]),
    def("album", Char('a'), &[Char('a')]),
    def("artist", Char('A'), &[Char('A')]),
    def("next_line", Char(']'), &[Char(']')]),
    def("previous_line", Char('['), &[Char('[')]),
    def("videos", Char('v'), &[Char('v')]),
    def("themes", Char('t'), &[Char('t')]),
    def("palette", Char(':'), &[Char(':')]),
    def("help", Char('?'), &[Char('?'), F(1)]),
    def("speaker", Char('E'), &[Char('E')]),
    def("sign_out", Char('X'), &[Char('X')]),
    def("quit", Char('q'), &[Char('q')]),
];

/// The names `config.toml` accepts under `[keys]`.
#[cfg(test)]
fn action_names() -> impl Iterator<Item = &'static str> {
    DEFS.iter().map(|d| d.name)
}

/// A key as written in `config.toml`, with only the modifiers that matter:
/// shift is part of a letter (`L`), so it only counts for other keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Spec {
    code: KeyCode,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl Spec {
    fn of(key: &KeyEvent) -> Spec {
        let m = key.modifiers;
        let code = match key.code {
            // Some terminals send shift+tab as Tab with shift.
            Tab if m.contains(KeyModifiers::SHIFT) => BackTab,
            code => code,
        };
        Spec {
            code,
            ctrl: m.contains(KeyModifiers::CONTROL),
            alt: m.contains(KeyModifiers::ALT),
            shift: m.contains(KeyModifiers::SHIFT) && !matches!(code, Char(_) | BackTab),
        }
    }

    fn plain(&self) -> bool {
        !self.ctrl && !self.alt
    }
}

/// Read a key name such as `j`, `J`, `space`, `ctrl+n` or `shift+right`.
fn parse_key(text: &str) -> Result<Spec, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("an empty key".into());
    }
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut rest = text;
    // "+" on its own (or at the end, as in "ctrl++") is the plus key.
    while let Some((head, tail)) = rest.split_once('+').filter(|(_, t)| !t.is_empty()) {
        match head.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" | "meta" => alt = true,
            "shift" => shift = true,
            _ => break,
        }
        rest = tail;
    }
    let mut chars = rest.chars();
    let code = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            if shift && c.is_alphabetic() {
                shift = false;
                Char(c.to_uppercase().next().unwrap_or(c))
            } else {
                Char(c)
            }
        }
        _ => match rest.to_ascii_lowercase().as_str() {
            "space" | "spacebar" => Char(' '),
            "tab" if shift => {
                shift = false;
                BackTab
            }
            "tab" => Tab,
            "backtab" => BackTab,
            "enter" | "return" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            "backspace" => KeyCode::Backspace,
            "delete" | "del" => KeyCode::Delete,
            "insert" => KeyCode::Insert,
            "left" => Left,
            "right" => Right,
            "up" => Up,
            "down" => Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            "plus" => Char('+'),
            "minus" => Char('-'),
            f if f.starts_with('f')
                && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) =>
            {
                F(f[1..].parse().unwrap_or(1))
            }
            _ => return Err(format!("'{text}' isn't a key Ember knows")),
        },
    };
    if ctrl && code == Char('c') {
        return Err("ctrl+c always quits".into());
    }
    let shift = shift && !matches!(code, Char(_));
    Ok(Spec {
        code,
        ctrl,
        alt,
        shift,
    })
}

/// How a key is shown on the help screen.
fn show(spec: &Spec) -> String {
    let name = match spec.code {
        Char(' ') => "space".to_owned(),
        Char(c) => c.to_string(),
        Tab => "tab".into(),
        BackTab => "shift+tab".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Backspace => "bksp".into(),
        KeyCode::Delete => "del".into(),
        KeyCode::Insert => "ins".into(),
        Left => "←".into(),
        Right => "→".into(),
        Up => "↑".into(),
        Down => "↓".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pgup".into(),
        KeyCode::PageDown => "pgdn".into(),
        F(n) => format!("F{n}"),
        _ => "?".into(),
    };
    let mut out = String::new();
    if spec.ctrl {
        out.push_str("ctrl+");
    }
    if spec.alt {
        out.push_str("alt+");
    }
    if spec.shift {
        out.push_str("shift+");
    }
    out.push_str(&name);
    out
}

/// The keys in use. Empty (the built-in keys) unless `config.toml` changes some.
#[derive(Debug, Default, Clone)]
pub struct Bindings {
    /// A changed key and the built-in key of its action.
    map: HashMap<Spec, KeyCode>,
    /// Built-in keys whose action moved to another key.
    freed: HashSet<KeyCode>,
    /// What the help screen shows for an action, by its built-in key.
    shown: HashMap<KeyCode, String>,
}

impl Bindings {
    /// Read `[keys]`. Mistakes are left out and described.
    pub fn from_settings(keys: &BTreeMap<String, Keys>) -> (Bindings, Vec<String>) {
        let mut bindings = Bindings::default();
        let mut problems = Vec::new();
        let mut owner: HashMap<Spec, &str> = HashMap::new();
        for (name, keys) in keys {
            let Some(def) = DEFS.iter().find(|d| d.name == name.as_str()) else {
                let names: Vec<&str> = DEFS.iter().map(|d| d.name).collect();
                problems.push(format!(
                    "keys: no action called '{name}' (they are: {})",
                    names.join(", ")
                ));
                continue;
            };
            let mut specs = Vec::new();
            for key in keys.list() {
                match parse_key(key) {
                    Ok(spec) => {
                        if let Some(other) = owner.insert(spec, def.name) {
                            problems.push(format!(
                                "keys: '{key}' is set for both {other} and {name}; {name} gets it"
                            ));
                        }
                        specs.push(spec);
                    }
                    Err(why) => problems.push(format!("keys.{name}: {why}")),
                }
            }
            if specs.is_empty() {
                continue;
            }
            bindings.freed.extend(def.defaults.iter().copied());
            bindings.shown.insert(
                def.code,
                specs.iter().map(show).collect::<Vec<_>>().join(" "),
            );
            for spec in specs {
                bindings.map.insert(spec, def.code);
            }
        }
        (bindings, problems)
    }

    /// The key the player should act on for `key`, or `None` when the key
    /// was freed and now does nothing.
    pub fn translate(&self, key: KeyEvent) -> Option<KeyEvent> {
        if self.map.is_empty() {
            return Some(key);
        }
        let spec = Spec::of(&key);
        if let Some(code) = self.map.get(&spec) {
            return Some(KeyEvent::new(*code, KeyModifiers::NONE));
        }
        if spec.plain() && self.freed.contains(&spec.code) {
            return None;
        }
        Some(key)
    }

    /// The keys shown for the action the player knows by `code`, when
    /// they were changed.
    pub fn shown(&self, code: KeyCode) -> Option<&str> {
        self.shown.get(&code).map(String::as_str)
    }
}

static CURRENT: OnceLock<Bindings> = OnceLock::new();

/// Use `bindings` for this run. Only the first call counts.
pub fn configure(bindings: Bindings) {
    let _ = CURRENT.set(bindings);
}

/// The keys in use.
pub fn current() -> &'static Bindings {
    static NONE: OnceLock<Bindings> = OnceLock::new();
    CURRENT
        .get()
        .unwrap_or_else(|| NONE.get_or_init(Bindings::default))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Keys> {
        pairs
            .iter()
            .map(|(name, keys)| {
                (
                    (*name).to_owned(),
                    Keys::Many(keys.iter().map(|k| (*k).to_owned()).collect()),
                )
            })
            .collect()
    }

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn parses_key_names() {
        let p = |t| parse_key(t).map(|s| (s.code, s.ctrl, s.alt, s.shift));
        assert_eq!(p("j"), Ok((Char('j'), false, false, false)));
        assert_eq!(p("J"), Ok((Char('J'), false, false, false)));
        assert_eq!(p("shift+j"), Ok((Char('J'), false, false, false)));
        assert_eq!(p("ctrl+n"), Ok((Char('n'), true, false, false)));
        assert_eq!(p("Ctrl+Alt+Right"), Ok((Right, true, true, false)));
        assert_eq!(p("shift+right"), Ok((Right, false, false, true)));
        assert_eq!(p("space"), Ok((Char(' '), false, false, false)));
        assert_eq!(p("+"), Ok((Char('+'), false, false, false)));
        assert_eq!(p("ctrl++"), Ok((Char('+'), true, false, false)));
        assert_eq!(p("shift+tab"), Ok((BackTab, false, false, false)));
        assert_eq!(p("f5"), Ok((F(5), false, false, false)));
        assert!(p("f13").is_err());
        assert!(p("spc").is_err());
        assert!(p("").is_err());
        assert!(p("ctrl+c").is_err());
    }

    #[test]
    fn a_moved_key_does_the_action_and_frees_the_old_one() {
        let (b, problems) = Bindings::from_settings(&keys(&[("next", &["j"])]));
        assert!(problems.is_empty(), "{problems:?}");
        let next = b.translate(press(Char('j'), KeyModifiers::NONE)).unwrap();
        assert_eq!(next.code, Char('n'));
        assert_eq!(b.translate(press(Char('n'), KeyModifiers::NONE)), None);
        // Other keys are untouched.
        let p = press(Char('p'), KeyModifiers::NONE);
        assert_eq!(b.translate(p), Some(p));
        assert_eq!(b.shown(Char('n')), Some("j"));
    }

    #[test]
    fn a_freed_key_can_be_taken_by_another_action() {
        let (b, _) = Bindings::from_settings(&keys(&[("next", &["j"]), ("search", &["n"])]));
        let n = b.translate(press(Char('n'), KeyModifiers::NONE)).unwrap();
        assert_eq!(n.code, Char('/'));
    }

    #[test]
    fn modifiers_must_match() {
        let (b, _) = Bindings::from_settings(&keys(&[
            ("next", &["ctrl+right"]),
            ("seek_forward", &["shift+l"]),
        ]));
        let skip = b.translate(press(Right, KeyModifiers::CONTROL)).unwrap();
        assert_eq!((skip.code, skip.modifiers), (Char('n'), KeyModifiers::NONE));
        // Plain right was freed by moving seek_forward.
        assert_eq!(b.translate(press(Right, KeyModifiers::NONE)), None);
        let seek = b.translate(press(Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!((seek.code, seek.modifiers), (Right, KeyModifiers::NONE));
    }

    #[test]
    fn mistakes_are_reported_and_skipped() {
        let (b, problems) =
            Bindings::from_settings(&keys(&[("nxt", &["j"]), ("next", &["j", "bogus"])]));
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("'nxt'")));
        assert!(problems.iter().any(|p| p.contains("bogus")));
        assert_eq!(
            b.translate(press(Char('j'), KeyModifiers::NONE))
                .unwrap()
                .code,
            Char('n')
        );
    }

    #[test]
    fn several_keys_show_together() {
        let (b, _) = Bindings::from_settings(&keys(&[("previous", &["k", "shift+left"])]));
        assert_eq!(b.shown(Char('p')), Some("k shift+←"));
    }

    #[test]
    fn no_settings_change_nothing() {
        let b = Bindings::default();
        let key = press(Char('n'), KeyModifiers::NONE);
        assert_eq!(b.translate(key), Some(key));
        assert_eq!(b.shown(Char('n')), None);
    }

    #[test]
    fn every_name_is_in_the_template() {
        for name in action_names() {
            assert!(
                crate::settings::TEMPLATE.contains(&format!("# {name} ")),
                "{name}"
            );
        }
    }
}
