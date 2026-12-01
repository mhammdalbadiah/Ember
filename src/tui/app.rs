//! Player state and input handling.
//!
//! [`App`] never does I/O. Input and engine events update the state and queue
//! [`Effect`]s, which the event loop carries out. That keeps every key press
//! instant and makes the behaviour testable without a terminal.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use crossterm::event::{
    Event as TermEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::{Position, Rect, Size};
use ratatui_image::protocol::Protocol;

use super::{
    input::Input,
    lyrics::Lyrics,
    media::{Cover, Loaded},
    playback::{PlayStatus, Playback},
    theme::{AccentFade, DEFAULT_ACCENT, Theme},
};
use crate::{
    config::{DASHBOARD_URL, is_valid_client_id, redirect_uri},
    engine::{
        CatalogItem, CatalogKind, Command, ConnectionState, DeviceInfo, Event, TrackInfo, volume,
    },
    spotify::SpotifyLink,
};

const SEEK_STEP_MS: i64 = 5_000;
const SEEK_BIG_STEP_MS: i64 = 15_000;
const VOLUME_STEP: u8 = 5;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(280);
const NOTICE_TIME: Duration = Duration::from_secs(4);
const CACHE_SIZE: usize = 24;

/// Work for the event loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Engine(Command),
    FetchCover(String),
    FetchLyrics(TrackInfo),
    OpenUrl(String),
    Copy(String),
    SetTitle(String),
}

/// What the right-hand panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Panel {
    #[default]
    Lyrics,
    Queue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Search(Search),
    Library { filter: Input, selected: usize },
    Devices { selected: usize },
    Link { input: Input, error: Option<String> },
    ClientId { input: Input, error: Option<String> },
    Help,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Search {
    pub input: Input,
    pub results: Vec<CatalogItem>,
    pub selected: usize,
    /// The query the results belong to.
    pub shown_query: String,
    pub loading: bool,
    pub due: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub kind: NoticeKind,
    pub until: Instant,
}

/// The cover on screen and its terminal encoding.
pub struct CoverState {
    pub url: String,
    pub cover: Arc<Cover>,
    pub encoded: Option<(Size, Protocol)>,
    pub pending: Option<Size>,
}

/// The logo encoded for terminal graphics: every animation frame at one size.
#[derive(Default)]
pub struct LogoState {
    pub encoded: Option<(Size, Vec<Protocol>)>,
    pub pending: Option<Size>,
}

/// Screen areas recorded while drawing, for mouse clicks.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    pub progress: Option<Rect>,
    /// The cell size the cover should be encoded at.
    pub cover: Option<Size>,
    /// The cell size the logo should be encoded at.
    pub logo: Option<Size>,
}

pub struct App {
    pub connection: ConnectionState,
    pub username: Option<String>,
    pub playback: Playback,
    pub devices: Vec<DeviceInfo>,
    pub custom_client_id: bool,
    pub lyrics: Lyrics,
    pub queue: Option<Vec<TrackInfo>>,
    pub panel: Panel,
    pub overlay: Option<Overlay>,
    pub notice: Option<Notice>,
    pub playlists: Option<Vec<CatalogItem>>,
    pub cover: Option<CoverState>,
    pub covers_enabled: bool,
    /// The terminal shows real images (kitty, sixel or iTerm2 graphics).
    pub graphics: bool,
    /// Covers drawn with sixel or iTerm2 can't be overdrawn by pop-ups.
    pub cover_blocks_overlays: bool,
    pub logo: LogoState,
    /// Whether the logo flickers. Off for sixel and iTerm2, which would
    /// resend the whole image every frame.
    pub logo_animated: bool,
    /// Why the last sign-in failed, shown on the sign-in screen.
    pub sign_in_error: Option<String>,
    pub hits: Hits,
    pub started: Instant,
    paint_background: bool,
    accent: AccentFade,
    muted_volume: Option<u8>,
    cover_cache: Cache<Arc<Cover>>,
    lyrics_cache: Cache<Lyrics>,
    effects: Vec<Effect>,
    quitting: bool,
}

