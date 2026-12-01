//! Player state and input handling.
//!
//! [`App`] never does I/O. Input and engine events update the state and queue
//! [`Effect`]s, which the event loop carries out. That keeps every key press
//! instant and makes the behaviour testable without a terminal.

use std::{
    collections::{HashMap, HashSet, VecDeque},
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
    color::Rgb,
    input::Input,
    look::Look,
    lyrics::Lyrics,
    media::{self, Cover, Loaded, Picture},
    playback::{PlayStatus, Playback},
    theme::{self, AccentFade, DEFAULT_ACCENT, Theme},
};
use crate::{
    config::{DASHBOARD_URL, is_valid_client_id, redirect_uri},
    engine::{
        CatalogItem, CatalogKind, Command, ConnectionState, DeviceInfo, Event, PlaybackUpdate,
        TrackInfo, volume,
    },
    spotify::SpotifyLink,
};

const SEEK_STEP_MS: i64 = 5_000;
const SEEK_BIG_STEP_MS: i64 = 15_000;
const VOLUME_STEP: u8 = 5;
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(280);
const NOTICE_TIME: Duration = Duration::from_secs(4);
const CACHE_SIZE: usize = 24;
/// "Previous" this far into a song starts it over, as in Spotify.
const RESTART_AFTER_MS: u32 = 3_000;
/// Songs remembered for an instant "previous".
const HISTORY_SIZE: usize = 30;
/// A new theme's layout fades in over this long…
const LOOK_FADE: Duration = Duration::from_millis(480);
/// …and a new song's words over this long.
const SONG_FADE: Duration = Duration::from_millis(420);
/// How long the cover cross-fade takes.
pub const COVER_FADE: Duration = Duration::from_millis(540);

/// Work for the event loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Engine(Command),
    FetchCover(String),
    FetchLyrics(TrackInfo),
    OpenUrl(String),
    Copy(String),
    SetTitle(String),
    SaveLook(Look),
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
    Library {
        filter: Input,
        selected: usize,
    },
    Devices {
        selected: usize,
    },
    Link {
        input: Input,
        error: Option<String>,
    },
    ClientId {
        input: Input,
        error: Option<String>,
    },
    Help,
    /// The theme picker. Moving previews; esc goes back to `original`.
    Themes {
        selected: usize,
        original: Look,
    },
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
    pub encoded: Option<(Size, Picture)>,
    pub pending: Option<Size>,
    /// The cross-fade from the previous song's cover, while it runs.
    pub fade: Option<CoverFade>,
}

/// The previous cover, kept on screen until the new one is ready, then
/// blended into it.
pub struct CoverFade {
    pub from: Arc<Cover>,
    pub from_encoded: Option<(Size, Picture)>,
    /// In-between frames, and when they started playing.
    pub frames: Vec<Picture>,
    pub started: Option<Instant>,
}

impl CoverState {
    /// What to draw now for a cover of `size` cells in a slot of `room`.
    pub fn shown(&self, size: Size, room: Size, now: Instant) -> Option<&Picture> {
        let fits = |(s, p): &(Size, Picture)| {
            // An older encoding is fine while a new size is prepared, if it fits.
            let ps = p.size();
            *s == size || (ps.width <= room.width && ps.height <= room.height)
        };
        if let Some(fade) = &self.fade {
            match fade.started {
                Some(started) if !fade.frames.is_empty() => {
                    let step = COVER_FADE.as_secs_f32() / (fade.frames.len() + 1) as f32;
                    let i = (now.saturating_duration_since(started).as_secs_f32() / step) as usize;
                    if let Some(frame) = fade.frames.get(i) {
                        return Some(frame);
                    }
                }
                None if self.encoded.is_none() => {
                    return fade
                        .from_encoded
                        .as_ref()
                        .filter(|e| fits(e))
                        .map(|(_, p)| p);
                }
                _ => {}
            }
        }
        self.encoded.as_ref().filter(|e| fits(e)).map(|(_, p)| p)
    }

    fn fading(&self, now: Instant) -> bool {
        self.fade.as_ref().is_some_and(|f| {
            f.started
                .is_none_or(|s| now.saturating_duration_since(s) < COVER_FADE)
        })
    }
}