impl App {
    pub fn new(custom_client_id: bool, covers_enabled: bool, paint_background: bool) -> Self {
        Self {
            connection: ConnectionState::Starting,
            username: None,
            playback: Playback::default(),
            devices: Vec::new(),
            custom_client_id,
            lyrics: Lyrics::NotFound,
            queue: None,
            panel: Panel::default(),
            overlay: None,
            notice: None,
            playlists: None,
            cover: None,
            covers_enabled,
            graphics: false,
            cover_blocks_overlays: false,
            logo: LogoState::default(),
            logo_animated: true,
            sign_in_error: None,
            hits: Hits::default(),
            started: Instant::now(),
            paint_background,
            accent: AccentFade::new(DEFAULT_ACCENT),
            muted_volume: None,
            cover_cache: Cache::default(),
            lyrics_cache: Cache::default(),
            effects: Vec::new(),
            quitting: false,
        }
    }

    pub fn theme(&self, now: Instant) -> Theme {
        Theme::new(self.accent.current(now), self.paint_background)
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn quitting(&self) -> bool {
        self.quitting
    }

    /// Whether the player (rather than the sign-in screen) is showing.
    pub fn in_player(&self) -> bool {
        matches!(self.connection, ConnectionState::Connected { .. })
            || (matches!(self.connection, ConnectionState::Reconnecting { .. })
                && self.username.is_some())
    }

    pub fn is_connected(&self) -> bool {
        matches!(self.connection, ConnectionState::Connected { .. })
    }

    /// When the loop should wake up next even without input.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let frame = self.is_animating(now).then(|| now + frame_interval(self));
        let search = match &self.overlay {
            Some(Overlay::Search(s)) => s.due,
            _ => None,
        };
        [frame, search, self.notice.as_ref().map(|n| n.until)]
            .into_iter()
            .flatten()
            .min()
    }

    fn is_animating(&self, now: Instant) -> bool {
        let logo_visible = !self.in_player() || self.playback.track.is_none();
        (logo_visible && self.logo_animated)
            || self.playback.is_playing()
            || self.accent.is_animating(now)
            || matches!(self.playback.status, PlayStatus::Loading)
            || matches!(
                self.connection,
                ConnectionState::Starting
                    | ConnectionState::Connecting
                    | ConnectionState::WaitingForBrowser { .. }
                    | ConnectionState::Reconnecting { .. }
            )
            || matches!(&self.overlay, Some(Overlay::Search(s)) if s.loading)
            || matches!(&self.overlay, Some(Overlay::Library { .. }) if self.playlists.is_none())
    }

    /// Timers: search debounce and notice expiry.
    pub fn on_tick(&mut self, now: Instant) {
        if let Some(Overlay::Search(search)) = &mut self.overlay
            && search.due.is_some_and(|due| due <= now)
        {
            search.due = None;
            let query = search.input.trimmed().to_owned();
            if !query.is_empty() && query != search.shown_query {
                search.loading = true;
                self.effects.push(Effect::Engine(Command::Search(query)));
            }
        }
        if self.notice.as_ref().is_some_and(|n| n.until <= now) {
            self.notice = None;
        }
    }

    // ---- engine events -------------------------------------------------

    pub fn on_engine(&mut self, event: Event, now: Instant) {
        match event {
            Event::Connection(state) => self.on_connection(state, now),
            Event::Playback(update) => {
                let changed = self.playback.apply(update, now);
                if changed {
                    self.on_track_changed(now);
                }
            }
            Event::Devices(devices) => {
                self.devices = devices;
                if let Some(Overlay::Devices { selected }) = &mut self.overlay {
                    *selected = (*selected).min(self.devices.len().saturating_sub(1));
                }
            }
            Event::ClientId { custom } => self.custom_client_id = custom,
            Event::SearchResults { query, items } => {
                if let Some(Overlay::Search(search)) = &mut self.overlay
                    && search.input.trimmed() == query
                {
                    search.results = items;
                    search.shown_query = query;
                    search.selected = 0;
                    search.loading = false;
                }
            }
            Event::Playlists(items) => self.playlists = Some(items),
            Event::Queue(tracks) => self.queue = Some(tracks),
            Event::Notice(text) => self.info(text, now),
            Event::Stopped => self.quitting = true,
        }
    }

    fn on_connection(&mut self, state: ConnectionState, now: Instant) {
        match &state {
            ConnectionState::Connected { username } => {
                self.username = Some(username.clone());
                self.sign_in_error = None;
            }
            ConnectionState::Reconnecting { .. } => {}
            ConnectionState::SignedOut { message } => {
                self.username = None;
                self.playlists = None;
                // Kept on the sign-in screen, not a toast that's easy to miss.
                if message.is_some() {
                    self.sign_in_error = message.clone();
                }
            }
            _ => self.username = None,
        }
        if !matches!(
            state,
            ConnectionState::Connected { .. } | ConnectionState::Reconnecting { .. }
        ) {
            let volume = self.playback.volume;
            self.playback = Playback::default();
            self.playback.volume = volume;
            self.on_track_changed(now);
            // Pop-ups that need a connection make no sense on the sign-in screen.
            if !matches!(self.overlay, Some(Overlay::ClientId { .. } | Overlay::Help)) {
                self.overlay = None;
            }
        }
        self.connection = state;
    }

    fn on_track_changed(&mut self, now: Instant) {
        self.queue = None;
        let Some(track) = self.playback.track.clone() else {
            self.cover = None;
            self.lyrics = Lyrics::NotFound;
            self.accent.set(DEFAULT_ACCENT, now);
            self.effects.push(Effect::SetTitle("Ember".into()));
            return;
        };
        self.effects.push(Effect::SetTitle(format!(
            "{} · {} — Ember",
            track.title,
            track.artist_line()
        )));

        self.lyrics = match self.lyrics_cache.get(&track.uri) {
            Some(lyrics) => lyrics.clone(),
            None => {
                self.effects.push(Effect::FetchLyrics(track.clone()));
                Lyrics::Loading
            }
        };

        match track.art_url.clone() {
            Some(url) if self.cover.as_ref().is_some_and(|c| c.url == url) => {}
            Some(url) => {
                self.cover = None;
                match self.cover_cache.get(&url).cloned() {
                    Some(cover) => self.show_cover(url, cover, now),
                    // Fetched even with covers hidden: the accent colour needs it.
                    None => self.effects.push(Effect::FetchCover(url)),
                }
            }
            None => {
                self.cover = None;
                self.accent.set(DEFAULT_ACCENT, now);
            }
        }

        if self.panel == Panel::Queue {
            self.effects.push(Effect::Engine(Command::LoadQueue));
        }
    }

    fn show_cover(&mut self, url: String, cover: Arc<Cover>, now: Instant) {
        self.accent.set(cover.accent.unwrap_or(DEFAULT_ACCENT), now);
        self.cover = Some(CoverState {
            url,
            cover,
            encoded: None,
            pending: None,
        });
    }

    // ---- background results --------------------------------------------

    pub fn on_loaded(&mut self, loaded: Loaded, now: Instant) {
        let current_art = self.playback.track.as_ref().and_then(|t| t.art_url.clone());
        match loaded {
            Loaded::Cover { url, cover } => {
                let Some(cover) = cover else {
                    if current_art.as_deref() == Some(&url) {
                        self.accent.set(DEFAULT_ACCENT, now);
                    }
                    return;
                };
                self.cover_cache.put(url.clone(), cover.clone());
                if current_art.as_deref() == Some(&url) {
                    self.show_cover(url, cover, now);
                }
            }
            Loaded::Encoded {
                url,
                size,
                protocol,
            } => {
                if let Some(state) = &mut self.cover
                    && state.url == url
                {
                    if state.pending == Some(size) {
                        state.pending = None;
                    }
                    if let Some(protocol) = protocol {
                        state.encoded = Some((size, protocol));
                    }
                }
            }
            Loaded::Logo { size, frames } => {
                if self.logo.pending == Some(size) {
                    self.logo.pending = None;
                }
                if !frames.is_empty() {
                    self.logo.encoded = Some((size, frames));
                }
            }
            Loaded::Lyrics { uri, lyrics } => {
                if self.playback.track.as_ref().is_some_and(|t| t.uri == uri) {
                    self.lyrics = lyrics.clone();
                }
                self.lyrics_cache.put(uri, lyrics);
            }
        }
    }

    /// After drawing: the cover encoding the view asked for, if it isn't
    /// already available or on its way.
    pub fn wanted_encoding(&mut self) -> Option<(String, Arc<Cover>, Size)> {
        let size = self.hits.cover?;
        let state = self.cover.as_mut()?;
        let have = state.encoded.as_ref().map(|(s, _)| *s);
        if have == Some(size) || state.pending == Some(size) || !self.covers_enabled {
            return None;
        }
        state.pending = Some(size);
        Some((state.url.clone(), state.cover.clone(), size))
    }