/// Theme pictures made from a cover, encoded at a size in cells.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArtKey {
    pub url: String,
    pub size: Size,
    pub kind: ArtKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtKind {
    /// Every frame of the turning record.
    Vinyl,
    /// The song before, peeking out left of the cover.
    Before,
    /// The song after, peeking out on the right.
    After,
}

/// Theme art to make: from this cover, on this background.
pub struct ArtJob {
    pub key: ArtKey,
    pub cover: Arc<Cover>,
    pub background: Option<Rgb>,
    pub accent: Rgb,
}

/// Theme art kept at once; a record is a couple of hundred images, so few
/// are kept.
const ART_CACHE: usize = 6;

/// A cover to encode for the terminal.
pub struct CoverJob {
    pub url: String,
    pub cover: Arc<Cover>,
    pub size: Size,
    pub from: Option<Arc<Cover>>,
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
    /// The player theme.
    pub look: Look,
    /// The player fading in after a theme or song change: since, for how long.
    pub fade_in: Option<(Instant, Duration)>,
    /// The previous song's cover, which Glass's backdrop blends away from.
    pub backdrop_from: Option<Arc<Cover>>,
    pub hits: Hits,
    pub started: Instant,
    paint_background: bool,
    accent: AccentFade,
    muted_volume: Option<u8>,
    cover_cache: Cache<Arc<Cover>>,
    lyrics_cache: Cache<Lyrics>,
    /// Songs played before this one, newest last.
    history: Vec<TrackInfo>,
    /// Cover and lyrics already on their way, so they aren't asked for twice.
    cover_loading: Option<String>,
    lyrics_loading: Option<String>,
    art: HashMap<ArtKey, Vec<Picture>>,
    art_order: VecDeque<ArtKey>,
    art_pending: HashSet<ArtKey>,
    art_wanted: Vec<ArtKey>,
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
            look: Look::default(),
            fade_in: None,
            backdrop_from: None,
            hits: Hits::default(),
            started: Instant::now(),
            paint_background,
            accent: AccentFade::new(DEFAULT_ACCENT),
            muted_volume: None,
            cover_cache: Cache::default(),
            lyrics_cache: Cache::default(),
            history: Vec::new(),
            cover_loading: None,
            lyrics_loading: None,
            art: HashMap::new(),
            art_order: VecDeque::new(),
            art_pending: HashSet::new(),
            art_wanted: Vec::new(),
            effects: Vec::new(),
            quitting: false,
        }
    }

    pub fn theme(&self, now: Instant) -> Theme {
        let accent = self.accent.current(now);
        // Glass draws on the blurred cover: fade text towards its middle.
        if self.look == Look::Glass
            && self.paint_background
            && self.in_player()
            && let Some(cover) = &self.cover
        {
            let middle = cover.cover.backdrop.at(0.5, 0.5);
            let target = cover.cover.accent.unwrap_or(DEFAULT_ACCENT);
            return Theme::on(accent, theme::frosted(theme::glass_tint(middle, target)));
        }
        Theme::new(accent, self.paint_background)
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
        let frame = self
            .is_animating(now)
            .then(|| now + frame_interval(self, now));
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
            || self.cover.as_ref().is_some_and(|c| c.fading(now))
            || self.fade_in_level(now).is_some()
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
        if let Some(cover) = &mut self.cover
            && cover.fade.as_ref().is_some_and(|f| f.started.is_some())
            && !cover.fading(now)
        {
            cover.fade = None;
        }
    }

    // ---- engine events -------------------------------------------------

    pub fn on_engine(&mut self, event: Event, now: Instant) {
        match event {
            Event::Connection(state) => self.on_connection(state, now),
            Event::Playback(update) => self.apply_playback(update, now),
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
            Event::Queue(mut tracks) => {
                // Asked for right after a skip, Spotify may still list the
                // song now showing as next. Keep only what comes after it.
                let current = self.playback.track.as_ref().map(|t| &t.uri);
                if let Some(at) = tracks.iter().position(|t| Some(&t.uri) == current) {
                    tracks.drain(..=at);
                }
                self.queue = Some(tracks);
                self.prefetch_next();
            }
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

    fn apply_playback(&mut self, update: PlaybackUpdate, now: Instant) {
        let before = self.playback.track.clone();
        if self.playback.apply(update, now) {
            self.remember(before);
            self.on_track_changed(now);
        }
    }

    /// Keep the song that just ended for "previous". Going back pops it.
    fn remember(&mut self, before: Option<TrackInfo>) {
        let now_uri = self.playback.track.as_ref().map(|t| &t.uri);
        if self.history.last().map(|t| &t.uri) == now_uri && now_uri.is_some() {
            self.history.pop();
        } else if let Some(track) = before {
            self.history.push(track);
            if self.history.len() > HISTORY_SIZE {
                self.history.remove(0);
            }
        }
    }

    /// Show the next song straight away; Spotify confirms in the background.
    fn skip_next(&mut self, now: Instant) {
        if !self.is_connected() {
            return;
        }
        self.command(Command::Next);
        if let Some(next) = self.queue.as_ref().and_then(|q| q.first()).cloned() {
            self.show_track_now(next, now);
        }
    }

    /// Start the song over, or show the one before, straight away.
    fn skip_previous(&mut self, now: Instant) {
        if !self.is_connected() || self.playback.track.is_none() {
            return;
        }
        self.command(Command::Previous);
        if self.playback.position(now) > RESTART_AFTER_MS {
            self.playback.seek(0, now);
        } else if let Some(previous) = self.history.last().cloned() {
            self.show_track_now(previous, now);
        }
    }

    fn show_track_now(&mut self, track: TrackInfo, now: Instant) {
        self.apply_playback(PlaybackUpdate::Track(track), now);
        if self.playback.status == PlayStatus::Paused {
            // Skipping starts playback in Spotify.
            self.apply_playback(PlaybackUpdate::Playing, now);
        }
    }

    /// Fetch the next song's cover (and accent) and lyrics ahead of time,
    /// so skipping to it shows everything at once.
    fn prefetch_next(&mut self) {
        let Some(next) = self.queue.as_ref().and_then(|q| q.first()).cloned() else {
            return;
        };
        if let Some(url) = next.art_url.clone()
            && self.cover_cache.get(&url).is_none()
            && self.cover_loading.as_ref() != Some(&url)
        {
            self.cover_loading = Some(url.clone());
            self.effects.push(Effect::FetchCover(url));
        }
        if self.lyrics_cache.get(&next.uri).is_none()
            && self.lyrics_loading.as_ref() != Some(&next.uri)
        {
            self.lyrics_loading = Some(next.uri.clone());
            self.effects.push(Effect::FetchLyrics(next));
        }
    }

    /// How far the player has faded in, 0 to 1, while it's fading.
    pub fn fade_in_level(&self, now: Instant) -> Option<f32> {
        let (since, length) = self.fade_in?;
        let t = now.saturating_duration_since(since).as_secs_f32() / length.as_secs_f32();
        (t < 1.0).then_some(t)
    }

    fn on_track_changed(&mut self, now: Instant) {
        if self.playback.track.is_some() && self.in_player() {
            // A theme fade already running carries on; otherwise fade the
            // new song's words in.
            if self.fade_in_level(now).is_none() {
                self.fade_in = Some((now, SONG_FADE));
            }
        }
        // The queue moves up by one when the new song was next in it.
        let new_uri = self.playback.track.as_ref().map(|t| t.uri.clone());
        self.queue = self
            .queue
            .take()
            .filter(|q| q.first().map(|t| &t.uri) == new_uri.as_ref())
            .map(|mut q| {
                q.remove(0);
                q
            });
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
                if self.lyrics_loading.as_ref() != Some(&track.uri) {
                    self.lyrics_loading = Some(track.uri.clone());
                    self.effects.push(Effect::FetchLyrics(track.clone()));
                }
                Lyrics::Loading
            }
        };

        match track.art_url.clone() {
            Some(url) if self.cover.as_ref().is_some_and(|c| c.url == url) => {}
            Some(url) => match self.cover_cache.get(&url).cloned() {
                Some(cover) => self.show_cover(url, cover, now),
                // The old cover stays up until this one arrives. Fetched even
                // with covers hidden: the accent colour needs it.
                None => {
                    if self.cover_loading.as_ref() != Some(&url) {
                        self.cover_loading = Some(url.clone());
                        self.effects.push(Effect::FetchCover(url));
                    }
                }
            },
            None => {
                self.cover = None;
                self.accent.set(DEFAULT_ACCENT, now);
            }
        }

        // Always: "up next" is also what makes skipping instant.
        self.effects.push(Effect::Engine(Command::LoadQueue));
    }

    fn show_cover(&mut self, url: String, cover: Arc<Cover>, now: Instant) {
        self.accent.set(cover.accent.unwrap_or(DEFAULT_ACCENT), now);
        self.backdrop_from = self.cover.as_ref().map(|c| c.cover.clone());
        // Fade from what's on screen now: the last cover, or the start of a
        // fade that hasn't had its frames yet.
        let fade = self.cover.take().and_then(|old| match old.fade {
            Some(fade) if fade.started.is_none() && old.encoded.is_none() => Some(fade),
            _ => old.encoded.is_some().then_some(CoverFade {
                from: old.cover,
                from_encoded: old.encoded,
                frames: Vec::new(),
                started: None,
            }),
        });
        self.cover = Some(CoverState {
            url,
            cover,
            encoded: None,
            pending: None,
            fade,
        });
    }

    // ---- background results --------------------------------------------

    pub fn on_loaded(&mut self, loaded: Loaded, now: Instant) {
        let current_art = self.playback.track.as_ref().and_then(|t| t.art_url.clone());
        match loaded {
            Loaded::Cover { url, cover } => {
                if self.cover_loading.as_ref() == Some(&url) {
                    self.cover_loading = None;
                }
                let Some(cover) = cover else {
                    if current_art.as_deref() == Some(&url) {
                        self.cover = None;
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
                fade,
            } => {
                if let Some(state) = &mut self.cover
                    && state.url == url
                {
                    if state.pending == Some(size) {
                        state.pending = None;
                    }
                    if let Some(protocol) = protocol {
                        state.encoded = Some((size, protocol));
                        state.fade =
                            state
                                .fade
                                .take()
                                .filter(|_| !fade.is_empty())
                                .map(|f| CoverFade {
                                    frames: fade,
                                    started: Some(now),
                                    ..f
                                });
                    }
                }
            }
            Loaded::Art { key, frames } => {
                self.art_pending.remove(&key);
                if !frames.is_empty() {
                    if self.art.insert(key.clone(), frames).is_none() {
                        self.art_order.push_back(key);
                    }
                    while self.art_order.len() > ART_CACHE {
                        if let Some(old) = self.art_order.pop_front() {
                            self.art.remove(&old);
                        }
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
                if self.lyrics_loading.as_ref() == Some(&uri) {
                    self.lyrics_loading = None;
                }
                if self.playback.track.as_ref().is_some_and(|t| t.uri == uri) {
                    self.lyrics = lyrics.clone();
                }
                self.lyrics_cache.put(uri, lyrics);
            }
        }
    }

    /// After drawing: the cover encoding the view asked for, if it isn't
    /// already available or on its way, and the cover to fade from.
    pub fn wanted_encoding(&mut self) -> Option<CoverJob> {
        let size = self.hits.cover?;
        let state = self.cover.as_mut()?;
        let have = state.encoded.as_ref().map(|(s, _)| *s);
        if have == Some(size) || state.pending == Some(size) || !self.covers_enabled {
            return None;
        }
        state.pending = Some(size);
        let from = state
            .fade
            .as_ref()
            .filter(|f| f.started.is_none() && media::FADE_FRAMES > 0)
            .map(|f| f.from.clone());
        Some(CoverJob {
            url: state.url.clone(),
            cover: state.cover.clone(),
            size,
            from,
        })
    }

    /// Theme art for the view: there already, or asked for (and `None`).
    pub fn art(&mut self, key: ArtKey) -> Option<&[Picture]> {
        if !self.covers_enabled {
            return None;
        }
        if !self.art.contains_key(&key) {
            if !self.art_pending.contains(&key) && !self.art_wanted.contains(&key) {
                self.art_wanted.push(key);
            }
            return None;
        }
        self.art.get(&key).map(Vec::as_slice)
    }

    /// After drawing: theme art to make, for covers that have loaded.
    pub fn wanted_art(&mut self) -> Vec<ArtJob> {
        let wanted = std::mem::take(&mut self.art_wanted);
        wanted
            .into_iter()
            .filter_map(|key| {
                let cover = self.cover_cache.get(&key.url)?.clone();
                let accent = cover.accent.unwrap_or(DEFAULT_ACCENT);
                self.art_pending.insert(key.clone());
                Some(ArtJob {
                    background: self
                        .paint_background
                        .then(|| theme::plain_background(accent)),
                    accent,
                    cover,
                    key,
                })
            })
            .collect()
    }

    /// A cover that's loaded (or on screen), for theme art.
    pub fn has_cover(&self, url: &str) -> bool {
        self.cover_cache.get(url).is_some()
    }

    /// Songs either side of this one, for Flow.
    pub fn neighbours(&self) -> (Option<&TrackInfo>, Option<&TrackInfo>) {
        (
            self.history.last(),
            self.queue.as_ref().and_then(|q| q.first()),
        )
    }

    /// How far the colours are into the change to this song, 0 to 1.
    pub fn change_progress(&self, now: Instant) -> f32 {
        self.accent.progress(now)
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
            KeyCode::Char('n') => self.skip_next(now),
            KeyCode::Char('p') => self.skip_previous(now),
            KeyCode::Right if key.modifiers.contains(KeyModifiers::CONTROL) => self.skip_next(now),
            KeyCode::Left if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.skip_previous(now)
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
            KeyCode::Char('t') => {
                let selected = Look::ALL.iter().position(|l| *l == self.look).unwrap_or(0);
                self.overlay = Some(Overlay::Themes {
                    selected,
                    original: self.look,
                });
            }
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
            if let Overlay::Themes { original, .. } = overlay
                && self.look != *original
            {
                self.look = *original;
                self.fade_in = Some((now, LOOK_FADE));
            }
            self.overlay = None;
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let up = matches!(key.code, KeyCode::Up)
            || (ctrl && matches!(key.code, KeyCode::Char('p' | 'k')));
        let down = matches!(key.code, KeyCode::Down)
            || (ctrl && matches!(key.code, KeyCode::Char('n' | 'j')));

        match overlay {
            Overlay::Themes { selected, .. } => {
                if up || down || matches!(key.code, KeyCode::Char('j' | 'k')) {
                    let up = up || key.code == KeyCode::Char('k');
                    *selected = step(*selected, Look::ALL.len(), up);
                    self.look = Look::ALL[*selected];
                    self.fade_in = Some((now, LOOK_FADE));
                } else if let KeyCode::Char(c @ '1'..='4') = key.code {
                    *selected = usize::from(c as u8 - b'1');
                    if self.look != Look::ALL[*selected] {
                        self.look = Look::ALL[*selected];
                        self.fade_in = Some((now, LOOK_FADE));
                    }
                } else if matches!(key.code, KeyCode::Enter | KeyCode::Char('t')) {
                    self.overlay = None;
                    self.effects.push(Effect::SaveLook(self.look));
                    let name = self.look.name();
                    self.info(format!("{name} theme saved."), now);
                } else if key.code == KeyCode::Char('q') {
                    self.overlay = None;
                }
            }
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
fn frame_interval(app: &App, now: Instant) -> Duration {
    // Colour and cover fades get a smooth frame rate; the rest is calmer.
    let playing = app.playback.is_playing() && app.in_player();
    if app.accent.is_animating(now)
        || app.cover.as_ref().is_some_and(|c| c.fading(now))
        || app.fade_in_level(now).is_some()
    {
        Duration::from_millis(33)
    } else if app.look == Look::Wave && app.playback.is_moving() && app.in_player() {
        Duration::from_millis(50)
    } else if playing && app.look == Look::Vinyl && app.logo_animated {
        // One frame of the record per tick, 24 a second.
        let frame = super::art::VINYL_TURN_MS / super::art::VINYL_FRAMES as u32;
        Duration::from_millis(u64::from(frame))
    } else if app.playback.is_playing() && app.overlay.is_none() {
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

    fn playing(app: &mut App, uri: &str) {
        app.on_engine(
            Event::Playback(PlaybackUpdate::Track(track(uri))),
            Instant::now(),
        );
        app.on_engine(Event::Playback(PlaybackUpdate::Playing), Instant::now());
    }

    fn uri(app: &App) -> &str {
        &app.playback.track.as_ref().unwrap().uri
    }

    #[test]
    fn next_shows_the_queued_song_at_once_and_prefetches_after_it() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        let effects = app.take_effects();
        assert!(effects.contains(&Effect::Engine(Command::LoadQueue)));
        app.on_engine(
            Event::Queue(vec![track("spotify:track:b"), track("spotify:track:c")]),
            Instant::now(),
        );
        // The next song's cover and lyrics load before anyone skips.
        let effects = app.take_effects();
        assert!(effects.contains(&Effect::FetchCover("https://img/spotify:track:b".into())));
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::FetchLyrics(t) if t.uri == "spotify:track:b"))
        );

        press(&mut app, KeyCode::Char('n'));
        assert_eq!(uri(&app), "spotify:track:b");
        assert_eq!(app.queue.as_ref().unwrap()[0].uri, "spotify:track:c");
        let effects = app.take_effects();
        assert!(effects.contains(&Effect::Engine(Command::Next)));
        // Already on its way: not fetched twice.
        assert!(!effects.contains(&Effect::FetchCover("https://img/spotify:track:b".into())));

        // Spotify confirming the same song changes nothing.
        playing(&mut app, "spotify:track:b");
        assert_eq!(uri(&app), "spotify:track:b");
    }

    #[test]
    fn previous_goes_back_through_history_or_restarts() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        playing(&mut app, "spotify:track:b");
        app.take_effects();

        // Early in a song: back to the one before, straight away.
        press(&mut app, KeyCode::Char('p'));
        assert_eq!(uri(&app), "spotify:track:a");
        assert!(
            app.take_effects()
                .contains(&Effect::Engine(Command::Previous))
        );

        // Late in a song: start it over.
        let now = Instant::now();
        app.playback.seek(60_000, now);
        press(&mut app, KeyCode::Char('p'));
        assert_eq!(uri(&app), "spotify:track:a");
        assert!(app.playback.position(Instant::now()) < 1_000);
    }

    #[test]
    fn a_stale_queue_after_a_skip_is_trimmed() {
        let mut app = connected();
        playing(&mut app, "spotify:track:b");
        app.on_engine(
            Event::Queue(vec![track("spotify:track:b"), track("spotify:track:c")]),
            Instant::now(),
        );
        assert_eq!(app.queue.as_ref().unwrap().len(), 1);
        assert_eq!(app.queue.as_ref().unwrap()[0].uri, "spotify:track:c");
    }

    #[test]
    fn theme_picker_previews_keeps_and_cancels() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();
        assert_eq!(app.look, Look::Flow);

        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Down);
        assert_eq!(app.look, Look::Vinyl, "moving previews");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.look, Look::Flow, "esc puts it back");
        assert!(app.overlay.is_none());

        press(&mut app, KeyCode::Char('t'));
        press(&mut app, KeyCode::Char('4'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.look, Look::Glass);
        assert!(app.take_effects().contains(&Effect::SaveLook(Look::Glass)));
    }

    #[test]
    fn skipping_with_nothing_known_waits_for_spotify() {
        let mut app = connected();
        playing(&mut app, "spotify:track:a");
        app.take_effects();
        press(&mut app, KeyCode::Char('n'));
        assert_eq!(uri(&app), "spotify:track:a");
        assert!(app.take_effects().contains(&Effect::Engine(Command::Next)));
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