    /// After drawing: the logo size to encode, if not already done or underway.
    pub fn wanted_logo_encoding(&mut self) -> Option<Size> {
        let size = self.hits.logo?;
        let have = self.logo.encoded.as_ref().map(|(s, _)| *s);
        if have == Some(size) || self.logo.pending == Some(size) {
            return None;
        }
        self.logo.pending = Some(size);
        Some(size)
    }

    // ---- input ---------------------------------------------------------

    pub fn on_terminal(&mut self, event: TermEvent, now: Instant) {
        match event {
            TermEvent::Key(key) if key.kind != KeyEventKind::Release => self.on_key(key, now),
            TermEvent::Paste(text) => self.on_paste(&text, now),
            TermEvent::Mouse(mouse) => self.on_mouse(mouse, now),
            _ => {}
        }
    }

    fn on_key(&mut self, key: KeyEvent, now: Instant) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('c')) {
            self.quit();
            return;
        }
        if self.overlay.is_some() {
            self.on_overlay_key(key, now);
        } else if self.in_player() {
            self.on_player_key(key, now);
        } else {
            self.on_sign_in_key(key);
        }
    }

    fn on_player_key(&mut self, key: KeyEvent, now: Instant) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char('q') => self.quit(),
            KeyCode::Char(' ') | KeyCode::Char('k') => self.play_pause(now),
            KeyCode::Char('n') => self.command(Command::Next),
            KeyCode::Char('p') => self.command(Command::Previous),
            KeyCode::Right if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.command(Command::Next)
            }
            KeyCode::Left if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.command(Command::Previous)
            }
            KeyCode::Right | KeyCode::Char('.') => self.seek_by(
                if shift {
                    SEEK_BIG_STEP_MS
                } else {
                    SEEK_STEP_MS
                },
                now,
            ),
            KeyCode::Left | KeyCode::Char(',') => self.seek_by(
                -(if shift {
                    SEEK_BIG_STEP_MS
                } else {
                    SEEK_STEP_MS
                }),
                now,
            ),
            KeyCode::Char(c @ '0'..='9') => {
                let fraction = f64::from(c.to_digit(10).unwrap_or(0)) / 10.0;
                self.seek_fraction(fraction, now);
            }
            KeyCode::Char('+' | '=') | KeyCode::Up => self.change_volume(VOLUME_STEP as i16),
            KeyCode::Char('-' | '_') | KeyCode::Down => self.change_volume(-(VOLUME_STEP as i16)),
            KeyCode::Char('m') => self.toggle_mute(),
            KeyCode::Char('s') => {
                let on = !self.playback.shuffle;
                self.playback.shuffle = on;
                self.command(Command::SetShuffle(on));
            }
            KeyCode::Char('r') => {
                let mode = self.playback.repeat.next();
                self.playback.repeat = mode;
                self.command(Command::SetRepeat(mode));
            }
            KeyCode::Tab | KeyCode::BackTab => self.toggle_panel(),
            KeyCode::Char('/') => self.overlay = Some(Overlay::Search(Search::default())),
            KeyCode::Char('l') => self.open_library(),
            KeyCode::Char('d') => {
                let selected = self.devices.iter().position(|d| d.is_active).unwrap_or(0);
                self.overlay = Some(Overlay::Devices { selected });
            }
            KeyCode::Char('o') => {
                self.overlay = Some(Overlay::Link {
                    input: Input::default(),
                    error: None,
                })
            }
            KeyCode::Char('L') => {
                self.playback.status = PlayStatus::Loading;
                self.command(Command::PlayLikedSongs);
            }
            KeyCode::Char('?') | KeyCode::F(1) => self.overlay = Some(Overlay::Help),
            KeyCode::Char('X') => self.command(Command::SignOut),
            _ => {}
        }
    }

    fn on_sign_in_key(&mut self, key: KeyEvent) {
        match (&self.connection, key.code) {
            (_, KeyCode::Char('q')) => self.quit(),
            (ConnectionState::SignedOut { .. }, KeyCode::Enter) => {
                self.notice = None;
                self.sign_in_error = None;
                self.command(Command::SignIn);
            }
            (
                ConnectionState::SignedOut { .. }
                | ConnectionState::Failed { .. }
                | ConnectionState::Reconnecting { .. },
                KeyCode::Char('i'),
            ) => {
                self.overlay = Some(Overlay::ClientId {
                    input: Input::default(),
                    error: None,
                });
            }
            (
                ConnectionState::SignedOut { .. }
                | ConnectionState::Failed { .. }
                | ConnectionState::Reconnecting { .. },
                KeyCode::Char('o'),
            ) => self.effects.push(Effect::OpenUrl(DASHBOARD_URL.into())),
            (
                ConnectionState::SignedOut { .. }
                | ConnectionState::Failed { .. }
                | ConnectionState::Reconnecting { .. },
                KeyCode::Char('c'),
            ) => {
                self.effects.push(Effect::Copy(redirect_uri()));
                self.info("Redirect URI copied.".into(), Instant::now());
            }
            (
                ConnectionState::WaitingForBrowser { url, .. },
                KeyCode::Enter | KeyCode::Char('o'),
            ) => {
                self.effects.push(Effect::OpenUrl(url.clone()));
            }
            (ConnectionState::WaitingForBrowser { url, .. }, KeyCode::Char('c')) => {
                self.effects.push(Effect::Copy(url.clone()));
                self.info(
                    "Sign-in link copied. Paste it into your browser.".into(),
                    Instant::now(),
                );
            }
            (ConnectionState::WaitingForBrowser { .. }, KeyCode::Esc) => {
                self.command(Command::CancelSignIn)
            }
            (
                ConnectionState::Failed { .. } | ConnectionState::Reconnecting { .. },
                KeyCode::Char('r') | KeyCode::Enter,
            ) => self.command(Command::Retry),
            (ConnectionState::Failed { .. }, KeyCode::Char('x')) => self.command(Command::SignOut),
            _ => {}
        }
    }

    fn on_overlay_key(&mut self, key: KeyEvent, now: Instant) {
        let Some(overlay) = self.overlay.as_mut() else {
            return;
        };
        if key.code == KeyCode::Esc {
            self.overlay = None;
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let up = matches!(key.code, KeyCode::Up)
            || (ctrl && matches!(key.code, KeyCode::Char('p' | 'k')));
        let down = matches!(key.code, KeyCode::Down)
            || (ctrl && matches!(key.code, KeyCode::Char('n' | 'j')));

        match overlay {
            Overlay::Help => {
                if matches!(key.code, KeyCode::Char('?' | 'q') | KeyCode::Enter) {
                    self.overlay = None;
                }
            }
            Overlay::Search(search) => {
                let count = search.results.len();
                if up || down {
                    search.selected = step(search.selected, count, up);
                } else if key.code == KeyCode::Enter {
                    if let Some(item) = search.results.get(search.selected).cloned() {
                        self.play_item(&item);
                    }
                } else if key.code == KeyCode::Tab || (ctrl && key.code == KeyCode::Char('a')) {
                    if let Some(item) = search.results.get(search.selected).cloned() {
                        self.enqueue(&item, now);
                    }
                } else if search.input.handle(key) {
                    search.due = Some(now + SEARCH_DEBOUNCE);
                    if search.input.trimmed().is_empty() {
                        search.results.clear();
                        search.shown_query.clear();
                        search.loading = false;
                    }
                }
            }
            Overlay::Library { filter, selected } => {
                let items = filtered(self.playlists.as_deref().unwrap_or_default(), filter);
                if up || down {
                    *selected = step(*selected, items.len(), up);
                } else if key.code == KeyCode::Enter {
                    if let Some(item) = items.get(*selected).map(|i| (*i).clone()) {
                        self.play_item(&item);
                    }
                } else if filter.handle(key) {
                    *selected = 0;
                }
            }
            Overlay::Devices { selected } => {
                if up || down || matches!(key.code, KeyCode::Char('j' | 'k')) {
                    let up = up || key.code == KeyCode::Char('k');
                    *selected = step(*selected, self.devices.len(), up);
                } else if key.code == KeyCode::Enter {
                    if let Some(device) = self.devices.get(*selected).cloned() {
                        self.overlay = None;
                        if !device.is_active {
                            self.command(Command::TransferTo(device.id));
                        }
                    }
                } else if key.code == KeyCode::Char('q') {
                    self.overlay = None;
                }
            }
            Overlay::Link { input, error } => {
                if key.code == KeyCode::Enter {
                    match SpotifyLink::parse(input.trimmed()) {
                        Ok(link) => {
                            self.overlay = None;
                            self.playback.status = PlayStatus::Loading;
                            self.command(Command::PlayLink(link));
                        }
                        Err(e) => *error = Some(e.to_string()),
                    }
                } else if input.handle(key) {
                    *error = None;
                }
            }
            Overlay::ClientId { input, error } => {
                if key.code == KeyCode::Enter {
                    let id = input.trimmed().to_owned();
                    if id.is_empty() || is_valid_client_id(&id) {
                        self.overlay = None;
                        self.effects.push(Effect::Engine(Command::SetClientId(id)));
                    } else {
                        *error = Some(
                            "A client ID is 32 letters and digits. Copy it from the \
                             Spotify developer dashboard."
                                .into(),
                        );
                    }
                } else if input.handle(key) {
                    *error = None;
                }
            }
        }
    }

    fn on_paste(&mut self, text: &str, now: Instant) {
        let in_player = self.in_player();
        match &mut self.overlay {
            Some(Overlay::Search(search)) => {
                search.input.paste(text);
                search.due = Some(now + SEARCH_DEBOUNCE);
            }
            Some(Overlay::Library { filter, selected }) => {
                filter.paste(text);
                *selected = 0;
            }
            Some(Overlay::Link { input, error }) => {
                input.paste(text);
                *error = None;
            }
            Some(Overlay::ClientId { input, error }) => {
                input.paste(text);
                *error = None;
            }
            Some(_) => {}
            // Pasting a Spotify link straight into the player plays it.
            None if in_player => match SpotifyLink::parse(text) {
                Ok(link) => {
                    self.playback.status = PlayStatus::Loading;
                    self.command(Command::PlayLink(link));
                }
                Err(e) => self.error(e.to_string(), now),
            },
            None => {}
        }
    }

    fn on_mouse(&mut self, mouse: MouseEvent, now: Instant) {
        let at = Position::new(mouse.column, mouse.row);
        let in_player = self.in_player();
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
                if self.overlay.is_none()
                    && let Some(bar) = self.hits.progress
                    && bar.contains(at)
                    && bar.width > 1
                {
                    let fraction = f64::from(at.x - bar.x) / f64::from(bar.width - 1);
                    self.seek_fraction(fraction, now);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let up = mouse.kind == MouseEventKind::ScrollUp;
                match &mut self.overlay {
                    Some(Overlay::Search(s)) => s.selected = step(s.selected, s.results.len(), up),
                    Some(Overlay::Devices { selected }) => {
                        *selected = step(*selected, self.devices.len(), up)
                    }
                    Some(Overlay::Library { filter, selected }) => {
                        let n =
                            filtered(self.playlists.as_deref().unwrap_or_default(), filter).len();
                        *selected = step(*selected, n, up);
                    }
                    Some(_) => {}
                    None if in_player => self.change_volume(if up { 2 } else { -2 }),
                    None => {}
                }
            }
            _ => {}
        }
    }

    // ---- actions -------------------------------------------------------

    fn quit(&mut self) {
        if !self.quitting {
            self.quitting = true;
            self.effects.push(Effect::Engine(Command::Shutdown));
        }
    }

    fn command(&mut self, command: Command) {
        self.effects.push(Effect::Engine(command));
    }

    fn play_pause(&mut self, now: Instant) {
        if self.is_connected() {
            self.playback.toggle_optimistic(now);
            self.command(Command::PlayPause);
        }
    }

    fn seek_by(&mut self, delta_ms: i64, now: Instant) {
        if self.playback.track.is_none() {
            return;
        }
        let target = i64::from(self.playback.position(now)) + delta_ms;
        let ms = self.playback.seek(target, now);
        self.command(Command::Seek(ms));
    }

    fn seek_fraction(&mut self, fraction: f64, now: Instant) {
        let Some(duration) = self.playback.track.as_ref().map(|t| t.duration_ms) else {
            return;
        };
        let target = (f64::from(duration) * fraction.clamp(0.0, 1.0)) as i64;
        let ms = self.playback.seek(target, now);
        self.command(Command::Seek(ms));
    }

    fn change_volume(&mut self, delta: i16) {
        let v = (i16::from(self.playback.volume) + delta).clamp(0, 100) as u8;
        self.muted_volume = None;
        self.set_volume(v);
    }

    fn toggle_mute(&mut self) {
        match self.muted_volume.take() {
            Some(previous) => self.set_volume(previous),
            None => {
                self.muted_volume = Some(self.playback.volume.max(VOLUME_STEP));
                self.set_volume(0);
            }
        }
    }

    fn set_volume(&mut self, percent: u8) {
        self.playback.volume = percent;
        self.command(Command::SetVolume(volume::from_percent(f32::from(percent))));
    }

    fn toggle_panel(&mut self) {
        self.panel = match self.panel {
            Panel::Lyrics => {
                self.command(Command::LoadQueue);
                Panel::Queue
            }
            Panel::Queue => Panel::Lyrics,
        };
    }

    fn open_library(&mut self) {
        // Always refresh: playlists change in other apps.
        self.command(Command::LoadPlaylists);
        self.overlay = Some(Overlay::Library {
            filter: Input::default(),
            selected: 0,
        });
    }

    fn play_item(&mut self, item: &CatalogItem) {
        self.overlay = None;
        self.playback.status = PlayStatus::Loading;
        self.command(Command::PlayUri(item.uri.clone()));
    }

    fn enqueue(&mut self, item: &CatalogItem, now: Instant) {
        if item.kind == CatalogKind::Track {
            self.command(Command::AddToQueue(item.uri.clone()));
            if self.panel == Panel::Queue {
                self.command(Command::LoadQueue);
            }
        } else {
            self.info("Only songs can be added to the queue.".into(), now);
        }
    }

    fn info(&mut self, text: String, now: Instant) {
        self.notify(text, NoticeKind::Info, now);
    }

    fn error(&mut self, text: String, now: Instant) {
        self.notify(text, NoticeKind::Error, now);
    }

    fn notify(&mut self, text: String, kind: NoticeKind, now: Instant) {
        let extra = Duration::from_millis(40 * text.len() as u64).min(Duration::from_secs(4));
        self.notice = Some(Notice {
            text,
            kind,
            until: now + NOTICE_TIME + extra,
        });
    }
}

/// Library entries matching the filter, case-insensitively.
pub fn filtered<'a>(items: &'a [CatalogItem], filter: &Input) -> Vec<&'a CatalogItem> {
    let needle = filter.trimmed().to_lowercase();
    items
        .iter()
        .filter(|i| needle.is_empty() || i.name.to_lowercase().contains(&needle))
        .collect()
}

/// Move a list selection, wrapping around.
fn step(selected: usize, len: usize, up: bool) -> usize {
    match (len, up) {
        (0, _) => 0,
        (_, true) => selected.checked_sub(1).unwrap_or(len - 1),
        (_, false) => (selected + 1) % len,
    }
}

/// Redraw often enough for smooth motion, but no more.
fn frame_interval(app: &App) -> Duration {
    if app.playback.is_playing() && app.overlay.is_none() {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(80)
    }
}

/// A small insertion-ordered cache.
struct Cache<T> {
    map: HashMap<String, T>,
    order: VecDeque<String>,
}

impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<T> Cache<T> {
    fn get(&self, key: &str) -> Option<&T> {
        self.map.get(key)
    }

    fn put(&mut self, key: String, value: T) {
        if self.map.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
            if self.order.len() > CACHE_SIZE
                && let Some(old) = self.order.pop_front()
            {
                self.map.remove(&old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::PlaybackUpdate;

    fn connected() -> App {
        let mut app = App::new(false, true, true);
        app.on_engine(
            Event::Connection(ConnectionState::Connected {
                username: "me".into(),
            }),
            Instant::now(),
        );
        app.take_effects();
        app
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_terminal(
            TermEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)),
            Instant::now(),
        );
    }

    fn track(uri: &str) -> TrackInfo {
        TrackInfo {
            uri: uri.into(),
            title: "Song".into(),
            artists: vec!["Artist".into()],
            duration_ms: 200_000,
            art_url: Some(format!("https://img/{uri}")),
            ..TrackInfo::default()
        }
    }

    #[test]
    fn track_change_fetches_cover_and_lyrics() {
        let mut app = connected();
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:a"))),
            Instant::now(),
        );
        let effects = app.take_effects();
        assert!(effects.contains(&Effect::FetchCover("https://img/spotify:track:a".into())));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::FetchLyrics(t) if t.uri == "spotify:track:a"))
        );
        assert_eq!(app.lyrics, Lyrics::Loading);

        // Cached lyrics are reused without another lookup.
        app.on_loaded(
            Loaded::Lyrics {
                uri: "spotify:track:a".into(),
                lyrics: Lyrics::Instrumental,
            },
            Instant::now(),
        );
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:b"))),
            Instant::now(),
        );
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:a"))),
            Instant::now(),
        );
        assert_eq!(app.lyrics, Lyrics::Instrumental);
    }

    #[test]
    fn keys_send_commands() {
        let mut app = connected();
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track("spotify:track:a"))),
            Instant::now(),
        );
        app.on_engine(Event::Playback(PlaybackUpdate::Playing), Instant::now());
        app.take_effects();

        press(&mut app, KeyCode::Char(' '));
        assert_eq!(app.playback.status, PlayStatus::Paused);
        press(&mut app, KeyCode::Char('n'));
        press(&mut app, KeyCode::Char('s'));
        press(&mut app, KeyCode::Char('5'));
        let effects = app.take_effects();
        assert_eq!(
            effects,
            vec![
                Effect::Engine(Command::PlayPause),
                Effect::Engine(Command::Next),
                Effect::Engine(Command::SetShuffle(true)),
                Effect::Engine(Command::Seek(100_000)),
            ]
        );
    }

    #[test]
    fn volume_and_mute() {
        let mut app = connected();
        app.playback.volume = 40;
        press(&mut app, KeyCode::Char('+'));
        assert_eq!(app.playback.volume, 45);
        press(&mut app, KeyCode::Char('m'));
        assert_eq!(app.playback.volume, 0);
        press(&mut app, KeyCode::Char('m'));
        assert_eq!(app.playback.volume, 45);
    }

    #[test]
    fn search_is_debounced_and_ignores_stale_results() {
        let mut app = connected();
        press(&mut app, KeyCode::Char('/'));
        for c in "abba".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        assert!(app.take_effects().is_empty(), "nothing sent while typing");
        app.on_tick(Instant::now() + SEARCH_DEBOUNCE * 2);
        assert_eq!(
            app.take_effects(),
            vec![Effect::Engine(Command::Search("abba".into()))]
        );

        let item = CatalogItem {
            kind: CatalogKind::Track,
            uri: "spotify:track:x".into(),
            name: "Dancing Queen".into(),
            detail: "ABBA".into(),
            duration_ms: Some(1),
        };
        app.on_engine(
            Event::SearchResults {
                query: "old".into(),
                items: vec![item.clone()],
            },
            Instant::now(),
        );
        let Some(Overlay::Search(search)) = &app.overlay else {
            panic!("search closed")
        };
        assert!(search.results.is_empty());

        app.on_engine(
            Event::SearchResults {
                query: "abba".into(),
                items: vec![item],
            },
            Instant::now(),
        );
        press(&mut app, KeyCode::Enter);
        assert!(app.overlay.is_none());
        assert_eq!(
            app.take_effects(),
            vec![Effect::Engine(Command::PlayUri("spotify:track:x".into()))]
        );
    }

    #[test]
    fn sign_in_screen_keys() {
        let mut app = App::new(false, true, true);
        app.on_engine(
            Event::Connection(ConnectionState::SignedOut { message: None }),
            Instant::now(),
        );
        app.take_effects();
        press(&mut app, KeyCode::Char(' '));
        assert!(app.take_effects().is_empty(), "player keys do nothing here");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.take_effects(), vec![Effect::Engine(Command::SignIn)]);

        press(&mut app, KeyCode::Char('i'));
        for c in "nope".chars() {
            press(&mut app, KeyCode::Char(c));
        }
        press(&mut app, KeyCode::Enter);
        assert!(matches!(
            &app.overlay,
            Some(Overlay::ClientId { error: Some(_), .. })
        ));
    }

    #[test]
    fn quitting_shuts_the_engine_down_once() {
        let mut app = connected();
        press(&mut app, KeyCode::Char('q'));
        press(&mut app, KeyCode::Char('q'));
        assert_eq!(app.take_effects(), vec![Effect::Engine(Command::Shutdown)]);
        assert!(app.quitting());
    }

    #[test]
    fn list_steps_wrap() {
        assert_eq!(step(0, 3, true), 2);
        assert_eq!(step(2, 3, false), 0);
        assert_eq!(step(0, 0, false), 0);
    }
}
